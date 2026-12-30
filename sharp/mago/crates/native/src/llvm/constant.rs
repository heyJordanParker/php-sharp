//! A `List`, `Map` or `Set` that the source writes whole, such as `["red": 1, "green": 2]`.
//!
//! Each run of the code gives an equal one, and a program tells two equal ones apart by nothing. So the first run makes
//! it, and each later one takes that. It is never freed, and code that changes it changes a copy, as it does where
//! another holder reads it.

use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::values::BasicValueEnum;

use super::Failure;
use super::Writer;
use super::layouts;
use crate::mir::Expression;

/// Whether the expression is a collection of which the source writes each key and each value.
pub(super) fn is_constant(expression: &Expression) -> bool {
    match expression {
        Expression::List(_, values) => !values.is_empty() && values.iter().all(is_written),
        Expression::Table { entries, .. } => {
            let written = |(key, value): &(_, Option<_>)| is_written(key) && value.as_ref().is_none_or(is_written);

            !entries.is_empty() && entries.iter().all(written)
        }
        _ => false,
    }
}

fn is_written(value: &Expression) -> bool {
    match value {
        Expression::At(_, value) => is_written(value),
        Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) | Expression::Text(_) => true,
        _ => false,
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The collection of [`is_constant`], which each thread makes once and holds for good.
    pub(super) fn constant(&mut self, expression: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let kept = self.module.add_global(pointer, None, "constant");
        kept.set_initializer(&pointer.const_null());
        kept.set_linkage(Linkage::Private);
        kept.set_thread_local(true);
        let kept = kept.as_pointer_value();
        let (makes, made) = (self.block("makes"), self.block("made"));
        let before = self.builder.build_load(pointer, kept, "")?;
        let none = self.builder.build_is_null(before.into_pointer_value(), "")?;
        let read = self.current()?;
        self.builder.build_conditional_branch(none, makes, made)?;
        self.builder.position_at_end(makes);
        let new = match expression {
            Expression::List(element, values) => self.list(*element, values, false)?,
            Expression::Table { key, values, entries } => self.table(*key, *values, entries)?,
            _ => return Err(Failure::new("a constant is a collection")),
        };
        // The count of an object is its first word.
        let good = self.context.i64_type().const_int(layouts::HELD_FOR_GOOD, false);
        self.builder.build_store(new.into_pointer_value(), good)?;
        self.builder.build_store(kept, new)?;
        let written = self.current()?;
        self.builder.build_unconditional_branch(made)?;
        self.builder.position_at_end(made);
        let constant = self.builder.build_phi(pointer, "")?;
        constant.add_incoming(&[(&before, read), (&new, written)]);

        Ok(constant.as_basic_value())
    }
}
