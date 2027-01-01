//! Writes a program of the browser as one WebAssembly module. The program and sharp/runtime/browser, which comes as
//! LLVM's bitcode, become one module before LLVM optimizes it, so the file holds only what the program reaches, and a
//! call between the two costs what a call within either does.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;

use inkwell::OptimizationLevel;
use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::context::Context;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::CodeModel;
use inkwell::targets::FileType;
use inkwell::targets::InitializationConfig;
use inkwell::targets::RelocMode;
use inkwell::targets::Target;
use inkwell::targets::TargetMachine;
use inkwell::targets::TargetTriple;
use inkwell::types::BasicTypeEnum;
use inkwell::values::AnyValueEnum;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::FunctionValue;
use inkwell::values::InstructionValue;

use super::Failure;
use super::layouts;
use super::split;
use super::split::Pages;
use crate::link::run_lld;
use crate::mir::Program;

/// What every browser since 2022 runs beside the first version of WebAssembly.
const FEATURES: &str = "+bulk-memory,+mutable-globals,+nontrapping-fptoint,+sign-ext";

/// What the page's JavaScript calls.
const EXPORTS: [&str; 6] = [
    "sharp_page_answered",
    "sharp_page_call",
    "sharp_page_event",
    "sharp_page_forget",
    "sharp_page_room",
    "sharp_page_turn",
];

/// What a function of sharp/runtime/browser that a browser can't answer is named after.
const OUTSIDE: &str = "sharp_outside_";

fn machine() -> Result<(TargetTriple, TargetMachine), String> {
    Target::initialize_webassembly(&InitializationConfig::default());
    let triple = TargetTriple::create("wasm32-unknown-unknown");
    let target = Target::from_triple(&triple).map_err(|message| message.to_string())?;
    let machine = target
        .create_target_machine(
            &triple,
            "generic",
            FEATURES,
            OptimizationLevel::Default,
            RelocMode::Static,
            CodeModel::Default,
        )
        .ok_or_else(|| format!("LLVM has no target machine for {triple}."))?;

    Ok((triple, machine))
}

/// Writes `program`, which starts one of `pages` pages, as the modules its pages load, with `runtime`, the bitcode of sharp/runtime/browser, and
/// `builtins`, the archive of what the compiler of that bitcode leaves to its linker. `file` is the one module of all of
/// it, with the names of its functions.
///
/// # Errors
///
/// Returns what LLVM or lld refuses, or what the program calls that no browser can answer.
pub fn write_browser_program(
    program: &Program,
    pages: usize,
    runtime: &[u8],
    builtins: &Path,
    file: &Path,
) -> Result<Pages, String> {
    layouts::for_browser(|| write(program, pages, runtime, builtins, file))
}

fn write(program: &Program, pages: usize, runtime: &[u8], builtins: &Path, file: &Path) -> Result<Pages, String> {
    let (triple, machine) = machine()?;
    let context = Context::create();
    let module = context.create_module("page");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    super::emit(&context, &module, program, None).map_err(|failure| failure.0)?;
    // The names and lines an exception says are in the code, and no debugger reads this one.
    module.strip_debug_info();

    let buffer = MemoryBuffer::create_from_memory_range(runtime, "runtime");
    let library = Module::parse_bitcode_from_buffer(&buffer, &context).map_err(|message| message.to_string())?;
    library.strip_debug_info();
    library.set_data_layout(&module.get_data_layout());
    library.set_triple(&triple);
    adapt(&context, &module, &library).map_err(|failure| failure.0)?;
    module.verify().map_err(|message| message.to_string())?;
    module.link_in_module(library).map_err(|message| message.to_string())?;
    quiet(&context, &module).map_err(|failure| failure.0)?;
    for function in module.get_functions() {
        // One machine writes all of it, so one set of features holds for all of it.
        for name in ["target-cpu", "target-features"] {
            function.remove_string_attribute(AttributeLoc::Function, name);
        }
        let small = Attribute::get_named_enum_kind_id("optsize");
        function.add_attribute(AttributeLoc::Function, context.create_enum_attribute(small, 0));
    }

    // A page has one thread, so its counts need no atomic steps, which no pass may take away.
    let starts: Vec<String> = (0..pages).map(start_of).collect();
    let named = || EXPORTS.into_iter().chain(starts.iter().map(String::as_str));
    let kept = named().map(|name| format!("preserve-gv={name}")).collect::<Vec<_>>().join(";");
    let passes = format!("internalize<{kept}>,function(lower-atomic),globaldce,default<O2>,globaldce");
    module.run_passes(&passes, &machine, PassBuilderOptions::create()).map_err(|message| message.to_string())?;
    if let Some((name, from)) = outside(&module) {
        return Err(format!("`{from}` runs in the browser, which has no {name}: call a method of the server for it."));
    }
    let functions = |names: &[&str]| -> Vec<_> { names.iter().filter_map(|name| module.get_function(name)).collect() };
    let pages: Vec<&str> = starts.iter().map(String::as_str).collect();
    let sets = split::sets(&module, &functions(&EXPORTS), &functions(&pages));
    let object = file.with_extension("o");
    machine.write_to_file(&module, FileType::Object, &object).map_err(|message| message.to_string())?;
    let linked = link(&object, named(), builtins, file);
    std::fs::remove_file(&object).ok();
    linked?;
    let module = std::fs::read(file).map_err(|error| format!("{} could not be read: {error}.", file.display()))?;

    split::split(&module, &sets)
}

/// The instruction a value is, or none for a constant.
fn instruction(value: AnyValueEnum<'_>) -> Option<InstructionValue<'_>> {
    match value {
        AnyValueEnum::InstructionValue(value) => Some(value),
        AnyValueEnum::PointerValue(value) => value.as_instruction(),
        AnyValueEnum::StructValue(value) => value.as_instruction(),
        AnyValueEnum::IntValue(value) => value.as_instruction(),
        AnyValueEnum::FloatValue(value) => value.as_instruction(),
        _ => None,
    }
}

/// What the code still calls that no browser answers, in words, and the function of the program that reaches it.
fn outside(module: &Module<'_>) -> Option<(String, String)> {
    module.get_functions().find_map(|function| {
        let name = function.get_name().to_str().ok()?.strip_prefix(OUTSIDE)?.replace('_', " ");
        let mut seen = vec![function];
        let mut next = 0;
        while let Some(called) = seen.get(next).copied() {
            next += 1;
            let mut used = called.as_global_value().as_pointer_value().get_first_use();
            while let Some(one) = used {
                used = one.get_next_use();
                let caller = instruction(one.get_user());
                let caller = caller.and_then(|call| call.get_parent()).and_then(|block| block.get_parent());
                let Some(caller) = caller else { continue };
                let named = caller.get_name().to_string_lossy().into_owned();
                // A function of the library's has a mangled name, or one of `sharp_`.
                if !named.starts_with("_R") && !named.starts_with("_ZN") && !named.starts_with("sharp_") {
                    return Some((name, named));
                }
                if !seen.contains(&caller) {
                    seen.push(caller);
                }
            }
        }

        (next > 1).then(|| (name, "its code".to_owned()))
    })
}

/// Makes each function of the library that the program declares one the library has. The program counts bytes in 64
/// bits everywhere, and passes a value of two words as both, where the library's own machine takes 32 bits and an
/// address. Each call goes through a function that LLVM then takes away.
fn adapt<'context>(
    context: &'context Context,
    module: &Module<'context>,
    library: &Module<'context>,
) -> Result<(), Failure> {
    let declared: Vec<_> = module.get_functions().filter(|function| function.count_basic_blocks() == 0).collect();
    let inline = context.create_enum_attribute(Attribute::get_named_enum_kind_id("alwaysinline"), 0);
    for function in declared {
        let name = function.get_name().to_string_lossy().into_owned();
        let Some(held) = library.get_function(&name) else {
            continue;
        };
        let wanted = held.get_type();
        if wanted == function.get_type() {
            continue;
        }
        function.as_global_value().set_name(&format!("{name}.called"));
        let called = module.add_function(&name, wanted, None);
        function.set_linkage(Linkage::Internal);
        function.add_attribute(AttributeLoc::Function, inline);
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(function, "entry"));
        let takes = wanted.get_param_types();
        let gives = function.get_type().get_return_type();
        // A value of two words comes back through an address the caller gives first.
        let room = match gives {
            Some(kind @ BasicTypeEnum::StructType(_)) if wanted.get_return_type().is_none() => {
                Some((kind, builder.build_alloca(kind, "given")?))
            }
            _ => None,
        };
        let mut arguments: Vec<BasicMetadataValueEnum<'context>> = Vec::with_capacity(takes.len());
        arguments.extend(room.map(|(_, room)| BasicMetadataValueEnum::from(room)));
        for value in function.get_params() {
            let wants = takes
                .get(arguments.len())
                .and_then(|kind| BasicTypeEnum::try_from(*kind).ok())
                .ok_or_else(|| Failure(format!("{name} takes fewer values than the compiler passes")))?;
            arguments.push(match (value, wants) {
                (BasicValueEnum::IntValue(value), BasicTypeEnum::IntType(wants)) => {
                    builder.build_int_cast_sign_flag(value, wants, false, "")?.into()
                }
                (BasicValueEnum::PointerValue(value), BasicTypeEnum::IntType(wants)) => {
                    builder.build_ptr_to_int(value, wants, "")?.into()
                }
                (BasicValueEnum::IntValue(value), BasicTypeEnum::PointerType(wants)) => {
                    builder.build_int_to_ptr(value, wants, "")?.into()
                }
                (value @ BasicValueEnum::StructValue(_), BasicTypeEnum::PointerType(_)) => {
                    let room = builder.build_alloca(value.get_type(), "passed")?;
                    builder.build_store(room, value)?;
                    room.into()
                }
                (value, _) => value.into(),
            });
        }
        if arguments.len() != takes.len() {
            return Err(Failure(format!("{name} takes more values than the compiler passes")));
        }
        let given = builder.build_call(called, &arguments, "")?.try_as_basic_value().basic();
        let given: Option<BasicValueEnum<'context>> = match (room, given, gives) {
            (Some((kind, room)), ..) => Some(builder.build_load(kind, room, "")?),
            (None, Some(BasicValueEnum::IntValue(given)), Some(BasicTypeEnum::IntType(wants))) => {
                Some(builder.build_int_cast_sign_flag(given, wants, false, "")?.into())
            }
            // The front end gives a call of a function that gives nothing a `bool` no code reads.
            (None, None, Some(BasicTypeEnum::IntType(wants))) => Some(wants.const_zero().into()),
            (None, given, Some(_)) => given,
            (None, _, None) => None,
        };
        builder.build_return(given.as_ref().map(|given| given as &dyn BasicValue<'context>))?;
    }

    Ok(())
}

/// Ends the page's code at once where Rust would first write why it panics, which takes more bytes than a page's code.
/// An exception of the program still says what it is.
fn quiet<'context>(context: &'context Context, module: &Module<'context>) -> Result<(), Failure> {
    const ENDS: [&str; 6] = [
        "9panicking",
        "12handle_error",
        "18handle_alloc_error",
        "13expect_failed",
        "13unwrap_failed",
        "17capacity_overflow",
    ];
    let functions: Vec<_> = module.get_functions().collect();
    for function in functions {
        let name = function.get_name().to_string_lossy().into_owned();
        let ends = ENDS.iter().any(|end| name.contains(end)) && function.get_type().get_return_type().is_none();
        if !ends || function.count_basic_blocks() == 0 {
            continue;
        }
        let end = module.add_function("page.ends", function.get_type(), Some(Linkage::Internal));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(end, "entry"));
        builder.build_unreachable()?;
        function.replace_all_uses_with(end);
    }

    Ok(())
}

/// The function the page's JavaScript calls to start the page at a place of the program's list.
fn start_of(page: usize) -> String {
    format!("page.{page}")
}

/// Writes the function that starts each page, which runs the static method of the pages' program for it and reports what
/// it throws. No code but JavaScript's calls one, so each page's code is its own.
pub(super) fn starts<'context>(
    context: &'context Context,
    module: &Module<'context>,
    uncaught: FunctionValue<'context>,
) -> Result<(), Failure> {
    let pages = (0..).map_while(|page| Some((page, module.get_function(&format!("PageProgram::page{page}"))?)));
    for (page, program) in pages {
        let start = module.add_function(&start_of(page), context.void_type().fn_type(&[], false), None);
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(start, "entry"));
        let result = builder.build_call(program, &[], "")?.try_as_basic_value().basic();
        let thrown = match result.ok_or(Failure::new("a function gives no result"))? {
            BasicValueEnum::StructValue(pair) => builder.build_extract_value(pair, 1, "")?.into_pointer_value(),
            thrown => thrown.into_pointer_value(),
        };
        let throws = context.append_basic_block(start, "throws");
        let returns = context.append_basic_block(start, "returns");
        let fine = builder.build_is_null(thrown, "")?;
        builder.build_conditional_branch(fine, returns, throws)?;
        builder.position_at_end(throws);
        builder.build_call(uncaught, &[thrown.into()], "")?;
        builder.build_unreachable()?;
        builder.position_at_end(returns);
        builder.build_return(None)?;
    }

    Ok(())
}

/// Links the page's object with what LLVM calls by itself, such as `memcmp`.
fn link<'name>(
    object: &Path,
    exports: impl Iterator<Item = &'name str>,
    builtins: &Path,
    file: &Path,
) -> Result<(), String> {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let mut arguments = vec![
        "wasm-ld".to_owned(),
        "--no-entry".to_owned(),
        "--gc-sections".to_owned(),
        "--no-merge-data-segments".to_owned(),
        "--strip-debug".to_owned(),
        // The names are LLVM's, by which the parts of it are told.
        "--no-demangle".to_owned(),
    ];
    arguments.extend(["-O2", "-z", "stack-size=262144", "--export=__heap_base", "-o"].map(str::to_owned));
    arguments.push(text(file));
    arguments.extend(exports.map(|name| format!("--export-if-defined={name}")));
    arguments.extend([text(object), text(builtins)]);
    let arguments = arguments
        .into_iter()
        .map(|argument| CString::new(argument).map_err(|_| "A path holds a zero byte.".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    let pointers: Vec<*const c_char> = arguments.iter().map(|argument| argument.as_ptr()).collect();
    let code: c_int = run_lld(&pointers);
    if code == 0 { Ok(()) } else { Err(format!("lld could not link {}.", file.display())) }
}
