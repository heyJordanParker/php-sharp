//! `clone` in a text, which copies the object and then runs the copy's `__clone`.

use mago_syntax::cst::Clone;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use crate::front::Unsupported;
use crate::mir;

impl Front<'_> {
    pub(super) fn cloned(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        clone: &Clone<'_>,
    ) -> Result<mir::Expression, Unsupported> {
        let line = self.line_of(expression).to_string();

        Ok(self.named_call(body, "sharp_clone", &[self.file.as_bytes(), line.as_bytes()], &[clone.object])?.0)
    }
}
