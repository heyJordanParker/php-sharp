//! The calls of `Internal` that reach sharp/runtime's programs, which the native `SystemProcess` and `ChildProcess`
//! make.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Element;
use crate::mir::Type;

impl Front<'_, '_> {
    /// What a call of one of the natives of processes gives, or none for any other native.
    pub(super) fn process_native(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        const INT: &[Type] = &[Type::Int];
        const CHILD: &[Type] = &[Type::Mixed];
        const TEXTS: Type = Type::List(Element::Counted);
        const RUN: &[Type] = &[Type::Text, TEXTS, Type::Int, Type::Int, Type::Text, TEXTS];
        const START: &[Type] = &[Type::Text, TEXTS, Type::Int, Type::Text, TEXTS];
        const TERMINAL: &[Type] = &[Type::Text, TEXTS, Type::Text, Type::Text, TEXTS];
        const EXEC: &[Type] = &[Type::Text, TEXTS, Type::Text, TEXTS];
        let (symbol, gives, parameters): (_, _, &[Type]) = match name {
            b"processRun" => ("sharp_process_run", Type::Int, RUN),
            b"processRunAwait" => ("sharp_process_run_over", Type::Bool, INT),
            b"processRunStatus" => ("sharp_process_run_status", Type::Int, INT),
            b"processRunCode" => ("sharp_process_run_code", Type::Int, INT),
            b"processRunOutput" => ("sharp_process_run_output", Type::Text, INT),
            b"processRunErrors" => ("sharp_process_run_errors", Type::Text, INT),
            b"processRunForget" => ("sharp_process_run_forget", Type::Bool, INT),
            b"processExec" => ("sharp_process_exec", Type::Bool, EXEC),
            b"processId" => ("sharp_process_id", Type::Int, &[]),
            b"processExit" => ("sharp_process_exit", Type::Bool, INT),
            b"processSignalCatch" => ("sharp_process_signal_catch", Type::Bool, INT),
            b"processSignalAwait" => ("sharp_process_signal_arrived", Type::Bool, INT),
            b"childStart" => ("sharp_child_start", Type::Mixed, START),
            b"terminalStart" => ("sharp_terminal_start", Type::Mixed, TERMINAL),
            b"terminalAttach" => ("sharp_terminal_attach", Type::Mixed, &[Type::Text]),
            b"childDeadline" => ("sharp_wait_until", Type::Int, INT),
            b"childReady" => ("sharp_child_ready", Type::Bool, &[Type::Mixed, Type::Int, Type::Int]),
            b"childResize" => ("sharp_child_resize", Type::Text, &[Type::Mixed, Type::Int, Type::Int]),
            b"childSignal" => ("sharp_child_signal", Type::Text, &[Type::Mixed, Type::Int]),
            b"childQueue" => ("sharp_child_queue", Type::Int, &[Type::Mixed, Type::Text]),
            b"childWritten" => ("sharp_child_written", Type::Text, &[Type::Mixed, Type::Int]),
            b"childCloseInput" => ("sharp_child_close_input", Type::Text, CHILD),
            b"childReadLine" => ("sharp_child_read_line", Type::Text, CHILD),
            b"childReadChunk" => ("sharp_child_read_chunk", Type::Text, CHILD),
            b"childReadOutput" => ("sharp_child_read_output", Type::Text, CHILD),
            b"childReadErrors" => ("sharp_child_read_errors", Type::Text, CHILD),
            b"childWait" => ("sharp_child_wait", Type::Mixed, CHILD),
            b"childKill" => ("sharp_child_kill", Type::Bool, CHILD),
            _ => return Ok(None),
        };
        if taken.len() != parameters.len() {
            return self.refuse(expression, "A call of a process with other arguments");
        }
        let mut values = Vec::with_capacity(taken.len());
        for (value, kind) in taken.iter().zip(parameters) {
            values.push(self.expression_as(body, value, Some(*kind))?);
        }
        if name == b"childReady" {
            return Ok(Some(paused_until(mir::Expression::Runtime(symbol, gives, values), Vec::new())));
        }
        if !matches!(name, b"processRunAwait" | b"processSignalAwait") {
            return Ok(Some(mir::Expression::Runtime(symbol, gives, values)));
        }
        let held = body.temporary(Type::Int);
        let Some(waited) = values.pop() else {
            return self.refuse(expression, "A call of a process with other arguments");
        };
        let over = mir::Expression::Runtime(symbol, gives, vec![mir::Expression::Local(held)]);

        Ok(Some(paused_until(over, vec![mir::Statement::Set(held, waited)])))
    }
}

/// Runs `first`, then pauses the call until `over` says its wait is over, and gives `true`.
pub(super) fn paused_until(over: mir::Expression, mut first: Vec<mir::Statement>) -> mir::Expression {
    first.push(mir::Statement::Loop {
        condition: mir::Expression::Unary(mir::Unary::Not, Box::new(over)),
        body: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
        step: Vec::new(),
        test_first: true,
    });

    mir::Expression::Around(first, Box::new(mir::Expression::Bool(true)), Vec::new())
}
