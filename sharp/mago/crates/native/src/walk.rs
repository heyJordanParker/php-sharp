//! Changes a function in place: each class, function and slot it names, and any expression whole.

use crate::mir::Catch;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::FunctionId;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::Missing;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Statement;

/// What a walk over a function changes.
pub(crate) trait Change {
    /// Puts another expression in place of this one, and gives whether it did. The walk leaves the parts of the new
    /// one as they are.
    fn replaces(&mut self, _: &mut Expression) -> bool {
        false
    }

    fn class(&mut self, _: &mut ClassId) {}

    fn classes(&mut self, classes: &mut [ClassId]) {
        for class in classes {
            self.class(class);
        }
    }

    fn function(&mut self, _: &mut FunctionId) {}

    fn slot(&mut self, _: &mut usize) {}

    fn local(&mut self, _: &mut Local) {}

    /// Where a value the code changes is held.
    fn place(&mut self, _: &mut Place) {}

    /// A tag of an exception class.
    fn tag(&mut self, _: &mut u64) {}
}

/// Changes each part of the statements, at any depth.
pub(crate) fn statements(list: &mut [Statement], change: &mut dyn Change) {
    for found in list {
        statement(found, change);
    }
}

fn parts(list: &mut [Part], change: &mut dyn Change) {
    for part in list {
        if let Part::Int(value) | Part::Value(value) = part {
            expression(value, change);
        }
    }
}

fn catches(list: &mut [Catch], change: &mut dyn Change) {
    for catch in list {
        for tag in &mut catch.types {
            change.tag(tag);
        }
        if let Some(local) = &mut catch.local {
            change.local(local);
        }
        statements(&mut catch.body, change);
    }
}

fn statement(found: &mut Statement, change: &mut dyn Change) {
    match found {
        Statement::Set(local, value) => {
            change.local(local);
            expression(value, change);
        }
        Statement::Yield(value) | Statement::Evaluate(value) | Statement::Throw(value) => expression(value, change),
        Statement::Frame(one, two) | Statement::Message(one, two) => {
            expression(one, change);
            expression(two, change);
        }
        Statement::Reframe(value) => expression(value, change),
        Statement::Start(local) | Statement::Resume(local) | Statement::End(local) => change.local(local),
        Statement::Global(names) => {
            for (_, local) in names {
                change.local(local);
            }
        }
        Statement::Instance
        | Statement::Shown(_)
        | Statement::Label(_)
        | Statement::Goto(_)
        | Statement::Line(_)
        | Statement::Break(_)
        | Statement::Continue(_) => {}
        Statement::ForEach { array, key, value, body, .. } => {
            change.local(array);
            if let Some(key) = key {
                change.local(key);
            }
            change.local(value);
            statements(body, change);
        }
        Statement::WriteLine(list) | Statement::Respond(list) => parts(list, change),
        Statement::If { condition, then, otherwise } => {
            expression(condition, change);
            statements(then, change);
            statements(otherwise, change);
        }
        Statement::Loop { condition, body, step, .. } => {
            expression(condition, change);
            statements(body, change);
            statements(step, change);
        }
        Statement::Return(value) => {
            if let Some(value) = value {
                expression(value, change);
            }
        }
        Statement::Record { line, value, .. } => {
            expression(line, change);
            expression(value, change);
        }
        Statement::Clear(held) => place(held, change),
        Statement::Append(held, value) | Statement::ArrayPush(held, value) | Statement::ArrayIncrement(held, value) => {
            place(held, change);
            expression(value, change);
        }
        Statement::ArraySet(held, key, value) => {
            place(held, change);
            expression(key, change);
            expression(value, change);
        }
        Statement::Try { body, catches: found, finally } => {
            statements(body, change);
            catches(found, change);
            statements(finally, change);
        }
    }
}

fn place(held: &mut Place, change: &mut dyn Change) {
    change.place(held);
    match held {
        Place::Local(local) => change.local(local),
        Place::Field(object, class, _) => {
            expression(object, change);
            change.class(class);
        }
        Place::Element(outer, index) => {
            place(outer, change);
            expression(index, change);
        }
    }
}

fn each(values: &mut [Expression], change: &mut dyn Change) {
    for value in values {
        expression(value, change);
    }
}

/// Changes the expression and each part of it, at any depth.
pub(crate) fn expression(found: &mut Expression, change: &mut dyn Change) {
    if change.replaces(found) {
        return;
    }
    match found {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Facts
        | Expression::Pause
        | Expression::Null(_) => {}
        Expression::Local(local)
        | Expression::Address(local)
        | Expression::Valid(local)
        | Expression::Current(local, _) => change.local(local),
        Expression::Assign(local, value)
        | Expression::Replace(local, value)
        | Expression::NextEntry(value, local)
        | Expression::EntryKey(value, local, _)
        | Expression::EntryValue(value, local, _) => {
            change.local(local);
            expression(value, change);
        }
        Expression::Parsed(_, value, one, other) => {
            change.local(one);
            change.local(other);
            expression(value, change);
        }
        Expression::Allocate(class) | Expression::Case(class, _) | Expression::Statics(class) => change.class(class),
        Expression::Join(values)
        | Expression::Numbers(_, values)
        | Expression::Runtime(_, _, values)
        | Expression::Given(_, _, values)
        | Expression::List(_, values)
        | Expression::Fixed(_, values) => each(values, change),
        Expression::Invoke(slot, _, values) => {
            change.slot(slot);
            each(values, change);
        }
        Expression::New(class, function, values) => {
            change.class(class);
            change.function(function);
            each(values, change);
        }
        Expression::Call(function, values) => {
            change.function(function);
            each(values, change);
        }
        Expression::Parallel(function, values, count) => {
            change.function(function);
            each(values, change);
            expression(count, change);
        }
        Expression::Copy(class, value)
        | Expression::Field(value, class, _)
        | Expression::IsWritten(value, class, _) => {
            change.class(class);
            expression(value, change);
        }
        Expression::Initialize(object, class, values) => {
            expression(object, change);
            change.class(class);
            for (_, value) in values {
                expression(value, change);
            }
        }
        Expression::SetField(one, class, _, two) => {
            change.class(class);
            expression(one, change);
            expression(two, change);
        }
        Expression::Instance(value, classes, ..) | Expression::IsOf(classes, value) => {
            change.classes(classes);
            expression(value, change);
        }
        Expression::ThrownIs(tags, value) => {
            for tag in tags {
                change.tag(tag);
            }
            expression(value, change);
        }
        Expression::TypedJson(value, plan, local) => {
            change.local(local);
            expression(value, change);
            for planned in &mut plan.classes {
                change.class(&mut planned.class);
                change.function(&mut planned.constructor);
                let fields = planned.fields.iter_mut().map(|(_, field)| field);
                for field in planned.arguments.iter_mut().chain(fields) {
                    if let Missing::Value(value) = &mut field.missing {
                        expression(value, change);
                    }
                }
            }
            for (class, _) in &mut plan.enums {
                change.class(class);
            }
        }
        Expression::IntToText(value)
        | Expression::Unary(_, value)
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
        | Expression::Some(value)
        | Expression::Unwrap(value)
        | Expression::IsNull(value)
        | Expression::Collected(_, value)
        | Expression::IsKind(_, value)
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
        | Expression::Number(value, _)
        | Expression::Cast(_, value)
        | Expression::Checked(_, value, ..)
        | Expression::FloatToInt(value) => expression(value, change),
        Expression::Then(one, two)
        | Expression::Binary(_, _, one, two)
        | Expression::Within(one, two)
        | Expression::And(one, two)
        | Expression::Or(one, two)
        | Expression::Caused(one, two)
        | Expression::Kept(one, two)
        | Expression::InstanceOf(one, two)
        | Expression::ListJoin(_, one, two)
        | Expression::Index(one, two, _)
        | Expression::Held(one, two, _)
        | Expression::Find(one, two, _)
        | Expression::Lookup(one, two, ..)
        | Expression::Has(one, two, _)
        | Expression::ArrayGet(one, two)
        | Expression::ArrayIsset(one, two)
        | Expression::Mixed(_, one, two) => {
            expression(one, change);
            expression(two, change);
        }
        Expression::Conditional(one, two, three) => {
            expression(one, change);
            expression(two, change);
            expression(three, change);
        }
        Expression::Mutate(_, held, values, _) => {
            place(held, change);
            each(values, change);
        }
        Expression::Named(name, values) => {
            expression(name, change);
            each(values, change);
        }
        Expression::Around(before, value, after) => {
            statements(before, change);
            expression(value, change);
            statements(after, change);
        }
        Expression::Leave(inner, _) => statement(inner, change),
        Expression::SetElement(held, index, value) => {
            place(held, change);
            expression(index, change);
            expression(value, change);
        }
        Expression::Table { entries, .. } => {
            for (key, value) in entries {
                expression(key, change);
                if let Some(value) = value {
                    expression(value, change);
                }
            }
        }
        Expression::Put(held, key, value, _) => {
            place(held, change);
            expression(key, change);
            if let Some(value) = value {
                expression(value, change);
            }
        }
        Expression::Remove(held, key, _) => {
            place(held, change);
            expression(key, change);
        }
        Expression::ArrayOf(items) => {
            for item in items {
                match item {
                    Item::Next(value) | Item::Spread(value) => expression(value, change),
                    Item::At(key, value) => {
                        expression(key, change);
                        expression(value, change);
                    }
                }
            }
        }
    }
}
