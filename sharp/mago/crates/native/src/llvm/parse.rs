//! `parse` of a collection, which sharp/runtime reads.

use inkwell::AddressSpace;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;

use super::Failure;
use super::Writer;
use super::value_type;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// Calls `sharp_parse`, and sets `read` and `problems` to what it wrote, null for what it didn't.
    pub(super) fn parsed(
        &mut self,
        shape: &[u8],
        value: &'body Expression,
        read: Local,
        problems: Local,
    ) -> Result<IntValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let value = self.value(value)?;
        let held = self.array(value.get_type(), &[value])?;
        let mixed = value_type(self.context, Type::Mixed);
        let written = self.array(mixed, &[mixed.const_zero()])?;
        let none: BasicValueEnum<'context> = pointer.const_null().into();
        let told = self.array(none.get_type(), &[none])?;
        let [shape, length] = self.text(shape);
        let parameters = [pointer.into(), pointer.into(), integer.into(), pointer.into(), pointer.into()];
        let signature = self.context.bool_type().fn_type(&parameters, false);
        let parses = self
            .module
            .get_function("sharp_parse")
            .unwrap_or_else(|| self.module.add_function("sharp_parse", signature, None));
        let arguments = [held.into(), shape, length, told.into(), written.into()];
        let fits = self.builder.build_call(parses, &arguments, "")?;
        let fits = fits.try_as_basic_value().basic().ok_or(Failure::new("`sharp_parse` gives a value"))?;
        self.release(value)?;
        for (local, out) in [(read, written), (problems, told)] {
            let local = self.locals[local.0];
            let old = self.builder.build_load(pointer, local, "")?;
            let new = self.builder.build_load(pointer, out, "")?;
            self.builder.build_store(local, new)?;
            self.release(old)?;
        }

        Ok(fits.into_int_value())
    }
}
