//! Holds an object that code only reads the fields of as one local for each field, passes it to a function as one
//! argument for each, and gives it back as the values alone, so no object is made.
//!
//! `left.zip(right).sumOf(pair => pair[0] * pair[1])` makes a tuple in each turn, passes it to the function, which reads
//! its two places, and frees it. `one * two + three` of fractions makes an object for each step. The functions are
//! written again for calls that know the values, and for calls that only want the values of what they give.
//!
//! A function as a value is an object too, whose fields are what it reads of the code around it.

use mago_hash::HashMap;

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_in;
use super::borrow::each_named;
use super::borrow::each_written;
use super::borrow::without_site;
use super::fused::in_blocks;
use super::lanes::literal;
use super::lanes::sited;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Local;
use crate::mir::Numbers;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::walk;
use crate::walk::Change;

/// The most fields an object has that is held as its values.
const MOST: usize = 8;

/// How many times the pass runs: once for each object, and once for those that were in the fields of another.
const ROUNDS: usize = 2;

pub(super) fn with_scattered(mut program: Program) -> Program {
    for _ in 0..ROUNDS {
        let count = program.functions.len();
        program = scatter(program);
        if program.functions.len() == count {
            break;
        }
    }

    program
}

fn scatter(mut program: Program) -> Program {
    let open = program.classes.iter().map(is_open).collect::<Vec<_>>();
    if !open.contains(&true) {
        return program;
    }
    for function in &mut program.functions {
        name_once(function);
        let locals = &function.locals;
        in_blocks(&mut function.body, &mut |statements| throw_ahead(statements, locals));
    }
    let kinds = program.classes.iter().map(|class| Numbers::of(&class.fields)).collect();
    let mut scattered = Scattered {
        fields: program.classes.iter().map(|class| class.fields.clone()).collect(),
        open,
        kinds,
        apart: Vec::new(),
        gives: vec![None; program.functions.len()],
        written: HashMap::default(),
        first: program.functions.len(),
        waiting: Vec::new(),
    };
    scattered.find_apart(&program.functions);
    scattered.find_gives(&program.functions);
    let functions = std::mem::take(&mut program.functions);
    let mut at = 0;
    // A function written again is written from what the front end gave, as the calls in it are then still the ones the
    // pass knows.
    while at < functions.len() + scattered.waiting.len() {
        let (mut function, opens) = match at.checked_sub(functions.len()) {
            None => (functions[at].clone(), None),
            Some(more) => {
                let (of, places, opens) = scattered.waiting[more].clone();
                let function = scattered.again(&functions[of], &places);

                (function, scattered.gives[of].filter(|_| opens))
            }
        };
        scattered.function(&mut function, opens);
        program.functions.push(function);
        at += 1;
    }

    program
}

/// Has the code read a parameter that holds an object by its own name alone, where a local holds the same one.
fn name_once(function: &mut Function) {
    let mut names = Vec::new();
    let mut changes: HashMap<Local, usize> = HashMap::default();
    each_in(&function.body, &mut |node| {
        each_written(node, &mut |local| *changes.entry(local).or_default() += 1);
        if let Node::Statement(Statement::End(local)) = node {
            *changes.entry(*local).or_default() += 2;
        }
        if let Node::Statement(Statement::Set(name, value)) = node
            && let Expression::Local(of) = without_site(value)
            && of.0 < function.parameters
            && name.0 >= function.parameters
            && is_object(function.locals[of.0])
            && function.locals[of.0] == function.locals[name.0]
        {
            names.push((*name, *of));
        }
    });
    names.retain(|(name, of)| changes.get(name) == Some(&1) && !changes.contains_key(of));
    if names.is_empty() || !is_plain(function) {
        return;
    }
    in_blocks(&mut function.body, &mut |statements| {
        statements.retain(
            |statement| !matches!(statement, Statement::Set(local, _) if names.iter().any(|(name, _)| name == local)),
        );
    });
    walk::statements(&mut function.body, &mut Named(names));
}

/// Names each of these locals by the other.
struct Named(Vec<(Local, Local)>);

impl Change for Named {
    fn local(&mut self, local: &mut Local) {
        if let Some((_, of)) = self.0.iter().find(|(name, _)| name == local) {
            *local = *of;
        }
    }
}

/// Has a statement of its own throw where the value of an object's local may throw instead, as `queue.removeFirst()`
/// does for an empty list, so what is left makes the object in every case.
fn throw_ahead(statements: &mut Vec<Statement>, locals: &[Type]) {
    let mut at = 0;
    while at < statements.len() {
        if let Statement::Set(local, value) = &mut statements[at]
            && matches!(locals[local.0], Type::Object | Type::Tuple(_))
            && let Expression::Conditional(fails, then, otherwise) = without_site(value)
            && matches!(without_site(then), Expression::Throw(..))
        {
            let [condition, thrown, left] = [fails, then, otherwise].map(|part| sited(value, part.as_ref().clone()));
            *value = left;
            let then = vec![Statement::Evaluate(thrown)];
            statements.insert(at, Statement::If { condition, then, otherwise: Vec::new() });
        }
        at += 1;
    }
}

/// Whether an object of the class is no more than the values of its fields to code that only reads them.
pub(super) fn is_open(class: &Class) -> bool {
    (1..=MOST).contains(&class.fields.len())
        && class.late.is_empty()
        && class.exception.is_none()
        && !class.destructs
        && !class.numbered
        && class.cases.iter().all(Vec::is_empty)
}

/// The class of each parameter that is an object the caller knows, by where the parameter stands.
type Places = Vec<(usize, ClassId)>;

struct Scattered {
    /// The types of the fields of each class.
    fields: Vec<Vec<Type>>,
    /// The classes [`is_open`] holds of.
    open: Vec<bool>,
    /// The type of the values of an object of each class, where each is a number.
    kinds: Vec<Option<Numbers>>,
    /// The parameters of each function that are objects it only reads the fields of.
    apart: Vec<Vec<usize>>,
    /// The class of the object each function gives, where it can give the values of its fields alone.
    gives: Vec<Option<ClassId>>,
    /// The functions that take or give the values, by the one each was written from.
    written: HashMap<(usize, Places, bool), FunctionId>,
    /// Those functions, in the order of their ids, which go on from the program's own.
    first: usize,
    waiting: Vec<(usize, Places, bool)>,
}

/// What an object comes from whose values code knows.
enum Source<'body> {
    /// The class and the values of a new one.
    New(ClassId, Vec<&'body Expression>),
    /// What a function gives.
    Call(FunctionId),
    Local(Local),
    Either(&'body Expression, &'body Expression, &'body Expression),
}

/// Whether each local of the function is named by the code that reads it.
fn is_plain(function: &Function) -> bool {
    let mut plain = !function.asynchronous && function.yields.is_none();
    each_in(&function.body, &mut |node| {
        plain &= !matches!(
            node,
            Node::Statement(
                Statement::Global(_) | Statement::ForEach { .. } | Statement::Frame(..) | Statement::Reframe(_)
            )
        );
    });

    plain
}

const fn is_object(kind: Type) -> bool {
    matches!(kind, Type::Tuple(_) | Type::Object | Type::Function(_))
}

/// The local the statement sets, and what to.
fn set_by(statement: &Statement) -> Option<(Local, &Expression)> {
    match statement {
        Statement::Set(local, value) => Some((*local, value)),
        Statement::Evaluate(value) => match without_site(value) {
            Expression::Assign(local, value) => Some((*local, value)),
            _ => None,
        },
        _ => None,
    }
}

impl Scattered {
    fn source<'body>(&self, value: &'body Expression) -> Option<Source<'body>> {
        match without_site(value) {
            Expression::Initialize(..) => {
                let (class, parts) = literal(value)?;
                let whole = self.open[class.0] && parts.len() == self.fields[class.0].len();

                whole.then(|| Source::New(class, parts.iter().map(|(_, part)| part).collect()))
            }
            Expression::Call(function, _) => {
                self.gives.get(function.0).copied().flatten().map(|_| Source::Call(*function))
            }
            Expression::Local(local) => Some(Source::Local(*local)),
            Expression::Conditional(condition, then, otherwise) => Some(Source::Either(condition, then, otherwise)),
            _ => None,
        }
    }

    /// Whether the values of what the expression gives are known, in a function where those of the locals in `held`
    /// are. Notes the class.
    fn is_known(&self, value: &Expression, held: &HashMap<Local, Option<ClassId>>, class: &mut Told) -> bool {
        match self.source(value) {
            Some(Source::New(of, _)) => class.is(of, self),
            Some(Source::Call(function)) => {
                self.gives.get(function.0).copied().flatten().is_some_and(|of| class.is(of, self))
            }
            Some(Source::Local(local)) => match held.get(&local) {
                Some(Some(of)) => class.is(*of, self),
                Some(None) => true,
                None => false,
            },
            Some(Source::Either(_, one, two)) => self.is_known(one, held, class) && self.is_known(two, held, class),
            None => false,
        }
    }

    /// Calls `found` with each local whose object the expression may give.
    fn each_given(&self, value: &Expression, found: &mut dyn FnMut(Local)) {
        match self.source(value) {
            Some(Source::Local(local)) => found(local),
            Some(Source::Either(_, one, two)) => {
                self.each_given(one, found);
                self.each_given(two, found);
            }
            _ => {}
        }
    }

    /// How many places name each local beside those that read a field of the object it holds, those that pass it where
    /// a function takes the values, and those that give it to a local in `held`, or back where the function `opens`
    /// the values.
    fn names_beside(
        &self,
        function: &Function,
        held: &HashMap<Local, Option<ClassId>>,
        opens: bool,
    ) -> HashMap<Local, isize> {
        let mut names: HashMap<Local, isize> = HashMap::default();
        each_in(&function.body, &mut |node| {
            each_named(node, &mut |local| *names.entry(local).or_default() += 1);
            let mut fine = |local: Local| *names.entry(local).or_default() -= 1;
            match node {
                Node::Expression(Expression::Field(object, ..)) => {
                    if let Expression::Local(object) = without_site(object) {
                        fine(*object);
                    }
                }
                Node::Expression(Expression::Call(called, given)) => {
                    for (at, given) in given.iter().enumerate() {
                        if self.takes_apart((called.0, at)) {
                            // What gives one of two objects is passed as numbers.
                            match self.source(given) {
                                Some(Source::Local(local)) => fine(local),
                                Some(Source::Either(..)) if self.is_number(given, held) => {
                                    self.each_given(given, &mut fine);
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Node::Statement(Statement::Return(Some(value))) if opens => self.each_given(value, &mut fine),
                Node::Statement(statement) => {
                    if let Some((local, value)) = set_by(statement)
                        && held.contains_key(&local)
                    {
                        fine(local);
                        self.each_given(value, &mut fine);
                    }
                }
                _ => {}
            }
        });

        names
    }

    /// Whether each value of what the expression gives is known and is a number.
    fn is_number(&self, value: &Expression, held: &HashMap<Local, Option<ClassId>>) -> bool {
        let mut class = Told(None);

        self.is_known(value, held, &mut class) && class.0.is_some_and(|class| self.kinds[class.0].is_some())
    }

    /// The locals of the function that hold objects only code that knows their values reads, each with its class.
    fn held(&self, function: &Function, opens: bool) -> HashMap<Local, Option<ClassId>> {
        let mut held: HashMap<Local, Option<ClassId>> = HashMap::default();
        if !function.locals[function.parameters..].iter().any(|kind| is_object(*kind)) || !is_plain(function) {
            return held;
        }
        let mut sets: Vec<(Local, &Expression)> = Vec::new();
        each_in(&function.body, &mut |node| {
            if let Node::Statement(statement) = node
                && let Some((local, value)) = set_by(statement)
                && local.0 >= function.parameters
                && is_object(function.locals[local.0])
            {
                held.insert(local, None);
                sets.push((local, value));
            }
        });
        loop {
            let count = held.len();
            let mut told = false;
            for (local, value) in &sets {
                let Some(known) = held.get(local) else {
                    continue;
                };
                let mut class = Told(*known);
                if self.is_known(value, &held, &mut class) {
                    told |= class.0 != *known;
                    held.insert(*local, class.0);
                } else {
                    held.remove(local);
                }
            }
            if held.is_empty() {
                return held;
            }
            if told || held.len() != count {
                continue;
            }
            let names = self.names_beside(function, &held, opens);
            held.retain(|local, class| class.is_some() && names.get(local).copied().unwrap_or(0) == 0);
            if held.len() == count {
                return held;
            }
        }
    }

    /// Finds the parameters that are objects a function only reads the fields of, or passes on to one that does.
    fn find_apart(&mut self, functions: &[Function]) {
        self.apart = functions
            .iter()
            .map(|function| {
                let is_one = |place: &usize| is_object(function.locals[*place]);
                let ones: Vec<usize> = (0..function.parameters).filter(is_one).collect();

                if ones.is_empty() || !is_plain(function) { Vec::new() } else { ones }
            })
            .collect();
        loop {
            let mut changed = false;
            for (at, function) in functions.iter().enumerate() {
                if self.apart[at].is_empty() {
                    continue;
                }
                let names = self.names_beside(function, &HashMap::default(), false);
                let mut left = std::mem::take(&mut self.apart[at]);
                let count = left.len();
                left.retain(|&place| names.get(&Local(place)).copied().unwrap_or(0) == 0);
                changed |= left.len() != count;
                self.apart[at] = left;
            }
            if !changed {
                return;
            }
        }
    }

    /// Finds the functions that can give the values of the object they make.
    fn find_gives(&mut self, functions: &[Function]) {
        let mut left: Vec<usize> = (0..functions.len())
            .filter(|&at| functions[at].returns.is_some_and(is_object) && is_plain(&functions[at]))
            .collect();
        loop {
            let count = left.len();
            left.retain(|&at| {
                self.gives[at] = self.given_by(&functions[at]);

                self.gives[at].is_none()
            });
            if left.len() == count {
                return;
            }
        }
    }

    /// The class of the object the function gives, where it knows the values and each is a number.
    fn given_by(&self, function: &Function) -> Option<ClassId> {
        let mut returns = Vec::new();
        each_in(&function.body, &mut |node| {
            if let Node::Statement(Statement::Return(value)) = node {
                returns.push(value.as_ref());
            }
        });
        if returns.iter().any(|value| value.is_none_or(|value| self.source(value).is_none())) {
            return None;
        }
        let held = self.held(function, true);
        let mut class = Told(None);
        let known = returns.into_iter().flatten().all(|value| self.is_known(value, &held, &mut class));

        class.0.filter(|class| known && self.kinds[class.0].is_some())
    }

    fn takes_apart(&self, (function, place): (usize, usize)) -> bool {
        self.apart.get(function).is_some_and(|apart| apart.contains(&place))
    }

    /// Scatters the objects of the function, which `opens` the values of its own where it gives one of a class.
    fn function(&mut self, function: &mut Function, opens: Option<ClassId>) {
        if function.yields.is_some() {
            return;
        }
        let held = self.held(function, opens.is_some());
        let mut passes = opens.is_some();
        each_in(&function.body, &mut |node| {
            passes |= match node {
                Node::Expression(Expression::Call(called, given)) => given.iter().enumerate().any(|(at, given)| {
                    let knows =
                        matches!(self.source(given), Some(Source::New(..) | Source::Call(_) | Source::Either(..)));

                    knows && self.takes_apart((called.0, at))
                }),
                Node::Expression(Expression::Field(object, ..)) => {
                    matches!(self.source(object), Some(Source::Call(_)))
                }
                Node::Expression(value) => opened(value).is_some(),
                _ => false,
            };
        });
        if held.is_empty() && !passes {
            return;
        }
        let mut parts = HashMap::default();
        for (local, class) in &held {
            if let Some(class) = class {
                parts.insert(*local, (function.locals.len(), *class));
                function.locals.extend(&self.fields[class.0]);
            }
        }
        let mut apart = Apart { parts, held, scattered: self, locals: std::mem::take(&mut function.locals) };
        apart.statements(&mut function.body, opens.is_some());
        function.locals = apart.locals;
        if let Some(kind) = opens.and_then(|class| self.kinds[class.0]) {
            function.returns = Some(Type::Numbers(kind));
        }
    }

    /// The function that takes the values of these parameters, and that gives those of its object where `opens`.
    fn of(&mut self, function: usize, places: Places, opens: bool) -> FunctionId {
        *self.written.entry((function, places, opens)).or_insert_with_key(|held| {
            self.waiting.push(held.clone());

            FunctionId(self.first + self.waiting.len() - 1)
        })
    }

    /// The function with a parameter for each field of the objects, in place of the objects.
    fn again(&self, function: &Function, places: &Places) -> Function {
        let mut function = function.clone();
        let mut locals = Vec::with_capacity(function.locals.len());
        let mut parameters = function.parameters;
        let mut moved = Vec::with_capacity(function.locals.len());
        for (at, kind) in function.locals.iter().enumerate() {
            moved.push(locals.len());
            match places.iter().find(|(place, _)| *place == at) {
                Some((_, class)) => {
                    let kinds = &self.fields[class.0];
                    locals.extend(kinds);
                    parameters = parameters + kinds.len() - 1;
                }
                None => locals.push(*kind),
            }
        }
        function.locals = locals;
        function.parameters = parameters;
        walk::statements(&mut function.body, &mut Moved { places, stands: &moved, fields: &self.fields });

        function
    }
}

/// The one class objects from several places are of, once one told it.
struct Told(Option<ClassId>);

impl Told {
    fn is(&mut self, class: ClassId, scattered: &Scattered) -> bool {
        match self.0 {
            Some(known) => scattered.fields[known.0] == scattered.fields[class.0],
            None => {
                self.0 = Some(class);
                true
            }
        }
    }
}

/// Reads each field from its own local, and passes the values one by one.
struct Apart<'all> {
    /// Where the fields of the object of each local begin among the locals, and its class.
    parts: HashMap<Local, (usize, ClassId)>,
    held: HashMap<Local, Option<ClassId>>,
    scattered: &'all mut Scattered,
    locals: Vec<Type>,
}

impl Apart<'_> {
    fn local(&mut self, kind: Type) -> Local {
        self.locals.push(kind);

        Local(self.locals.len() - 1)
    }

    fn statements(&mut self, list: &mut Vec<Statement>, opens: bool) {
        for mut statement in std::mem::take(list) {
            if let Some((local, value)) = set_by(&statement)
                && self.parts.contains_key(&local)
            {
                self.set(local, value, list);
                continue;
            }
            match &mut statement {
                Statement::If { condition, then, otherwise } => {
                    walk::expression(condition, self);
                    self.statements(then, opens);
                    self.statements(otherwise, opens);
                }
                Statement::Loop { condition, body, step, .. } => {
                    walk::expression(condition, self);
                    self.statements(body, opens);
                    self.statements(step, opens);
                }
                Statement::Try { body, catches, finally } => {
                    self.statements(body, opens);
                    for catch in catches {
                        self.statements(&mut catch.body, opens);
                    }
                    self.statements(finally, opens);
                }
                Statement::Return(Some(value)) if opens => {
                    if let Some(numbers) = self.numbers(value) {
                        *value = numbers;
                    }
                }
                other => walk::statements(std::slice::from_mut(other), self),
            }
            list.push(statement);
        }
    }

    /// Sets each field of the local to its value.
    fn set(&mut self, local: Local, value: &Expression, list: &mut Vec<Statement>) {
        let Some(&(first, _)) = self.parts.get(&local) else {
            return;
        };
        match self.scattered.source(value) {
            Some(Source::New(_, values)) => {
                // Each value is worked out before the first is set, as one may read the object the local held.
                let mut reads = false;
                for value in &values {
                    each(value, &mut |node| each_named(node, &mut |named| reads |= named == local));
                }
                let mut later = Vec::new();
                for (at, part) in values.into_iter().enumerate() {
                    let mut part = sited(value, part.clone());
                    walk::expression(&mut part, self);
                    let into = Local(first + at);
                    if reads {
                        let kept = self.local(self.locals[into.0]);
                        list.push(Statement::Set(kept, part));
                        later.push(Statement::Set(into, Expression::Local(kept)));
                    } else {
                        list.push(Statement::Set(into, part));
                    }
                }
                list.append(&mut later);
            }
            Some(Source::Call(_)) => {
                if let Some((numbers, kind)) = self.typed(value) {
                    let kept = self.local(Type::Numbers(kind));
                    list.push(Statement::Set(kept, numbers));
                    let reads = (0..kind.count()).map(|at| Statement::Set(Local(first + at), number(kept, at)));
                    list.extend(reads);
                }
            }
            Some(Source::Local(from)) => {
                if let Some(&(from, class)) = self.parts.get(&from) {
                    let count = self.scattered.fields[class.0].len();
                    list.extend(
                        (0..count).map(|at| Statement::Set(Local(first + at), Expression::Local(Local(from + at)))),
                    );
                }
            }
            Some(Source::Either(condition, one, two)) => {
                let mut condition = condition.clone();
                walk::expression(&mut condition, self);
                let (mut then, mut otherwise) = (Vec::new(), Vec::new());
                self.set(local, one, &mut then);
                self.set(local, two, &mut otherwise);
                list.push(Statement::If { condition, then, otherwise });
            }
            None => {}
        }
    }

    /// What gives the numbers of the object the expression gives, and their type, where each value is a number.
    fn typed(&mut self, value: &Expression) -> Option<(Expression, Numbers)> {
        let mut class = Told(None);
        if !self.scattered.is_known(value, &self.held, &mut class) {
            return None;
        }
        let kind = self.scattered.kinds[class.0?.0]?;

        Some((self.numbers(value)?, kind))
    }

    /// What gives the numbers of the object the expression gives.
    fn numbers(&mut self, value: &Expression) -> Option<Expression> {
        let numbers = match self.scattered.source(value)? {
            Source::New(class, values) => {
                let mut values: Vec<Expression> = values.into_iter().cloned().collect();
                for value in &mut values {
                    walk::expression(value, self);
                }

                Expression::Numbers(self.scattered.kinds[class.0]?, values)
            }
            Source::Call(function) => {
                let Expression::Call(_, given) = without_site(value) else {
                    return None;
                };

                self.call(function, given.clone(), true)
            }
            Source::Local(local) => {
                let &(first, class) = self.parts.get(&local)?;
                let kind = self.scattered.kinds[class.0]?;

                Expression::Numbers(kind, (0..kind.count()).map(|at| Expression::Local(Local(first + at))).collect())
            }
            Source::Either(condition, one, two) => {
                let mut condition = condition.clone();
                walk::expression(&mut condition, self);
                let (one, two) = (self.numbers(one)?, self.numbers(two)?);

                Expression::Conditional(Box::new(condition), Box::new(one), Box::new(two))
            }
        };

        Some(sited(value, numbers))
    }

    /// The call with the values of the objects it passes to a function that only reads them.
    fn call(&mut self, function: FunctionId, given: Vec<Expression>, opens: bool) -> Expression {
        let mut places = Vec::new();
        let mut passed = Vec::with_capacity(given.len());
        for (at, mut given) in given.into_iter().enumerate() {
            if self.scattered.takes_apart((function.0, at))
                && let Some((class, values)) = self.values(&given)
            {
                places.push((at, class));
                passed.extend(values);
            } else {
                walk::expression(&mut given, self);
                passed.push(given);
            }
        }
        let is_same = places.is_empty() && !opens;
        let called = if is_same { function } else { self.scattered.of(function.0, places, opens) };

        Expression::Call(called, passed)
    }

    /// The class and the values of the object the argument is, where the code knows them.
    fn values(&mut self, given: &Expression) -> Option<(ClassId, Vec<Expression>)> {
        match self.scattered.source(given)? {
            Source::New(class, values) => {
                let mut values: Vec<_> = values.into_iter().map(|value| sited(given, value.clone())).collect();
                for value in &mut values {
                    walk::expression(value, self);
                }

                Some((class, values))
            }
            Source::Local(local) => {
                let &(first, class) = self.parts.get(&local)?;
                let count = self.scattered.fields[class.0].len();

                Some((class, (0..count).map(|at| Expression::Local(Local(first + at))).collect()))
            }
            Source::Call(_) | Source::Either(..) => {
                let mut class = Told(None);
                self.scattered.is_known(given, &self.held, &mut class);
                let (numbers, kind) = self.typed(given)?;
                let kept = self.local(Type::Numbers(kind));
                let mut values: Vec<Expression> = (0..kind.count()).map(|at| number(kept, at)).collect();
                let first = values.first_mut()?;
                let sets = Expression::Assign(kept, Box::new(numbers));
                *first = Expression::Then(Box::new(sets), Box::new(first.clone()));

                Some((class.0?, values))
            }
        }
    }
}

impl Change for Apart<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let read = match found {
            Expression::Field(object, _, place) => match self.scattered.source(object) {
                Some(Source::Local(object)) => {
                    self.parts.get(&object).map(|(first, _)| Expression::Local(Local(first + *place)))
                }
                Some(Source::Call(_)) => {
                    self.typed(object).map(|(numbers, _)| Expression::Number(Box::new(numbers), *place))
                }
                _ => None,
            },
            Expression::Call(called, given) => Some(self.call(*called, std::mem::take(given), false)),
            _ => opened(found)
                .filter(|made| matches!(self.scattered.source(made), Some(Source::Call(_))))
                .cloned()
                .and_then(|made| self.typed(&made))
                .map(|(numbers, _)| numbers),
        };
        let Some(read) = read else {
            return false;
        };
        *found = read;

        true
    }
}

/// The call that gives the object whose numbers the expression reads one by one, and nothing else of it.
fn opened(value: &Expression) -> Option<&Expression> {
    let Expression::Then(first, second) = value else {
        return None;
    };
    let (Expression::Assign(object, made), Expression::Numbers(_, values)) = (first.as_ref(), second.as_ref()) else {
        return None;
    };
    let reads = |(at, value): (usize, &Expression)| {
        matches!(without_site(value), Expression::Field(held, _, field)
            if *field == at && *without_site(held) == Expression::Local(*object))
    };

    (matches!(without_site(made), Expression::Call(..)) && values.iter().enumerate().all(reads)).then_some(made)
}

/// The number at the place of those the local holds.
fn number(local: Local, at: usize) -> Expression {
    Expression::Number(Box::new(Expression::Local(local)), at)
}

/// Names each local where it stands now.
struct Moved<'all> {
    places: &'all Places,
    stands: &'all [usize],
    fields: &'all [Vec<Type>],
}

impl Change for Moved<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let class = |local: &Local| self.places.iter().find(|(at, _)| *at == local.0).map(|(_, class)| *class);
        let part = |local: &Local, place: usize| Expression::Local(Local(self.stands[local.0] + place));
        let read = match &*found {
            Expression::Field(object, _, place) => match without_site(object) {
                Expression::Local(object) => class(object).map(|_| part(object, *place)),
                _ => None,
            },
            // One the function passes on goes to a function that takes its values too.
            Expression::Local(object) => class(object).map(|class| {
                let parts = (0..self.fields[class.0].len()).map(|place| (place, part(object, place))).collect();

                Expression::Initialize(Box::new(Expression::Allocate(class)), class, parts)
            }),
            _ => None,
        };
        let Some(read) = read else {
            return false;
        };
        *found = read;

        true
    }

    fn local(&mut self, local: &mut Local) {
        local.0 = self.stands[local.0];
    }
}
