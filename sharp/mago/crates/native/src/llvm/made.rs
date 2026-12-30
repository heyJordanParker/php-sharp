//! The objects whose constructor only keeps what it takes. Such an object is written where it is made, so each value
//! the caller holds for the call becomes the field's, and none is counted for the call alone.

use inkwell::values::BasicValueEnum;

use super::Failure;
use super::Memory;
use super::Writer;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::Local;
use crate::mir::Statement;

/// A field a constructor writes, and what it writes there.
struct Kept<'body> {
    class: ClassId,
    field: usize,
    value: &'body Expression,
}

/// The fields the constructor writes, where it does nothing else, and keeps each value it takes in one field at most.
fn kept_by(constructor: &Function) -> Option<Vec<Kept<'_>>> {
    let mut kept: Vec<Kept<'_>> = Vec::new();
    for statement in &constructor.body {
        let value = match statement {
            Statement::Line(_) | Statement::Return(None) => continue,
            Statement::Evaluate(value) => value,
            _ => return None,
        };
        let Expression::SetField(object, class, field, value) = super::borrow::without_site(value) else {
            return None;
        };
        let taken = match value.as_ref() {
            Expression::Local(local) => (1..constructor.parameters).contains(&local.0),
            Expression::Int(_) | Expression::Bool(_) | Expression::Float(_) => true,
            _ => false,
        };
        let is_local = matches!(value.as_ref(), Expression::Local(_));
        let again = kept.iter().any(|one| one.field == *field || (is_local && one.value == value.as_ref()));
        if **object != Expression::Local(Local(0)) || !taken || again {
            return None;
        }
        kept.push(Kept { class: *class, field: *field, value });
    }

    Some(kept)
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The new object, or none where its constructor does more than keep what it takes.
    pub(super) fn made_here(
        &mut self,
        class: ClassId,
        constructor: usize,
        arguments: &'body [Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        // An object with a number takes it before the objects its arguments make take theirs.
        if self.declared[class.0].exception.is_some() || self.classes[class.0].numbered {
            return Ok(None);
        }
        let program = self.program;
        let Some(kept) = kept_by(&program[constructor]) else {
            return Ok(None);
        };
        let mark = self.kept.len();
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let object = self.allocate(class)?;
        let mut held = vec![false; values.len()];
        for Kept { class, field, value } in kept {
            let value = match value {
                Expression::Local(local) => {
                    held[local.0 - 1] = true;
                    values[local.0 - 1]
                }
                Expression::Int(value) => self.context.i64_type().const_int(value.cast_unsigned(), true).into(),
                Expression::Bool(value) => self.context.bool_type().const_int(u64::from(*value), false).into(),
                Expression::Float(value) => self.context.f64_type().const_float(*value).into(),
                _ => return Err(Failure::new("a constructor keeps a value of another kind")),
            };
            let slot = self.slot(object, class, field)?;
            self.tag_store(self.builder.build_store(slot, value)?, Memory::Field(self.families[class.0], field))?;
            self.flag_write(object, class, field)?;
        }
        for (value, held) in values.into_iter().zip(held) {
            if !held {
                self.release(value)?;
            }
        }

        Ok(Some(object.into()))
    }
}
