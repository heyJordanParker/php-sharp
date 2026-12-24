//! `Any`, a value of any type: what holds one as it is, and what goes in as one.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Unsupported;
use crate::mir;
use crate::mir::Type;

impl<'program> Front<'program, '_> {
    /// `expression` as a value of any type.
    pub(super) fn boxed(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'program>,
    ) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, expression)?;
        let written = self.expression(body, expression)?;
        match kind {
            Type::Mixed => Ok(written),
            Type::Int | Type::Float | Type::Bool | Type::Text | Type::Object => {
                Ok(mir::Expression::Boxed(kind, Box::new(written)))
            }
            _ => self.refuse(expression, "A value of this type as an `Any`"),
        }
    }
}
