//! A module's program runs on one thread, so nothing but a paused call can stand in a `synchronized` object another call
//! enters. Where no `synchronized` method of the program is `async`, none pauses in one, and the program's methods enter
//! and leave no object at all.

use crate::mir::Expression;
use crate::mir::Program;
use crate::mir::Statement;
use crate::walk::Node;
use crate::walk::each_in;

pub(crate) fn enter(program: &mut Program) {
    let mut pauses = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            pauses |= matches!(node, Node::Expression(Expression::Runtime("sharp_synchronized_try", ..)));
        });
    }
    if pauses {
        return;
    }
    for function in &mut program.functions {
        let asks = |statement: &Statement| {
            matches!(statement, Statement::Set(_, Expression::Runtime("sharp_synchronized_lock", ..)))
        };
        // The method asks to enter, throws where it can't, and then runs, and leaves however it ends.
        let Some(at) = function.body.iter().position(asks) else {
            continue;
        };
        if let Some(Statement::Try { body, .. }) = function.body.get_mut(at + 2) {
            let body = std::mem::take(body);
            function.body.splice(at..at + 3, body);
        }
    }
}
