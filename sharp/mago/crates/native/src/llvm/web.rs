//! The `main` of a web program, which hands sharp/runtime/web the function that answers a request.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;

use super::Failure;

/// Writes `main`, which serves with `settings`, and the function it hands over, which runs `start`: it gives the
/// response's `string`, or null and writes the exception that left `start`.
pub(super) fn main<'context>(
    context: &'context Context,
    module: &Module<'context>,
    start: FunctionValue<'context>,
    settings: &[u8],
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let (status, length) = (context.i32_type(), context.i64_type());
    let builder = context.create_builder();

    let handle = module.add_function("handle", pointer.fn_type(&[pointer.into()], false), Some(Linkage::Internal));
    builder.position_at_end(context.append_basic_block(handle, "entry"));
    let (Some(BasicValueEnum::StructValue(pair)), Some(BasicValueEnum::PointerValue(thrown))) =
        (builder.build_call(start, &[], "")?.try_as_basic_value().basic(), handle.get_first_param())
    else {
        return Err(Failure::new("a web program's start gives no response"));
    };
    let exception = builder.build_extract_value(pair, 1, "")?.into_pointer_value();
    builder.build_store(thrown, exception)?;
    let text = builder.build_extract_value(pair, 0, "")?.into_pointer_value();
    let fine = builder.build_is_null(exception, "")?;
    let response = builder.build_select(fine, text, pointer.const_null(), "")?;
    builder.build_return(Some(&response))?;

    let bytes = context.const_string(settings, false);
    let held = module.add_global(bytes.get_type(), None, "settings");
    held.set_initializer(&bytes);
    held.set_constant(true);
    held.set_linkage(Linkage::Private);

    let takes = [status.into(), pointer.into(), pointer.into(), length.into(), pointer.into()];
    let serve = module.add_function("sharp_serve", status.fn_type(&takes, false), None);
    let main = module.add_function("main", status.fn_type(&[status.into(), pointer.into()], false), None);
    builder.position_at_end(context.append_basic_block(main, "entry"));
    let arguments = [
        main.get_nth_param(0).ok_or(Failure::new("main takes no count"))?.into(),
        main.get_nth_param(1).ok_or(Failure::new("main takes no arguments"))?.into(),
        held.as_pointer_value().into(),
        length.const_int(settings.len() as u64, false).into(),
        handle.as_global_value().as_pointer_value().into(),
    ];
    let code = builder
        .build_call(serve, &arguments, "code")?
        .try_as_basic_value()
        .basic()
        .ok_or(Failure::new("sharp_serve gives no exit code"))?;
    builder.build_return(Some(&code))?;

    Ok(())
}
