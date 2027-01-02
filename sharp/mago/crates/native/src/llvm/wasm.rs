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
use super::declared::Wrapper;
use super::emit;
use super::finds_by_name;
use super::shows_fields;
use crate::alone;
use crate::asked;
use crate::extend;
use crate::fixed;
use crate::given;
use crate::letters;
use crate::mir::CONSTANT;
use crate::mir::Class;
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

/// The methods the runtime itself calls by their names, in small letters, beside those that start with `__`.
const CALLED: [&str; 16] = [
    "accept",
    "count",
    "current",
    "getchildren",
    "getiterator",
    "getoffset",
    "haschildren",
    "jsonserialize",
    "key",
    "next",
    "offsetexists",
    "offsetget",
    "offsetset",
    "offsetunset",
    "rewind",
    "valid",
];

/// What marks a call that declares a part of a class's names: the class's table, without which a module leaves it out.
pub(super) const KEPT_BY: &str = "kept-by";

/// The class's name without its namespace, which the names of its functions start with.
pub(super) fn short(class: &[u8]) -> &[u8] {
    class.rsplit(|byte| *byte == b'.').next().unwrap_or_default()
}

/// The classes of PHP#'s own library that no other class shares its short name with.
fn library(program: &Program) -> impl Iterator<Item = (usize, &Class)> {
    let is_library = |class: &Class| class.name.starts_with(b"Sharp.");
    let others = program.classes.iter().filter(|class| !is_library(class)).map(|class| short(&class.name));
    let others: BTreeSet<&[u8]> = others.collect();
    let all = program.classes.iter().enumerate();

    all.filter(move |(_, class)| is_library(class) && !others.contains(short(&class.name)))
}

/// The classes nothing asks for by their names, so that only code with one of its objects asks for a method: a
/// closure's, and those of PHP#'s own library that no text of the program names and nothing throws.
pub(super) fn kept_by_tables(program: &Program) -> Vec<usize> {
    let words = words(program);
    let is_thrown = |class: &Class| class.above.iter().any(|above| above.ends_with(b"Throwable"));
    let unnamed = library(program)
        .filter(|(_, class)| !is_thrown(class) && !words.contains(&short(&class.name).to_ascii_lowercase()));
    let classes = program.classes.iter().enumerate();
    let closures = classes.filter(|(_, class)| class.name.starts_with(b"lambda@"));

    closures.chain(unnamed).map(|(place, _)| place).collect()
}

/// Each word of each text of the program, in small letters. PHP#'s own library names nothing by a text.
fn words(program: &Program) -> BTreeSet<Vec<u8>> {
    let mut words = BTreeSet::new();
    let library: BTreeSet<&[u8]> = library(program).map(|(_, class)| short(&class.name)).collect();
    for function in &program.functions {
        let class = function.name.windows(2).position(|pair| pair == b"::").map(|end| &function.name[..end]);
        if class.is_some_and(|class| library.contains(class)) {
            continue;
        }
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Text(text)) = node {
                let words_of = text.split(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_' && byte.is_ascii());
                words.extend(words_of.map(<[u8]>::to_ascii_lowercase));
            }
        });
    }

    words
}

/// Leaves out of `wrappers`, which the program calls by their names, each method of PHP#'s own library whose name stands
/// in no text of the program, and what makes an object of a class that none names. So a module doesn't hold all of a
/// library's class because it holds one method of it. Code that lists the methods of a class finds each of them.
pub(super) fn keep_named(program: &Program, wrappers: &mut Vec<Wrapper>) {
    let mut lists = false;
    for function in &program.functions {
        each_in(&function.body, &mut |node| {
            if let Node::Expression(Expression::Runtime(symbol, ..) | Expression::Given(symbol, ..)) = node {
                lists |= symbol.contains("get_class_methods");
            }
        });
    }
    let mut words = words(program);
    if lists || words.iter().any(|word| word.starts_with(b"reflection") || word == b"get_class_methods") {
        return;
    }
    words.extend(CALLED.map(|name| name.as_bytes().to_vec()));
    let library: BTreeSet<&[u8]> = library(program).map(|(_, class)| short(&class.name)).collect();
    let unnamed = kept_by_tables(program).into_iter().map(|class| short(&program.classes[class].name));
    let unnamed: BTreeSet<&[u8]> = unnamed.collect();
    wrappers.retain(|wrapper| {
        let class = wrapper.class.as_slice();
        if wrapper.makes || wrapper.method == b"__construct" {
            return !unnamed.contains(class);
        }
        let name = match wrapper.method.as_slice() {
            [CONSTANT, _, name @ ..] | name => name.to_ascii_lowercase(),
        };

        !library.contains(class) || name.starts_with(b"__") || words.contains(&name)
    });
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

/// Whether the program calls or names one of PHP's functions whose name starts with one of `starts`.
pub(super) fn names_any(module: &Module<'_>, program: &Program, starts: &[&str]) -> bool {
    let is_one = |name: &str| starts.iter().any(|start| name.starts_with(start));
    let calls = module.get_functions().any(|function| {
        let name = function.get_name().to_string_lossy();
        let called = ["sharp_row_", "sharp_php_"].iter().find_map(|start| name.strip_prefix(start));

        called.is_some_and(is_one) && function.as_global_value().as_pointer_value().get_first_use().is_some()
    });

    calls || names(program).lines().any(is_one)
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

/// The module and the name of each function the WebAssembly at `bytes` imports, or none where they are no module.
fn imports(bytes: &[u8]) -> Option<Vec<(String, String)>> {
    fn number(bytes: &mut &[u8]) -> Option<usize> {
        let mut found = 0;
        for place in 0..5 {
            let (&byte, rest) = bytes.split_first()?;
            *bytes = rest;
            found |= usize::from(byte & 127) << (7 * place);
            if byte < 128 {
                return Some(found);
            }
        }

        None
    }
    fn text(bytes: &mut &[u8]) -> Option<String> {
        let length = number(bytes)?;
        let (text, rest) = bytes.split_at_checked(length)?;
        *bytes = rest;

        String::from_utf8(text.to_vec()).ok()
    }
    /// The number of the section that holds the imports.
    const IMPORTS: u8 = 2;
    let mut rest = bytes.strip_prefix(b"\0asm\x01\0\0\0")?;
    while let Some((&section, mut next)) = rest.split_first() {
        let length = number(&mut next)?;
        let (mut held, after) = next.split_at_checked(length)?;
        if section != IMPORTS {
            rest = after;
            continue;
        }

        let mut found = Vec::new();
        for _ in 0..number(&mut held)? {
            found.push((text(&mut held)?, text(&mut held)?));
            // A module imports functions alone: a zero and the number of the signature.
            held = held.strip_prefix(&[0])?;
            number(&mut held)?;
        }

        return Some(found);
    }

    Some(Vec::new())
}

/// What a program calls that no module has, by the start of the runtime's name for it.
const ABSENT: [(&str, &str); 5] = [
    ("sharp_request_", "a web server"),
    ("sharp_run_", "processes"),
    ("sharp_signal_", "signals"),
    ("sharp_resolve", "DNS"),
    ("sharp_require", "PHP files read while it runs"),
];

/// Writes the JavaScript that starts the linked `module` and calls its `exports` beside it.
///
/// # Errors
///
/// Returns a message, and removes the module, where the program calls what no module has. Returns one too where a file
/// can't be read or written.
pub fn finish_module(exports: &[Export], module: &Path) -> Result<(), String> {
    let failed = |path: &Path, error: &std::io::Error| format!("{}: {error}", path.display());
    let bytes = std::fs::read(module).map_err(|error| failed(module, &error))?;
    let imported = imports(&bytes).ok_or_else(|| format!("{}: lld wrote no module.", module.display()))?;
    let absent: BTreeSet<String> = imported
        .iter()
        .filter(|(from, _)| from != "sharp")
        .map(|(_, name)| {
            let known = ABSENT.iter().find(|(start, _)| name.starts_with(start)).map(|(_, what)| (*what).to_owned());

            known.unwrap_or_else(|| match name.strip_prefix("sharp_php_") {
                Some(function) => format!("{function}()"),
                None => name.clone(),
            })
        })
        .collect();
    if !absent.is_empty() {
        std::fs::remove_file(module).map_err(|error| failed(module, &error))?;
        let absent: Vec<String> = absent.into_iter().collect();

        return Err(format!("A WebAssembly module has none of what this program calls: {}.", absent.join(", ")));
    }
    let script = module.with_extension("js");
    let names: Vec<&str> = imported.iter().map(|(_, name)| name.as_str()).collect();

    std::fs::write(&script, javascript(exports, &names)).map_err(|error| failed(&script, &error))
}

/// The JavaScript that gives a module the functions it `imports` and calls its `exports`. A line of sharp.js that starts
/// with `//?` names what the ones after it are for, and a module that needs none of it has them not.
fn javascript(exports: &[Export], imports: &[&str]) -> String {
    let passed = || exports.iter().flat_map(|export| &export.parameters);
    let needed = |name: &str| match name {
        "exports" => !exports.is_empty(),
        "numbers" => passed().any(|passed| matches!(passed.kind, Type::Int | Type::Float)),
        "booleans" => passed().any(|passed| matches!(passed.kind, Type::Bool)),
        "takes" => passed().any(is_text),
        "gives" => exports.iter().any(|export| export.returns.as_ref().is_some_and(is_text)),
        "files" => imports.iter().any(|import| import.starts_with("file_")),
        _ => imports.contains(&name),
    };
    let mut keeps = true;
    let mut kept = String::new();
    for line in include_str!("../../../../../runtime/wasm/sharp.js").lines() {
        if let Some(names) = line.trim_start().strip_prefix("//?") {
            keeps = names.is_empty() || names.split_whitespace().any(needed);
        } else if keeps && line == "/* files */" {
            kept.push_str(include_str!("../../../../../runtime/wasm/files.js"));
        } else if keeps && line.trim_start() == "/* methods */" {
            kept.extend(exports.iter().map(method));
        } else if keeps {
            kept.push_str(line);
            kept.push('\n');
        }
    }

    kept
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
    alone::enter(&mut program);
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
