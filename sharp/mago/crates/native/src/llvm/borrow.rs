//! What a function only reads, and so counts nowhere, as Swift counts no argument.
//!
//! A caller holds what it passes until the call returns, so no function counts a parameter or `this` it assigns nothing
//! to. A `List` held that way keeps its elements too: a write to a `List` with another holder writes a copy, and a local
//! that something else can change is counted as it is passed. In a copy that `parallel()` runs, whose counts are atomic,
//! so does an object each field that neither the function nor anything it calls writes. No other code can write one,
//! since the build refuses a run's write to what was made before it. A local that only ever holds such values counts
//! nothing either. Every other value is counted, as is a lent one once it is kept.
//!
//! A local that only whole statements change stays as it is while an expression reads it, so the expression counts
//! nothing for it: the local is the holder of what the expression passes to a call, or reads an element of.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use super::is_made_once;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

/// The class and the index of each field that is written while a function runs, after its object is made.
pub(super) type Written = BTreeSet<(usize, usize)>;

/// What one function lends.
pub(super) struct Lender<'program> {
    /// Whether each local only ever holds what another holder keeps.
    locals: Vec<bool>,
    /// Whether nothing inside an expression changes each local.
    steady: Vec<bool>,
    written: &'program Written,
    /// Whether the function is the copy that `parallel()` runs.
    shared: bool,
    constructs: bool,
}

impl<'program> Lender<'program> {
    pub(super) fn new(function: &Function, constructs: bool, shared: bool, written: &'program Written) -> Self {
        // A paused body outlives the call that gave its values, so it holds each of them.
        let lends = !function.asynchronous && function.yields.is_none();
        let locals = vec![lends; function.locals.len()];
        let mut steady = vec![lends; function.locals.len()];
        for local in changed_inside(&function.body) {
            steady[local.0] = false;
        }
        let mut lender = Self { locals, steady, written, shared, constructs };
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

    /// Whether the local is a holder of its own, which a `return` of it may pass on.
    pub(super) fn gives_up(&self, local: Local) -> bool {
        self.steady[local.0] && !self.locals[local.0]
    }

    /// Whether the value of the expression is one that another holder keeps while the expression around it is worked
    /// out.
    pub(super) fn lends(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Local(local) => self.local(*local) || self.steady[local.0],
            Expression::At(_, value) | Expression::Then(_, value) | Expression::Boxed(_, value) => self.lends(value),
            Expression::Conditional(_, then, otherwise) => self.lends(then) && self.lends(otherwise),
            _ => self.keeps(expression),
        }
    }

    /// Whether the value of the expression is one that another holder keeps for as long as the function runs.
    fn keeps(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Local(local) => self.local(*local),
            Expression::Text(_) | Expression::Case(..) | Expression::Statics(_) | Expression::Null(_) => true,
            // A constructor is still writing the fields of its object.
            Expression::Field(object, class, index) => {
                self.shared && !self.constructs && !self.written.contains(&(class.0, *index)) && self.keeps(object)
            }
            Expression::Index(list, ..) => self.keeps(list),
            Expression::At(_, value) | Expression::Then(_, value) => self.keeps(value),
            Expression::Conditional(_, then, otherwise) => self.keeps(then) && self.keeps(otherwise),
            _ => is_made_once(expression),
        }
    }

    /// Adds each local that the node gives a value it holds itself.
    fn owns(&self, node: Node<'_>, parameters: usize, owned: &mut Vec<Local>) {
        // A parameter is its caller's only until it is given another value.
        let kept = |local: &Local, value: &Expression| local.0 >= parameters && self.keeps(value);
        match node {
            Node::Expression(Expression::Assign(local, value)) if kept(local, value) => {}
            Node::Statement(Statement::Set(local, value)) if kept(local, value) => {}
            _ => changes(node, owned),
        }
    }
}

/// Adds each local that the node itself changes.
fn changes(node: Node<'_>, changed: &mut Vec<Local>) {
    match node {
        Node::Expression(Expression::Assign(local, _) | Expression::Replace(local, _) | Expression::Address(local)) => {
            changed.push(*local)
        }
        Node::Expression(Expression::Parsed(_, _, read, problems)) => changed.extend([*read, *problems]),
        Node::Expression(
            Expression::Mutate(_, place, ..)
            | Expression::Put(place, ..)
            | Expression::Remove(place, ..)
            | Expression::SetElement(place, ..),
        ) => changed.extend(local_of(place)),
        Node::Statement(Statement::Set(local, _) | Statement::Start(local) | Statement::Resume(local)) => {
            changed.push(*local);
        }
        Node::Statement(Statement::Global(globals)) => changed.extend(globals.iter().map(|(_, local)| *local)),
        Node::Statement(Statement::ForEach { array, key, value, .. }) => {
            changed.extend([Some(*array), *key, Some(*value)].into_iter().flatten());
        }
        Node::Statement(Statement::Try { catches, .. }) => {
            changed.extend(catches.iter().filter_map(|catch| catch.local));
        }
        Node::Statement(
            Statement::Clear(place)
            | Statement::Append(place, _)
            | Statement::ArraySet(place, ..)
            | Statement::ArrayPush(place, _)
            | Statement::ArrayIncrement(place, _),
        ) => changed.extend(local_of(place)),
        _ => {}
    }
}

/// The locals that change while an expression of the statements is worked out. One that a statement changes once its
/// expressions are worked out, as `x = f(x);` and `x.add(f(x));` do, is none of them.
fn changed_inside(statements: &[Statement]) -> Vec<Local> {
    let mut changed = Vec::new();
    let mut last: Vec<*const Expression> = Vec::new();
    each_in(statements, &mut |node| match node {
        Node::Statement(statement) => match statement {
            Statement::Set(_, value) | Statement::Evaluate(value) => {
                last.clear();
                add_last(value, &mut last);
            }
            Statement::Clear(_)
            | Statement::Append(..)
            | Statement::ArraySet(..)
            | Statement::ArrayPush(..)
            | Statement::ArrayIncrement(..) => {}
            _ => changes(node, &mut changed),
        },
        Node::Expression(Expression::Around(before, _, after)) => {
            each_in(before, &mut |node| changes(node, &mut changed));
            each_in(after, &mut |node| changes(node, &mut changed));
        }
        Node::Expression(Expression::Leave(statement, _)) => {
            each_statement(statement, &mut |node| changes(node, &mut changed));
        }
        // The change is the last thing the statement does, and what it takes is counted by then.
        Node::Expression(
            expression @ (Expression::Assign(..)
            | Expression::Mutate(..)
            | Expression::Put(..)
            | Expression::Remove(..)
            | Expression::SetElement(..)),
        ) if last.contains(&std::ptr::from_ref(expression)) => {}
        Node::Expression(_) => changes(node, &mut changed),
    });

    changed
}

/// Adds each expression that can be the last thing the statement of `expression` works out.
fn add_last(expression: &Expression, last: &mut Vec<*const Expression>) {
    match expression {
        Expression::At(_, value) | Expression::Then(_, value) => add_last(value, last),
        Expression::Conditional(_, then, otherwise) => {
            add_last(then, last);
            add_last(otherwise, last);
        }
        value => last.push(std::ptr::from_ref(value)),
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

/// Whether the expression only reads numbers and locals, and so runs no code and frees nothing.
pub(super) fn is_read(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_) | Expression::Local(_) => true,
        Expression::At(_, value) => is_read(value),
        Expression::Binary(_, Type::Int, left, right) => is_read(left) && is_read(right),
        _ => false,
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

/// What each function can write while it runs, itself or through what it calls, with the same field of each class above
/// and below the one the code names.
pub(super) fn written(program: &Program, constructors: &BTreeSet<usize>) -> Vec<Written> {
    let functions = program.functions.len();
    let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
    // One set for each function, then one for each method slot, which a call of the slot can run any method of, and one
    // for code the compiler can't name, which can write whatever any code writes.
    let anywhere = functions + width;
    let mut found = vec![Written::new(); anywhere + 1];
    let mut calls = vec![BTreeSet::new(); anywhere + 1];
    for class in &program.classes {
        for (slot, method) in class.methods.iter().enumerate() {
            calls[functions + slot].extend(method.map(|method| method.0));
        }
    }
    for (id, function) in program.functions.iter().enumerate() {
        // A constructor writes the fields of its own object, which nothing has lent yet.
        let constructs = constructors.contains(&id);
        let own = |object: &Expression| constructs && *object == Expression::Local(Local(0));
        let (writes, called) = (&mut found[id], &mut calls[id]);
        each_in(&function.body, &mut |node| {
            let place = match node {
                Node::Expression(Expression::Call(function, _) | Expression::Parallel(function, ..)) => {
                    called.insert(function.0);
                    None
                }
                Node::Expression(Expression::New(_, constructor, _)) => {
                    called.insert(constructor.0);
                    None
                }
                Node::Expression(Expression::Invoke(slot, ..)) => {
                    called.extend((*slot < width).then_some(functions + slot));
                    None
                }
                // The runtime runs the program's code by name, and a paused body runs beside this one.
                Node::Expression(
                    Expression::Named(..)
                    | Expression::Runtime(..)
                    | Expression::Given(..)
                    | Expression::Mixed(..)
                    | Expression::Cast(..)
                    | Expression::Await(..)
                    | Expression::Wait(_)
                    | Expression::Begin(_)
                    | Expression::Poll(_),
                )
                | Node::Statement(Statement::Start(_) | Statement::Resume(_)) => {
                    called.insert(anywhere);
                    None
                }
                Node::Expression(Expression::SetField(object, class, index, _)) if !own(object) => {
                    writes.insert((class.0, *index));
                    None
                }
                Node::Expression(Expression::Initialize(_, class, values)) => {
                    writes.extend(values.iter().map(|(index, _)| (class.0, *index)));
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
                        writes.insert((class.0, *index));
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
    let every: Written = found.iter().flatten().copied().collect();
    let widened: BTreeMap<(usize, usize), Vec<(usize, usize)>> = every
        .iter()
        .map(|&(class, index)| {
            let classes = (0..program.classes.len()).filter(|&other| related(class, other));
            ((class, index), classes.map(|other| (other, index)).collect())
        })
        .collect();
    for writes in &mut found {
        *writes = writes.iter().flat_map(|field| widened[field].iter().copied()).collect();
    }
    found[anywhere] = widened.values().flatten().copied().collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (node, edges) in calls.iter().enumerate() {
            for &edge in edges {
                let more: Vec<(usize, usize)> = found[edge].difference(&found[node]).copied().collect();
                grew |= !more.is_empty();
                found[node].extend(more);
            }
        }
    }
    found.truncate(functions);

    found
}

/// A statement or an expression of a body.
#[derive(Clone, Copy)]
enum Node<'body> {
    Statement(&'body Statement),
    Expression(&'body Expression),
}

/// Calls `found` on each expression of the statements, at any depth.
pub(super) fn each_expression<'body>(statements: &'body [Statement], found: &mut dyn FnMut(&'body Expression)) {
    each_in(statements, &mut |node| {
        if let Node::Expression(expression) = node {
            found(expression);
        }
    });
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
        Statement::Frame(object, arguments) => {
            each(object, found);
            each(arguments, found);
        }
        Statement::Reframe(arguments) => each(arguments, found),
        Statement::Instance
        | Statement::Shown(_)
        | Statement::Start(_)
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
        | Expression::Origin(value)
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
        | Expression::Called(_, value)
        | Expression::Gave(_, value)
        | Expression::IntToFloat(value)
        | Expression::ArrayCount(value)
        | Expression::TextLength(value)
        | Expression::Cast(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => each(value, found),
        Expression::Then(one, two)
        | Expression::SetField(one, _, _, two)
        | Expression::Locked(one, _, two)
        | Expression::Binary(_, _, one, two)
        | Expression::And(one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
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
