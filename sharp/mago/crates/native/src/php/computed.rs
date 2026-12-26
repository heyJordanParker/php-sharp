//! A class a text names by an expression, which the program finds while it runs.

use mago_syntax::cst::ClassConstantAccess;
use mago_syntax::cst::ClassLikeConstantSelector;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use crate::front::Unsupported;

/// Whether the access is `::class` of a value, as `$error::class`.
pub(super) fn asks_class_of_value(access: &ClassConstantAccess<'_>) -> bool {
    let value = !matches!(
        access.class,
        Expression::Identifier(_) | Expression::Self_(_) | Expression::Static(_) | Expression::Parent(_)
    );

    value
        && matches!(&access.constant, ClassLikeConstantSelector::Identifier(name)
        if name.value.eq_ignore_ascii_case(b"class"))
}

impl Front<'_> {
    pub(super) fn class_of_value(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        value: &Expression<'_>,
    ) -> Result<Value, Unsupported> {
        // A package's compiled code calls the function by its row, and a script by its name.
        if !self.script {
            return self.library_call(body, expression, b"get_class", &[value]);
        }
        let line = self.line_of(expression).to_string();
        let site = [b"get_class".as_slice(), self.file.as_bytes(), line.as_bytes()];

        self.named_call(body, "sharp_call_function", &site, &[value])
    }
}
