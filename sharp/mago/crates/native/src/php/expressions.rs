//! PHP's `empty` and `@`, and a `throw` that stands where a value does.

use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::Value;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    pub(super) fn empty(&mut self, body: &mut Body, value: &Expression<'_>) -> Result<Value, Unsupported> {
        let held = match self.quiet_read(body, value)? {
            Some(read) => read,
            None => self.value_of(body, value, Type::Mixed)?,
        };
        let truth = Box::new(mir::Expression::Cast(Type::Bool, Box::new(held)));

        Ok((mir::Expression::Unary(mir::Unary::Not, truth), Type::Bool))
    }

    /// The value `@` gives, with the warnings of working it out left unsaid.
    pub(super) fn silenced_value(&mut self, body: &mut Body, operand: &Expression<'_>) -> Result<Value, Unsupported> {
        let (value, kind) = self.value(body, operand)?;
        let class = self.class_of(body, &value);
        let made = body.temporary((kind, class));
        let ran = Self::silenced(body, mir::Statement::Set(made, value));

        Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(made)), Vec::new()), kind))
    }

    /// The statement between the two ends of `@`, the second of which also runs where the first throws.
    pub(super) fn silenced(body: &mut Body, statement: mir::Statement) -> Vec<mir::Statement> {
        let was = body.temporary((Type::Mixed, None));
        let start = mir::Expression::Runtime("sharp_silence", Type::Mixed, Vec::new());
        let end = mir::Expression::Runtime("sharp_unsilence", Type::Mixed, vec![mir::Expression::Local(was)]);
        let run = mir::Statement::Try {
            body: vec![statement],
            catches: Vec::new(),
            finally: vec![mir::Statement::Evaluate(end)],
        };

        vec![mir::Statement::Set(was, start), run]
    }

    pub(super) fn thrown(&mut self, body: &mut Body, exception: &Expression<'_>) -> Result<Value, Unsupported> {
        let mir::Statement::Throw(value) = self.throw(body, exception)? else {
            return self.refuse(exception, "A `throw` of this");
        };

        self.raises = true;

        Ok((mir::Expression::Throw(Box::new(value), Type::Mixed), Type::Mixed))
    }
}
