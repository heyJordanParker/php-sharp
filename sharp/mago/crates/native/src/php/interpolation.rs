//! A string with variables inside it, in double quotes, a heredoc or a nowdoc: its parts joined.

use mago_syntax::cst::CompositeString;
use mago_syntax::cst::Expression;
use mago_syntax::cst::StringPart;

use super::Body;
use super::Front;
use super::Value;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    pub(super) fn interpolated(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        string: &CompositeString<'_>,
    ) -> Result<Value, Unsupported> {
        let parts = match string {
            CompositeString::Interpolated(string) => &string.parts,
            CompositeString::Document(string) => &string.parts,
            CompositeString::ShellExecute(_) => return self.refuse(expression, "The shell operator"),
        };
        // The parser has dropped a heredoc's indentation, and the newline before its closing line.
        let mut joined = Vec::new();
        for part in parts.iter() {
            let value = match part {
                StringPart::Literal(literal) => {
                    let Some(value) = literal.value else {
                        return self.refuse(expression, "A string with no value");
                    };
                    joined.push(mir::Expression::Text(value.to_vec()));
                    continue;
                }
                StringPart::Expression(value) => value,
                StringPart::BracedExpression(braced) => braced.expression,
            };
            joined.push(self.text_of(body, value)?);
        }

        Ok((mir::Expression::Join(joined), Type::Text))
    }
}
