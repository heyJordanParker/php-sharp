//! Adds the values of a short list the source writes right to the end of the list that takes them in.
//!
//! `values.flatMap((value) => value > 0 ? [value] : [])` makes a list for each element, adds what it holds to the result,
//! and frees it. Where the function does nothing but choose among such lists, each value goes to the result itself.

use super::borrow::Node;
use super::borrow::each;
use super::borrow::each_named;
use super::borrow::without_site;
use crate::mir::Binary;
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

pub(super) fn with_flattened(mut program: Program) -> Program {
    let chosen: Vec<Option<Chosen>> = program.functions.iter().map(chosen).collect();
    for function in &mut program.functions {
        let mut body = std::mem::take(&mut function.body);
        statements(&mut body, &mut function.locals, &chosen);
        function.body = body;
    }

    program
}

/// A function that only gives one of the lists it writes.
struct Chosen {
    parameters: usize,
    locals: Vec<Type>,
    /// What it reads first, such as a value its lambda captured.
    before: Vec<Statement>,
    value: Expression,
}

fn chosen(function: &Function) -> Option<Chosen> {
    let (last, before) = function.body.split_last()?;
    let Statement::Return(Some(value)) = last else {
        return None;
    };
    let sets = before.iter().filter(|statement| !matches!(statement, Statement::Line(_)));
    let reads = sets.clone().all(|statement| matches!(statement, Statement::Set(_, value) if is_safe(value)));

    (reads && !function.asynchronous && function.yields.is_none() && is_written(value)).then(|| Chosen {
        parameters: function.parameters,
        locals: function.locals.clone(),
        before: sets.cloned().collect(),
        value: value.clone(),
    })
}

/// Whether the expression is a list the source writes, or chooses among some, and no part of it can throw.
fn is_written(expression: &Expression) -> bool {
    match without_site(expression) {
        Expression::List(_, values) => values.iter().all(is_safe),
        Expression::Conditional(condition, then, otherwise) => {
            is_safe(condition) && is_written(then) && is_written(otherwise)
        }
        _ => false,
    }
}

/// Whether working the expression out changes nothing and can't throw.
fn is_safe(expression: &Expression) -> bool {
    match expression {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Null(_)
        | Expression::Local(_) => true,
        Expression::At(_, value)
        | Expression::Unary(Unary::Not, value)
        | Expression::Field(value, ..)
        | Expression::Count(value)
        | Expression::TextLength(value)
        | Expression::IntToFloat(value) => is_safe(value),
        Expression::Binary(operator, kind, one, two) => {
            let holds = match operator {
                Binary::Equal | Binary::NotEqual => !kind.is_counted() || *kind == Type::Text,
                Binary::Less
                | Binary::LessOrEqual
                | Binary::Greater
                | Binary::GreaterOrEqual
                | Binary::BitwiseAnd
                | Binary::BitwiseOr
                | Binary::BitwiseXor => !kind.is_counted(),
                Binary::Add | Binary::Subtract | Binary::Multiply => *kind == Type::Float,
                Binary::Remainder => {
                    *kind == Type::Int && matches!(without_site(two), Expression::Int(by) if !matches!(by, -1 | 0))
                }
                _ => false,
            };

            holds && is_safe(one) && is_safe(two)
        }
        Expression::And(one, two) | Expression::Or(one, two) => is_safe(one) && is_safe(two),
        Expression::Conditional(one, two, three) => is_safe(one) && is_safe(two) && is_safe(three),
        _ => false,
    }
}

fn statements(list: &mut Vec<Statement>, locals: &mut Vec<Type>, chosen: &[Option<Chosen>]) {
    for mut statement in std::mem::take(list) {
        match &mut statement {
            Statement::If { then, otherwise, .. } => {
                statements(then, locals, chosen);
                statements(otherwise, locals, chosen);
            }
            Statement::Loop { body, step, .. } => {
                statements(body, locals, chosen);
                statements(step, locals, chosen);
            }
            Statement::Try { body, catches, finally } => {
                statements(body, locals, chosen);
                for catch in catches {
                    statements(&mut catch.body, locals, chosen);
                }
                statements(finally, locals, chosen);
            }
            Statement::Evaluate(value) => {
                if let Some((into, more)) = taken_in(value)
                    && let Some(written) = written(into, more, locals, chosen)
                {
                    list.extend(written);
                    continue;
                }
            }
            _ => {}
        }
        list.push(statement);
    }
}

/// The local whose list takes in the values of another one, and that one.
fn taken_in(value: &Expression) -> Option<(Local, &Expression)> {
    let Expression::Mutate(symbol, place, given, None) = without_site(value) else {
        return None;
    };
    let (Place::Local(into), [more]) = (place.as_ref(), given.as_slice()) else {
        return None;
    };

    symbol.starts_with("sharp_list_extend_").then_some((*into, more))
}

/// The statements that add each value of `more` to the list in the local `into`.
fn written(
    into: Local,
    more: &Expression,
    locals: &mut Vec<Type>,
    chosen: &[Option<Chosen>],
) -> Option<Vec<Statement>> {
    let mut before = Vec::new();
    let value = match without_site(more) {
        Expression::Call(function, given) => {
            let chosen = chosen.get(function.0)?.as_ref()?;
            if given.len() != chosen.parameters {
                return None;
            }
            let first = locals.len();
            locals.extend(&chosen.locals);
            let mut own = [chosen.before.as_slice(), &[Statement::Return(Some(chosen.value.clone()))]].concat();
            walk::statements(&mut own, &mut Moved(first));
            let Some(Statement::Return(Some(value))) = own.pop() else {
                return None;
            };
            for (place, given) in given.iter().enumerate() {
                before.push(Statement::Set(Local(first + place), given.clone()));
            }
            before.extend(own);
            value
        }
        value if is_written(value) => {
            let mut reads = false;
            each(value, &mut |node: Node<'_>| each_named(node, &mut |local| reads |= local == into));
            if reads {
                return None;
            }
            value.clone()
        }
        _ => return None,
    };
    before.extend(added(into, value));

    Some(before)
}

fn added(into: Local, value: Expression) -> Vec<Statement> {
    match value {
        Expression::At(_, value) => added(into, *value),
        Expression::List(_, values) => {
            values.into_iter().map(|value| Statement::Append(Place::Local(into), value)).collect()
        }
        Expression::Conditional(condition, then, otherwise) => {
            vec![Statement::If { condition: *condition, then: added(into, *then), otherwise: added(into, *otherwise) }]
        }
        _ => Vec::new(),
    }
}

/// Moves each local of an expression this many places on.
struct Moved(usize);

impl Change for Moved {
    fn local(&mut self, local: &mut Local) {
        local.0 += self.0;
    }
}
