//! What each part of a function's body is made of, for the passes that read or change one whole.

use crate::mir::Expression;
use crate::mir::Item;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Statement;

/// A part of a body.
#[derive(Debug)]
pub enum Node<'body> {
    Statement(&'body mut Statement),
    /// Statements that run one after another.
    Block(&'body mut Vec<Statement>),
    Expression(&'body mut Expression),
    Place(&'body mut Place),
}

/// Gives each part right under the statement, in the order they run.
pub fn of_statement<'body>(statement: &'body mut Statement, each: &mut dyn FnMut(Node<'body>)) {
    match statement {
        Statement::Start(_)
        | Statement::Resume(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Instance
        | Statement::Shown(_)
        | Statement::Global(_)
        | Statement::Break(_)
        | Statement::Continue(_)
        | Statement::Return(None) => {}
        Statement::Yield(value)
        | Statement::Reframe(value)
        | Statement::Set(_, value)
        | Statement::Evaluate(value)
        | Statement::Return(Some(value))
        | Statement::Throw(value) => each(Node::Expression(value)),
        Statement::Frame(one, two) | Statement::Message(one, two) | Statement::Record { line: one, value: two, .. } => {
            each(Node::Expression(one));
            each(Node::Expression(two));
        }
        Statement::WriteLine(parts) | Statement::Respond(parts) => {
            for part in parts {
                match part {
                    Part::Text(_) => {}
                    Part::Int(value) | Part::Value(value) => each(Node::Expression(value)),
                }
            }
        }
        Statement::If { condition, then, otherwise } => {
            each(Node::Expression(condition));
            each(Node::Block(then));
            each(Node::Block(otherwise));
        }
        Statement::Loop { condition, body, step, .. } => {
            each(Node::Expression(condition));
            each(Node::Block(body));
            each(Node::Block(step));
        }
        Statement::Clear(place) => each(Node::Place(place)),
        Statement::Append(place, value)
        | Statement::ArrayPush(place, value)
        | Statement::ArrayIncrement(place, value) => {
            each(Node::Place(place));
            each(Node::Expression(value));
        }
        Statement::ArraySet(place, key, value) => {
            each(Node::Place(place));
            each(Node::Expression(key));
            each(Node::Expression(value));
        }
        Statement::ForEach { body, .. } => each(Node::Block(body)),
        Statement::Try { body, catches, finally } => {
            each(Node::Block(body));
            for catch in catches {
                each(Node::Block(&mut catch.body));
            }
            each(Node::Block(finally));
        }
    }
}

/// Gives each part right under the place.
pub fn of_place<'body>(place: &'body mut Place, each: &mut dyn FnMut(Node<'body>)) {
    match place {
        Place::Local(_) => {}
        Place::Field(object, ..) => each(Node::Expression(object)),
        Place::Element(list, index) => {
            each(Node::Place(list));
            each(Node::Expression(index));
        }
    }
}

/// Gives each part right under the expression, in the order they run.
pub fn of_expression<'body>(expression: &'body mut Expression, each: &mut dyn FnMut(Node<'body>)) {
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
        | Expression::FloatToInt(value) => each(Node::Expression(value)),
        Expression::Then(one, two)
        | Expression::SetField(one, _, _, two)
        | Expression::Locked(one, _, two)
        | Expression::Binary(_, _, one, two)
        | Expression::And(one, two)
        | Expression::Or(one, two)
        | Expression::Kept(one, two)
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
            each(Node::Expression(one));
            each(Node::Expression(two));
        }
        Expression::Conditional(one, two, three) => {
            each(Node::Expression(one));
            each(Node::Expression(two));
            each(Node::Expression(three));
        }
        Expression::Join(values)
        | Expression::New(_, _, values)
        | Expression::Invoke(_, _, values)
        | Expression::Call(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::List(_, values) => {
            for value in values {
                each(Node::Expression(value));
            }
        }
        Expression::Initialize(object, _, fields) => {
            each(Node::Expression(object));
            for (_, value) in fields {
                each(Node::Expression(value));
            }
        }
        Expression::Parallel(_, values, count) => {
            for value in values {
                each(Node::Expression(value));
            }
            each(Node::Expression(count));
        }
        Expression::Mutate(_, place, values, _) => {
            each(Node::Place(place));
            for value in values {
                each(Node::Expression(value));
            }
        }
        Expression::Named(object, values) => {
            each(Node::Expression(object));
            for value in values {
                each(Node::Expression(value));
            }
        }
        Expression::Around(before, value, after) => {
            each(Node::Block(before));
            each(Node::Expression(value));
            each(Node::Block(after));
        }
        Expression::Leave(statement, _) => each(Node::Statement(statement)),
        Expression::SetElement(place, one, two) => {
            each(Node::Place(place));
            each(Node::Expression(one));
            each(Node::Expression(two));
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                each(Node::Expression(key));
                if let Some(value) = value {
                    each(Node::Expression(value));
                }
            }
        }
        Expression::Put(place, key, value, _) => {
            each(Node::Place(place));
            each(Node::Expression(key));
            if let Some(value) = value {
                each(Node::Expression(value));
            }
        }
        Expression::Remove(place, key, _) => {
            each(Node::Place(place));
            each(Node::Expression(key));
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => each(Node::Expression(value)),
                    Item::At(key, value) => {
                        each(Node::Expression(key));
                        each(Node::Expression(value));
                    }
                }
            }
        }
    }
}

/// Gives each part right under the node.
pub fn of_node<'body>(node: Node<'body>, each: &mut dyn FnMut(Node<'body>)) {
    match node {
        Node::Statement(statement) => of_statement(statement, each),
        Node::Block(block) => block.iter_mut().for_each(|statement| each(Node::Statement(statement))),
        Node::Expression(expression) => of_expression(expression, each),
        Node::Place(place) => of_place(place, each),
    }
}
