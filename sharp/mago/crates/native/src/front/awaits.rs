//! Writes `await`, spec section 34.

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use crate::mir;

impl Front<'_, '_> {
    /// `await operand`, the expression, which runs the `Async` the operand gives.
    pub(super) fn awaited(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        operand: &Expression<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let found = self.concrete(self.checked.types().expression_type(operand), body.arguments);
        let Some(Concrete::Async(gives)) = found else {
            return self.refuse(expression, "An `await` of other than an `Async`");
        };
        let gives = gives.as_deref().map(Concrete::kind);
        let awaited = self.at(expression, mir::Expression::Await(Box::new(self.expression(body, operand)?), gives));

        Ok(match gives {
            Some(kind) => self.narrowed(body, expression, kind, awaited),
            // A generic method reads what a call of a `void` method gives as null.
            None if self.concrete(self.checked.types().expression_type(expression), body.arguments)
                == Some(Concrete::Void) =>
            {
                let none = Box::new(mir::Expression::Null(mir::Type::Mixed));

                mir::Expression::Around(vec![mir::Statement::Evaluate(awaited)], none, Vec::new())
            }
            None => awaited,
        })
    }
}
