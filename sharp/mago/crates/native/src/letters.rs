//! Holds the characters of a text as one text, where the program only counts them and reads them by index.
//!
//! `text.characters()` gives a `List` of a reference for each character, which takes eight times the memory of the
//! text. A lexer keeps one and reads `letters[at]`. So a local or a field that holds nothing else, and that nothing
//! else reads, holds what sharp/runtime's `sharp_text_letters` gives: a text of characters as wide as each other. So does
//! a parameter that every call gives such a one.

use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::flat::called_through;
use crate::flat::methods_of;
use crate::llvm::finds_by_name;
use crate::mir::Binary;
use crate::mir::Class;
use crate::mir::Element;
use crate::mir::Exception;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_child;
use crate::walk::each_in;
use crate::walk::parts;

/// What can hold the characters: a local of a function, or a field of a class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Slot {
    Local(usize, usize),
    Field(usize, usize),
}

const LIST: Type = Type::List(Element::Counted);

/// Has each slot hold them, where `shows` says whether the program may show a field to code that only knows its type.
pub(crate) fn hold(program: &mut Program, shows: bool) {
    let cuts: Vec<bool> = program.functions.iter().map(cuts).collect();
    if !cuts.contains(&true) {
        return;
    }
    let named = named(program);
    let mut found = Found { cuts, named, uses: HashMap::default(), known: HashSet::default(), of: HashMap::default() };
    for (id, function) in program.functions.iter().enumerate() {
        found.function(id, function);
    }
    let held = found.held(program, shows);
    if held.is_empty() {
        return;
    }
    for (id, function) in program.functions.iter_mut().enumerate() {
        let mut letters = Letters { id, held: &held, cuts: &found.cuts, locals: &mut function.locals };
        for statement in &mut function.body {
            letters.statement(statement);
        }
        for (local, kind) in function.locals.iter_mut().enumerate() {
            if held.contains(&Slot::Local(id, local)) {
                *kind = Type::Text;
            }
        }
    }
    for slot in held {
        if let Slot::Field(class, field) = slot {
            program.classes[class].fields[field] = Type::Text;
            // Nothing writes an object of the class, as `shows` says.
            program.classes[class].json = None;
        }
    }
}

/// Whether the function gives the characters of its one argument.
fn cuts(function: &Function) -> bool {
    match function.body.as_slice() {
        [Statement::Return(Some(value))] => matches!(
            bare(value),
            Expression::Runtime("sharp_characters", _, taken) if *taken == [Expression::Local(Local(0))]
        ),
        _ => false,
    }
}

fn bare(mut expression: &Expression) -> &Expression {
    while let Expression::At(_, inner) = expression {
        expression = inner;
    }

    expression
}

/// Whether each function runs only where a call names it.
fn named(program: &Program) -> Vec<bool> {
    let is_plain = |function: &Function| !function.asynchronous && function.yields.is_none();
    let mut named: Vec<bool> = program.functions.iter().map(is_plain).collect();
    let worker = program.worker.as_ref().map(|worker| [worker.start.0, worker.stop.0]);
    let methods = if finds_by_name(program) { methods_of } else { called_through };
    let outside = program.classes.iter().flat_map(methods);
    for function in outside.chain(worker.into_iter().flatten()).chain([program.main.0]) {
        named[function] = false;
    }
    for function in &program.functions {
        each_in(&function.body, &mut |node| match node {
            Node::Expression(
                Expression::Sorted(called, ..)
                | Expression::Ranked(called, ..)
                | Expression::Parallel(called, ..)
                | Expression::New(_, called, _)
                | Expression::Value(_, called, _),
            ) => named[called.0] = false,
            _ => {}
        });
    }

    named
}

struct Found {
    cuts: Vec<bool>,
    named: Vec<bool>,
    /// How often each slot is read, less the reads that ask for a count or a character.
    uses: HashMap<Slot, isize>,
    /// The slots that hold the characters of a text.
    known: HashSet<Slot>,
    /// The slot whose value each slot is given, and none where it is given anything else.
    of: HashMap<Slot, Vec<Option<Slot>>>,
}

impl Found {
    fn slot(id: usize, value: &Expression) -> Option<Slot> {
        match bare(value) {
            Expression::Local(local) => Some(Slot::Local(id, local.0)),
            Expression::Field(_, class, field) => Some(Slot::Field(class.0, *field)),
            _ => None,
        }
    }

    fn cut<'body>(&self, value: &'body Expression) -> Option<&'body Expression> {
        match bare(value) {
            Expression::Call(called, arguments) if self.cuts[called.0] => arguments.first(),
            _ => None,
        }
    }

    fn give(&mut self, id: usize, to: Slot, value: &Expression) {
        if self.cut(value).is_some() {
            self.known.insert(to);
        } else {
            let from = Self::slot(id, value);
            if let Some(from) = from {
                *self.uses.entry(from).or_default() -= 1;
            }
            self.of.entry(to).or_default().push(from);
        }
    }

    fn function(&mut self, id: usize, function: &Function) {
        let mut written = Vec::new();
        each_in(&function.body, &mut |node| {
            if let Some(place) = node.changes() {
                self.changes(id, place);
            }
            let mut read = |value: &Expression, by: isize| {
                if let Some(slot) = Self::slot(id, value) {
                    *self.uses.entry(slot).or_default() += by;
                }
            };
            match node {
                Node::Expression(expression) => match expression {
                    Expression::Local(_) | Expression::Field(..) => read(expression, 1),
                    Expression::Count(list) | Expression::Index(list, _, Type::Text) => read(list, -1),
                    Expression::SetField(_, class, field, value) => {
                        let slot = Slot::Field(class.0, *field);
                        *self.uses.entry(slot).or_default() += 1;
                        written.push((slot, value.as_ref()));
                    }
                    Expression::Initialize(_, class, values) => {
                        written.extend(values.iter().map(|(field, value)| (Slot::Field(class.0, *field), value)));
                    }
                    Expression::Call(called, values) if self.named[called.0] => {
                        let given = values.iter().enumerate();
                        written.extend(given.map(|(local, value)| (Slot::Local(called.0, local), value)));
                    }
                    // What stands anywhere but alone gives its value to what is around it.
                    Expression::Assign(local, _)
                    | Expression::Replace(local, _)
                    | Expression::Address(local)
                    | Expression::Valid(local)
                    | Expression::Current(local, _) => {
                        *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                    }
                    Expression::Parsed(_, _, one, other) => {
                        for local in [one, other] {
                            *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                        }
                    }
                    Expression::IsWritten(_, class, field) => {
                        *self.uses.entry(Slot::Field(class.0, *field)).or_default() += 1;
                    }
                    _ => {}
                },
                Node::Statement(statement) => match statement {
                    Statement::Set(local, value) => written.push((Slot::Local(id, local.0), value)),
                    Statement::Evaluate(value) => match bare(value) {
                        Expression::Assign(local, value) => {
                            let slot = Slot::Local(id, local.0);
                            *self.uses.entry(slot).or_default() -= 1;
                            written.push((slot, value));
                        }
                        Expression::SetField(_, class, field, _) => {
                            *self.uses.entry(Slot::Field(class.0, *field)).or_default() -= 1;
                        }
                        _ => {}
                    },
                    Statement::Start(local) | Statement::Resume(local) => {
                        *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                    }
                    Statement::ForEach { array, key, value, .. } => {
                        for local in [Some(array), key.as_ref(), Some(value)].into_iter().flatten() {
                            *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                        }
                    }
                    Statement::Global(globals) => {
                        for (_, local) in globals {
                            *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                        }
                    }
                    Statement::Try { catches, .. } => {
                        for local in catches.iter().filter_map(|catch| catch.local) {
                            *self.uses.entry(Slot::Local(id, local.0)).or_default() += 1;
                        }
                    }
                    _ => {}
                },
                Node::Entered | Node::Left => {}
            }
        });
        for (slot, value) in written {
            self.give(id, slot, value);
        }
        if !self.named[id] {
            for local in 0..function.parameters {
                *self.uses.entry(Slot::Local(id, local)).or_default() += 1;
            }
        }
    }

    fn changes(&mut self, id: usize, place: &Place) {
        let mut place = place;
        while let Place::Element(outer, _) = place {
            place = outer;
        }
        let slot = match place {
            Place::Local(local) => Slot::Local(id, local.0),
            Place::Field(_, class, field) => Slot::Field(class.0, *field),
            Place::Element(..) => return,
        };
        *self.uses.entry(slot).or_default() += 1;
    }

    /// The slots that only ever hold the characters of a text, and are only read for one or for their count.
    fn held(&self, program: &Program, shows: bool) -> HashSet<Slot> {
        let is_open = |class: &Class, field: usize| {
            class.late.iter().any(|unset| unset.field == field) || !class.cases.is_empty()
        };
        // Code names a field by the class it knows its object as.
        let is_family = |one: usize| {
            let class = &program.classes[one];

            program.classes.iter().any(|other| other.above.contains(&class.name)) || !class.above.is_empty()
        };
        let kind = |slot: &Slot| match *slot {
            Slot::Local(id, local) => program.functions[id].locals[local],
            Slot::Field(class, field) => program.classes[class].fields[field],
        };
        let mut held: HashSet<Slot> = self.known.iter().chain(self.of.keys()).copied().collect();
        held.retain(|slot| {
            let closed = match *slot {
                Slot::Local(..) => true,
                Slot::Field(class, field) => !shows && !is_open(&program.classes[class], field) && !is_family(class),
            };

            closed && kind(slot) == LIST && self.uses.get(slot).copied().unwrap_or_default() == 0
        });
        loop {
            let mut others: HashSet<Slot> = HashSet::default();
            for (to, given) in &self.of {
                for from in given {
                    match from {
                        Some(from) if held.contains(from) && held.contains(to) => {}
                        Some(from) => others.extend([*from, *to]),
                        None => _ = others.insert(*to),
                    }
                }
            }
            let before = held.len();
            held.retain(|slot| !others.contains(slot));
            if held.len() == before {
                break;
            }
        }

        // One that nothing gives characters holds nothing.
        let mut lit: HashSet<Slot> = self.known.iter().filter(|slot| held.contains(slot)).copied().collect();
        loop {
            let more: Vec<Slot> = held
                .iter()
                .filter(|slot| {
                    !lit.contains(slot)
                        && self.of.get(slot).is_some_and(|given| given.iter().flatten().any(|from| lit.contains(from)))
                })
                .copied()
                .collect();
            if more.is_empty() {
                return lit;
            }
            lit.extend(more);
        }
    }
}

struct Letters<'program> {
    id: usize,
    held: &'program HashSet<Slot>,
    cuts: &'program [bool],
    locals: &'program mut Vec<Type>,
}

impl Letters<'_> {
    fn child(&mut self, child: Child<'_>) {
        if let Child::Statement(statement) = child {
            return self.statement(statement);
        }
        if let Child::Statements(statements) = child {
            return statements.iter_mut().for_each(|statement| self.statement(statement));
        }
        each_child(child, &mut |expression| self.expression(expression));
    }

    fn statement(&mut self, statement: &mut Statement) {
        if let Statement::Set(local, value) = statement
            && self.held.contains(&Slot::Local(self.id, local.0))
        {
            self.give(value);
        }
        parts(statement, &mut |child| self.child(child));
    }

    /// Has the value that a slot is given hold its characters as one text.
    fn give(&self, value: &mut Expression) {
        match value {
            Expression::At(_, value) => self.give(value),
            Expression::Call(FunctionId(called), arguments) if self.cuts[*called] => {
                *value = Expression::Runtime("sharp_text_letters", Type::Text, std::mem::take(arguments));
            }
            _ => {}
        }
    }

    fn is_held(&self, value: &Expression) -> bool {
        Found::slot(self.id, value).is_some_and(|slot| self.held.contains(&slot))
    }

    fn expression(&mut self, expression: &mut Expression) {
        match expression {
            Expression::Assign(local, value) if self.held.contains(&Slot::Local(self.id, local.0)) => self.give(value),
            Expression::SetField(_, class, field, value) if self.held.contains(&Slot::Field(class.0, *field)) => {
                self.give(value);
            }
            Expression::Initialize(_, class, values) => {
                for (field, value) in values {
                    if self.held.contains(&Slot::Field(class.0, *field)) {
                        self.give(value);
                    }
                }
            }
            Expression::Call(called, values) => {
                for (local, value) in values.iter_mut().enumerate() {
                    if self.held.contains(&Slot::Local(called.0, local)) {
                        self.give(value);
                    }
                }
            }
            _ => {}
        }
        children(expression, &mut |child| self.child(child));
        let count = |letters| Expression::Runtime("sharp_text_letters_count", Type::Int, vec![letters]);
        match expression {
            Expression::Count(list) if self.is_held(list) => *expression = count(take(list)),
            Expression::Index(list, index, _) if self.is_held(list) => {
                let (letters, index) = (take(list), take(index));
                self.locals.push(Type::Int);
                let at = Local(self.locals.len() - 1);
                let read = || Box::new(Expression::Local(at));
                let compared = |operator, one, other| Box::new(Expression::Binary(operator, Type::Int, one, other));
                let below = compared(
                    Binary::Less,
                    Box::new(Expression::Assign(at, Box::new(index))),
                    Box::new(Expression::Int(0)),
                );
                let past = compared(Binary::GreaterOrEqual, read(), Box::new(count(letters.clone())));
                let message = Expression::Join(vec![
                    Expression::Text(b"Undefined array key ".to_vec()),
                    Expression::IntToText(read()),
                ]);
                let missing = Expression::Exception(Exception::ArgumentOutOfRange, Box::new(message));
                *expression = Expression::Conditional(
                    Box::new(Expression::Or(below, past)),
                    Box::new(Expression::Throw(Box::new(missing), Type::Text)),
                    Box::new(Expression::Runtime("sharp_text_letter", Type::Text, vec![letters, *read()])),
                );
            }
            _ => {}
        }
    }
}

fn take(expression: &mut Expression) -> Expression {
    std::mem::replace(expression, Expression::Null(Type::Text))
}
