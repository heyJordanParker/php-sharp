//! Every statement and expression of a body, at any depth.

use crate::mir::Expression;
use crate::mir::Item;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Statement;

/// A statement or an expression of a body.
#[derive(Clone, Copy)]
pub(crate) enum Node<'body> {
    Statement(&'body Statement),
    Expression(&'body Expression),
    /// What follows runs on each turn of a loop, until its `Left`.
    Entered,
    Left,
}

#[cfg(feature = "llvm")]
impl<'body> Node<'body> {
    /// The place that the statement or the expression changes.
    pub(crate) fn changes(self) -> Option<&'body Place> {
        match self {
            Node::Statement(
                Statement::Clear(place, _)
                | Statement::Append(place, _)
                | Statement::ArraySet(place, ..)
                | Statement::ArrayPush(place, _)
                | Statement::ArrayIncrement(place, _),
            ) => Some(place),
            Node::Expression(
                Expression::Mutate(_, place, ..)
                | Expression::SetElement(place, ..)
                | Expression::Put(place, ..)
                | Expression::Remove(place, ..)
                | Expression::Take(place, ..),
            ) => Some(place),
            _ => None,
        }
    }
}

/// Calls `found` on each statement and each expression of the statements, at any depth.
pub(crate) fn each_in<'body>(statements: &'body [Statement], found: &mut dyn FnMut(Node<'body>)) {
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
        | Statement::Inline(_)
        | Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_) => {}
        Statement::Write(parts) | Statement::WriteLine(parts) | Statement::Respond(parts) => {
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
            found(Node::Entered);
            each(condition, found);
            each_in(body, found);
            each_in(step, found);
            found(Node::Left);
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
        Statement::Clear(place, _) => each_place(place, found),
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
        Statement::ForEach { body, .. } => {
            found(Node::Entered);
            each_in(body, found);
            found(Node::Left);
        }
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

/// [`each_in`] of one expression.
pub(crate) fn each<'body>(expression: &'body Expression, found: &mut dyn FnMut(Node<'body>)) {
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
        | Expression::Value(_, _, values)
        | Expression::Invoke(_, _, values)
        | Expression::Call(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::Foreign(_, _, _, values)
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
        | Expression::Load(_, value)
        | Expression::Part(value, _)
        | Expression::Small(_, value)
        | Expression::Whole(_, value)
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
        | Expression::Places(value)
        | Expression::Keys(value, ..)
        | Expression::Values(value, ..)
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
        | Expression::Store(_, one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Sorted(_, _, one, two)
        | Expression::Index(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::IsGone(one, two, _)
        | Expression::EntryKey(one, two, ..)
        | Expression::EntryValue(one, two, ..)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            each(one, found);
            each(two, found);
        }
        Expression::Conditional(one, two, three) | Expression::Within(one, two, three) => {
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
        Expression::Fields(_, from, values) => {
            if let Some(from) = from {
                each(from, found);
            }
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
        Expression::Remove(place, key, _) | Expression::Take(place, key, ..) => {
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

/// Calls `found` on each run of statements that stands directly inside the statement.
#[cfg(feature = "llvm")]
pub(crate) fn blocks(statement: &mut Statement, found: &mut dyn FnMut(&mut Vec<Statement>)) {
    match statement {
        Statement::If { then, otherwise, .. } => {
            found(then);
            found(otherwise);
        }
        Statement::Loop { body, step, .. } => {
            found(body);
            found(step);
        }
        Statement::ForEach { body, .. } => found(body),
        Statement::Try { body, catches, finally } => {
            found(body);
            for caught in catches {
                found(&mut caught.body);
            }
            found(finally);
        }
        _ => {}
    }
}

/// What stands directly inside an expression.
pub(crate) enum Child<'body> {
    Expression(&'body mut Expression),
    Place(&'body mut Place),
    Statement(&'body mut Statement),
    Statements(&'body mut [Statement]),
}

/// Calls `found` on each expression that is the child, or stands in it with no other around it.
#[cfg(feature = "llvm")]
pub(crate) fn each_child(child: Child<'_>, found: &mut dyn FnMut(&mut Expression)) {
    match child {
        Child::Expression(expression) => found(expression),
        Child::Place(Place::Field(object, ..)) => found(object),
        Child::Place(Place::Element(outer, index)) => {
            each_child(Child::Place(outer), found);
            found(index);
        }
        Child::Place(Place::Local(_)) => {}
        Child::Statement(statement) => parts(statement, &mut |child| each_child(child, found)),
        Child::Statements(statements) => {
            for statement in statements {
                parts(statement, &mut |child| each_child(child, found));
            }
        }
    }
}

/// Calls `found` on what stands directly inside the expression, to change it.
pub(crate) fn children(expression: &mut Expression, found: &mut dyn FnMut(Child<'_>)) {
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
        | Expression::Value(_, _, values)
        | Expression::Invoke(_, _, values)
        | Expression::Call(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::Foreign(_, _, _, values)
        | Expression::List(_, values) => {
            for value in values {
                found(Child::Expression(value));
            }
        }
        Expression::IntToText(value)
        | Expression::Assign(_, value)
        | Expression::Replace(_, value)
        | Expression::Unary(_, value)
        | Expression::Copy(_, value)
        | Expression::Field(value, ..)
        | Expression::Load(_, value)
        | Expression::Part(value, _)
        | Expression::Small(_, value)
        | Expression::Whole(_, value)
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
        | Expression::Places(value)
        | Expression::Keys(value, ..)
        | Expression::Values(value, ..)
        | Expression::Count(value)
        | Expression::At(_, value)
        | Expression::Called(_, value)
        | Expression::Gave(_, value)
        | Expression::IntToFloat(value)
        | Expression::ArrayCount(value)
        | Expression::TextLength(value)
        | Expression::Cast(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => found(Child::Expression(value)),
        Expression::Then(one, two)
        | Expression::SetField(one, _, _, two)
        | Expression::Locked(one, _, two)
        | Expression::Binary(_, _, one, two)
        | Expression::And(one, two)
        | Expression::Store(_, one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Sorted(_, _, one, two)
        | Expression::Index(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::IsGone(one, two, _)
        | Expression::EntryKey(one, two, ..)
        | Expression::EntryValue(one, two, ..)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            found(Child::Expression(one));
            found(Child::Expression(two));
        }
        Expression::Conditional(one, two, three) | Expression::Within(one, two, three) => {
            found(Child::Expression(one));
            found(Child::Expression(two));
            found(Child::Expression(three));
        }
        Expression::Initialize(object, _, values) => {
            found(Child::Expression(object));
            for (_, value) in values {
                found(Child::Expression(value));
            }
        }
        Expression::Fields(_, from, values) => {
            if let Some(from) = from {
                found(Child::Expression(from));
            }
            for (_, value) in values {
                found(Child::Expression(value));
            }
        }
        Expression::Parallel(_, values, count) => {
            for value in values {
                found(Child::Expression(value));
            }
            found(Child::Expression(count));
        }
        Expression::Mutate(_, place, values, _) => {
            found(Child::Place(place));
            for value in values {
                found(Child::Expression(value));
            }
        }
        Expression::Named(name, values) => {
            found(Child::Expression(name));
            for value in values {
                found(Child::Expression(value));
            }
        }
        Expression::Around(before, value, after) => {
            found(Child::Statements(before));
            found(Child::Expression(value));
            found(Child::Statements(after));
        }
        Expression::Leave(statement, _) => found(Child::Statement(statement)),
        Expression::SetElement(place, index, value) => {
            found(Child::Place(place));
            found(Child::Expression(index));
            found(Child::Expression(value));
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                found(Child::Expression(key));
                if let Some(value) = value {
                    found(Child::Expression(value));
                }
            }
        }
        Expression::Put(place, key, value, _) => {
            found(Child::Place(place));
            found(Child::Expression(key));
            if let Some(value) = value {
                found(Child::Expression(value));
            }
        }
        Expression::Remove(place, key, _) | Expression::Take(place, key, ..) => {
            found(Child::Place(place));
            found(Child::Expression(key));
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => found(Child::Expression(value)),
                    Item::At(key, value) => {
                        found(Child::Expression(key));
                        found(Child::Expression(value));
                    }
                }
            }
        }
    }
}

/// Calls `found` on what stands directly inside the statement, to change it.
pub(crate) fn parts(statement: &mut Statement, found: &mut dyn FnMut(Child<'_>)) {
    match statement {
        Statement::Yield(value)
        | Statement::Set(_, value)
        | Statement::Evaluate(value)
        | Statement::Throw(value)
        | Statement::Reframe(value)
        | Statement::Return(Some(value)) => found(Child::Expression(value)),
        Statement::Frame(one, two) | Statement::Message(one, two) => {
            found(Child::Expression(one));
            found(Child::Expression(two));
        }
        Statement::Record { line, value, .. } => {
            found(Child::Expression(line));
            found(Child::Expression(value));
        }
        Statement::Write(parts) | Statement::WriteLine(parts) | Statement::Respond(parts) => {
            for part in parts {
                if let Part::Int(value) | Part::Value(value) = part {
                    found(Child::Expression(value));
                }
            }
        }
        Statement::If { condition, then, otherwise } => {
            found(Child::Expression(condition));
            found(Child::Statements(then));
            found(Child::Statements(otherwise));
        }
        Statement::Loop { condition, body, step, .. } => {
            found(Child::Expression(condition));
            found(Child::Statements(body));
            found(Child::Statements(step));
        }
        Statement::Clear(place, _) => found(Child::Place(place)),
        Statement::Append(place, value)
        | Statement::ArrayPush(place, value)
        | Statement::ArrayIncrement(place, value) => {
            found(Child::Place(place));
            found(Child::Expression(value));
        }
        Statement::ArraySet(place, key, value) => {
            found(Child::Place(place));
            found(Child::Expression(key));
            found(Child::Expression(value));
        }
        Statement::ForEach { body, .. } => found(Child::Statements(body)),
        Statement::Try { body, catches, finally } => {
            found(Child::Statements(body));
            for catch in catches {
                found(Child::Statements(&mut catch.body));
            }
            found(Child::Statements(finally));
        }
        Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Instance
        | Statement::Shown(_)
        | Statement::Inline(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_)
        | Statement::Return(None) => {}
    }
}
