//! `clone`, which copies the object and then runs the copy's `__clone`.

use mago_syntax::cst::Clone;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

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

    /// A copy of the object, on which the class's `__clone` then runs.
    pub(super) fn copied(&mut self, body: &mut Body, object: &Expression<'_>) -> Result<Value, Unsupported> {
        let (value, _) = self.value(body, object)?;
        let Some(class) = self.class_of(body, &value) else {
            return self.refuse(object, "A `clone` of a value of no known class");
        };
        let extended = (0..self.classes.len())
            .any(|below| below != class && !self.is_interface(below) && self.closure(below).contains(&class));
        if extended || self.is_interface(class) || self.thrown_class(class) {
            return self.refuse(object, "A `clone` of an object whose class is picked while the program runs");
        }
        let copy = mir::Expression::Copy(self.use_class(class)?, Box::new(value));
        let Some((held, _)) = self.method_of(class, b"__clone") else {
            return Ok((copy, Type::Object));
        };
        let made = body.temporary((Type::Object, Some(class)));
        let call = mir::Expression::Call(self.function_of(held, b"__clone"), vec![mir::Expression::Local(made)]);
        let ran = vec![mir::Statement::Set(made, copy), mir::Statement::Evaluate(call)];
        self.raises = true;

        Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(made)), Vec::new()), Type::Object))
    }
}
