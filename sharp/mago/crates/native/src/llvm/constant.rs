//! A `List`, `Map` or `Set` that the source writes whole, such as `["red": 1, "green": 2]`.
//!
//! Each run of the code gives an equal one, and a program tells two equal ones apart by nothing. So the first run makes
//! it, and each later one takes that. It is never freed, and code that changes it changes a copy, as it does where
//! another holder reads it.

use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::values::BasicValueEnum;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::layouts;
use super::lists;
use crate::mir::Element;
use crate::mir::Expression;

/// Whether the expression is a collection of which the source writes each key and each value.
pub(super) fn is_constant(expression: &Expression) -> bool {
    match expression {
        Expression::List(_, values) => values.iter().all(is_written),
        Expression::Table { entries, .. } => {
            let written = |(key, value): &(_, Option<_>)| is_written(key) && value.as_ref().is_none_or(is_written);

            !entries.is_empty() && entries.iter().all(written)
        }
        _ => false,
    }
}

/// Whether the expression is a `Map` or a `Set` of no entries.
pub(super) fn is_empty_table(expression: &Expression) -> bool {
    matches!(expression, Expression::Table { entries, .. } if entries.is_empty())
}

/// Whether the expression is a list of no elements. Adding to one makes a list of its own, so code that does so at once
/// starts with it too.
pub(super) fn is_empty_list(expression: &Expression) -> bool {
    matches!(expression, Expression::List(_, values) if values.is_empty())
}

fn is_written(value: &Expression) -> bool {
    match value {
        Expression::At(_, value) => is_written(value),
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Case(..) => true,
        Expression::List(..) | Expression::Table { .. } => is_constant(value) && !is_empty_list(value),
        _ => false,
    }
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The collection of [`is_constant`], which each thread makes once and holds for good.
    pub(super) fn constant(&mut self, expression: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        if let Expression::List(element, values) = expression
            && values.is_empty()
        {
            return Ok(self.empty_list(*element).into());
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        // Every table of no entries of a kind is one object.
        let name = match expression {
            Expression::Table { key, values, entries } if entries.is_empty() => format!("constant.{key:?}.{values:?}"),
            _ => String::from("constant"),
        };
        let held = self.module.get_global(&name).filter(|_| name != "constant");
        let kept = held.unwrap_or_else(|| {
            let kept = self.module.add_global(pointer, None, &name);
            kept.set_initializer(&pointer.const_null());
            kept.set_linkage(Linkage::Private);
            kept.set_thread_local(true);

            kept
        });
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

    /// The one list of no elements that the program holds of the kind.
    pub(super) fn empty_list(&self, element: Element) -> PointerValue<'context> {
        let (integer, half) = (self.context.i64_type(), self.context.i32_type());
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mut name = format!("empty.{}", lists::name_of(element));
        let mut table = self.literal;
        let mut parts: Vec<BasicValueEnum<'context>> = vec![
            // A place that holds no element, as an address that is no null.
            integer.const_int(8, false).const_to_pointer(pointer).into(),
            integer.const_zero().into(),
            half.const_zero().into(),
            half.const_zero().into(),
        ];
        if let Element::Flat(flat) = element {
            let (words, counted) = flat.words();
            name = format!("{name}.{words}.{counted}.{}", flat.leads());
            parts.extend([
                half.const_int(words as u64, false).into(),
                BasicValueEnum::from(half.const_int(counted.into(), false)),
            ]);
            if flat.leads() {
                let leading = || self.module.add_global(self.context.i8_type(), None, "sharp_leading_table");
                table = self.module.get_global("sharp_leading_table").unwrap_or_else(leading).as_pointer_value();
            }
        }
        if let Some(global) = self.module.get_global(&name) {
            return global.as_pointer_value();
        }
        parts.splice(0..0, [integer.const_int(layouts::HELD_FOR_GOOD, false).into(), table.into()]);
        let object = self.context.const_struct(&parts, false);
        // Each holder writes the count, so the object is no constant.
        let global = self.module.add_global(object.get_type(), None, &name);
        global.set_initializer(&object);
        global.set_linkage(Linkage::Private);

        global.as_pointer_value()
    }
}
