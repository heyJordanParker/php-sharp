//! Writes the program of a page: one module of the app's code and the runtime's, which is optimized as a whole, so the
//! browser loads what the page uses and no more, and a call into the runtime costs what a call in it does.

use std::path::Path;

use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::FileType;
use inkwell::targets::TargetMachine;
use inkwell::types::BasicMetadataTypeEnum;
use inkwell::types::BasicTypeEnum;
use inkwell::types::IntType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::CallSiteValue;
use inkwell::values::InstructionOpcode;
use inkwell::values::InstructionValue;
use inkwell::values::IntValue;
use inkwell::values::Operand;
use inkwell::values::PointerValue;

use crate::link::EXPORTS;

/// What the processor of every browser that runs the page has: what Rust's own target names.
pub(super) const FEATURES: &str = "+bulk-memory,+bulk-memory-opt,+call-indirect-overlong,+multivalue,+mutable-globals,\
    +nontrapping-fptoint,+reference-types,+sign-ext";

/// Gives each call of the runtime the types its function has, through a function in between where the two differ. A
/// count is a word of 64 bits in compiled code and of 32 in WebAssembly, and C gives a result of two words in registers on
/// a processor and through an address in WebAssembly.
fn fit_calls<'context>(
    context: &'context Context,
    module: &Module<'context>,
    runtime: &Module<'context>,
) -> Result<(), String> {
    let declared: Vec<_> = module.get_functions().filter(|function| function.count_basic_blocks() == 0).collect();
    for called in declared {
        let name = called.get_name().to_string_lossy().into_owned();
        let Some(defined) = runtime.get_function(&name) else {
            continue;
        };
        let (wanted, held) = (called.get_type(), defined.get_type());
        if wanted == held {
            continue;
        }
        let differs = || format!("the program calls {name} as {wanted}, and the runtime has {held}");
        let (given, taken) = (wanted.get_return_type(), held.get_return_type());
        // The address the result is written at comes before the values.
        let through = given.is_some_and(BasicTypeEnum::is_struct_type) && taken.is_none();
        let parameters = &held.get_param_types()[usize::from(through)..];
        let fits =
            |one: BasicTypeEnum<'_>, other: BasicTypeEnum<'_>| one == other || one.is_int_type() && other.is_int_type();
        let all = wanted.get_param_types().iter().zip(parameters).all(|(one, other)| match (*one, *other) {
            (BasicMetadataTypeEnum::IntType(_), BasicMetadataTypeEnum::IntType(_))
            | (BasicMetadataTypeEnum::StructType(_), BasicMetadataTypeEnum::PointerType(_)) => true,
            (one, other) => one == other,
        });
        let returned = match (given, taken) {
            (Some(given), Some(taken)) => fits(given, taken),
            _ => true,
        };
        if !all || !returned || parameters.len() != wanted.count_param_types() as usize {
            return Err(differs());
        }

        called.as_global_value().set_name(&format!("{name}.given"));
        called.set_linkage(Linkage::Internal);
        let function = module.add_function(&name, held, None);
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(called, "entry"));
        let write = || -> Result<(), BuilderError> {
            let mut values: Vec<BasicMetadataValueEnum<'context>> = Vec::new();
            let slot = given.filter(|_| through).map(|given| builder.build_alloca(given, "")).transpose()?;
            values.extend(slot.map(BasicMetadataValueEnum::from));
            for (value, kind) in called.get_param_iter().zip(parameters) {
                values.push(match (value, *kind) {
                    (BasicValueEnum::IntValue(value), BasicMetadataTypeEnum::IntType(kind)) => {
                        fitted(&builder, value, kind)?.into()
                    }
                    // A value of several words is read at an address.
                    (BasicValueEnum::StructValue(value), BasicMetadataTypeEnum::PointerType(_)) => {
                        let slot = builder.build_alloca(value.get_type(), "")?;
                        builder.build_store(slot, value)?;

                        slot.into()
                    }
                    (value, _) => value.into(),
                });
            }
            let call = builder.build_call(function, &values, "")?.try_as_basic_value().basic();
            let result = match (given, call, slot) {
                (Some(given), _, Some(slot)) => Some(builder.build_load(given, slot, "")?),
                (Some(BasicTypeEnum::IntType(given)), Some(BasicValueEnum::IntValue(value)), _) => {
                    Some(fitted(&builder, value, given)?.into())
                }
                (Some(_), Some(value), _) => Some(value),
                // A function that gives nothing is called for its effect, and what the call gives is never read.
                (Some(given), None, None) => Some(given.const_zero()),
                (None, ..) => None,
            };
            match &result {
                Some(result) => builder.build_return(Some(result))?,
                None => builder.build_return(None)?,
            };

            Ok(())
        };
        write().map_err(|error| error.to_string())?;
    }

    Ok(())
}

/// The whole number in as many bits as `kind` has. A count is never below 0.
fn fitted<'context>(
    builder: &Builder<'context>,
    value: IntValue<'context>,
    kind: IntType<'context>,
) -> Result<IntValue<'context>, BuilderError> {
    if value.get_type().get_bit_width() > kind.get_bit_width() {
        builder.build_int_truncate(value, kind, "")
    } else {
        builder.build_int_z_extend_or_bit_cast(value, kind, "")
    }
}

/// Writes `module` with the runtime, whose bitcode `runtime` holds, as the object `object`.
pub(super) fn write<'context>(
    context: &'context Context,
    module: &Module<'context>,
    machine: &TargetMachine,
    runtime: &Path,
    object: &Path,
) -> Result<(), String> {
    let failed = |message: &str| format!("LLVM can't read {}: {message}", runtime.display());
    let bitcode = MemoryBuffer::create_from_file(runtime).map_err(|message| failed(&message.to_string()))?;
    let held = Module::parse_bitcode_from_buffer(&bitcode, context).map_err(|message| failed(&message.to_string()))?;
    // No page asks for a trace, so no download holds where its code came from.
    module.strip_debug_info();
    held.strip_debug_info();
    fit_calls(context, module, &held)?;
    module.link_in_module(held).map_err(|message| failed(&message.to_string()))?;

    for function in module.get_functions().filter(|function| function.count_basic_blocks() > 0) {
        let name = function.get_name().to_string_lossy();
        if !EXPORTS.contains(&name.as_ref()) {
            function.set_linkage(Linkage::Internal);
        }
    }
    for global in module.get_globals().filter(|global| global.get_initializer().is_some()) {
        if !global.get_name().to_string_lossy().starts_with("llvm.") {
            global.set_linkage(Linkage::Internal);
        }
    }
    // A page is downloaded before it runs, and what it waits on is the browser's own work, so the smaller code is taken.
    let small = context.create_enum_attribute(Attribute::get_named_enum_kind_id("optsize"), 0);
    for function in module.get_functions().filter(|function| function.count_basic_blocks() > 0) {
        function.add_attribute(AttributeLoc::Function, small);
    }
    // A call is smaller than the count it does, and a page has hundreds.
    if let Some(retain) = module.get_function("retain") {
        let called = context.create_enum_attribute(Attribute::get_named_enum_kind_id("noinline"), 0);
        retain.add_attribute(AttributeLoc::Function, called);
    }
    let run = |passes: &str| {
        module.run_passes(passes, machine, PassBuilderOptions::create()).map_err(|message| message.to_string())
    };
    run("default<O2>")?;
    // A function that held values may only read once it holds none, so what calls it holds fewer too.
    for _ in 0..2 {
        for block in module.get_functions().flat_map(|function| function.get_basic_block_iter()) {
            drop_needless_holds(block);
        }
        run("function(instcombine,adce),cgscc(function-attrs)")?;
    }
    run("function(instcombine,adce,simplifycfg)")?;

    machine.write_to_file(module, FileType::Object, object).map_err(|message| message.to_string())
}

/// Takes out of the block each hold of a value that ends in it while something else holds the value too, which inlining
/// leaves many of, and each hold of a literal, which is never freed.
///
/// Something else holds the value as the block starts to, so the hold is needless where nothing that runs before its end
/// can let the value go.
fn drop_needless_holds(block: BasicBlock<'_>) {
    let mut held: Vec<(PointerValue<'_>, InstructionValue<'_>, bool)> = Vec::new();
    let mut next = block.get_first_instruction();
    while let Some(instruction) = next {
        next = instruction.get_next_instruction();
        match instruction.get_opcode() {
            InstructionOpcode::Call => {}
            // A read of a value's own count asks whether anything else holds it.
            InstructionOpcode::Load => {
                let read = instruction.get_operand(0).and_then(Operand::value);
                for (value, _, sure) in &mut held {
                    *sure &= read != Some((*value).into());
                }
                continue;
            }
            _ => continue,
        }
        let Some((name, value)) = counted(instruction) else {
            if !is_harmless(instruction) {
                for (_, _, sure) in &mut held {
                    *sure = false;
                }
            }
            continue;
        };
        if value.is_const() {
            instruction.erase_from_basic_block();
            continue;
        }
        if name == "retain" {
            held.push((value, instruction, true));
            continue;
        }
        let last = held.iter().rposition(|(other, ..)| *other == value);
        match last {
            Some(last) if held[last].2 => {
                held.remove(last).1.erase_from_basic_block();
                instruction.erase_from_basic_block();
            }
            _ => {
                if let Some(last) = last {
                    held.remove(last);
                }
                for (_, _, sure) in &mut held {
                    *sure = false;
                }
            }
        }
    }
}

/// The name and the value of a call of `retain` or `release`.
fn counted(instruction: InstructionValue<'_>) -> Option<(&'static str, PointerValue<'_>)> {
    let callee = instruction.get_operand(instruction.get_num_operands().checked_sub(1)?)?.value()?;
    let BasicValueEnum::PointerValue(callee) = callee else {
        return None;
    };
    let name = ["retain", "release"].into_iter().find(|name| callee.get_name().to_bytes() == name.as_bytes())?;
    let BasicValueEnum::PointerValue(value) = instruction.get_operand(0)?.value()? else {
        return None;
    };

    Some((name, value))
}

/// Whether the call frees nothing: LLVM's own functions do not, and one that writes nowhere can't.
fn is_harmless(instruction: InstructionValue<'_>) -> bool {
    let Ok(call) = CallSiteValue::try_from(instruction) else {
        return false;
    };

    call.get_called_fn_value().is_some_and(|called| {
        let memory = called.get_enum_attribute(AttributeLoc::Function, Attribute::get_named_enum_kind_id("memory"));

        called.get_name().to_bytes().starts_with(b"llvm.")
            // Each kind of memory has two bits, the second of which says that the function writes it.
            || memory.is_some_and(|memory| memory.get_enum_value() & 0xAAAA_AAAA == 0)
    })
}
