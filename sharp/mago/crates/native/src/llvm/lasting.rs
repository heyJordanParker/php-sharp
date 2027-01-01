//! Makes one object of a `List` whose elements the source writes, as Rust does of an array of constants: it lasts as
//! long as the program, so code that only reads it makes nothing. Code that changes it copies it first, as it does any
//! `List` with another holder.

use mago_hash::HashMap;
use mago_hash::HashSet;

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::each_written;
use super::borrow::without_site;
use crate::mir::Element;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_lasting(mut program: Program) -> Program {
    for function in &mut program.functions {
        hold(function);
    }

    program
}

/// Whether each of the values is one the source writes.
pub(super) fn is_written(element: Element, values: &[Expression]) -> bool {
    values.iter().all(|value| match without_site(value) {
        Expression::Int(_) | Expression::Float(_) => element == Element::Word,
        Expression::Bool(_) => element == Element::Byte,
        Expression::Text(_) | Expression::Case(..) | Expression::Null(Type::Object) => element == Element::Counted,
        Expression::List(inner, values) | Expression::Fixed(inner, values) => {
            element == Element::Counted && is_written(*inner, values)
        }
        Expression::Numbers(_, values) => {
            let is_number =
                |value: &Expression| matches!(without_site(value), Expression::Int(_) | Expression::Float(_));

            element.is_wide() && values.iter().all(is_number)
        }
        _ => false,
    })
}

fn hold(function: &mut Function) {
    walk::statements(&mut function.body, &mut Numbers);
    let mut changed = Changed(HashSet::default());
    walk::statements(&mut function.body, &mut changed);
    in_statements(&mut function.body, &changed.0);
    walk::statements(&mut function.body, &mut Reads);
    let lengths = lengths(&function.body, function.parameters);
    walk::statements(&mut function.body, &mut Lengths(lengths));
}

/// How long the list of each local is that is given one such `List` and nothing else.
fn lengths(body: &[Statement], parameters: usize) -> HashMap<Local, i64> {
    let (mut writes, mut lengths): (HashMap<Local, usize>, HashMap<Local, i64>) = Default::default();
    each_in(body, &mut |node| {
        each_written(node, &mut |local| *writes.entry(local).or_default() += 1);
        if let Node::Statement(Statement::Set(local, value)) = node
            && let Expression::Fixed(_, values) = without_site(value)
            && let Ok(length) = i64::try_from(values.len())
        {
            lengths.insert(*local, length);
        }
    });
    lengths.retain(|local, _| local.0 >= parameters && writes.get(local) == Some(&1));

    lengths
}

/// Has code that asks how long such a list is know it.
struct Lengths(HashMap<Local, i64>);

impl Change for Lengths {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Count(list) = found else {
            return false;
        };
        let Expression::Local(list) = without_site(list) else {
            return false;
        };
        let Some(length) = self.0.get(list) else {
            return false;
        };
        *found = Expression::Int(*length);

        true
    }
}

/// Has a number below 0 be one the source writes, as `-1` is.
struct Numbers;

impl Change for Numbers {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Unary(operator, value) = found else {
            return false;
        };
        let number = match (operator, without_site(value)) {
            (Unary::NegateInt, Expression::Int(number)) if *number != i64::MIN => Expression::Int(-number),
            (Unary::NegateFloat, Expression::Float(number)) => Expression::Float(-number),
            _ => return false,
        };
        *found = number;

        true
    }
}

fn fix(value: &mut Expression) {
    match value {
        Expression::At(_, value) => fix(value),
        Expression::List(element, values) if is_written(*element, values) => {
            values.iter_mut().for_each(fix);
            *value = Expression::Fixed(*element, std::mem::take(values));
        }
        _ => {}
    }
}

/// Has each local that is given such a `List`, and never changed, hold the one object.
fn in_statements(statements: &mut [Statement], changed: &HashSet<Local>) {
    for statement in statements {
        match statement {
            Statement::Set(local, value) if !changed.contains(local) => fix(value),
            Statement::If { then, otherwise, .. } => {
                in_statements(then, changed);
                in_statements(otherwise, changed);
            }
            Statement::Loop { body, step, .. } => {
                in_statements(body, changed);
                in_statements(step, changed);
            }
            Statement::Try { body, catches, finally } => {
                in_statements(body, changed);
                for catch in catches {
                    in_statements(&mut catch.body, changed);
                }
                in_statements(finally, changed);
            }
            _ => {}
        }
    }
}

/// The locals whose `List` the code changes where the local holds it.
struct Changed(HashSet<Local>);

impl Change for Changed {
    fn place(&mut self, place: &mut Place) {
        if let Place::Local(local) = place {
            self.0.insert(*local);
        }
    }
}

/// Has what reads such a `List` where it is written read the one object.
struct Reads;

impl Change for Reads {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        match found {
            Expression::Index(list, ..) | Expression::Count(list) => fix(list),
            Expression::Call(_, values) | Expression::Invoke(_, _, values) => values.iter_mut().for_each(fix),
            _ => {}
        }

        false
    }
}
