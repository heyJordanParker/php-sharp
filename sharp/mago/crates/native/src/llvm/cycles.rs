//! What the cycle collector reads of a class: the function that visits what an object holds.

use inkwell::AddressSpace;
use inkwell::IntPredicate;
use inkwell::builder::Builder;
use inkwell::module::Linkage;
use inkwell::types::StructType;
use inkwell::values::FunctionValue;
use inkwell::values::PointerValue;

use super::COUNTED_TAG;
use super::Counting;
use super::Failure;
use super::value_type;
use crate::mir::Type;

impl<'context> Counting<'context, '_> {
    /// The function that calls what it is given on each slot of the object that holds a counted object, as
    /// sharp/runtime's `Visit` is. The fields start at slot `first`.
    pub(super) fn visit(
        &self,
        name: &str,
        object: StructType<'context>,
        first: u32,
        fields: &[Type],
    ) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let nothing = self.context.void_type();
        let each = nothing.fn_type(&[pointer.into(), pointer.into()], false);
        let signature = nothing.fn_type(&[pointer.into(), pointer.into(), pointer.into()], false);
        let visit = self.module.add_function(&format!("visit.{name}"), signature, Some(Linkage::Internal));
        let builder = self.context.create_builder();
        builder.position_at_end(self.context.append_basic_block(visit, "entry"));
        let parameter = |index| {
            let parameter = visit.get_nth_param(index).ok_or(Failure::new("a visit takes three pointers"))?;

            Ok::<_, Failure>(parameter.into_pointer_value())
        };
        let (held, call, given) = (parameter(0)?, parameter(1)?, parameter(2)?);
        for (index, kind) in (first..).zip(fields.iter().copied()) {
            if kind == Type::Mixed {
                self.visit_any(&builder, visit, object, held, index, call, given)?;
            } else {
                for (slot, _) in self.references(&builder, object, held, index, kind)? {
                    builder.build_indirect_call(each, call, &[slot.into(), given.into()], "")?;
                }
            }
        }
        builder.build_return(None)?;

        Ok(visit.as_global_value().as_pointer_value())
    }

    /// The slot of each counted reference in the field, with its type: the field's own, or those of the fields it holds.
    pub(super) fn references(
        &self,
        builder: &Builder<'context>,
        object: StructType<'context>,
        held: PointerValue<'context>,
        index: u32,
        kind: Type,
    ) -> Result<Vec<(PointerValue<'context>, Type)>, Failure> {
        if !kind.is_counted() {
            return Ok(Vec::new());
        }
        let slot = builder.build_struct_gep(object, held, index, "")?;
        let Type::Struct(flat) = kind else {
            return Ok(vec![(slot, kind)]);
        };
        let outer = value_type(self.context, kind).into_struct_type();
        let fields = outer.get_field_type_at_index(0).ok_or(Failure::new("fields of no type"))?.into_struct_type();
        let mut found = Vec::new();
        for (index, kind) in (0..).zip(flat.fields) {
            found.extend(self.references(builder, fields, slot, index, *kind)?);
        }

        Ok(found)
    }

    /// Visits the object the value of any type in the field holds, if it holds one: past a `string`'s tag, the first
    /// of its two words is a counted object.
    #[allow(clippy::too_many_arguments)]
    fn visit_any(
        &self,
        builder: &Builder<'context>,
        visit: FunctionValue<'context>,
        object: StructType<'context>,
        held: PointerValue<'context>,
        index: u32,
        call: PointerValue<'context>,
        given: PointerValue<'context>,
    ) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let each = self.context.void_type().fn_type(&[pointer.into(), pointer.into()], false);
        let words = value_type(self.context, Type::Mixed).into_struct_type();
        let slot = builder.build_struct_gep(object, held, index, "")?;
        let tag = builder.build_struct_gep(words, slot, 1, "")?;
        let tag = builder.build_load(integer, tag, "")?.into_int_value();
        let string = integer.const_int(COUNTED_TAG, false);
        let counted = builder.build_int_compare(IntPredicate::UGT, tag, string, "")?;
        let visits = self.context.append_basic_block(visit, "visits");
        let next = self.context.append_basic_block(visit, "next");
        builder.build_conditional_branch(counted, visits, next)?;
        builder.position_at_end(visits);
        builder.build_indirect_call(each, call, &[slot.into(), given.into()], "")?;
        builder.build_unconditional_branch(next)?;
        builder.position_at_end(next);

        Ok(())
    }
}
