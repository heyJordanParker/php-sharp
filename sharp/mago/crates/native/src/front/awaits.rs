//! Writes `await`, spec section 34.

use mago_syntax::cst::Expression;

use super::Body;
use super::Concrete;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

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
            // A type parameter that was given `void` has a value, which is null.
            None if !self.checked.types().expression_type(expression).is_void() => {
                mir::Expression::Then(Box::new(awaited), Box::new(mir::Expression::Null(Type::Mixed)))
            }
            None => awaited,
        })
    }
}
