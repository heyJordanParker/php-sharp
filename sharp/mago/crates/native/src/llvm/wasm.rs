//! Writes a program as the one object of a module of WebAssembly, for a browser and any other engine of it.
//!
//! What a visitor downloads is all of it, so it is optimized for its size, with the runtime's own code and as a whole.
//! The passes that copy code for speed are left out, and so are those that hold the fields of small objects in place of
//! the object, whose lists the runtime reads as words of 64 bits.

use std::collections::BTreeSet;
use std::ffi::CString;
use std::ffi::c_char;
use std::path::Path;

use inkwell::AddressSpace;
use inkwell::FloatPredicate;
use inkwell::IntPredicate;
use inkwell::OptimizationLevel;
use inkwell::attributes::AttributeLoc;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::llvm_sys::target_machine::LLVMTargetMachineRef;
use inkwell::module::Module;
use inkwell::targets::CodeModel;
use inkwell::targets::InitializationConfig;
use inkwell::targets::RelocMode;
use inkwell::targets::Target;
use inkwell::targets::TargetMachine;
use inkwell::targets::TargetTriple;
use inkwell::types::BasicMetadataTypeEnum;
use inkwell::types::BasicType;
use inkwell::types::BasicTypeEnum;
use inkwell::types::FunctionType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::FloatValue;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;

use super::Failure;
use super::bitcode::said;
use super::emit;
use super::finds_by_name;
use super::shows_fields;
use crate::asked;
use crate::extend;
use crate::fixed;
use crate::given;
use crate::letters;
use crate::mir::Export;
use crate::mir::Expression;
use crate::mir::Passed;
use crate::mir::Program;
use crate::mir::Type;
use crate::numbers;
use crate::paused;
use crate::php::YIELDS;
use crate::presence::Presence;
use crate::ranges::Ranges;
use crate::settled;
use crate::spent;
use crate::take;
use crate::walk::Node;
use crate::walk::each_in;

unsafe extern "C" {
    fn sharp_write_module(
        machine: LLVMTargetMachineRef,
        program: LLVMModuleRef,
        runtime: *const c_char,
        names: *const c_char,
        object: *const c_char,
    ) -> *mut c_char;
}

/// The target of every module, as Rust names it too.
const TARGET: &str = "wasm32-unknown-unknown";

/// What each engine has run since 2022 or before, and rustc compiles for.
const FEATURES: &str = "+bulk-memory,+bulk-memory-opt,+call-indirect-overlong,+multivalue,+mutable-globals,\
                        +nontrapping-fptoint,+reference-types,+sign-ext";

/// Whether the module is one of WebAssembly.
pub(super) fn is_target(module: &Module<'_>) -> bool {
    module.get_triple().as_str().to_bytes().starts_with(b"wasm32")
}

/// The texts of the program that can name one of PHP's own classes or functions, in small letters, each on a line.
fn names(program: &Program) -> String {
    let mut names = BTreeSet::new();
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Text(text)) = node {
                let text = text.strip_prefix(b"\\").unwrap_or(text);
                let is_name = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
                if text.iter().all(is_name) {
                    names.extend(std::str::from_utf8(text).ok().map(str::to_ascii_lowercase));
                }
            }
        });
    }

    names.into_iter().collect::<Vec<_>>().join("\n")
}

/// The machine every module runs on, and its target triple.
fn machine() -> Result<(TargetTriple, TargetMachine), String> {
    Target::initialize_webassembly(&InitializationConfig::default());
    let triple = TargetTriple::create(TARGET);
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

/// The greatest number JavaScript holds with each whole number below it, and the least.
const MOST: u64 = (1 << 53) - 1;

/// Writes the function of each of the program's exports, which takes and gives what JavaScript passes with no code in
/// between: an `int` and a `float` are its numbers, a `bool` is 0 or 1, and a `string` is the address of one, whose
/// holder comes with it. The host is told of an exception that leaves a method, and of an `int` its numbers don't hold,
/// and throws once the call returned. So no throw leaves the module's stack where it was.
pub(super) fn exports<'context>(
    context: &'context Context,
    module: &Module<'context>,
    exports: &[Export],
    functions: &[FunctionValue<'context>],
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let takes_text = exports.iter().any(|export| export.parameters.iter().any(is_text));
    if takes_text {
        // The host makes the texts it passes, so the runtime's function for it is there though no code here calls it.
        declared(module, ROOM, pointer.fn_type(&[context.i32_type().into()], false));
    }
    for export in exports {
        Exported::new(context, module, export).write(functions[export.function.0])?;
    }

    Ok(())
}

/// The JavaScript that starts the module and calls its `exports`.
#[must_use]
pub fn javascript(exports: &[Export]) -> String {
    let methods: String = exports.iter().map(method).collect();

    include_str!("../../../../../runtime/wasm/sharp.js").replace("    /* methods */\n", &methods)
}

/// The method of JavaScript that calls the export. It refuses a value of another type before the program sees one.
fn method(export: &Export) -> String {
    let name = String::from_utf8_lossy(&export.name);
    let names: Vec<String> = (0..export.parameters.len()).map(|place| format!("a{place}")).collect();
    let checks: String = export
        .parameters
        .iter()
        .zip(&names)
        .map(|(passed, name)| match passed.kind {
            Type::Int | Type::Float => format!("      number({name});\n"),
            Type::Bool => format!("      boolean({name});\n"),
            _ if passed.nullable => format!("      if ({name} !== null) string({name});\n"),
            _ => format!("      string({name});\n"),
        })
        .collect();
    let arguments: Vec<String> = export
        .parameters
        .iter()
        .zip(&names)
        .map(|(passed, name)| match passed.kind {
            Type::Text if passed.nullable => format!("{name} === null ? 0 : pass({name})"),
            Type::Text => format!("pass({name})"),
            _ => name.clone(),
        })
        .collect();
    let call = format!("leave(program.{name}({}))", arguments.join(", "));
    let call = match export.returns.map(|passed| passed.kind) {
        Some(Type::Text) => format!("read({call})"),
        Some(Type::Bool) => format!("{call} === 1"),
        _ => call,
    };

    format!("    {name}: ({}) => {{\n{checks}      enter();\n      return {call};\n    }},\n", names.join(", "))
}

/// The runtime's function that makes a text for the host to fill, which wasm.cpp exports too.
const ROOM: &str = "sharp_module_room";

const fn is_text(passed: &Passed) -> bool {
    matches!(passed.kind, Type::Text)
}

fn declared<'context>(
    module: &Module<'context>,
    name: &str,
    signature: FunctionType<'context>,
) -> FunctionValue<'context> {
    module.get_function(name).unwrap_or_else(|| module.add_function(name, signature, None))
}

/// The function of one export, while it is written.
struct Exported<'context, 'module> {
    context: &'context Context,
    module: &'module Module<'context>,
    export: &'module Export,
    function: FunctionValue<'context>,
    builder: Builder<'context>,
}

impl<'context, 'module> Exported<'context, 'module> {
    fn new(context: &'context Context, module: &'module Module<'context>, export: &'module Export) -> Self {
        let passed = |passed: &Passed| -> BasicTypeEnum<'context> {
            match passed.kind {
                Type::Int | Type::Float => context.f64_type().into(),
                Type::Bool => context.i32_type().into(),
                _ => context.ptr_type(AddressSpace::default()).into(),
            }
        };
        let takes: Vec<BasicMetadataTypeEnum<'context>> =
            export.parameters.iter().map(|parameter| passed(parameter).into()).collect();
        let signature = match &export.returns {
            Some(returns) => passed(returns).fn_type(&takes, false),
            None => context.void_type().fn_type(&takes, false),
        };
        let name = String::from_utf8_lossy(&export.name);
        let function = module.add_function(&format!("export.{name}"), signature, None);
        function.add_attribute(AttributeLoc::Function, context.create_string_attribute("wasm-export-name", &name));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(function, "entry"));

        Self { context, module, export, function, builder }
    }

    fn write(&self, method: FunctionValue<'context>) -> Result<(), Failure> {
        let mut arguments: Vec<BasicMetadataValueEnum<'context>> = Vec::new();
        for (place, passed) in (0u32..).zip(&self.export.parameters) {
            let given = self.function.get_nth_param(place).ok_or(Failure::new("an export has no parameter"))?;
            arguments.push(match passed.kind {
                Type::Int => self.whole(given.into_float_value(), place)?.into(),
                Type::Bool => {
                    let none = self.context.i32_type().const_zero();

                    self.builder.build_int_compare(IntPredicate::NE, given.into_int_value(), none, "")?.into()
                }
                Type::Float => given.into(),
                _ => {
                    let integer = self.context.i64_type();

                    self.builder.build_ptr_to_int(given.into_pointer_value(), integer, "")?.into()
                }
            });
        }
        let called = self.builder.build_call(method, &arguments, "")?.try_as_basic_value().basic();
        let (value, thrown) = match called.ok_or(Failure::new("a function gives no result"))? {
            BasicValueEnum::StructValue(pair) => {
                (Some(self.builder.build_extract_value(pair, 0, "")?), self.builder.build_extract_value(pair, 1, "")?)
            }
            thrown => (None, thrown),
        };
        let returns = self.context.append_basic_block(self.function, "returns");
        let raises = self.context.append_basic_block(self.function, "throws");
        let fine = self.builder.build_is_null(thrown.into_pointer_value(), "")?;
        self.builder.build_conditional_branch(fine, returns, raises)?;
        self.builder.position_at_end(raises);
        self.tell("sharp_module_raise", thrown.into())?;
        self.nothing()?;
        self.builder.position_at_end(returns);
        let given = match (value, self.export.returns.map(|passed| passed.kind)) {
            (Some(value), Some(Type::Int)) => self.number(value.into_int_value())?,
            (Some(value), Some(Type::Bool)) => {
                self.builder.build_int_z_extend(value.into_int_value(), self.context.i32_type(), "")?.into()
            }
            (Some(value), Some(Type::Text)) => {
                let pointer = self.context.ptr_type(AddressSpace::default());
                let give = declared(self.module, "sharp_module_give", pointer.fn_type(&[pointer.into()], false));
                let given = self.builder.build_call(give, &[value.into()], "")?.try_as_basic_value().basic();

                given.ok_or(Failure::new("a text has no address"))?
            }
            (Some(value), Some(_)) => value,
            _ => {
                self.builder.build_return(None)?;
                return Ok(());
            }
        };
        self.builder.build_return(Some(&given))?;

        Ok(())
    }

    /// Calls a function of the runtime that takes the one value and gives none.
    fn tell(&self, name: &str, value: BasicMetadataValueEnum<'context>) -> Result<(), Failure> {
        let takes = match value {
            BasicMetadataValueEnum::IntValue(value) => value.get_type().into(),
            _ => self.context.ptr_type(AddressSpace::default()).into(),
        };
        let signature = self.context.void_type().fn_type(&[takes], false);
        self.builder.build_call(declared(self.module, name, signature), &[value], "")?;

        Ok(())
    }

    /// Returns with no value of the method's, which the host doesn't read as it throws.
    fn nothing(&self) -> Result<(), Failure> {
        let none = self.function.get_type().get_return_type().map(|kind| kind.const_zero());
        self.builder.build_return(none.as_ref().map(|value| value as &dyn BasicValue<'context>))?;

        Ok(())
    }

    /// Whether JavaScript's numbers hold the `int`, and each one near it apart.
    fn is_held(&self, number: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let moved = self.builder.build_int_add(number, integer.const_int(MOST, false), "")?;
        let most = integer.const_int(MOST * 2, false);

        Ok(self.builder.build_int_compare(IntPredicate::ULE, moved, most, "")?)
    }

    /// The `int` the host gave as a number. It returns and tells the host where the number is none.
    fn whole(&self, given: FloatValue<'context>, place: u32) -> Result<IntValue<'context>, Failure> {
        let (integer, float) = (self.context.i64_type(), self.context.f64_type());
        let convert = declared(self.module, "llvm.fptosi.sat.i64.f64", integer.fn_type(&[float.into()], false));
        let number = self.builder.build_call(convert, &[given.into()], "")?.try_as_basic_value().basic();
        let number = number.ok_or(Failure::new("a number is missing"))?.into_int_value();
        let back = self.builder.build_signed_int_to_float(number, float, "")?;
        let same = self.builder.build_float_compare(FloatPredicate::OEQ, back, given, "")?;
        let held = self.builder.build_and(same, self.is_held(number)?, "")?;
        let goes_on = self.context.append_basic_block(self.function, "whole");
        let refused = self.context.append_basic_block(self.function, "refused");
        self.builder.build_conditional_branch(held, goes_on, refused)?;
        self.builder.position_at_end(refused);
        // The texts came with their holders, which the method doesn't take now.
        for (text, _) in (0u32..).zip(&self.export.parameters).filter(|(_, passed)| is_text(passed)) {
            let text = self.function.get_nth_param(text).ok_or(Failure::new("an export has no parameter"))?;
            self.tell("sharp_module_drop", text.into_pointer_value().into())?;
        }
        self.refuse(place)?;
        self.builder.position_at_end(goes_on);

        Ok(number)
    }

    /// The `int` a method gives as the host's number. It returns and tells the host where no number holds it.
    fn number(&self, value: IntValue<'context>) -> Result<BasicValueEnum<'context>, Failure> {
        let held = self.is_held(value)?;
        let goes_on = self.context.append_basic_block(self.function, "held");
        let refused = self.context.append_basic_block(self.function, "refused");
        self.builder.build_conditional_branch(held, goes_on, refused)?;
        self.builder.position_at_end(refused);
        self.refuse(u32::MAX)?;
        self.builder.position_at_end(goes_on);

        Ok(self.builder.build_signed_int_to_float(value, self.context.f64_type(), "")?.into())
    }

    fn refuse(&self, place: u32) -> Result<(), Failure> {
        self.tell("sharp_module_refuse", self.context.i32_type().const_int(place.into(), false).into())?;

        self.nothing()
    }
}

/// Writes `program` to `object`, with what it calls of `runtime`, the bitcode of sharp/runtime for WebAssembly. Its host
/// calls `exports`.
///
/// # Errors
///
/// Returns LLVM's message when it refuses the module or can't write the file.
pub fn write_module(program: &Program, exports: &[Export], runtime: &Path, object: &Path) -> Result<(), String> {
    let (triple, machine) = machine()?;
    let context = Context::create();
    let module = context.create_module("program");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    let mut program = program.clone();
    // A body with plain PHP's `yield` stops in itself, as no module has a stack for it.
    for function in &mut program.functions {
        if function.name.windows(YIELDS.len()).any(|part| part == YIELDS) {
            function.yields = Some(Type::Mixed);
        }
    }
    numbers::hold(&mut program);
    let shows = shows_fields(&program);
    letters::hold(&mut program, shows);
    settled::settle(&mut program);
    paused::source(&mut program);
    given::give(&mut program);
    if !finds_by_name(&program) {
        fixed::call(&mut program);
    }
    paused::unpause(&mut program);
    asked::branch(&mut program);
    extend::extend(&mut program);
    spent::spend(&mut program);
    take::take(&mut program);
    let ranges = Ranges::of(&mut program);
    let presence = Presence::of(&program);
    emit(&context, &module, &program, (&ranges, &presence), None, exports).map_err(|failure| failure.0)?;
    let path = |path: &Path| {
        CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "A path holds a zero byte.".to_owned())
    };
    let (runtime, object) = (path(runtime)?, path(object)?);
    let names = CString::new(names(&program)).map_err(|_| "A name holds a zero byte.".to_owned())?;
    let to = (names.as_ptr(), object.as_ptr());

    // SAFETY: the machine and the module are live, and each text ends in zero and outlives the call.
    said(unsafe { sharp_write_module(machine.as_mut_ptr(), module.as_mut_ptr(), runtime.as_ptr(), to.0, to.1) })
}
