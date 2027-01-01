//! The calls of `Internal` that reach sharp/runtime's HTTP client, which `SystemHttp` makes.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_, '_> {
    /// What a call of one of the HTTP client's natives gives, or none for any other native.
    pub(super) fn http_native(
        &self,
        body: &mut Body<'_>,
        name: &[u8],
        taken: &[&Expression<'_>],
    ) -> Result<Option<mir::Expression>, Unsupported> {
        Ok(Some(match (name, taken) {
            (b"http", [request]) => self.http_step(body, request)?,
            (b"httpClosing", [request]) => {
                let request = self.expression_as(body, request, Some(Type::Text))?;

                mir::Expression::Runtime("sharp_http_closing", Type::Mixed, vec![request])
            }
            _ => return Ok(None),
        }))
    }

    /// Runs the step `request` names, and pauses until it has its answer, which this gives. The step ends where it
    /// stands when the code that waits for it does.
    pub(super) fn http_step(
        &self,
        body: &mut Body<'_>,
        request: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let request = self.expression_as(body, request, Some(Type::Text))?;
        let step = body.temporary(Type::Mixed);
        let asked = |native, gives| mir::Expression::Runtime(native, gives, vec![mir::Expression::Local(step)]);
        let waits = mir::Statement::Loop {
            condition: mir::Expression::Unary(mir::Unary::Not, Box::new(asked("sharp_http_over", Type::Bool))),
            body: vec![mir::Statement::Evaluate(mir::Expression::Pause)],
            step: Vec::new(),
            test_first: true,
        };
        let start = mir::Expression::Runtime("sharp_http_start", Type::Mixed, vec![request]);

        Ok(mir::Expression::Around(
            vec![mir::Statement::Set(step, start), waits],
            Box::new(asked("sharp_http_answer", Type::Text)),
            Vec::new(),
        ))
    }
}
