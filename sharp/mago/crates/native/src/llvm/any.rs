//! Reading a value of any type: the tests of what it is, and the value as that type.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;

use super::COUNTED_TAG;
use super::Failure;
use super::Writer;
use crate::mir::ClassId;
use crate::mir::Expression;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Whether the value of any type is of the type, which releases the value.
    pub(super) fn is_kind(&mut self, kind: Type, value: &'body Expression) -> Result<IntValue<'context>, Failure> {
        let tag = match kind {
            Type::Bool => 1,
            Type::Int => 2,
            Type::Float => 3,
            Type::Text => COUNTED_TAG,
            _ => return Err(Failure::new("a value of any type has no test for this type")),
        };
        let value = self.value(value)?;
        let [_, found] = self.words(value)?;
        let tag = found.get_type().const_int(tag, false);
        let same = self.builder.build_int_compare(IntPredicate::EQ, found, tag, "")?;
        self.release(value)?;

        Ok(same)
    }

    /// Whether the value of any type is an object whose table is one of the classes', which releases the value.
    pub(super) fn is_of(
        &mut self,
        classes: &[ClassId],
        value: &'body Expression,
    ) -> Result<IntValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let value = self.value(value)?;
        let [word, found] = self.words(value)?;
        let tag = found.get_type().const_int(COUNTED_TAG + 2, false);
        let object = self.builder.build_int_compare(IntPredicate::EQ, found, tag, "")?;
        let before = self.builder.get_insert_block().ok_or(Failure::new("no block to write"))?;
        let (reads, done) = (self.block("reads"), self.block("tested"));
        self.builder.build_conditional_branch(object, reads, done)?;

        self.builder.position_at_end(reads);
        let object = self.builder.build_int_to_ptr(word, pointer, "")?;
        let mut one = self.context.bool_type().const_zero();
        for class in classes {
            let layout = &self.classes[class.0];
            let (header, table) = (layout.object, layout.table);
            let slot = self.builder.build_struct_gep(header, object, 1, "")?;
            let held = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
            let held = self.builder.build_ptr_to_int(held, self.context.i64_type(), "")?;
            let table = self.builder.build_ptr_to_int(table, self.context.i64_type(), "")?;
            let same = self.builder.build_int_compare(IntPredicate::EQ, held, table, "")?;
            one = self.builder.build_or(one, same, "")?;
        }
        self.builder.build_unconditional_branch(done)?;

        self.builder.position_at_end(done);
        let result = self.builder.build_phi(self.context.bool_type(), "")?;
        result.add_incoming(&[(&self.context.bool_type().const_zero(), before), (&one, reads)]);
        self.release(value)?;

        Ok(result.as_basic_value().into_int_value())
    }

    /// The value of any type as the type it is, which takes its holder.
    pub(super) fn unboxed(
        &mut self,
        kind: Type,
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;
        let [word, _] = self.words(value)?;
        let pointer = self.context.ptr_type(AddressSpace::default());

        Ok(match kind {
            Type::Bool => self.builder.build_int_truncate(word, self.context.bool_type(), "")?.into(),
            Type::Int => word.into(),
            Type::Float => self.builder.build_bit_cast(word, self.context.f64_type(), "")?,
            Type::Text | Type::Object => self.builder.build_int_to_ptr(word, pointer, "")?.into(),
            _ => return Err(Failure::new("a value of any type is not read as this type")),
        })
    }
}
