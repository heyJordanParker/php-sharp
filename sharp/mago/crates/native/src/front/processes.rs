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
        const RUN: &[Type] = &[Type::Text, Type::List(Element::Counted), Type::Int];
        const START: &[Type] = &[Type::Text, Type::List(Element::Counted)];
        let (symbol, gives, parameters): (_, _, &[Type]) = match name {
            b"processRun" => ("sharp_process_run", Type::Int, RUN),
            b"processRunAwait" => ("sharp_process_run_over", Type::Bool, INT),
            b"processRunStatus" => ("sharp_process_run_status", Type::Int, INT),
            b"processRunCode" => ("sharp_process_run_code", Type::Int, INT),
            b"processRunOutput" => ("sharp_process_run_output", Type::Text, INT),
            b"processRunErrors" => ("sharp_process_run_errors", Type::Text, INT),
            b"processRunForget" => ("sharp_process_run_forget", Type::Bool, INT),
            b"processId" => ("sharp_process_id", Type::Int, &[]),
            b"processExit" => ("sharp_process_exit", Type::Bool, INT),
            b"processSignalCatch" => ("sharp_process_signal_catch", Type::Bool, INT),
            b"processSignalAwait" => ("sharp_process_signal_arrived", Type::Bool, INT),
            b"childStart" => ("sharp_child_start", Type::Int, START),
            b"childWrite" => ("sharp_child_write", Type::Int, &[Type::Int, Type::Text]),
            b"childCloseInput" => ("sharp_child_close_input", Type::Bool, INT),
            b"childReadLine" => ("sharp_child_read_line", Type::Text, INT),
            b"childReadOutput" => ("sharp_child_read_output", Type::Text, INT),
            b"childReadErrors" => ("sharp_child_read_errors", Type::Text, INT),
            b"childWait" => ("sharp_child_wait", Type::Int, &[Type::Int, Type::Int]),
            b"childKill" => ("sharp_child_kill", Type::Bool, INT),
            b"childDrop" => ("sharp_child_drop", Type::Bool, INT),
            _ => return Ok(None),
        };
        if taken.len() != parameters.len() {
            return self.refuse(expression, "A call of a process with other arguments");
        }
        let mut values = Vec::with_capacity(taken.len());
        for (value, kind) in taken.iter().zip(parameters) {
            values.push(self.expression_as(body, value, Some(*kind))?);
        }
        if !matches!(name, b"processRunAwait" | b"processSignalAwait") {
            return Ok(Some(mir::Expression::Runtime(symbol, gives, values)));
        }
        let held = body.temporary(Type::Int);
        let Some(waited) = values.pop() else {
            return self.refuse(expression, "A call of a process with other arguments");
        };
        let over = mir::Expression::Runtime(symbol, gives, vec![mir::Expression::Local(held)]);
        let turns = mir::Statement::Loop {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(over)),
            body: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
            step: Vec::new(),
            test_first: true,
        };

        Ok(Some(mir::Expression::Around(
            vec![mir::Statement::Set(held, waited), turns],
            Box::new(mir::Expression::Bool(true)),
            Vec::new(),
        )))
    }
}
