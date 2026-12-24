//! What the cycle collector reads of a class: the function that visits what an object holds.

use inkwell::AddressSpace;
use inkwell::module::Linkage;
use inkwell::types::StructType;
use inkwell::values::PointerValue;

use super::Counting;
use super::Failure;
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
            // A value of any type is two words, not a slot of an object, so a cycle through one stays in memory.
            if kind.is_counted() && kind != Type::Mixed {
                let slot = builder.build_struct_gep(object, held, index, "")?;
                builder.build_indirect_call(each, call, &[slot.into(), given.into()], "")?;
            }
        }
        builder.build_return(None)?;

        Ok(visit.as_global_value().as_pointer_value())
    }
}
