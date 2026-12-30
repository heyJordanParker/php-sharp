//! Runs a call of an `async` function that never waits as a call, where an `await` takes it at once. Most of a
//! program's `async` functions only wait where they reach the clock, the disk or the network, and one that reaches none
//! needs no memory for a call that stops midway.

use super::borrow::Node;
use super::borrow::each_in;
use super::borrow::without_site;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk;
use crate::walk::Change;

/// The program with a function that is not `async` after its own for each `async` one that never waits, which each
/// `await` of a call of one runs.
pub(super) fn with_ready(program: &Program) -> Program {
    let mut program = program.clone();
    let mut next = program.functions.len();
    let mut ready: Vec<Option<FunctionId>> = never_wait(&program.functions)
        .into_iter()
        .map(|never| {
            never.then(|| {
                next += 1;

                FunctionId(next - 1)
            })
        })
        .collect();
    let copies: Vec<Function> = program
        .functions
        .iter()
        .zip(&ready)
        .filter(|(_, ready)| ready.is_some())
        .map(|(function, _)| Function { asynchronous: false, ..function.clone() })
        .collect();
    program.functions.extend(copies);
    ready.resize(program.functions.len(), None);
    for function in &mut program.functions {
        walk::statements(&mut function.body, &mut Awaits(&ready));
    }

    program
}

/// The copy to run in place of each function, by the function's number.
struct Awaits<'program>(&'program [Option<FunctionId>]);

impl Change for Awaits<'_> {
    fn replaces(&mut self, found: &mut Expression) -> bool {
        let Expression::Await(awaited, _) = found else {
            return false;
        };
        let Some(call) = called(awaited) else {
            return false;
        };
        let Some(ready) = self.0[call.0] else {
            return false;
        };
        let mut call = std::mem::replace(&mut **awaited, Expression::Bool(false));
        walk::expression(&mut call, self);
        let mut inner = &mut call;
        while let Expression::At(_, value) = inner {
            inner = &mut **value;
        }
        if let Expression::Call(function, _) = inner {
            *function = ready;
        }
        *found = call;

        true
    }
}

/// The function whose call the expression is.
fn called(expression: &Expression) -> Option<FunctionId> {
    match without_site(expression) {
        Expression::Call(function, _) => Some(*function),
        _ => None,
    }
}

/// Whether each function is an `async` one that runs from its start to its end once it is awaited.
fn never_wait(functions: &[Function]) -> Vec<bool> {
    let mut never: Vec<bool> = functions.iter().map(|held| held.asynchronous && held.yields.is_none()).collect();
    loop {
        let waits: Vec<usize> =
            (0..functions.len()).filter(|&at| never[at] && waits(&functions[at], &never)).collect();
        if waits.is_empty() {
            return never;
        }
        for at in waits {
            never[at] = false;
        }
    }
}

/// Whether the function may wait, or does with an `Async` what a call can't.
fn waits(function: &Function, never: &[bool]) -> bool {
    let mut waits = false;
    each_in(&function.body, &mut |node| {
        waits |= match node {
            Node::Expression(Expression::Await(awaited, _)) => called(awaited).is_none_or(|called| !never[called.0]),
            Node::Expression(Expression::Wait(_) | Expression::Pause) => true,
            Node::Statement(Statement::Yield(_)) => true,
            _ => false,
        };
    });

    waits
}
