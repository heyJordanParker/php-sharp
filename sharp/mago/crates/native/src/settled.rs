//! Calls an `async` method that never waits as any other method.
//!
//! A call of an `async` method makes an `Async`, which holds the stopped call until an `await` runs it. Where the method
//! waits for nothing, and the `await` stands at the call, the `Async` holds nothing anybody can see: the call runs from
//! its start to its end either way. So the call goes to a copy of the method that is not `async`.

use crate::mir::Class;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Place;
use crate::mir::Program;
use crate::walk::Child;
use crate::walk::Node;
use crate::walk::children;
use crate::walk::each_in;
use crate::walk::parts;

/// Has each `await` of a call that waits for nothing call the method itself.
pub(crate) fn settle(program: &mut Program) {
    let only = only_methods(&program.classes);
    let mut settled: Vec<bool> =
        program.functions.iter().map(|function| function.asynchronous && function.yields.is_none()).collect();
    loop {
        let waits: Vec<usize> =
            (0..settled.len()).filter(|&at| settled[at] && waits(&program.functions[at], &settled, &only)).collect();
        if waits.is_empty() {
            break;
        }
        for at in waits {
            settled[at] = false;
        }
    }
    if !settled.contains(&true) {
        return;
    }
    let mut copies = vec![None; settled.len()];
    for at in 0..settled.len() {
        if settled[at] {
            copies[at] = Some(FunctionId(program.functions.len()));
            program.functions.push(Function { asynchronous: false, ..program.functions[at].clone() });
        }
    }
    let calls = Calls { copies, only };
    for function in &mut program.functions {
        for statement in &mut function.body {
            parts(statement, &mut |child| calls.child(child));
        }
    }
}

/// The method each slot of an interface runs, where it is the same one for every class.
fn only_methods(classes: &[Class]) -> Vec<Option<FunctionId>> {
    let width = classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();

    (0..width)
        .map(|slot| {
            let mut methods = classes.iter().filter_map(|class| class.methods.get(slot).copied().flatten());
            let first = methods.next()?;

            methods.all(|method| method == first).then_some(first)
        })
        .collect()
}

/// Whether the method waits, or awaits what may.
fn waits(function: &Function, settled: &[bool], only: &[Option<FunctionId>]) -> bool {
    let mut waits = false;
    each_in(&function.body, &mut |node| {
        let Node::Expression(expression) = node else {
            return;
        };
        waits |= match expression {
            Expression::Await(operand, _) => called(operand, only).is_none_or(|method| !settled[method.0]),
            Expression::Wait(_)
            | Expression::Pause
            | Expression::Begin(_)
            | Expression::Poll(_)
            | Expression::Failed(_)
            | Expression::Taken(..)
            | Expression::Cancel(_) => true,
            _ => false,
        };
    });

    waits
}

/// The method the awaited expression calls.
fn called(operand: &Expression, only: &[Option<FunctionId>]) -> Option<FunctionId> {
    match operand {
        Expression::At(_, operand) => called(operand, only),
        Expression::Call(method, _) => Some(*method),
        // The first slot is each function value's own.
        Expression::Invoke(slot @ 1.., ..) => only.get(*slot).copied().flatten(),
        _ => None,
    }
}

struct Calls {
    copies: Vec<Option<FunctionId>>,
    only: Vec<Option<FunctionId>>,
}

impl Calls {
    fn child(&self, child: Child<'_>) {
        match child {
            Child::Expression(expression) => {
                children(expression, &mut |child| self.child(child));
                self.expression(expression);
            }
            Child::Statement(statement) => parts(statement, &mut |child| self.child(child)),
            Child::Statements(statements) => {
                for statement in statements {
                    parts(statement, &mut |child| self.child(child));
                }
            }
            Child::Place(Place::Field(object, ..)) => self.child(Child::Expression(object)),
            Child::Place(Place::Element(outer, index)) => {
                self.child(Child::Place(outer));
                self.child(Child::Expression(index));
            }
            Child::Place(Place::Local(_)) => {}
        }
    }

    fn expression(&self, expression: &mut Expression) {
        let Expression::Await(operand, _) = expression else {
            return;
        };
        let Some(copy) = called(operand, &self.only).and_then(|method| self.copies[method.0]) else {
            return;
        };
        let mut call = std::mem::replace(&mut **operand, Expression::Pause);
        let mut inner = &mut call;
        while let Expression::At(_, held) = inner {
            inner = held;
        }
        if let Expression::Call(_, arguments) | Expression::Invoke(_, _, arguments) = inner {
            *inner = Expression::Call(copy, std::mem::take(arguments));
        }
        *expression = call;
    }
}
