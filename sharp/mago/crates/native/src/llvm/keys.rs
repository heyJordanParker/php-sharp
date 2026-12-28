//! The functions sharp/runtime calls to compare two objects as keys, as `value::Keying` lays them out.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::PointerValue;

use crate::Failure;

/// The C function over `function`, which compares two objects when `compares`, and hashes one otherwise, and leaves
/// what it throws for the code that asked for the key.
pub(super) fn adapter<'context>(
    context: &'context Context,
    module: &Module<'context>,
    function: FunctionValue<'context>,
    compares: bool,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let signature = if compares {
        context.i8_type().fn_type(&[pointer.into(), pointer.into()], false)
    } else {
        context.i64_type().fn_type(&[pointer.into()], false)
    };
    let written = module.add_function("keyed", signature, Some(Linkage::Private));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(written, "entry"));
    let taken: Vec<_> = written.get_param_iter().map(Into::into).collect();
    let given = builder.build_call(function, &taken, "")?.try_as_basic_value().basic();
    let missing = || Failure::new("a function that compares a key gives nothing");
    let given = given.ok_or_else(missing)?.into_struct_value();
    let thrown = builder.build_extract_value(given, 1, "")?;
    let threw = module.get_function("sharp_key_threw").unwrap_or_else(|| {
        module.add_function("sharp_key_threw", context.void_type().fn_type(&[pointer.into()], false), None)
    });
    builder.build_call(threw, &[thrown.into()], "")?;
    let value = builder.build_extract_value(given, 0, "")?.into_int_value();
    let value: BasicValueEnum<'context> =
        if compares { builder.build_int_z_extend(value, context.i8_type(), "")?.into() } else { value.into() };
    builder.build_return(Some(&value))?;

    Ok(written.as_global_value().as_pointer_value())
}
