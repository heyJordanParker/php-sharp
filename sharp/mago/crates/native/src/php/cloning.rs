//! `clone`, which copies the object and then runs the copy's `__clone`.

use mago_syntax::cst::Clone;
use mago_syntax::cst::Expression;

use super::BUILT_IN;
use super::Body;
use super::Front;
use super::Value;
use super::boxed;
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

    /// A copy of the object, on which the class's `__clone` then runs. Where other classes extend the object's, or it is
    /// an interface, the copy is of the class the object has when the program runs.
    pub(super) fn copied(&mut self, body: &mut Body, object: &Expression<'_>) -> Result<Value, Unsupported> {
        let (value, kind) = self.value(body, object)?;
        let Some(class) = self.class_of(body, &value) else {
            // A built-in class written in PHP copies the date or the interval it holds, which the runtime does.
            if self.classes[self.class].file == BUILT_IN {
                let held = vec![boxed(kind, value)];

                return Ok((mir::Expression::Runtime("sharp_date_copy", Type::Mixed, held), Type::Mixed));
            }
            return self.refuse(object, "A `clone` of a value of no known class");
        };
        let mut classes: Vec<usize> = (0..self.classes.len())
            .filter(|&below| !self.is_interface(below) && self.closure(below).contains(&class))
            .filter(|&below| !self.is_abstract(below))
            .collect();
        // A class is asked about before the one it extends, whose instance it also is.
        classes.sort_by_key(|&below| std::cmp::Reverse(self.closure(below).len()));
        if classes.iter().any(|&below| self.thrown_class(below)) {
            return self.refuse(object, "A `clone` of a `Throwable`");
        }
        let Some(last) = classes.pop() else {
            return self.refuse(object, "A `clone` of an object of no class that can be made");
        };
        let held = body.temporary((Type::Object, Some(class)));
        let made = body.temporary((Type::Object, Some(class)));
        let mut ran = self.copy_of(body, last, held, made)?;
        for below in classes.into_iter().rev() {
            let name = mir::Expression::Text(self.classes[below].full.to_vec());
            let condition = mir::Expression::InstanceOf(
                Box::new(boxed(Type::Object, mir::Expression::Local(held))),
                Box::new(boxed(Type::Text, name)),
            );
            let then = self.copy_of(body, below, held, made)?;
            ran = vec![mir::Statement::If { condition, then, otherwise: ran }];
        }
        ran.insert(0, mir::Statement::Set(held, value));

        Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(made)), Vec::new()), Type::Object))
    }

    /// Makes `made` a copy of `held`, an object of the class.
    fn copy_of(
        &mut self,
        body: &mut Body,
        class: usize,
        held: mir::Local,
        made: mir::Local,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let copy = mir::Expression::Copy(self.use_class(class)?, Box::new(mir::Expression::Local(held)));
        let Some((declared, _)) = self.method_of(class, b"__clone") else {
            return Ok(vec![mir::Statement::Set(made, copy)]);
        };
        let own = body.temporary((Type::Object, Some(class)));
        let call = mir::Expression::Call(self.function_of(declared, b"__clone"), vec![mir::Expression::Local(own)]);
        self.raises = true;

        Ok(vec![
            mir::Statement::Set(own, copy),
            mir::Statement::Evaluate(call),
            mir::Statement::Set(made, mir::Expression::Local(own)),
        ])
    }
}
