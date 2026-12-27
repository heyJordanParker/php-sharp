//! What a function only reads, and so counts nowhere, as Swift counts no argument.
//!
//! A caller holds what it passes until the call returns, so no function counts a parameter or `this` it assigns nothing
//! to. In a copy that `parallel()` runs, whose counts are atomic, what is read from such a value stays held too while
//! no code changes it: a field no code writes after its object is made, and an element of a `List` held that way. A
//! local that only ever holds such values counts nothing either. Every other value is counted, as is a lent one once it
//! is kept.

use std::collections::BTreeSet;

use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;

/// The class and the index of each field that some code writes after its object is made.
pub(super) type Written = BTreeSet<(usize, usize)>;

/// What one function lends.
pub(super) struct Lender<'program> {
    /// Whether each local only ever holds what another holder keeps.
    locals: Vec<bool>,
    written: &'program Written,
    /// Whether the function is the copy that `parallel()` runs.
    shared: bool,
    constructs: bool,
}

impl<'program> Lender<'program> {
    pub(super) fn new(function: &Function, constructs: bool, shared: bool, written: &'program Written) -> Self {
        // A paused body outlives the call that gave its values, so it holds each of them.
        let lends = !function.asynchronous && function.yields.is_none();
        // Only a copy lends what a local took from elsewhere.
        let locals = (0..function.locals.len()).map(|local| lends && (shared || local < function.parameters)).collect();
        let mut lender = Self { locals, written, shared, constructs };
        if !lends {
            return lender;
        }
        // A local that some statement gives a value it holds itself is not lent, nor is one that takes it from there.
        loop {
            let mut owned = Vec::new();
            each_in(&function.body, &mut |node| lender.owns(node, function.parameters, &mut owned));
            if !owned.iter().any(|local: &Local| std::mem::replace(&mut lender.locals[local.0], false)) {
                return lender;
            }
        }
    }

    pub(super) fn local(&self, local: Local) -> bool {
        self.locals[local.0]
    }

    /// Whether the value of the expression is one that another holder keeps for as long as it is read.
    pub(super) fn lends(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Local(local) => self.local(*local),
            Expression::Text(_) | Expression::Case(..) | Expression::Statics(_) | Expression::Null(_) => true,
            // A constructor is still writing the fields of its object.
            Expression::Field(object, class, index) => {
                self.shared && !self.constructs && (index < &usize::MAX || !self.written.contains(&(class.0, *index))) && self.lends(object)
            }
            Expression::Index(list, ..) => self.shared && self.lends(list),
            Expression::At(_, value) | Expression::Then(_, value) => self.lends(value),
            Expression::Conditional(_, then, otherwise) => self.lends(then) && self.lends(otherwise),
            _ => false,
        }
    }

    /// Adds each local that the node gives a value it holds itself.
    fn owns(&self, node: Node<'_>, parameters: usize, owned: &mut Vec<Local>) {
        // A parameter is its caller's only until it is given another value.
        let set = |local: &Local, value: &Expression| local.0 < parameters || !self.lends(value);
        match node {
            Node::Expression(Expression::Assign(local, value)) if set(local, value) => owned.push(*local),
            Node::Expression(Expression::Replace(local, _) | Expression::Address(local)) => owned.push(*local),
            Node::Expression(Expression::Parsed(_, _, read, problems)) => owned.extend([*read, *problems]),
            Node::Expression(Expression::Mutate(_, place, ..)) => owned.extend(local_of(place)),
            Node::Expression(Expression::Put(place, ..) | Expression::Remove(place, ..)) => {
                owned.extend(local_of(place));
            }
            Node::Expression(Expression::SetElement(place, ..)) => owned.extend(local_of(place)),
            Node::Statement(Statement::Set(local, value)) if set(local, value) => owned.push(*local),
            Node::Statement(Statement::Start(local) | Statement::Resume(local)) => owned.push(*local),
            Node::Statement(Statement::Global(globals)) => owned.extend(globals.iter().map(|(_, local)| *local)),
            Node::Statement(Statement::ForEach { array, key, value, .. }) => {
                owned.extend([Some(*array), *key, Some(*value)].into_iter().flatten());
            }
            Node::Statement(Statement::Try { catches, .. }) => {
                owned.extend(catches.iter().filter_map(|catch| catch.local));
            }
            Node::Statement(
                Statement::Clear(place)
                | Statement::Append(place, _)
                | Statement::ArraySet(place, ..)
                | Statement::ArrayPush(place, _)
                | Statement::ArrayIncrement(place, _),
            ) => owned.extend(local_of(place)),
            _ => {}
        }
    }
}

/// The local a change of the place changes, or none for a place in a field.
fn local_of(place: &Place) -> Option<Local> {
    match place {
        Place::Local(local) => Some(*local),
        Place::Field(..) => None,
        Place::Element(outer, _) => local_of(outer),
    }
}

/// The functions that write the fields of a new object: each that a `new` calls, and each `__construct`, which the
/// one of a class below calls.
pub(super) fn constructors(program: &Program) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    for (id, function) in program.functions.iter().enumerate() {
        if function.name.ends_with(b"::__construct") {
            found.insert(id);
        }
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::New(_, constructor, _)) = node {
                found.insert(constructor.0);
            }
        });
    }

    found
}

/// Every field that code writes, once its object is made, and the same field of each class above and below its class.
pub(super) fn written(program: &Program, constructors: &BTreeSet<usize>) -> Written {
    let mut found = Written::new();
    for (id, function) in program.functions.iter().enumerate() {
        // A constructor writes the fields of its own object, which nothing has lent yet.
        let constructs = constructors.contains(&id);
        let own = |object: &Expression| constructs && *object == Expression::Local(Local(0));
        each_in(&function.body, &mut |node| {
            let place = match node {
                Node::Expression(Expression::SetField(object, class, index, _)) if !own(object) => {
                    found.insert((class.0, *index));
                    None
                }
                Node::Expression(Expression::Initialize(_, class, values)) => {
                    found.extend(values.iter().map(|(index, _)| (class.0, *index)));
                    None
                }
                Node::Expression(
                    Expression::Mutate(_, place, ..)
                    | Expression::Put(place, ..)
                    | Expression::Remove(place, ..)
                    | Expression::SetElement(place, ..),
                ) => Some(place.as_ref()),
                Node::Statement(
                    Statement::Clear(place)
                    | Statement::Append(place, _)
                    | Statement::ArraySet(place, ..)
                    | Statement::ArrayPush(place, _)
                    | Statement::ArrayIncrement(place, _),
                ) => Some(place),
                _ => None,
            };
            let mut place = place;
            while let Some(held) = place {
                place = match held {
                    Place::Element(outer, _) => Some(outer.as_ref()),
                    Place::Field(_, class, index) => {
                        found.insert((class.0, *index));
                        None
                    }
                    Place::Local(_) => None,
                };
            }
        });
    }
    let related = |one: usize, other: usize| {
        let (one, other) = (&program.classes[one], &program.classes[other]);
        one.name == other.name || one.above.contains(&other.name) || other.above.contains(&one.name)
    };
    let classes = 0..program.classes.len();

    found
        .iter()
        .flat_map(|&(class, index)| {
            classes.clone().filter(move |&other| related(class, other)).map(move |other| (other, index))
        })
        .collect()
}

/// A statement or an expression of a body.
#[derive(Clone, Copy)]
enum Node<'body> {
    Statement(&'body Statement),
    Expression(&'body Expression),
}

/// Calls `found` on each statement and each expression of the statements, at any depth.
fn each_in<'body>(statements: &'body [Statement], found: &mut dyn FnMut(Node<'body>)) {
    for statement in statements {
        each_statement(statement, found);
    }
}

fn each_statement<'body>(statement: &'body Statement, found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Statement(statement));
    match statement {
        Statement::Yield(value) | Statement::Set(_, value) | Statement::Evaluate(value) | Statement::Throw(value) => {
            each(value, found);
        }
        Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_) => {}
        Statement::WriteLine(parts) | Statement::Respond(parts) => {
            for part in parts {
                if let Part::Int(value) | Part::Value(value) = part {
                    each(value, found);
                }
            }
        }
        Statement::If { condition, then, otherwise } => {
            each(condition, found);
            each_in(then, found);
            each_in(otherwise, found);
        }
        Statement::Loop { condition, body, step, .. } => {
            each(condition, found);
            each_in(body, found);
            each_in(step, found);
        }
        Statement::Return(value) => {
            if let Some(value) = value {
                each(value, found);
            }
        }
        Statement::Message(exception, message) => {
            each(exception, found);
            each(message, found);
        }
        Statement::Record { line, value, .. } => {
            each(line, found);
            each(value, found);
        }
        Statement::Clear(place) => each_place(place, found),
        Statement::Append(place, value)
        | Statement::ArrayPush(place, value)
        | Statement::ArrayIncrement(place, value) => {
            each_place(place, found);
            each(value, found);
        }
        Statement::ArraySet(place, key, value) => {
            each_place(place, found);
            each(key, found);
            each(value, found);
        }
        Statement::ForEach { body, .. } => each_in(body, found),
        Statement::Try { body, catches, finally } => {
            each_in(body, found);
            for catch in catches {
                each_in(&catch.body, found);
            }
            each_in(finally, found);
        }
    }
}

fn each_place<'body>(place: &'body Place, found: &mut dyn FnMut(Node<'body>)) {
    match place {
        Place::Local(_) => {}
        Place::Field(object, ..) => each(object, found),
        Place::Element(outer, index) => {
            each_place(outer, found);
            each(index, found);
        }
    }
}

fn each<'body>(expression: &'body Expression, found: &mut dyn FnMut(Node<'body>)) {
    found(Node::Expression(expression));
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Local(_)
        | Expression::Allocate(_)
        | Expression::Case(..)
        | Expression::Facts
        | Expression::Address(_)
        | Expression::Pause
        | Expression::Valid(_)
        | Expression::Current(..)
        | Expression::Statics(_)
        | Expression::Null(_) => {}
        Expression::Join(values)
        | Expression::New(_, _, values)
        | Expression::Invoke(_, _, values)
        | Expression::Call(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::List(_, values) => {
            for value in values {
                each(value, found);
            }
        }
        Expression::IntToText(value)
        | Expression::Assign(_, value)
        | Expression::Replace(_, value)
        | Expression::Unary(_, value)
        | Expression::Copy(_, value)
        | Expression::Field(value, ..)
        | Expression::IsWritten(value, ..)
        | Expression::ClassOf(value)
        | Expression::Throw(value, _)
        | Expression::Await(value, _)
        | Expression::Wait(value)
        | Expression::Begin(value)
        | Expression::Poll(value)
        | Expression::Failed(value)
        | Expression::Taken(value, _)
        | Expression::Cancel(value)
        | Expression::Exception(_, value)
        | Expression::ExceptionMessage(value)
        | Expression::ExceptionPrevious(value)
        | Expression::ExceptionClass(value)
        | Expression::Boxed(_, value)
        | Expression::Instance(value, ..)
        | Expression::Some(value)
        | Expression::Unwrap(value)
        | Expression::IsNull(value)
        | Expression::Collected(_, value)
        | Expression::Parsed(_, value, ..)
        | Expression::IsKind(_, value)
        | Expression::IsOf(_, value)
        | Expression::ThrownIs(_, value)
        | Expression::Unboxed(_, value)
        | Expression::Size(value)
        | Expression::Keys(value, _)
        | Expression::Values(value, _)
        | Expression::Count(value)
        | Expression::At(_, value)
        | Expression::IntToFloat(value)
        | Expression::ArrayCount(value)
        | Expression::TextLength(value)
        | Expression::Cast(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => each(value, found),
        Expression::Then(one, two)
        | Expression::SetField(one, _, _, two)
        | Expression::Binary(_, _, one, two)
        | Expression::And(one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Index(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            each(one, found);
            each(two, found);
        }
        Expression::Conditional(one, two, three) => {
            each(one, found);
            each(two, found);
            each(three, found);
        }
        Expression::Initialize(object, _, values) => {
            each(object, found);
            for (_, value) in values {
                each(value, found);
            }
        }
        Expression::Parallel(_, values, count) => {
            for value in values {
                each(value, found);
            }
            each(count, found);
        }
        Expression::Mutate(_, place, values, _) => {
            each_place(place, found);
            for value in values {
                each(value, found);
            }
        }
        Expression::Named(name, values) => {
            each(name, found);
            for value in values {
                each(value, found);
            }
        }
        Expression::Around(before, value, after) => {
            each_in(before, found);
            each(value, found);
            each_in(after, found);
        }
        Expression::Leave(statement, _) => each_statement(statement, found),
        Expression::SetElement(place, index, value) => {
            each_place(place, found);
            each(index, found);
            each(value, found);
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                each(key, found);
                if let Some(value) = value {
                    each(value, found);
                }
            }
        }
        Expression::Put(place, key, value, _) => {
            each_place(place, found);
            each(key, found);
            if let Some(value) = value {
                each(value, found);
            }
        }
        Expression::Remove(place, key, _) => {
            each_place(place, found);
            each(key, found);
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => each(value, found),
                    Item::At(key, value) => {
                        each(key, found);
                        each(value, found);
                    }
                }
            }
        }
    }
}
