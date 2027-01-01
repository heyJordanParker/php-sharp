//! A `List`, `Map` or `Set` that the source writes whole, such as `["red": 1, "green": 2]`.
//!
//! Each run of the code gives an equal one, and a program tells two equal ones apart by nothing. So a list stands in the
//! executable, and the first run makes a table, which each later one takes. Neither is ever freed, and code that changes
//! it changes a copy, as it does where another holder reads it.
//!
//! Each holder writes the count of a list, which threads would wait for each other to do. So where several run the code,
//! each makes a list of its own.

use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::values::BasicValueEnum;
use inkwell::values::PointerValue;

use super::Failure;
use super::Writer;
use super::layouts;
use super::lists;
use super::small;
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

/// Whether the expression is a list of no elements. Adding to one makes a list of its own, so code that does so at once
/// starts with it too.
pub(super) fn is_empty_list(expression: &Expression) -> bool {
    matches!(expression, Expression::List(_, values) if values.is_empty())
}

fn bare(mut value: &Expression) -> &Expression {
    while let Expression::At(_, inner) | Expression::Small(_, inner) = value {
        value = inner;
    }

    value
}

fn is_written(value: &Expression) -> bool {
    match bare(value) {
        Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) | Expression::Text(_) => true,
        value => is_constant(value),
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
        if let Expression::List(element, values) = expression
            && !self.shared
            && !self.served
            && let Some(list) = self.fixed_list(*element, values)?
        {
            return Ok(list.into());
        }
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

    /// The list of the values as a part of the executable, or none where its elements are no plain numbers or references.
    fn fixed_list(
        &mut self,
        element: Element,
        values: &'body [Expression],
    ) -> Result<Option<PointerValue<'context>>, Failure> {
        let count = u32::try_from(values.len()).map_err(|_| Failure::new("a list has too many elements"))?;
        let kind = match element {
            Element::Word => self.context.i64_type(),
            Element::Byte => self.context.i8_type(),
            Element::Small(width) => small(self.context, width),
            Element::Counted => return self.fixed_references(values),
            Element::Mixed | Element::Maybe | Element::Flat(_) => return Ok(None),
        };
        let mut numbers = Vec::with_capacity(values.len());
        for value in values {
            let number = match bare(value) {
                Expression::Int(value) => value.cast_unsigned(),
                Expression::Float(value) => value.to_bits(),
                Expression::Bool(value) => u64::from(*value),
                _ => return Ok(None),
            };
            numbers.push(kind.const_int(number, true));
        }

        Ok(Some(self.fixed(kind.const_array(&numbers).into(), count)))
    }

    /// [`Self::fixed_list`] of texts or of such lists.
    fn fixed_references(&mut self, values: &'body [Expression]) -> Result<Option<PointerValue<'context>>, Failure> {
        let mut held = Vec::with_capacity(values.len());
        for value in values {
            held.push(match bare(value) {
                Expression::Text(text) => self.literal(text),
                Expression::List(element, values) if values.is_empty() => self.empty_list(*element),
                Expression::List(element, values) => match self.fixed_list(*element, values)? {
                    Some(list) => list,
                    None => return Ok(None),
                },
                _ => return Ok(None),
            });
        }
        let count = u32::try_from(values.len()).map_err(|_| Failure::new("a list has too many elements"))?;
        let held = self.context.ptr_type(AddressSpace::default()).const_array(&held);

        Ok(Some(self.fixed(held.into(), count)))
    }

    /// The list that holds the array of `count` elements.
    fn fixed(&self, elements: BasicValueEnum<'context>, count: u32) -> PointerValue<'context> {
        let (integer, half) = (self.context.i64_type(), self.context.i32_type());
        let array = self.module.add_global(elements.get_type(), None, "elements");
        array.set_initializer(&elements);
        array.set_linkage(Linkage::Private);
        array.set_constant(true);
        array.set_alignment(8);
        let object = self.context.const_struct(
            &[
                integer.const_int(layouts::HELD_FOR_GOOD, false).into(),
                self.literal.into(),
                array.as_pointer_value().into(),
                integer.const_int(count.into(), false).into(),
                half.const_int(count.into(), false).into(),
                half.const_zero().into(),
            ],
            false,
        );
        // Each holder writes the count, so the object is no constant.
        let global = self.module.add_global(object.get_type(), None, "constant");
        global.set_initializer(&object);
        global.set_linkage(Linkage::Private);

        global.as_pointer_value()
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
