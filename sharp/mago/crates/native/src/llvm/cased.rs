//! Holds a case of an enum as its number, as Rust does.
//!
//! A case is one object that lasts as long as the program, and code that held one counted a holder of it each time. Where
//! every value that a local, a parameter, a field or a result is ever given is a case of one enum or null, it holds which
//! case that is, counted from one, and zero for null. Code that compares it with a case compares two numbers, and code
//! that reads the case itself finds it in a list of them. The pass follows each value from where it is made through the
//! whole program.

use mago_hash::HashMap;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use super::families;
use super::laid::shows;
use super::spans::called_from_elsewhere;
use super::spans::root;
use super::unused::finds_by_name;
use crate::mir::Binary;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_cases(mut program: Program) -> Program {
    let has_cases = program.classes.iter().any(|class| !class.cases.is_empty());
    let numbered = program.classes.iter().any(|class| class.numbered);
    if !has_cases || numbered || finds_by_name(&program) || shows(&program) {
        return program;
    }
    let held = Places::of(&program);
    if !held.has_any() {
        return program;
    }
    for (id, class) in program.classes.iter_mut().enumerate() {
        for (index, kind) in class.fields.iter_mut().enumerate() {
            if held.field(id, index).enumeration().is_some() {
                *kind = Type::Int;
            }
        }
    }
    let counts: Vec<usize> = program.classes.iter().map(|class| class.cases.len()).collect();
    for (id, function) in program.functions.iter_mut().enumerate() {
        for (kind, held) in function.locals.iter_mut().zip(&held.locals[id]) {
            if held.enumeration().is_some() {
                *kind = Type::Int;
            }
        }
        if held.results[id].enumeration().is_some() {
            function.returns = Some(Type::Int);
        }
        Numbers { held: &held, counts: &counts, id }.statements(&mut function.body);
    }

    program
}

/// What a place of the program is given.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// Nothing but null yet.
    Unmet,
    /// A case of the enum or null, every time.
    Case(usize),
    Any,
}

impl Held {
    fn with(self, other: Self) -> Self {
        match (self, other) {
            (Self::Unmet, held) | (held, Self::Unmet) => held,
            (one, other) if one == other => one,
            _ => Self::Any,
        }
    }

    fn enumeration(self) -> Option<usize> {
        match self {
            Self::Case(class) => Some(class),
            _ => None,
        }
    }
}

struct Places {
    families: Vec<usize>,
    locals: Vec<Vec<Held>>,
    results: Vec<Held>,
    fields: HashMap<(usize, usize), Held>,
    /// What a field holds that no code is known to write.
    unwritten: Held,
}

impl Places {
    fn of(program: &Program) -> Self {
        let open = called_from_elsewhere(program);
        let mut held = Self {
            families: families(&program.classes),
            locals: Vec::with_capacity(open.len()),
            results: Vec::with_capacity(open.len()),
            fields: HashMap::default(),
            unwritten: Held::Unmet,
        };
        for (function, open) in program.functions.iter().zip(&open) {
            let pauses = function.asynchronous || function.yields.is_some();
            let start = |(local, kind): (usize, &Type)| {
                let is_open = pauses || (*open && local < function.parameters);

                if *kind == Type::Object && !is_open { Held::Unmet } else { Held::Any }
            };
            held.locals.push(function.locals.iter().enumerate().map(start).collect());
            let gives = function.returns == Some(Type::Object) && !pauses && !open;
            held.results.push(if gives { Held::Unmet } else { Held::Any });
        }
        for (id, class) in program.classes.iter().enumerate() {
            for (index, kind) in class.fields.iter().enumerate() {
                let is_late = class.late.iter().any(|late| late.field == index);
                if *kind != Type::Object || is_late {
                    held.fields.insert((held.families[id], index), Held::Any);
                }
            }
        }
        held.leave_out(program);
        held.follow(program);
        // A place that is given nothing stays as it is, and so does all that it is read for.
        for place in held.locals.iter_mut().flatten().chain(&mut held.results).chain(held.fields.values_mut()) {
            if *place == Held::Unmet {
                *place = Held::Any;
            }
        }
        held.unwritten = Held::Any;
        held.follow(program);

        held
    }

    fn follow(&mut self, program: &Program) {
        loop {
            let mut changed = false;
            for (id, function) in program.functions.iter().enumerate() {
                each_in(&function.body, &mut |node| changed |= self.node(id, node));
            }
            if !changed {
                return;
            }
        }
    }

    /// Leaves each field out that code reads in a way with no number for it: the statics of a class, a field that is
    /// changed where it lies, and one whose write is read for its value.
    fn leave_out(&mut self, program: &Program) {
        let (mut writes, mut others) = (HashMap::<(usize, usize), isize>::default(), Vec::new());
        for function in &program.functions {
            each_in(&function.body, &mut |node| match node {
                Node::Statement(Statement::Evaluate(value)) => {
                    if let Expression::SetField(_, class, index, _) = without_site(value) {
                        *writes.entry((self.families[class.0], *index)).or_default() -= 1;
                    }
                }
                Node::Expression(Expression::SetField(_, class, index, _)) => {
                    *writes.entry((self.families[class.0], *index)).or_default() += 1;
                }
                Node::Expression(Expression::Statics(class)) => {
                    let count = program.classes[class.0].fields.len();
                    others.extend((0..count).map(|index| (self.families[class.0], index)));
                }
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) => others.extend(self.field_of(place)),
                Node::Statement(
                    Statement::Clear(place)
                    | Statement::Append(place, _)
                    | Statement::ArraySet(place, ..)
                    | Statement::ArrayPush(place, _)
                    | Statement::ArrayIncrement(place, _),
                ) => others.extend(self.field_of(place)),
                _ => {}
            });
        }
        others.extend(writes.into_iter().filter(|(_, read)| *read != 0).map(|(field, _)| field));
        for field in others {
            self.fields.insert(field, Held::Any);
        }
    }

    fn field_of(&self, place: &Place) -> Option<(usize, usize)> {
        match root(place) {
            Place::Field(_, class, index) => Some((self.families[class.0], *index)),
            _ => None,
        }
    }

    fn has_any(&self) -> bool {
        let is_case = |held: &Held| held.enumeration().is_some();

        self.locals.iter().flatten().chain(&self.results).chain(self.fields.values()).any(is_case)
    }

    fn field(&self, class: usize, index: usize) -> Held {
        self.fields.get(&(self.families[class], index)).copied().unwrap_or(self.unwritten)
    }

    fn of_value(&self, id: usize, value: &Expression) -> Held {
        match value {
            Expression::At(_, value) | Expression::Then(_, value) => self.of_value(id, value),
            Expression::Conditional(_, one, two) => self.of_value(id, one).with(self.of_value(id, two)),
            Expression::Local(local) | Expression::Assign(local, _) => self.locals[id][local.0],
            Expression::Field(_, class, index) => self.field(class.0, *index),
            Expression::Call(called, _) => self.results[called.0],
            Expression::Case(class, _) => Held::Case(class.0),
            Expression::Null(Type::Object) | Expression::Throw(..) | Expression::Leave(..) => Held::Unmet,
            _ => Held::Any,
        }
    }

    fn node(&mut self, id: usize, node: Node<'_>) -> bool {
        match node {
            Node::Statement(Statement::Set(local, value)) => self.gives(id, *local, self.of_value(id, value)),
            Node::Statement(Statement::Return(Some(value))) => {
                let held = self.results[id].with(self.of_value(id, value));

                std::mem::replace(&mut self.results[id], held) != held
            }
            Node::Expression(Expression::Assign(local, value)) => self.gives(id, *local, self.of_value(id, value)),
            Node::Expression(Expression::SetField(_, class, index, value)) => {
                self.gives_field(class.0, *index, self.of_value(id, value))
            }
            Node::Expression(Expression::Initialize(_, class, values)) => {
                let mut changed = false;
                for (index, value) in values {
                    changed |= self.gives_field(class.0, *index, self.of_value(id, value));
                }

                changed
            }
            Node::Expression(Expression::Call(called, given)) => self.passes(id, *called, 0, given),
            Node::Expression(Expression::New(_, called, given)) => self.passes(id, *called, 1, given),
            Node::Expression(Expression::Parallel(called, ..)) => {
                let locals = 0..self.locals[called.0].len();

                locals.fold(false, |changed, local| changed | self.gives(called.0, Local(local), Held::Any))
            }
            node => {
                let mut changed = false;
                each_written(node, &mut |local| changed |= self.gives(id, local, Held::Any));

                changed
            }
        }
    }

    fn gives(&mut self, id: usize, local: Local, given: Held) -> bool {
        let held = self.locals[id][local.0].with(given);

        std::mem::replace(&mut self.locals[id][local.0], held) != held
    }

    fn gives_field(&mut self, class: usize, index: usize, given: Held) -> bool {
        let held = self.field(class, index).with(given);

        self.fields.insert((self.families[class], index), held).unwrap_or(self.unwritten) != held
    }

    fn passes(&mut self, id: usize, called: FunctionId, first: usize, given: &[Expression]) -> bool {
        let mut changed = false;
        for (at, value) in given.iter().enumerate() {
            let held = self.of_value(id, value);
            if first + at < self.locals[called.0].len() {
                changed |= self.gives(called.0, Local(first + at), held);
            }
        }

        changed
    }
}

/// Writes the numbers of the cases in one function.
struct Numbers<'all> {
    held: &'all Places,
    /// How many cases each enum has.
    counts: &'all [usize],
    id: usize,
}

impl Numbers<'_> {
    fn statements(&mut self, statements: &mut [Statement]) {
        for statement in statements {
            match statement {
                Statement::Set(local, value) => self.given(self.held.locals[self.id][local.0], value),
                Statement::Return(Some(value)) => self.given(self.held.results[self.id], value),
                Statement::Evaluate(value) => self.dropped(value),
                Statement::If { condition, then, otherwise } => {
                    walk::expression(condition, self);
                    self.statements(then);
                    self.statements(otherwise);
                }
                Statement::Loop { condition, body, step, .. } => {
                    walk::expression(condition, self);
                    self.statements(body);
                    self.statements(step);
                }
                Statement::ForEach { body, .. } => self.statements(body),
                Statement::Try { body, catches, finally } => {
                    self.statements(body);
                    for catch in catches {
                        self.statements(&mut catch.body);
                    }
                    self.statements(finally);
                }
                other => walk::statements(std::slice::from_mut(other), self),
            }
        }
    }

    /// The value that a place which holds such is given.
    fn given(&mut self, held: Held, value: &mut Expression) {
        if held.enumeration().is_some() {
            self.number(value);
        } else {
            walk::expression(value, self);
        }
    }

    /// A value that nothing reads.
    fn dropped(&mut self, value: &mut Expression) {
        self.given(self.held.of_value(self.id, value), value);
    }

    fn passed(&mut self, called: FunctionId, first: usize, given: &mut [Expression]) {
        for (at, value) in given.iter_mut().enumerate() {
            let held = self.held.locals[called.0].get(first + at).copied().unwrap_or(Held::Any);
            self.given(held, value);
        }
    }

    /// Has the expression, which only ever is a case, give the number of it.
    fn number(&mut self, value: &mut Expression) {
        match value {
            Expression::At(_, value) | Expression::Assign(_, value) => self.number(value),
            Expression::Then(first, value) => {
                self.dropped(first);
                self.number(value);
            }
            Expression::Conditional(condition, one, two) => {
                walk::expression(condition, self);
                self.number(one);
                self.number(two);
            }
            Expression::Field(object, ..) => walk::expression(object, self),
            Expression::Call(called, given) => self.passed(*called, 0, given),
            Expression::Case(_, index) => *value = Expression::Int(*index as i64 + 1),
            Expression::Null(_) => *value = Expression::Int(0),
            Expression::Throw(exception, kind) => {
                walk::expression(exception, self);
                *kind = Type::Int;
            }
            Expression::Leave(statement, kind) => {
                self.statements(std::slice::from_mut(&mut **statement));
                *kind = Type::Int;
            }
            _ => {}
        }
    }
}

impl Change for Numbers<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        match found {
            Expression::Binary(Binary::Equal | Binary::NotEqual, kind @ Type::Object, one, two) => {
                let (left, right) = (self.held.of_value(self.id, one), self.held.of_value(self.id, two));
                let is_same = left.with(right).enumeration().is_some();
                if is_same {
                    self.number(one);
                    self.number(two);
                    *kind = Type::Int;
                }

                is_same
            }
            Expression::Then(first, value) => {
                self.dropped(first);
                walk::expression(value, self);

                true
            }
            Expression::IsNull(value) if self.held.of_value(self.id, value).enumeration().is_some() => {
                self.number(value);
                let number = std::mem::replace(&mut **value, Expression::Bool(false));
                *found = Expression::Binary(Binary::Equal, Type::Int, Box::new(number), Box::new(Expression::Int(0)));

                true
            }
            Expression::SetField(object, class, index, value) => {
                walk::expression(object, self);
                self.given(self.held.field(class.0, *index), value);

                true
            }
            Expression::Initialize(object, class, values) => {
                walk::expression(object, self);
                for (index, value) in values {
                    self.given(self.held.field(class.0, *index), value);
                }

                true
            }
            Expression::New(_, constructor, given) => {
                self.passed(*constructor, 1, given);

                true
            }
            Expression::Local(_) | Expression::Assign(..) | Expression::Field(..) | Expression::Call(..) => {
                let Some(class) = self.held.of_value(self.id, found).enumeration() else {
                    if let Expression::Call(called, given) = found {
                        self.passed(*called, 0, given);

                        return true;
                    }

                    return false;
                };
                self.number(found);
                let number = std::mem::replace(found, Expression::Bool(false));
                let cases = (0..self.counts[class]).map(|index| Expression::Case(ClassId(class), index));
                let cases = std::iter::once(Expression::Null(Type::Object)).chain(cases);
                let cases = Expression::Fixed(Element::Counted, cases.collect());
                *found = Expression::Index(Box::new(cases), Box::new(number), Type::Object);

                true
            }
            _ => false,
        }
    }
}
