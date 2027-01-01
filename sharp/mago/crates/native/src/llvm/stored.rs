//! Stores a value right where a method that does nothing but store it is called.
//!
//! `node.add(this.parsed())` passes an object nothing else holds to `void add(Node node) => this.nodes.add(node);`. The
//! caller held it for as long as the call ran, and the list held it once more. Let go of by the caller, it was one that
//! lost a holder, which the collector has to look at. Stored in the caller, the list takes the one holder it has.

use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::mir::Type;

pub(super) fn with_stores(mut program: Program) -> Program {
    let stores: Vec<Option<Statement>> = program.functions.iter().map(stored).collect();
    if stores.iter().all(Option::is_none) {
        return program;
    }
    for function in &mut program.functions {
        in_statements(&mut function.body, &stores);
    }

    program
}

/// What the function does, where that is to store its second parameter in a field of the first, or in a list that one
/// holds.
fn stored(function: &Function) -> Option<Statement> {
    let ([statement], [_, kind]) = (function.body.as_slice(), &function.locals[..function.parameters]) else {
        return None;
    };
    let (object, value) = match statement {
        Statement::Append(Place::Field(object, ..), value) => (object, value),
        Statement::Evaluate(stored) => match without_site(stored) {
            Expression::SetField(object, _, _, value) => (&**object, &**value),
            _ => return None,
        },
        _ => return None,
    };
    let is_local = |value: &Expression, at| *without_site(value) == Expression::Local(Local(at));
    let only_stores = is_local(object, 0) && is_local(value, 1) && *kind == Type::Object;

    (only_stores && !function.asynchronous && function.yields.is_none()).then(|| statement.clone())
}

fn in_statements(statements: &mut [Statement], stores: &[Option<Statement>]) {
    for statement in statements {
        match statement {
            Statement::Evaluate(value) => {
                if let Some(stored) = placed(value, stores) {
                    *statement = stored;
                }
            }
            Statement::If { then, otherwise, .. } => {
                in_statements(then, stores);
                in_statements(otherwise, stores);
            }
            Statement::Loop { body, step, .. } => {
                in_statements(body, stores);
                in_statements(step, stores);
            }
            Statement::ForEach { body, .. } => in_statements(body, stores),
            Statement::Try { body, catches, finally } => {
                in_statements(body, stores);
                for catch in catches {
                    in_statements(&mut catch.body, stores);
                }
                in_statements(finally, stores);
            }
            _ => {}
        }
    }
}

/// The statement that stores what the call passes.
fn placed(call: &Expression, stores: &[Option<Statement>]) -> Option<Statement> {
    let Expression::Call(function, given) = without_site(call) else {
        return None;
    };
    let ([object, value], Some(mut statement)) = (given.as_slice(), stores[function.0].clone()) else {
        return None;
    };
    match &mut statement {
        Statement::Append(Place::Field(into, ..), added) => {
            *into = object.clone();
            *added = value.clone();
        }
        Statement::Evaluate(set) => {
            let Expression::SetField(into, _, _, set) = set else {
                return None;
            };
            **into = object.clone();
            **set = value.clone();
        }
        _ => return None,
    }

    Some(statement)
}
