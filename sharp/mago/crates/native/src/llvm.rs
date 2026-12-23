//! Writes a middle form program as one object file for this machine.

use std::path::Path;

use inkwell::AddressSpace;
use inkwell::OptimizationLevel;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::module::Linkage;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::CodeModel;
use inkwell::targets::FileType;
use inkwell::targets::InitializationConfig;
use inkwell::targets::RelocMode;
use inkwell::targets::Target;
use inkwell::targets::TargetTriple;

use crate::link::MACOS;
use crate::mir::Call;
use crate::mir::Program;
use crate::mir::Statement;

/// Writes `program` to `object`, optimized at `-O2`. The object's `main` calls the program's and returns its exit code.
///
/// # Errors
///
/// Returns LLVM's message when it refuses the module or can't write the file.
pub fn write_object(program: &Program, object: &Path) -> Result<(), String> {
    Target::initialize_native(&InitializationConfig::default())?;
    // The executable runs on this macOS and each later one, or on any Linux, as musl is linked in whole.
    let triple = if cfg!(target_os = "macos") {
        let architecture = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };

        TargetTriple::create(&format!("{architecture}-apple-macosx{MACOS}.0"))
    } else {
        TargetTriple::create(&format!("{}-unknown-linux-musl", std::env::consts::ARCH))
    };
    let target = Target::from_triple(&triple).map_err(|message| message.to_string())?;
    let level = OptimizationLevel::Default;
    let machine = target
        .create_target_machine(&triple, "generic", "", level, RelocMode::PIC, CodeModel::Default)
        .ok_or_else(|| format!("LLVM has no target machine for {triple}."))?;

    let context = Context::create();
    let module = context.create_module("program");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    let builder = context.create_builder();
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let write_line_type = context.void_type().fn_type(&[pointer.into(), integer.into()], false);
    let write_line = module.add_function("sharp_console_write_line", write_line_type, None);

    let functions: Vec<_> = program
        .functions
        .iter()
        .map(|function| {
            let name = String::from_utf8_lossy(&function.name);

            module.add_function(&name, integer.fn_type(&[], false), Some(Linkage::Internal))
        })
        .collect();
    let failed = |error: BuilderError| error.to_string();
    for (function, value) in program.functions.iter().zip(&functions) {
        builder.position_at_end(context.append_basic_block(*value, "entry"));
        let mut returned = false;
        for statement in &function.body {
            match statement {
                Statement::Call(Call::Function(id)) => {
                    builder.build_call(functions[id.0], &[], "").map_err(failed)?;
                }
                Statement::Call(Call::WriteLine(text)) => {
                    let bytes = context.const_string(text, false);
                    let global = module.add_global(bytes.get_type(), None, "text");
                    global.set_initializer(&bytes);
                    global.set_constant(true);
                    global.set_linkage(Linkage::Private);
                    let length = integer.const_int(text.len() as u64, false);
                    let arguments = [global.as_pointer_value().into(), length.into()];
                    builder.build_call(write_line, &arguments, "").map_err(failed)?;
                }
                Statement::Return(code) => {
                    let code = integer.const_int(code.cast_unsigned(), true);
                    builder.build_return(Some(&code)).map_err(failed)?;
                    returned = true;
                    break;
                }
            }
        }
        if !returned {
            builder.build_return(Some(&integer.const_zero())).map_err(failed)?;
        }
    }

    let status = context.i32_type();
    let main = module.add_function("main", status.fn_type(&[], false), None);
    builder.position_at_end(context.append_basic_block(main, "entry"));
    let call = builder.build_call(functions[program.main.0], &[], "code").map_err(failed)?;
    let code = call.try_as_basic_value().unwrap_basic().into_int_value();
    let code = builder.build_int_truncate(code, status, "status").map_err(failed)?;
    builder.build_return(Some(&code)).map_err(failed)?;

    module.verify().map_err(|message| message.to_string())?;
    let passes = PassBuilderOptions::create();
    module.run_passes("default<O2>", &machine, passes).map_err(|message| message.to_string())?;
    machine.write_to_file(&module, FileType::Object, object).map_err(|message| message.to_string())
}
