//! The `main` of a web program, which hands sharp/runtime/web the function that answers a request.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::GlobalValue;

use super::Failure;

/// What writes a `string` and an `int` to the response, declared at their first use.
pub(super) fn response_writers<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> (FunctionValue<'context>, FunctionValue<'context>) {
    let declared = |name, takes: &[_]| {
        module
            .get_function(name)
            .unwrap_or_else(|| module.add_function(name, context.void_type().fn_type(takes, false), None))
    };
    let (pointer, length) = (context.ptr_type(AddressSpace::default()), context.i64_type());

    (
        declared("sharp_response_write", &[pointer.into(), length.into()]),
        declared("sharp_response_write_int", &[length.into()]),
    )
}

/// The tag of the exception that ends a request past `request-timeout`, which no type has.
pub(super) const ENDED: u64 = u64::MAX;

/// The count of requests that have to end, and what says whether this thread's is one, declared at their first use.
pub(super) fn interrupts<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> (GlobalValue<'context>, FunctionValue<'context>) {
    let ending = module
        .get_global("sharp_ending")
        .unwrap_or_else(|| module.add_global(context.i64_type(), None, "sharp_ending"));
    let ended = module
        .get_function("sharp_request_ended")
        .unwrap_or_else(|| module.add_function("sharp_request_ended", context.bool_type().fn_type(&[], false), None));

    (ending, ended)
}

/// Writes a function that runs `run`, and writes the exception that left it.
fn called<'context>(
    context: &'context Context,
    module: &Module<'context>,
    name: &str,
    run: FunctionValue<'context>,
) -> Result<FunctionValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let takes = context.void_type().fn_type(&[pointer.into()], false);
    let called = module.add_function(name, takes, Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(called, "entry"));
    let (Some(BasicValueEnum::PointerValue(exception)), Some(BasicValueEnum::PointerValue(thrown))) =
        (builder.build_call(run, &[], "")?.try_as_basic_value().basic(), called.get_first_param())
    else {
        return Err(Failure::new("a web program's start gives a value"));
    };
    builder.build_store(thrown, exception)?;
    builder.build_return(None)?;

    Ok(called)
}

fn throwing_nothing<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> Result<FunctionValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let function = module.add_function("thread_idle", pointer.fn_type(&[], false), Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(function, "entry"));
    builder.build_return(Some(&pointer.const_null()))?;

    Ok(function)
}

/// Writes `main`, which serves with `settings`, and the functions it hands over: one runs `start` for each request,
/// and two run `thread`'s as a thread that answers them starts and stops.
pub(super) fn main<'context>(
    context: &'context Context,
    module: &Module<'context>,
    names: Option<FunctionValue<'context>>,
    start: FunctionValue<'context>,
    thread: Option<(FunctionValue<'context>, FunctionValue<'context>)>,
    settings: &[u8],
    ends: Option<(FunctionValue<'context>, FunctionValue<'context>)>,
    collects: bool,
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let (status, length) = (context.i32_type(), context.i64_type());
    let builder = context.create_builder();

    let nothing = context.void_type();
    let handle = module.add_function("handle", nothing.fn_type(&[pointer.into()], false), Some(Linkage::Internal));
    builder.position_at_end(context.append_basic_block(handle, "entry"));
    let (Some(BasicValueEnum::PointerValue(exception)), Some(BasicValueEnum::PointerValue(thrown))) =
        (builder.build_call(start, &[], "")?.try_as_basic_value().basic(), handle.get_first_param())
    else {
        return Err(Failure::new("a web program's start gives a value"));
    };
    builder.build_store(thrown, exception)?;
    if let Some((paused_end, pending_take)) = ends {
        // A request that threw nothing ends the program's run of it, so what is still paused runs its `finally`.
        let (answers, returns) =
            (context.append_basic_block(handle, "ends"), context.append_basic_block(handle, "out"));
        let none = builder.build_is_null(exception, "")?;
        builder.build_conditional_branch(none, answers, returns)?;
        builder.position_at_end(answers);
        builder.build_call(paused_end, &[], "")?;
        let pending = builder.build_call(pending_take, &[], "")?.try_as_basic_value().basic();
        builder.build_store(thrown, pending.ok_or(Failure::new("nothing says what is pending"))?)?;
        builder.build_unconditional_branch(returns)?;
        builder.position_at_end(returns);
    }
    builder.build_return(None)?;

    let bytes = context.const_string(settings, false);
    let held = module.add_global(bytes.get_type(), None, "settings");
    held.set_initializer(&bytes);
    held.set_constant(true);
    held.set_linkage(Linkage::Private);

    let (building, ending) = match thread {
        Some(thread) => thread,
        None => {
            let nothing_thrown = throwing_nothing(context, module)?;

            (nothing_thrown, nothing_thrown)
        }
    };
    let building = called(context, module, "thread_start", building)?;
    let ending = called(context, module, "thread_stop", ending)?;
    let takes =
        [status.into(), pointer.into(), pointer.into(), length.into(), pointer.into(), pointer.into(), pointer.into()];
    let serve = module.add_function("sharp_serve", status.fn_type(&takes, false), None);
    let main = module.add_function("main", status.fn_type(&[status.into(), pointer.into()], false), None);
    builder.position_at_end(context.append_basic_block(main, "entry"));
    super::keep_arguments(context, module, &builder, main)?;
    super::trace::hand(context, module, &builder, main)?;
    if let Some(declare) = names {
        super::declared::names(context, module, &builder, declare)?;
    }
    if collects {
        super::turn_cycles_on(context, module, &builder)?;
    }
    let arguments = [
        main.get_nth_param(0).ok_or(Failure::new("main takes no count"))?.into(),
        main.get_nth_param(1).ok_or(Failure::new("main takes no arguments"))?.into(),
        held.as_pointer_value().into(),
        length.const_int(settings.len() as u64, false).into(),
        handle.as_global_value().as_pointer_value().into(),
        building.as_global_value().as_pointer_value().into(),
        ending.as_global_value().as_pointer_value().into(),
    ];
    let code = builder
        .build_call(serve, &arguments, "code")?
        .try_as_basic_value()
        .basic()
        .ok_or(Failure::new("sharp_serve gives no exit code"))?;
    builder.build_return(Some(&code))?;

    Ok(())
}
