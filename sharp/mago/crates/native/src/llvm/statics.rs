//! Reads the statics of a class where they lie, once code that ran before saw that they hold their first values.
//!
//! Each use of a static calls the function that gives a class its first values, as nobody knows which one runs first.
//! `Tally.totals[name] = (Tally.totals[name] ?? 0) + 1` calls it twice. What runs after the first call finds the same
//! object with no look, and code that reads and writes one place is then seen to.

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::is_quiet;
use super::borrow::without_site;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

pub(super) fn with_statics(mut program: Program) -> Program {
    let givers: Vec<Option<ClassId>> = program.functions.iter().map(gives_statics).collect();
    if givers.iter().all(Option::is_none) {
        return program;
    }
    for (function, giver) in program.functions.iter_mut().zip(&givers) {
        let mut calls = 0;
        each_in(&function.body, &mut |node| {
            calls += usize::from(matches!(node, Node::Expression(value) if called(value, &givers).is_some()));
        });
        if giver.is_none() && calls > 1 {
            in_statements(&mut function.body, &givers, &mut Vec::new());
        }
    }

    program
}

/// The class whose statics the function gives, once it saw that they hold their first values.
fn gives_statics(function: &Function) -> Option<ClassId> {
    match function.body.last() {
        Some(Statement::Return(Some(Expression::Statics(class)))) if function.parameters == 0 => Some(*class),
        _ => None,
    }
}

/// The function that the expression calls for the statics of a class.
fn called(expression: &Expression, givers: &[Option<ClassId>]) -> Option<FunctionId> {
    match expression {
        Expression::Call(function, _) if givers.get(function.0).is_some_and(Option::is_some) => Some(*function),
        _ => None,
    }
}

/// Has each statement read the statics that a function in `ran` gave before it, or that it asks for before all else.
fn in_statements(list: &mut Vec<Statement>, givers: &[Option<ClassId>], ran: &mut Vec<FunctionId>) {
    for mut statement in std::mem::take(list) {
        if let Some(function) = first_of(&statement).and_then(|value| first_called(value, givers))
            && !ran.contains(&function)
        {
            list.push(Statement::Evaluate(Expression::Call(function, Vec::new())));
            ran.push(function);
        }
        walk::statements(std::slice::from_mut(&mut statement), &mut Read { givers, ran });
        match &mut statement {
            Statement::If { then, otherwise, .. } => {
                in_statements(then, givers, &mut ran.clone());
                in_statements(otherwise, givers, &mut ran.clone());
            }
            Statement::Loop { body, step, .. } => {
                in_statements(body, givers, &mut ran.clone());
                in_statements(step, givers, &mut ran.clone());
            }
            Statement::ForEach { body, .. } => in_statements(body, givers, &mut ran.clone()),
            Statement::Try { body, catches, finally } => {
                in_statements(body, givers, &mut ran.clone());
                for catch in catches {
                    in_statements(&mut catch.body, givers, &mut ran.clone());
                }
                in_statements(finally, givers, &mut ran.clone());
            }
            _ => {}
        }
        list.push(statement);
    }
}

/// What the statement works out before all else.
fn first_of(statement: &Statement) -> Option<&Expression> {
    match statement {
        Statement::Evaluate(value)
        | Statement::Set(_, value)
        | Statement::Return(Some(value))
        | Statement::If { condition: value, .. }
        | Statement::Loop { condition: value, test_first: true, .. } => Some(value),
        Statement::Append(Place::Field(object, ..), value) if is_quiet(value) => Some(object),
        _ => None,
    }
}

/// The function for the statics of a class that the expression calls before it does anything else that code can tell.
fn first_called(expression: &Expression, givers: &[Option<ClassId>]) -> Option<FunctionId> {
    let first = |expression| first_called(expression, givers);
    let of_place = |place: &Place| match place {
        Place::Field(object, ..) => first_called(object, givers),
        _ => None,
    };
    match without_site(expression) {
        Expression::Call(_, given) | Expression::New(_, _, given) if !given.is_empty() => {
            first(given.iter().find(|value| !is_quiet(value))?)
        }
        Expression::Field(value, ..)
        | Expression::SetField(value, ..)
        | Expression::Assign(_, value)
        | Expression::Unary(_, value)
        | Expression::Count(value)
        | Expression::Size(value)
        | Expression::IsNull(value)
        | Expression::Unwrap(value)
        | Expression::IntToText(value)
        | Expression::IntToFloat(value)
        | Expression::TextLength(value)
        | Expression::Then(value, _)
        | Expression::And(value, _)
        | Expression::Or(value, _)
        | Expression::Conditional(value, ..) => first(value),
        Expression::Binary(_, _, one, two) => first(if is_quiet(one) { two } else { one }),
        Expression::Index(value, at, _) | Expression::Lookup(value, at, ..) | Expression::Has(value, at, _) => {
            if is_quiet(at) {
                first(value)
            } else {
                None
            }
        }
        Expression::Put(place, key, ..) if is_quiet(key) => of_place(place),
        Expression::SetElement(place, at, _) if is_quiet(at) => of_place(place),
        Expression::Mutate(_, place, given, _) if given.iter().all(is_quiet) => of_place(place),
        value => called(value, givers),
    }
}

/// Reads the statics that code before saw to.
struct Read<'all> {
    givers: &'all [Option<ClassId>],
    ran: &'all [FunctionId],
}

impl Change for Read<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Some(function) = called(found, self.givers).filter(|function| self.ran.contains(function)) else {
            return false;
        };
        let Some(class) = self.givers[function.0] else {
            return false;
        };
        *found = Expression::Statics(class);

        true
    }
}
