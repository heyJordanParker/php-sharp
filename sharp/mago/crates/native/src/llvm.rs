//! Writes a middle form program as the objects of its units for this machine, in one archive.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::CStr;
use std::path::Path;

use inkwell::AddressSpace;
use inkwell::AtomicOrdering;
use inkwell::AtomicRMWBinOp;
use inkwell::FloatPredicate;
use inkwell::IntPredicate;
use inkwell::OptimizationLevel;
use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::debug_info::AsDIScope;
use inkwell::debug_info::DebugInfoBuilder;
use inkwell::intrinsics::Intrinsic;
use inkwell::llvm_sys::support::LLVMParseCommandLineOptions;
use inkwell::module::Linkage;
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
use inkwell::types::StructType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::FloatValue;
use inkwell::values::FunctionValue;
use inkwell::values::IntValue;
use inkwell::values::PhiValue;
use inkwell::values::PointerValue;
use inkwell::values::StructValue;
use mago_hash::HashMap;

use crate::link::MACOS;
use crate::mir;
use crate::mir::Binary;
use crate::mir::CaseValue;
use crate::mir::Catch;
use crate::mir::Class;
use crate::mir::ClassId;
use crate::mir::Element;
use crate::mir::Exception;
use crate::mir::Expression;
use crate::mir::Function;
use crate::mir::FunctionId;
use crate::mir::Item;
use crate::mir::Local;
use crate::mir::MixedOperator;
use crate::mir::Part;
use crate::mir::Place;
use crate::mir::Program;
use crate::mir::Site;
use crate::mir::Statement;
use crate::mir::Type;
use crate::mir::Unary;
use crate::mir::Unset;

mod any;
mod borrow;
mod coroutine;
mod cycles;
mod declared;
mod facts;
mod goto;
mod keys;
mod lambdas;
mod layouts;
mod parse;
mod trace;
mod units;
mod web;

pub use layouts::Measured;
pub use layouts::measured;

/// Why a program can't be written: what LLVM refuses, or what the front end should not have written.
struct Failure(String);

impl Failure {
    fn new(message: &str) -> Self {
        Self(message.to_owned())
    }
}

impl From<BuilderError> for Failure {
    fn from(error: BuilderError) -> Self {
        Self(error.to_string())
    }
}

const OVERFLOW: (Exception, &str) = (Exception::Overflow, "Integer overflow");
const DIVISION: (Exception, &str) = (Exception::DivideByZero, "Division by zero");
const MODULO: (Exception, &str) = (Exception::DivideByZero, "Modulo by zero");
const SHIFT: (Exception, &str) = (Exception::Overflow, "Bit shift by negative number");
const POWER: (Exception, &str) = (Exception::Overflow, "Integer raised to a negative power");

/// Writes `program` to `object`, an archive of the objects of its units, each optimized at `-O2`. The archive's
/// `main` calls the program's and returns its exit code.
///
/// # Errors
///
/// Returns LLVM's message when it refuses the module or can't write the file.
pub fn write_object(program: &Program, object: &Path) -> Result<(), String> {
    write(program, None, object)
}

/// Writes the object of a web program, which serves with `settings`, the bytes of its `server.json`.
///
/// # Errors
///
/// As [`write_object`].
pub fn write_web_object(program: &Program, settings: &[u8], object: &Path) -> Result<(), String> {
    write(program, Some(settings), object)
}

/// The machine the executable runs on, and its target triple.
/// Sets LLVM's own options once, before any code is written.
static OPTIONS: std::sync::Once = std::sync::Once::new();

fn machine() -> Result<(TargetTriple, TargetMachine), String> {
    Target::initialize_native(&InitializationConfig::default())?;
    OPTIONS.call_once(|| {
        let options = [c"sharp", c"-enable-tail-merge=false", c"-enable-misched=false", c"-enable-post-misched=false"]
            .map(CStr::as_ptr);
        // SAFETY: the options are NUL-terminated and outlive the call, and LLVM reads them once, here.
        unsafe { LLVMParseCommandLineOptions(4, options.as_ptr(), std::ptr::null()) };
    });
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

    Ok((triple, machine))
}

fn write(program: &Program, settings: Option<&[u8]>, object: &Path) -> Result<(), String> {
    let (triple, machine) = machine()?;
    let context = Context::create();
    let module = context.create_module("program");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    let traces = emit(&context, &module, program, settings).map_err(|failure| failure.0)?;

    // The check's time grows faster than the module, so a release build leaves it out, as rustc does.
    if cfg!(debug_assertions) {
        module.verify().map_err(|message| message.to_string())?;
    }

    units::write(module, &traces.into_listed(), object)
}

fn value_type(context: &Context, kind: Type) -> BasicTypeEnum<'_> {
    match kind {
        Type::Int => context.i64_type().into(),
        Type::Float => context.f64_type().into(),
        Type::Bool => context.bool_type().into(),
        Type::Object
        | Type::Text
        | Type::List(_)
        | Type::Table { .. }
        | Type::Function(_)
        | Type::Tuple(_)
        | Type::Async
        | Type::Array => context.ptr_type(AddressSpace::default()).into(),
        Type::Mixed => layouts::any(context).into(),
        Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => {
            let held = match kind {
                Type::MaybeInt => context.i64_type().into(),
                Type::MaybeFloat => context.f64_type().into(),
                _ => BasicTypeEnum::from(context.bool_type()),
            };
            context.struct_type(&[held, context.bool_type().into()], false).into()
        }
    }
}

/// Whether working the expression out changes no local and runs none of the program's code.
fn steady(expression: &Expression) -> bool {
    match expression {
        Expression::Local(_) | Expression::Text(_) | Expression::Int(_) | Expression::Bool(_) => true,
        Expression::Boxed(_, value) => steady(value),
        _ => false,
    }
}

/// Whether the runtime's function may run the program's code or throw.
fn runs_code(symbol: &str) -> bool {
    matches!(
        symbol,
        "sharp_property_set"
            | "sharp_shared_set"
            | "sharp_property_write"
            | "sharp_property_remove"
            | "sharp_unpack"
            | "sharp_constant"
            | "sharp_constant_of"
            | "sharp_define"
            | "sharp_exit"
            | "sharp_json_decode_as"
            | "sharp_spread"
            | "sharp_call_spread"
            | "sharp_new_spread"
            | "sharp_method_target"
            | "sharp_debug_backtrace"
            | "sharp_arguments_at"
            | "sharp_debug_print_backtrace"
            | "sharp_include_global"
            | "sharp_load_class"
            | "sharp_clone_object"
            | "sharp_extract"
            | "sharp_generator"
            | "sharp_suspend"
            | "sharp_suspend_pair"
            | "sharp_suspend_from"
            | "sharp_object_equals"
            | "sharp_zone_offsets"
    ) || symbol.starts_with("sharp_offset_")
}

/// Whether a value is a PHP value of any type, the one struct of two words.
fn is_mixed(value: BasicValueEnum<'_>) -> bool {
    let BasicValueEnum::StructValue(held) = value else {
        return false;
    };

    held.get_type()
        .get_field_type_at_index(1)
        .is_some_and(|kind| matches!(kind, BasicTypeEnum::IntType(integer) if integer.get_bit_width() == 64))
}

/// The least tag of a value of any type that is a counted object, as sharp/runtime writes it.
const COUNTED_TAG: u64 = 4;

/// The functions of sharp/runtime a program calls.
#[derive(Clone, Copy)]
struct Runtime<'context> {
    write: FunctionValue<'context>,
    write_int: FunctionValue<'context>,
    begin_line: FunctionValue<'context>,
    end_line: FunctionValue<'context>,
    cycle_root: FunctionValue<'context>,
    cycle_forget: FunctionValue<'context>,
    app_written: FunctionValue<'context>,
    uncaught: FunctionValue<'context>,
    shutdown: FunctionValue<'context>,
    paused: FunctionValue<'context>,
    resumed: FunctionValue<'context>,
    pending_throw: FunctionValue<'context>,
    text_length: FunctionValue<'context>,
    pending_take: FunctionValue<'context>,
    paused_end: FunctionValue<'context>,
    out_of_memory: FunctionValue<'context>,
    allocate: FunctionValue<'context>,
    free: FunctionValue<'context>,
    join: FunctionValue<'context>,
    int_to_text: FunctionValue<'context>,
    text_equals: FunctionValue<'context>,
    text_compare: FunctionValue<'context>,
    exception_class: FunctionValue<'context>,
    exception_class_value: FunctionValue<'context>,
    /// What locks the slots of a class's statics to read one or to change one, and what ends each.
    statics_read: FunctionValue<'context>,
    statics_read_end: FunctionValue<'context>,
    statics_write: FunctionValue<'context>,
    statics_write_end: FunctionValue<'context>,
    /// By [`Element`]: what builds a list, and what adds to one.
    lists: [FunctionValue<'context>; 4],
    adds: [FunctionValue<'context>; 4],
    joins: [FunctionValue<'context>; 4],
    sets: [FunctionValue<'context>; 4],
    undefined_key: FunctionValue<'context>,
    record: FunctionValue<'context>,
    tables: Tables<'context>,
    arrays: Arrays<'context>,
}

/// The most calls one function that declares the program's names holds. Code generation takes more than twice as long for
/// twice the calls in one function, and a program of packages declares 100,000 names.
const DECLARATIONS: usize = 1000;

/// Declares the names of a program in functions of `DECLARATIONS` calls each, which `declare.names` calls in turn.
struct Declarations<'context> {
    builder: Builder<'context>,
    chunks: Vec<FunctionValue<'context>>,
    calls: usize,
}

impl<'context> Declarations<'context> {
    fn new(context: &'context Context) -> Self {
        Declarations { builder: context.create_builder(), chunks: Vec::new(), calls: DECLARATIONS }
    }

    /// Calls `function`, in a new function of its own once the last one holds `DECLARATIONS` calls.
    fn call(
        &mut self,
        context: &'context Context,
        module: &Module<'context>,
        function: FunctionValue<'context>,
        arguments: &[BasicMetadataValueEnum<'context>],
    ) -> Result<(), BuilderError> {
        if self.calls == DECLARATIONS {
            if !self.chunks.is_empty() {
                self.builder.build_return(None)?;
            }
            let name = format!("declare.names.{}", self.chunks.len());
            let chunk = module.add_function(&name, context.void_type().fn_type(&[], false), Some(Linkage::Internal));
            // The body of the function that calls it would take the calls back, as one function again.
            chunk.add_attribute(
                AttributeLoc::Function,
                context.create_enum_attribute(Attribute::get_named_enum_kind_id("noinline"), 0),
            );
            self.builder.position_at_end(context.append_basic_block(chunk, "entry"));
            self.chunks.push(chunk);
            self.calls = 0;
        }
        self.builder.build_call(function, arguments, "")?;
        self.calls += 1;

        Ok(())
    }

    /// Ends the last function, and makes `constructor` call each in the order they were written.
    fn finish(self, context: &'context Context, constructor: FunctionValue<'context>) -> Result<(), BuilderError> {
        if !self.chunks.is_empty() {
            self.builder.build_return(None)?;
        }
        self.builder.position_at_end(context.append_basic_block(constructor, "entry"));
        for chunk in &self.chunks {
            self.builder.build_call(*chunk, &[], "")?;
        }
        self.builder.build_return(None)?;

        Ok(())
    }
}

fn emit<'context>(
    context: &'context Context,
    module: &Module<'context>,
    program: &Program,
    settings: Option<&[u8]>,
) -> Result<trace::Traces<'context>, Failure> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let nothing = context.void_type();
    let text = [pointer.into(), integer.into()];
    let lists = ["sharp_list_words", "sharp_list_bytes", "sharp_list_references", "sharp_list_mixed"]
        .map(|name| module.add_function(name, pointer.fn_type(&text, false), None));
    let joins =
        ["sharp_list_join_words", "sharp_list_join_bytes", "sharp_list_join_references", "sharp_list_join_mixed"]
            .map(|name| module.add_function(name, pointer.fn_type(&[pointer.into(), pointer.into()], false), None));
    let adds = [
        ("sharp_list_add_word", integer.into()),
        ("sharp_list_add_byte", context.bool_type().into()),
        ("sharp_list_add_reference", pointer.into()),
        ("sharp_list_add_mixed", pointer.into()),
    ]
    .map(|(name, value): (&str, BasicMetadataTypeEnum<'context>)| {
        module.add_function(name, nothing.fn_type(&[pointer.into(), value], false), None)
    });
    let sets = [
        ("sharp_list_set_word", integer.into()),
        ("sharp_list_set_byte", context.bool_type().into()),
        ("sharp_list_set_reference", pointer.into()),
        ("sharp_list_set_mixed", pointer.into()),
    ]
    .map(|(name, value): (&str, BasicMetadataTypeEnum<'context>)| {
        module.add_function(name, nothing.fn_type(&[pointer.into(), integer.into(), value], false), None)
    });
    // A web program counts what it holds against its heap-hard-limit.
    let [allocate, free] = allocator(
        context,
        module,
        if settings.is_some() { ["sharp_budget_malloc", "sharp_budget_free"] } else { ["mi_malloc", "mi_free"] },
    );
    let slots = |name| module.add_function(name, nothing.fn_type(&[pointer.into()], false), None);
    let runtime = Runtime {
        statics_read: slots("sharp_statics_read"),
        statics_read_end: slots("sharp_statics_read_end"),
        statics_write: slots("sharp_statics_write"),
        statics_write_end: slots("sharp_statics_write_end"),
        sets,
        lists,
        adds,
        joins,
        tables: Tables::new(context, module),
        arrays: Arrays::new(context, module),
        record: module.add_function(
            "sharp_record",
            nothing.fn_type(&[integer.into(), pointer.into(), pointer.into(), integer.into()], false),
            None,
        ),
        undefined_key: module.add_function("sharp_text_undefined_key", pointer.fn_type(&[integer.into()], false), None),
        write: module.add_function("sharp_console_write", nothing.fn_type(&text, false), None),
        write_int: module.add_function("sharp_console_write_int", nothing.fn_type(&[integer.into()], false), None),
        begin_line: module.add_function("sharp_console_begin_line", nothing.fn_type(&[], false), None),
        end_line: module.add_function("sharp_console_end_line", nothing.fn_type(&[], false), None),
        cycle_root: module.add_function("sharp_cycle_root", nothing.fn_type(&[pointer.into()], false), None),
        cycle_forget: module.add_function("sharp_cycle_forget", nothing.fn_type(&[pointer.into()], false), None),
        app_written: module.add_function(
            "sharp_app_written",
            nothing.fn_type(&[pointer.into(), pointer.into()], false),
            None,
        ),
        uncaught: module.add_function("sharp_uncaught", nothing.fn_type(&[pointer.into()], false), None),
        shutdown: module.add_function("sharp_shutdown", nothing.fn_type(&[], false), None),
        paused: module.add_function("sharp_paused", nothing.fn_type(&[pointer.into(), pointer.into()], false), None),
        resumed: module.add_function("sharp_resumed", nothing.fn_type(&[pointer.into()], false), None),
        pending_throw: module.add_function("sharp_pending_throw", nothing.fn_type(&[pointer.into()], false), None),
        pending_take: module.add_function("sharp_pending_take", pointer.fn_type(&[], false), None),
        paused_end: module.add_function("sharp_paused_end", nothing.fn_type(&[], false), None),
        out_of_memory: module.add_function("sharp_out_of_memory", nothing.fn_type(&[], false), None),
        allocate,
        free,
        join: module.add_function("sharp_text_join", pointer.fn_type(&text, false), None),
        int_to_text: module.add_function("sharp_text_int", pointer.fn_type(&[integer.into()], false), None),
        exception_class: module.add_function("sharp_exception_class", pointer.fn_type(&[pointer.into()], false), None),
        exception_class_value: module.add_function(
            "sharp_exception_class_value",
            pointer.fn_type(&[pointer.into()], false),
            None,
        ),
        text_equals: text_equals(context, module)?,
        text_length: text_length(context, module)?,
        text_compare: module.add_function(
            "sharp_text_compare",
            integer.fn_type(&[pointer.into(), pointer.into()], false),
            None,
        ),
    };
    let wrappers = declared::wrappers(program);
    let readers: Vec<_> = (0..program.classes.len()).map(|class| declared::readers(program, class)).collect();
    let counting = Counting::new(context, module, &runtime, false)?;
    // The counts of the copy that `parallel()` runs.
    let atomic = Counting::new(context, module, &runtime, true)?;
    let mut classes = program
        .classes
        .iter()
        .map(|class| {
            let header = if class.exception.is_some() { EXCEPTION_HEADER } else { HEADER + u32::from(class.numbered) };
            let name = String::from_utf8_lossy(&class.name);
            counting.class(&name, header, class)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let functions: Vec<_> = program.functions.iter().map(|function| declare(context, module, function)).collect();
    // A class's table holds the function that frees an object, the one that visits what it holds, or null when it takes
    // part in no cycle, what `Json.encode` writes for it, or null, how it is compared as a key, or null, its class
    // value, or null, the function that frees it
    // while its holders are counted atomically, then the method of each interface slot, and in a program that runs a
    // `parallel()` the copy of each.
    let literal = literal_table(context, module)?;
    let facts = facts::write(context, module, literal, &program.facts);
    let mut described = Vec::with_capacity(program.classes.len());
    // Where each description names the one `Json.encode` reads while a `parallel()` runs, and its class.
    let mut descriptions = Vec::new();
    for (index, (class, layout)) in program.classes.iter().zip(&mut classes).enumerate() {
        let json = match (&class.json, class.writes) {
            (None, None) => pointer.const_null(),
            (json, writes) => {
                let other = module.add_global(pointer, None, "json.shared").as_pointer_value();
                let plain = |id: FunctionId| functions[id.0];
                let lent = counting.release;
                let held = any::described(context, module, layout, json.as_ref(), writes, &plain, lent, other)?;
                descriptions.push((index, other, held));
                held
            }
        };
        let value = class
            .value
            .as_ref()
            .map_or_else(|| pointer.const_null(), |text| literal_object(context, module, literal, text));
        let numbered = context.i64_type().const_int(class.numbered.into(), false).const_to_pointer(pointer);
        let drop_entry = layout.drop.as_global_value().as_pointer_value();
        // The table is written once the copy is, and takes the place of this one.
        layout.table = module.add_global(pointer, None, "table").as_pointer_value();
        described.push([drop_entry, layout.visit, numbered, json, pointer.const_null(), value]);
        layout.late.clone_from(&class.late);
        layout.shared = settings.is_some() && class.shared;
        // A case's object lives as long as the program, so its count starts where no release can end it.
        for values in &class.cases {
            let count = context.i64_type().const_int(1 << 62, false);
            let mut fields: Vec<BasicValueEnum<'context>> = vec![count.into(), layout.table.into()];
            fields.extend(class.numbered.then(|| BasicValueEnum::from(context.i64_type().const_zero())));
            // A field the case gives no value, as each of a class's statics, starts as zero or null.
            fields.extend(layout.fields.iter().enumerate().map(|(index, kind)| match values.get(index) {
                Some(CaseValue::Int(value)) if *kind == Type::Bool => {
                    context.bool_type().const_int(u64::from(*value != 0), false).into()
                }
                Some(CaseValue::Int(value)) => context.i64_type().const_int(value.cast_unsigned(), false).into(),
                Some(CaseValue::Text(text)) => literal_object(context, module, literal, text).into(),
                None => value_type(context, *kind).const_zero(),
            }));
            let case = module.add_global(layout.object, None, "case");
            case.set_initializer(&layout.object.const_named_struct(&fields));
            case.set_linkage(Linkage::Private);
            layout.cases.push(case.as_pointer_value());
        }
    }
    let numbered = program.classes.iter().any(|class| class.numbered);
    let exception = ExceptionLayout::new(context, module, &counting, &atomic, numbered)?;
    // Only a paused body's `finally` and a `__destruct` run as an object is released, so only a program with one looks
    // for what it threw.
    let closes = program.classes.iter().any(|class| class.destructs)
        || program.functions.iter().any(|function| function.yields.is_some() && has_finally(&function.body));
    let copies = Copies::new(context, module, program);
    let constructors = borrow::constructors(program);
    let written_fields = borrow::written(program, &constructors);
    let lambdas = lambdas::known(program);
    let traces = trace::Traces::new(module);
    for (function, value) in program.functions.iter().zip(&functions) {
        traces.declare(context, *value, function);
    }
    let writer = |id, value| Writer {
        id,
        lambdas: &lambdas,
        copies: &copies,
        shared: false,
        context,
        module,
        debug: traces.builder(),
        builder: context.create_builder(),
        function: value,
        runtime,
        functions: &functions,
        counting: &counting,
        classes: &classes,
        declared: &program.classes,
        objects: Vec::new(),
        locals: Vec::new(),
        kinds: Vec::new(),
        scopes: Vec::new(),
        jumps: goto::Jumps::default(),
        kept: Vec::new(),
        locked: Vec::new(),
        mark: 0,
        site: None,
        called_at: None,
        exception: &exception,
        literal,
        facts,
        coroutine: None,
        lender: None,
        framed: false,
        name: &[],
        served: settings.is_some(),
        closes,
        closing: false,
        unwinds: Cell::new(None),
    };
    for (id, (function, value)) in program.functions.iter().zip(&functions).enumerate() {
        let lender = Some(borrow::Lender::new(function, constructors.contains(&id), false, &written_fields[id]));
        let written = Writer { lender, ..writer(id, *value) };
        // Every call of a function with a subprogram says where it is, also those before its first line.
        written.located(0);
        written.write(function)?;
    }
    // Only a `parallel()` asks for a copy as the program is written, and only then does a run's thread call anything.
    let shares = copies.written.iter().any(|copy| copy.get().is_some());
    // Only a program that runs text, calls a method by name, or has the runtime throw an exception by its class's name
    // is called by name. `main` declares the names before anything else, since not every platform runs a list of
    // constructors.
    let mut names_declared = None;
    let by_name = [
        "sharp_eval",
        "sharp_include",
        "sharp_include_global",
        "sharp_require",
        "sharp_call_method",
        "sharp_call_static",
        "sharp_new_built_in",
        "sharp_offset_get",
        "sharp_offset_isset",
        "sharp_offset_set",
        "sharp_object_offset_set",
        "sharp_iterator",
        "sharp_offset_push",
        "sharp_offset_unset",
        "sharp_offset_count",
        "sharp_offset_count_mode",
        "sharp_call_value",
        "sharp_call_spread",
        "sharp_new_spread",
        "sharp_spread",
        "sharp_method_target",
        "sharp_property",
        "sharp_property_isset",
        "sharp_new_of",
        "sharp_load_class",
        "sharp_constant_of",
        "sharp_clone_object",
        "sharp_generator",
        "sharp_suspend",
        "sharp_suspend_pair",
        "sharp_suspend_from",
        "sharp_callable",
        "sharp_callable_method",
        "sharp_callable_value",
        "sharp_property_set",
        "sharp_property_write",
        "sharp_unpack",
        "sharp_library_row",
        "sharp_variable",
        "sharp_look_step",
    ];
    let checks_classes = ["sharp_check_classes", "sharp_instance_of_named"].iter().any(|name| {
        let held = module.get_function(name);
        held.is_some_and(|held| held.as_global_value().as_pointer_value().get_first_use().is_some())
    });
    if checks_classes || by_name.iter().any(|name| module.get_function(name).is_some()) {
        let constructor = module.add_function("declare.names", nothing.fn_type(&[], false), Some(Linkage::Internal));
        let mut declaring = Declarations::new(context);
        let names = writer(usize::MAX, constructor);
        let shape = [pointer.into(); 6];
        let declare_class = module.add_function("sharp_declare_class", nothing.fn_type(&shape, false), None);
        let byte = context.i8_type();
        let six = [pointer.into(), pointer.into(), pointer.into(), pointer.into(), byte.into(), pointer.into()];
        let declare_method = module.add_function("sharp_declare_method", nothing.fn_type(&six, false), None);
        let restricted = program.classes.iter().flat_map(|class| class.restricted.iter().copied());
        let restricted: std::collections::BTreeMap<usize, u8> =
            restricted.map(|(function, held)| (function.0, held)).collect();
        // The visibility, with the high bit for a method that takes its object first.
        let shape = |place: usize| {
            let instance = wrappers.iter().any(|wrapper| wrapper.place == place && wrapper.instance);
            let visibility = *restricted.get(&place).unwrap_or(&0);
            byte.const_int(u64::from(visibility) | if instance { 0x80 } else { 0 }, false)
        };
        let held = [pointer.into(), pointer.into(), byte.into(), pointer.into(), pointer.into(), pointer.into()];
        let declare_constant = module.add_function("sharp_declare_constant", nothing.fn_type(&held, false), None);
        let three = [pointer.into(), pointer.into(), integer.into()];
        let declare_fields = module.add_function("sharp_declare_fields", nothing.fn_type(&three, false), None);
        // What a name calls has its copy too, and a call on a run's thread picks it.
        let written = |function: &Function, shared: bool| -> Result<FunctionValue<'context>, Failure> {
            let value = declared::declared(context, module, function);
            // What a wrapper inlines stays in a trace only where the wrapper says its own calls' places, and only
            // the table of names calls one, which says none.
            traces.declare(context, value, function);
            let kept = context.create_enum_attribute(Attribute::get_named_enum_kind_id("noinline"), 0);
            value.add_attribute(AttributeLoc::Function, kept);
            let writer = writer(usize::MAX, value);
            let writer = if shared { Writer { shared, counting: &atomic, ..writer } } else { writer };
            writer.located(0);
            writer.write(function)?;

            Ok(value)
        };
        let mut methods = Vec::new();
        for wrapper in &wrappers {
            let Some(all) = wrapper.functions.last() else {
                continue;
            };
            let taken = &all.locals[..all.parameters];
            let signature = wrapper.signature.as_ref().map(|signature| {
                let first = taken.len() + 1 - signature.split(|byte| *byte == b'\n').count();

                (names.literal(signature), first)
            });
            let called = |shared: bool| -> Result<PointerValue<'context>, Failure> {
                let values = wrapper.functions.iter().map(|function| written(function, shared));
                let values = values.collect::<Result<Vec<_>, _>>()?;

                declared::called(context, module, &values, signature, taken, wrapper.makes)
            };
            let mut held = called(false)?;
            if shares {
                held = declared::either(context, module, held, called(true)?)?;
            }
            methods.push((wrapper, held));
        }
        let by_place: HashMap<usize, usize> =
            methods.iter().enumerate().map(|(at, (wrapper, _))| (wrapper.place, at)).collect();
        let by_class: HashMap<&[u8], usize> = methods
            .iter()
            .enumerate()
            .filter(|(_, (wrapper, _))| wrapper.method == declared::MAKES)
            .map(|(at, (wrapper, _))| (wrapper.class.as_slice(), at))
            .collect();
        let two = [pointer.into(), pointer.into()];
        let declare_interfaces = module.add_function("sharp_declare_interfaces", nothing.fn_type(&two, false), None);
        let declare_uses = module.add_function("sharp_declare_uses", nothing.fn_type(&two, false), None);
        for (index, (class, layout)) in program.classes.iter().zip(&classes).enumerate() {
            let name = names.literal(&class.name);
            if class.interface {
                let above = names.literal(&class.above.join(&b'|'));
                declaring.call(context, module, declare_interfaces, &[name.into(), above.into()])?;
                continue;
            }
            let builder_of = by_class.get(class.spelled()).map(|at| &methods[*at]);
            let make = builder_of.map_or_else(|| pointer.const_null(), |(_, called)| *called);
            let parent = names.literal(&class.parent);
            let above = names.literal(&class.above.join(&b'|'));
            let none = pointer.const_null().into();
            let arguments = [name.into(), layout.table.into(), make.into(), none, parent.into(), above.into()];
            declaring.call(context, module, declare_class, &arguments)?;
            for (used, traits) in &class.uses {
                let arguments = [names.literal(used).into(), names.literal(&traits.join(&b'|')).into()];
                declaring.call(context, module, declare_uses, &arguments)?;
            }
            let mut fields = Vec::new();
            for (at, reader) in &readers[index] {
                let Some(property) = class.properties.get(*at).filter(|property| !property.name.is_empty()) else {
                    continue;
                };
                let mut read = declared::read(context, module, written(reader, false)?, counting.retain)?;
                if shares {
                    let copy = declared::read(context, module, written(reader, true)?, atomic.retain)?;
                    read = declared::either(context, module, read, copy)?;
                }
                let written_by = declared::writer(program, index, *at).ok_or(Failure::new("a field has no place"))?;
                let called = |shared| {
                    let values = [written(&written_by, shared)?];
                    declared::called(context, module, &values, None, &written_by.locals, false)
                };
                let mut write = called(false)?;
                if shares {
                    write = declared::either(context, module, write, called(true)?)?;
                }
                let visibility = context.i8_type().const_int(u64::from(property.visibility), false);
                let held = [names.literal(&property.name).into(), names.literal(&property.declared_by).into()];
                let written_as = names.literal(&property.written).into();
                let takes = names.literal(&property.takes).into();
                let state = context.i8_type().const_int(u64::from(property.state), false).into();
                let writers = context.i8_type().const_int(u64::from(property.writers), false).into();
                let strict = context.i8_type().const_int(u64::from(property.strict), false).into();
                let shape = [
                    held[0],
                    held[1],
                    visibility.into(),
                    read.into(),
                    written_as,
                    write.into(),
                    takes,
                    state,
                    writers,
                    strict,
                ];
                fields.push(context.const_struct(&shape, false));
            }
            if let Some(first) = fields.first() {
                let held = first.get_type().const_array(&fields);
                let global = module.add_global(held.get_type(), None, "fields");
                global.set_initializer(&held);
                global.set_constant(true);
                global.set_linkage(Linkage::Private);
                let count = integer.const_int(fields.len() as u64, false);
                let arguments = [name.into(), global.as_pointer_value().into(), count.into()];
                declaring.call(context, module, declare_fields, &arguments)?;
            }
        }
        for class in &program.classes {
            for (method, function) in &class.inherited {
                let found = by_place.get(&function.0).map(|at| &methods[*at]);
                let Some((wrapper, called)) = found else {
                    continue;
                };
                if let [mir::CONSTANT, held, name @ ..] = method.as_slice() {
                    let shape = byte.const_int(u64::from(*held), false);
                    let (class, declared_by) = (names.literal(&class.name), names.literal(&wrapper.class));
                    let arguments = [
                        class.into(),
                        names.literal(name).into(),
                        shape.into(),
                        declared_by.into(),
                        (*called).into(),
                        pointer.const_null().into(),
                    ];
                    declaring.call(context, module, declare_constant, &arguments)?;
                    continue;
                }
                let (class, method) = (names.literal(&class.name), names.literal(method));
                let arguments = [
                    class.into(),
                    method.into(),
                    (*called).into(),
                    pointer.const_null().into(),
                    shape(function.0).into(),
                    names.literal(&wrapper.class).into(),
                ];
                declaring.call(context, module, declare_method, &arguments)?;
            }
        }
        // A text the program runs lets go of what it holds as its statements end only where a class has a destructor.
        if program.classes.iter().any(|class| class.destructs) {
            let declare = module.add_function("sharp_declare_destructors", nothing.fn_type(&[], false), None);
            declaring.call(context, module, declare, &[])?;
        }
        let three_pointers = [pointer.into(); 3];
        let declare_function = nothing.fn_type(&three_pointers, false);
        let declare_function = module.add_function("sharp_declare_free_function", declare_function, None);
        let declare_signature = nothing.fn_type(&three_pointers, false);
        let declare_signature = module.add_function("sharp_declare_signature", declare_signature, None);
        for (wrapper, called) in methods {
            if let Some(signature) = &wrapper.signature {
                let parts = [wrapper.class.as_slice(), &wrapper.method, signature];
                declaring.call(context, module, declare_signature, &parts.map(|part| names.literal(part).into()))?;
            }
            if wrapper.class.is_empty() {
                let name = names.literal(&wrapper.method);
                let arguments = [name.into(), called.into(), pointer.const_null().into()];
                declaring.call(context, module, declare_function, &arguments)?;
                continue;
            }
            if let [mir::CONSTANT, held, name @ ..] = wrapper.method.as_slice() {
                let shape = byte.const_int(u64::from(*held), false);
                let class = names.literal(&wrapper.class);
                let arguments = [
                    class.into(),
                    names.literal(name).into(),
                    shape.into(),
                    class.into(),
                    called.into(),
                    pointer.const_null().into(),
                ];
                declaring.call(context, module, declare_constant, &arguments)?;
                continue;
            }
            let (class, method) = (names.literal(&wrapper.class), names.literal(&wrapper.method));
            let arguments = [
                class.into(),
                method.into(),
                called.into(),
                pointer.const_null().into(),
                shape(wrapper.place).into(),
                class.into(),
            ];
            declaring.call(context, module, declare_method, &arguments)?;
        }
        // A class of a file that does more than declare is declared when its first use runs the file.
        // Such a class's name ends in the file, after its second mark.
        let loaded = |name: &[u8]| name.contains(&2) || name.split(|byte| *byte == 1).count() > 2;
        if program.classes.iter().any(|class| loaded(&class.name)) {
            let load = module.add_function("sharp_load_files", nothing.fn_type(&[pointer.into()], false), None);
            let require = module
                .get_function("sharp_require")
                .unwrap_or_else(|| module.add_function("sharp_require", nothing.fn_type(&[], false), None));
            declaring.call(context, module, load, &[require.as_global_value().as_pointer_value().into()])?;
        }
        declaring.finish(context, constructor)?;
        names_declared = Some(constructor);
    }

    // Each copy that code asks for is written, and each method a copy calls on an object brings its copy in every class
    // that has one there.
    let width = program.classes.iter().map(|class| class.methods.len()).max().unwrap_or_default();
    // What `Json.encode` calls on a thread of a run is a copy too.
    for (index, other, held) in descriptions {
        let read = if shares {
            let (class, layout) = (&program.classes[index], &classes[index]);
            let atomically = |id: FunctionId| copies.function(id);
            let lent = atomic.release;
            any::described(context, module, layout, class.json.as_ref(), class.writes, &atomically, lent, other)?
        } else {
            held
        };
        // Nothing reads the placeholder after this.
        other.replace_all_uses_with(read);
    }
    // One function compares the objects of every class that takes one `==`, so the runtime sees they compare.
    let mut adapters: mago_hash::HashMap<(usize, bool), PointerValue<'context>> = mago_hash::HashMap::default();
    for (class, described) in program.classes.iter().zip(&mut described) {
        let Some((equals, hash)) = class.keyed else {
            continue;
        };
        // A thread of a run compares shared objects, so it counts their holders atomically.
        let mut adapter = |id: FunctionId, compares: bool| -> Result<_, Failure> {
            if let Some(written) = adapters.get(&(id.0, compares)) {
                return Ok(*written);
            }
            let function = if shares { copies.function(id) } else { functions[id.0] };
            let written = keys::adapter(context, module, function, compares)?;
            adapters.insert((id.0, compares), written);

            Ok(written)
        };
        let parts = [adapter(equals, true)?.into(), adapter(hash, false)?.into()];
        let keying = module.add_global(context.const_struct(&parts, false).get_type(), None, "keying");
        keying.set_initializer(&context.const_struct(&parts, false));
        keying.set_constant(true);
        keying.set_linkage(Linkage::Private);
        described[4] = keying.as_pointer_value();
    }
    loop {
        while let Some(id) = copies.next() {
            let function = &program.functions[id];
            let lender = Some(borrow::Lender::new(function, constructors.contains(&id), true, &written_fields[id]));
            let writer =
                Writer { shared: true, lender, counting: &atomic, ..writer(id, copies.function(FunctionId(id))) };
            writer.write(function)?;
        }
        let slots: Vec<usize> = copies.slots.borrow().iter().copied().collect();
        for class in &program.classes {
            for method in slots.iter().filter_map(|slot| class.methods.get(*slot).copied().flatten()) {
                copies.function(method);
            }
        }
        if copies.queue.borrow().is_empty() {
            break;
        }
    }
    if !shares {
        // No thread of a run frees an exception, so no program without a `parallel()` holds the function that would.
        let [plain, atomically] = exception.drops;
        atomically.replace_all_uses_with(plain);
    }
    for ((class, layout), described) in program.classes.iter().zip(&mut classes).zip(described) {
        let drop = if shares {
            let header = if class.exception.is_some() { EXCEPTION_HEADER } else { HEADER + u32::from(class.numbered) };
            let name = String::from_utf8_lossy(&class.name);
            atomic.class(&name, header, class)?.drop
        } else {
            layout.drop
        };
        let mut entries = described.to_vec();
        entries.push(drop.as_global_value().as_pointer_value());
        let method = |values: &dyn Fn(FunctionId) -> Option<PointerValue<'context>>, slot: usize| {
            let method = class.methods.get(slot).copied().flatten().and_then(values);

            method.unwrap_or_else(|| pointer.const_null())
        };
        let own = |id: FunctionId| Some(functions[id.0].as_global_value().as_pointer_value());
        entries.extend((0..width).map(|slot| method(&own, slot)));
        if shares {
            let copy =
                |id: FunctionId| copies.written[id.0].get().map(|copy| copy.as_global_value().as_pointer_value());
            entries.extend((0..width).map(|slot| method(&copy, slot)));
        }
        let table = pointer.const_array(&entries);
        let global = module.add_global(table.get_type(), None, "table");
        global.set_initializer(&table);
        global.set_constant(true);
        global.set_linkage(Linkage::Private);
        let placeholder = layout.table;
        // Nothing reads the placeholder after this, and a global nothing reads is in no object file.
        placeholder.replace_all_uses_with(global.as_pointer_value());
    }

    if let Some(settings) = settings {
        let ends = closes.then_some((runtime.paused_end, runtime.pending_take));

        let thread = program.worker.map(|worker| (functions[worker.start.0], functions[worker.stop.0]));

        web::main(context, module, names_declared, functions[program.main.0], thread, settings, ends)?;

        return Ok(traces);
    }

    let status = context.i32_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let main = module.add_function("main", status.fn_type(&[status.into(), pointer.into()], false), None);
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(main, "entry"));
    builder.build_store(alone(context, module), context.i8_type().const_int(1, false))?;
    keep_arguments(context, module, &builder, main)?;
    if let Some(declare) = names_declared {
        builder.build_call(declare, &[], "")?;
    }
    let result = builder
        .build_call(functions[program.main.0], &[], "code")?
        .try_as_basic_value()
        .basic()
        .ok_or(Failure::new("a function gives no result"))?;
    let (code, thrown) = match result {
        BasicValueEnum::StructValue(pair) => (
            Some(builder.build_extract_value(pair, 0, "")?.into_int_value()),
            builder.build_extract_value(pair, 1, "")?.into_pointer_value(),
        ),
        thrown => (None, thrown.into_pointer_value()),
    };
    let (ends, returns) = (context.append_basic_block(main, "throws"), context.append_basic_block(main, "returns"));
    let fine = builder.build_is_null(thrown, "")?;
    builder.build_conditional_branch(fine, returns, ends)?;
    builder.position_at_end(ends);
    builder.build_call(runtime.uncaught, &[thrown.into()], "")?;
    builder.build_unreachable()?;
    builder.position_at_end(returns);
    if closes {
        // What is still paused runs its `finally` as the program ends.
        builder.build_call(runtime.paused_end, &[], "")?;
        let thrown = builder.build_call(runtime.pending_take, &[], "")?.try_as_basic_value().basic();
        let thrown = thrown.ok_or(Failure::new("nothing says what is pending"))?.into_pointer_value();
        let (ends, fine) = (context.append_basic_block(main, "throws"), context.append_basic_block(main, "ends"));
        let none = builder.build_is_null(thrown, "")?;
        builder.build_conditional_branch(none, fine, ends)?;
        builder.position_at_end(ends);
        builder.build_call(runtime.uncaught, &[thrown.into()], "")?;
        builder.build_unreachable()?;
        builder.position_at_end(fine);
    }
    builder.build_call(runtime.shutdown, &[], "")?;
    let code = match code {
        Some(code) => builder.build_int_truncate(code, status, "status")?,
        None => status.const_zero(),
    };
    builder.build_return(Some(&code))?;

    traces.finish();

    Ok(traces)
}

/// Hands `main`'s arguments to the runtime.
fn keep_arguments<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
    main: FunctionValue<'context>,
) -> Result<(), Failure> {
    let takes = [context.i32_type().into(), context.ptr_type(AddressSpace::default()).into()];
    let keep = module.add_function("sharp_keep_arguments", context.void_type().fn_type(&takes, false), None);
    let arguments = [
        main.get_nth_param(0).ok_or(Failure::new("main takes no count"))?.into(),
        main.get_nth_param(1).ok_or(Failure::new("main takes no arguments"))?.into(),
    ];
    builder.build_call(keep, &arguments, "")?;
    let pointer = context.ptr_type(AddressSpace::default());
    let table = trace::table(module).ok_or(Failure::new("the module holds no place for its trace table"))?;
    let table = builder.build_load(pointer, table.as_pointer_value(), "")?;
    let takes = context.void_type().fn_type(&[pointer.into(), pointer.into()], false);
    let handed = module.add_function("sharp_trace_table", takes, None);
    builder.build_call(handed, &[table.into(), main.as_global_value().as_pointer_value().into()], "")?;

    Ok(())
}

/// Whether a `try` among the statements has a `finally`.
fn has_finally(statements: &[Statement]) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Try { body, catches, finally } => {
            !finally.is_empty() || has_finally(body) || catches.iter().any(|catch| has_finally(&catch.body))
        }
        Statement::If { then, otherwise, .. } => has_finally(then) || has_finally(otherwise),
        Statement::Loop { body, .. } => has_finally(body),
        _ => false,
    })
}

/// A function gives its value and the exception it threw, which is null when it returned. A `void` one gives the
/// exception alone.
fn signature<'context>(
    context: &'context Context,
    returns: Option<Type>,
    parameters: &[BasicMetadataTypeEnum<'context>],
) -> FunctionType<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    match returns {
        Some(kind) => {
            context.struct_type(&[value_type(context, kind), pointer.into()], false).fn_type(parameters, false)
        }
        None => pointer.fn_type(parameters, false),
    }
}

/// The exception object, as sharp/runtime reads it: the count and table of every object, its type, the type's name,
/// its message, a `string` it holds, its file, its line, and the exception that caused it, which it holds too.
#[derive(Clone, Copy)]
struct ExceptionLayout<'context> {
    object: StructType<'context>,
    table: PointerValue<'context>,
    /// The function that frees an exception, then the one that does while a `parallel()` runs.
    drops: [PointerValue<'context>; 2],
}

impl<'context> ExceptionLayout<'context> {
    const KIND: u32 = 3;
    const NAME: u32 = 4;
    const MESSAGE: u32 = 5;
    const FILE: u32 = 6;
    const LINE: u32 = 7;
    const PREVIOUS: u32 = 8;

    fn new(
        context: &'context Context,
        module: &Module<'context>,
        counting: &Counting<'context, '_>,
        atomic: &Counting<'context, '_>,
        numbered: bool,
    ) -> Result<Self, Failure> {
        let pointer = context.ptr_type(AddressSpace::default());
        let object = context.struct_type(&layouts::exception(context), false);
        let [drop, shared_drop] = [counting, atomic].map(|counting| Self::drop(context, module, object, counting));
        let (drop, shared_drop) = (drop?, shared_drop?.as_global_value().as_pointer_value());
        let visit = counting.visit("exception", object, Self::PREVIOUS, &[Type::Object])?;
        let word = context.i64_type().const_int(numbered.into(), false).const_to_pointer(pointer);
        let drop_entry = drop.as_global_value().as_pointer_value();
        let none = pointer.const_null();
        let entries = pointer.const_array(&[drop_entry, visit, word, none, none, none, shared_drop]);
        let table = module.add_global(entries.get_type(), None, "table");
        table.set_initializer(&entries);
        table.set_constant(true);
        table.set_linkage(Linkage::Private);

        let drops = [drop_entry, shared_drop];

        Ok(Self { object, table: table.as_pointer_value(), drops })
    }

    /// The function that frees an exception.
    fn drop(
        context: &'context Context,
        module: &Module<'context>,
        object: StructType<'context>,
        counting: &Counting<'context, '_>,
    ) -> Result<FunctionValue<'context>, Failure> {
        let pointer = context.ptr_type(AddressSpace::default());
        let signature = context.void_type().fn_type(&[pointer.into()], false);
        let drop = module.add_function("drop.exception", signature, Some(Linkage::Internal));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(drop, "entry"));
        let held = drop.get_nth_param(0).ok_or(Failure::new("a drop takes no object"))?.into_pointer_value();
        let slot = builder.build_struct_gep(object, held, Self::MESSAGE, "")?;
        let message = builder.build_load(pointer, slot, "")?;
        builder.build_call(counting.release, &[message.into()], "")?;
        let slot = builder.build_struct_gep(object, held, Self::PREVIOUS, "")?;
        let previous = builder.build_load(pointer, slot, "")?;
        builder.build_call(counting.release, &[previous.into()], "")?;
        builder.build_call(counting.forget, &[held.into()], "")?;
        counting.give_number(&builder, object, held)?;
        builder.build_call(counting.free, &[held.into()], "")?;
        builder.build_return(None)?;

        Ok(drop)
    }
}

/// The bytes of `text` as a constant, and their length.
/// The most entries an array of literals is built with a call for each.
const STORED_PAST: usize = 64;

/// Writes the array of the items as PHP's `serialize` does, and gives how many entries it and its arrays hold. Gives
/// nothing where an entry is no literal, or where some entries name their key and others do not.
fn store_array(items: &[Item], stored: &mut Vec<u8>) -> Option<usize> {
    stored.extend_from_slice(format!("a:{}:{{", items.len()).as_bytes());
    let keyed = matches!(items.first(), Some(Item::At(..)));
    let mut entries = items.len();
    for (at, item) in items.iter().enumerate() {
        let value = match item {
            Item::Next(value) if !keyed => {
                stored.extend_from_slice(format!("i:{at};").as_bytes());
                value
            }
            Item::At(key, value) if keyed => {
                let written = stored.len();
                store_literal(key, stored)?;
                if !matches!(stored.get(written), Some(b'i' | b's')) {
                    return None;
                }
                value
            }
            _ => return None,
        };
        entries += store_literal(value, stored)?;
    }
    stored.push(b'}');

    Some(entries)
}

/// Writes the value of a literal as PHP's `serialize` does, and gives how many entries it holds.
fn store_literal(expression: &Expression, stored: &mut Vec<u8>) -> Option<usize> {
    match expression {
        Expression::Int(value) => stored.extend_from_slice(format!("i:{value};").as_bytes()),
        Expression::Float(value) if value.is_finite() => {
            stored.extend_from_slice(format!("d:{value:e};").as_bytes());
        }
        Expression::Bool(value) => stored.extend_from_slice(format!("b:{};", u8::from(*value)).as_bytes()),
        Expression::Null(Type::Mixed) => stored.extend_from_slice(b"N;"),
        Expression::Text(text) => {
            stored.extend_from_slice(format!("s:{}:\"", text.len()).as_bytes());
            stored.extend_from_slice(text);
            stored.extend_from_slice(b"\";");
        }
        Expression::ArrayOf(items) => return store_array(items, stored),
        Expression::Boxed(_, inner)
        | Expression::At(_, inner)
        | Expression::Called(_, inner)
        | Expression::Gave(_, inner) => return store_literal(inner, stored),
        _ => return None,
    }

    Some(0)
}

fn constant_text<'context>(
    context: &'context Context,
    module: &Module<'context>,
    text: &[u8],
) -> [BasicMetadataValueEnum<'context>; 2] {
    let bytes = context.const_string(text, false);
    let global = module.add_global(bytes.get_type(), None, "text");
    global.set_initializer(&bytes);
    global.set_constant(true);
    global.set_linkage(Linkage::Private);
    let length = context.i64_type().const_int(text.len() as u64, false);

    [global.as_pointer_value().into(), length.into()]
}

/// The object of a literal `string`: a count no release ends, then its bytes, as sharp/runtime holds a `string`.
fn literal_object<'context>(
    context: &'context Context,
    module: &Module<'context>,
    table: PointerValue<'context>,
    text: &[u8],
) -> PointerValue<'context> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    // Equal literals are one object, as PHP's interned strings are, so a read knows a name by its pointer.
    let name = text.iter().fold(String::from("literal."), |name, byte| format!("{name}{byte:02x}"));
    if let Some(global) = module.get_global(&name).filter(|_| text.len() <= 64) {
        return global.as_pointer_value();
    }
    let [bytes, length] = constant_text(context, module, text);
    let object = layouts::string(context).const_named_struct(&[
        integer.const_int(1 << 62, false).into(),
        table.into(),
        bytes.into_pointer_value().into(),
        length.into_int_value().into(),
        pointer.const_null().into(),
        // The hash, which the runtime writes once a `Map` asks for it, and beside it what the bytes are.
        integer.const_int(if text.is_ascii() { KNOWN_ASCII } else { 0 }, false).into(),
    ]);
    // Each holder writes the count, so the object is no constant.
    let global = module.add_global(object.get_type(), None, &name);
    global.set_initializer(&object);
    global.set_linkage(Linkage::Private);

    global.as_pointer_value()
}

/// The table a literal `string`'s object holds. No release reaches its count, so its function frees nothing.
fn literal_table<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> Result<PointerValue<'context>, Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let signature = context.void_type().fn_type(&[pointer.into()], false);
    let drop = module.add_function("drop.literal", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(drop, "entry"));
    builder.build_return(None)?;
    let entries = {
        let none = pointer.const_null();
        let drop = drop.as_global_value().as_pointer_value();
        pointer.const_array(&[drop, none, none, none, none, none, drop])
    };
    let table = module.add_global(entries.get_type(), None, "table");
    table.set_initializer(&entries);
    table.set_constant(true);
    table.set_linkage(Linkage::Private);

    Ok(table.as_pointer_value())
}

/// The function of the program's, with no body yet.
fn declare<'context>(
    context: &'context Context,
    module: &Module<'context>,
    function: &Function,
) -> FunctionValue<'context> {
    let name = String::from_utf8_lossy(&function.name);
    let parameters: Vec<BasicMetadataTypeEnum<'context>> =
        function.locals[..function.parameters].iter().map(|kind| value_type(context, *kind).into()).collect();
    let stops = function.asynchronous || function.yields.is_some();
    let returns = if stops { Some(Type::Async) } else { function.returns };
    let signature = signature(context, returns, &parameters);
    let declared = module.add_function(&name, signature, Some(Linkage::Internal));
    if stops {
        coroutine::mark(context, declared);
    }

    declared
}

/// The second copy of the code `parallel()` can reach, whose counts are atomic. A function is copied once code asks for
/// it, and all other code stays as it is.
struct Copies<'context, 'program> {
    context: &'context Context,
    module: &'program Module<'context>,
    functions: &'program [Function],
    /// The copy of each function that code asked for.
    written: Vec<Cell<Option<FunctionValue<'context>>>>,
    /// The copies with no body yet.
    queue: RefCell<Vec<usize>>,
    /// The slots of the methods the copies call on objects.
    slots: RefCell<BTreeSet<usize>>,
}

impl<'context, 'program> Copies<'context, 'program> {
    fn new(context: &'context Context, module: &'program Module<'context>, program: &'program Program) -> Self {
        let written = std::iter::repeat_with(Cell::default).take(program.functions.len()).collect();
        let (queue, slots) = (RefCell::default(), RefCell::default());

        Self { context, module, functions: &program.functions, written, queue, slots }
    }

    fn function(&self, id: FunctionId) -> FunctionValue<'context> {
        self.written[id.0].get().unwrap_or_else(|| {
            let copy = declare(self.context, self.module, &self.functions[id.0]);
            self.written[id.0].set(Some(copy));
            self.queue.borrow_mut().push(id.0);

            copy
        })
    }

    fn next(&self) -> Option<usize> {
        self.queue.borrow_mut().pop()
    }
}

/// What a `break`, a `continue`, a `return` or a throw passes on its way out.
#[derive(Clone, Copy)]
enum Scope<'context, 'body> {
    /// The blocks `continue` and `break` go to.
    Loop { next: BasicBlock<'context>, after: BasicBlock<'context> },
    /// A throw goes to `handler`, which reads the exception from `thrown`, and releases the objects kept after the
    /// first `kept`. Leaving runs `finally`.
    Try { handler: BasicBlock<'context>, thrown: PointerValue<'context>, kept: usize, finally: &'body [Statement] },
}

/// sharp/runtime's functions on a `Map` or a `Set`.
#[derive(Clone, Copy)]
struct Tables<'context> {
    new: FunctionValue<'context>,
    new_any_keyed: FunctionValue<'context>,
    any_keys: FunctionValue<'context>,
    find: FunctionValue<'context>,
    put: FunctionValue<'context>,
    remove: FunctionValue<'context>,
    clear: FunctionValue<'context>,
    keys: FunctionValue<'context>,
    values: FunctionValue<'context>,
    key_at: FunctionValue<'context>,
    value_at: FunctionValue<'context>,
}

impl<'context> Tables<'context> {
    fn new(context: &'context Context, module: &Module<'context>) -> Self {
        let pointer = BasicMetadataTypeEnum::from(context.ptr_type(AddressSpace::default()));
        let integer = BasicMetadataTypeEnum::from(context.i64_type());
        let flag = BasicMetadataTypeEnum::from(context.i8_type());
        let object = context.ptr_type(AddressSpace::default());
        let truth = context.bool_type();
        let declare = |name: &str, signature| module.add_function(name, signature, None);

        Self {
            new: declare(
                "sharp_table_new",
                object.fn_type(&[pointer, pointer, integer, flag, context.i8_type().into()], false),
            ),
            new_any_keyed: declare(
                "sharp_table_new_any_keyed",
                object.fn_type(&[pointer, pointer, integer, context.i8_type().into()], false),
            ),
            any_keys: declare("sharp_table_any_keys", object.fn_type(&[pointer], false)),
            find: declare("sharp_table_find", object.fn_type(&[pointer, integer, flag], false)),
            put: declare("sharp_table_put", truth.fn_type(&[pointer, integer, flag, pointer], false)),
            remove: declare("sharp_table_remove", truth.fn_type(&[pointer, integer, flag], false)),
            clear: declare("sharp_table_clear", context.void_type().fn_type(&[pointer], false)),
            keys: declare("sharp_table_keys", object.fn_type(&[pointer, flag], false)),
            values: declare("sharp_table_values", object.fn_type(&[pointer, integer], false)),
            key_at: declare("sharp_table_key_at", object.fn_type(&[pointer, flag, integer], false)),
            value_at: declare("sharp_table_value_at", object.fn_type(&[pointer, integer, integer], false)),
        }
    }
}

/// What sharp/runtime's `compiled` answers. A value of any type goes in and comes out as its two words.
#[derive(Clone, Copy)]
struct Arrays<'context> {
    new: FunctionValue<'context>,
    literal: FunctionValue<'context>,
    count: FunctionValue<'context>,
    get: FunctionValue<'context>,
    isset: FunctionValue<'context>,
    set: FunctionValue<'context>,
    push: FunctionValue<'context>,
    spread: FunctionValue<'context>,
    increment: FunctionValue<'context>,
    next: FunctionValue<'context>,
    int: FunctionValue<'context>,
    text: FunctionValue<'context>,
    bool: FunctionValue<'context>,
    float: FunctionValue<'context>,
    operator: FunctionValue<'context>,
    check: FunctionValue<'context>,
    instance: FunctionValue<'context>,
    instance_of: FunctionValue<'context>,
    instance_of_named: FunctionValue<'context>,
    check_classes: FunctionValue<'context>,
}

impl<'context> Arrays<'context> {
    fn new(context: &'context Context, module: &Module<'context>) -> Self {
        let pointer = BasicMetadataTypeEnum::from(context.ptr_type(AddressSpace::default()));
        let word = BasicMetadataTypeEnum::from(context.i64_type());
        let object = context.ptr_type(AddressSpace::default());
        let nothing = context.void_type();
        let declare = |name: &str, signature| module.add_function(name, signature, None);

        Self {
            new: declare("sharp_array_new", object.fn_type(&[], false)),
            literal: declare("sharp_array_literal", object.fn_type(&[pointer, word], false)),
            count: declare("sharp_array_count", context.i64_type().fn_type(&[pointer], false)),
            get: declare("sharp_array_get", nothing.fn_type(&[pointer, word, word, pointer], false)),
            isset: declare("sharp_array_isset", context.bool_type().fn_type(&[pointer, word, word], false)),
            set: declare("sharp_array_set", nothing.fn_type(&[pointer, word, word, word, word], false)),
            push: declare("sharp_array_push", nothing.fn_type(&[pointer, word, word], false)),
            spread: declare("sharp_array_spread", nothing.fn_type(&[pointer, word, word], false)),
            increment: declare("sharp_array_increment", nothing.fn_type(&[pointer, word, word], false)),
            next: declare(
                "sharp_array_next",
                context.bool_type().fn_type(&[pointer, pointer, pointer, pointer], false),
            ),
            int: declare("sharp_mixed_int", context.i64_type().fn_type(&[word, word], false)),
            text: declare("sharp_mixed_text", object.fn_type(&[word, word], false)),
            bool: declare("sharp_mixed_bool", context.bool_type().fn_type(&[word, word], false)),
            float: declare("sharp_mixed_float", context.f64_type().fn_type(&[word, word], false)),
            operator: declare("sharp_mixed_operator", nothing.fn_type(&[word, word, word, word, word, pointer], false)),
            check: declare(
                "sharp_mixed_check",
                context.i64_type().fn_type(&[word, word, word, pointer, pointer], false),
            ),
            instance: declare("sharp_instance", object.fn_type(&[word, word, pointer, word, pointer, pointer], false)),
            instance_of: declare(
                "sharp_instance_of",
                context.i64_type().fn_type(&[word, word, pointer, word, pointer], false),
            ),
            instance_of_named: declare(
                "sharp_instance_of_named",
                context.i64_type().fn_type(&[word, word, word, word], false),
            ),
            check_classes: declare(
                "sharp_check_classes",
                context.i64_type().fn_type(&[word, word, pointer, pointer], false),
            ),
        }
    }
}

/// What the word of a key of the type is, as `sharp_table_new` reads it: a number, a `string` or an object.
fn key_kind(key: Type) -> u64 {
    match key {
        Type::Text => 1,
        Type::Object => 2,
        _ => 0,
    }
}

/// An object starts with its count and its class's table, whose first function frees it, then holds one slot for each field.
const HEADER: u32 = 2;

/// An exception object goes on with its type's tag, the type's name, its message, its file, its line and its cause,
/// before the fields of a class that extends it.
const EXCEPTION_HEADER: u32 = 9;
/// The slot of an object's number and flags, which every exception and every object of a PHP class has.
const NUMBER: u32 = 2;

/// A class's objects.
struct Layout<'context> {
    object: StructType<'context>,
    /// How many slots come before the first field.
    header: u32,
    fields: Vec<Type>,
    /// [`mir::Class::late`].
    late: Vec<Unset>,
    drop: FunctionValue<'context>,
    /// The function that visits what an object holds, or null for a class that takes part in no cycle.
    visit: PointerValue<'context>,
    /// Whether each object takes PHP's number.
    numbered: bool,
    /// Whether the threads of an app change the object, a class's statics, so a lock guards its slots.
    shared: bool,
    table: PointerValue<'context>,
    cases: Vec<PointerValue<'context>>,
}

/// The bit of an object's count that says it is app state, as sharp/runtime lays the count out.
const APP: u64 = 1 << 59;

/// The bit of an object's count that says the collector holds it as a root.
const BUFFERED: u64 = 1 << 60;

/// What the word of a `string`'s hash says of an ASCII one, as sharp/runtime lays it out.
pub const KNOWN_ASCII: u64 = (1 << 55) | (1 << 54);

/// Whether the value is the same each time and holds nothing that can change.
fn is_constant(value: &Expression) -> bool {
    match value {
        Expression::Int(_)
        | Expression::Float(_)
        | Expression::Bool(_)
        | Expression::Text(_)
        | Expression::Case(..)
        | Expression::Null(_) => true,
        Expression::Boxed(_, value) | Expression::At(_, value) => is_constant(value),
        _ => false,
    }
}

/// Whether the value is a `List`, `Map` or `Set` of constants, which the program makes once. An object as a key runs the
/// program's `hash()`.
fn is_made_once(value: &Expression) -> bool {
    match value {
        Expression::List(_, values) => values.iter().all(is_constant),
        Expression::Table { key, entries, .. } => {
            let constant = |(key, value): &(_, Option<_>)| is_constant(key) && value.as_ref().is_none_or(is_constant);

            *key != Type::Object && entries.iter().all(constant)
        }
        _ => false,
    }
}

/// The places of a `string`'s length and of the word of its hash in its object.
const TEXT_LENGTH: u32 = 3;
const TEXT_HASH: u32 = 5;

/// `text.equal`: whether two `string`s, or two nulls, are the same. Most that differ have different lengths, and most
/// that are equal are one object, which takes no call.
fn text_equals<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> Result<FunctionValue<'context>, Failure> {
    let (pointer, integer, truth) =
        (context.ptr_type(AddressSpace::default()), context.i64_type(), context.bool_type());
    let signature = truth.fn_type(&[pointer.into(), pointer.into()], false);
    let runtime = module.add_function("sharp_text_equals", signature, None);
    let equal = module.add_function("text.equal", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    let [entry, other, sized, compared, ended] =
        ["entry", "other", "sized", "compared", "ended"].map(|name| context.append_basic_block(equal, name));
    let parameter = |at| equal.get_nth_param(at).ok_or(Failure::new("a comparison takes two values"));
    let [left, right] = [parameter(0)?.into_pointer_value(), parameter(1)?.into_pointer_value()];
    builder.position_at_end(entry);
    let same = builder.build_int_compare(IntPredicate::EQ, left, right, "")?;
    builder.build_conditional_branch(same, ended, other)?;
    builder.position_at_end(other);
    let none = builder.build_or(builder.build_is_null(left, "")?, builder.build_is_null(right, "")?, "")?;
    builder.build_conditional_branch(none, ended, sized)?;
    builder.position_at_end(sized);
    let length = |text| {
        let slot = builder.build_struct_gep(layouts::string(context), text, TEXT_LENGTH, "")?;

        Ok::<_, Failure>(builder.build_load(integer, slot, "")?.into_int_value())
    };
    let alike = builder.build_int_compare(IntPredicate::EQ, length(left)?, length(right)?, "")?;
    builder.build_conditional_branch(alike, compared, ended)?;
    builder.position_at_end(compared);
    let found = builder.build_call(runtime, &[left.into(), right.into()], "")?.try_as_basic_value().basic();
    let found = found.ok_or(Failure::new("a comparison gives nothing"))?;
    builder.build_unconditional_branch(ended)?;
    builder.position_at_end(ended);
    let answer = builder.build_phi(truth, "")?;
    let (yes, no) = (truth.const_int(1, false), truth.const_zero());
    answer.add_incoming(&[(&yes, entry), (&no, other), (&no, sized), (&found, compared)]);
    builder.build_return(Some(&answer.as_basic_value()))?;

    Ok(equal)
}

/// `text.length`: how many characters a UTF-8 `string` has. One known to be ASCII has as many as bytes.
fn text_length<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> Result<FunctionValue<'context>, Failure> {
    let (pointer, integer) = (context.ptr_type(AddressSpace::default()), context.i64_type());
    let signature = integer.fn_type(&[pointer.into(), pointer.into()], false);
    let counts = module.add_function("sharp_mb_strlen", signature, None);
    let length = module.add_function("text.length", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    let [entry, known, counted] = ["entry", "known", "counted"].map(|name| context.append_basic_block(length, name));
    let parameter = |at| length.get_nth_param(at).ok_or(Failure::new("a length is asked of a text"));
    let [text, encoding] = [parameter(0)?.into_pointer_value(), parameter(1)?.into_pointer_value()];
    let read = |place| {
        let slot = builder.build_struct_gep(layouts::string(context), text, place, "")?;

        Ok::<_, Failure>(builder.build_load(integer, slot, "")?)
    };
    builder.position_at_end(entry);
    let word = read(TEXT_HASH)?;
    relaxed(word)?;
    let kept = builder.build_and(word.into_int_value(), integer.const_int(KNOWN_ASCII, false), "")?;
    let ascii = builder.build_int_compare(IntPredicate::EQ, kept, integer.const_int(KNOWN_ASCII, false), "")?;
    builder.build_conditional_branch(ascii, known, counted)?;
    builder.position_at_end(known);
    builder.build_return(Some(&read(TEXT_LENGTH)?))?;
    builder.position_at_end(counted);
    let count = builder.build_call(counts, &[text.into(), encoding.into()], "")?.try_as_basic_value().basic();
    builder.build_return(Some(&count.ok_or(Failure::new("a length gives nothing"))?))?;

    Ok(length)
}

/// A value, and whether something else holds it while it is read.
type Lent<'context> = (BasicValueEnum<'context>, bool);

/// The object a place's slot is in, and the slot.
type Placed<'context> = (Option<Lent<'context>>, PointerValue<'context>);

/// The bytes a `List` holds a value of a table in, where it is of no union.
fn size_of(kind: Type) -> u64 {
    if kind == Type::Bool { 1 } else { 8 }
}

/// Whether the expression is the local's own list and then others, which it adds to `added` with their elements.
fn adds_to<'body>(expression: &'body Expression, local: Local, added: &mut Vec<(Element, &'body Expression)>) -> bool {
    match expression {
        Expression::ListJoin(element, left, right) => {
            let found = matches!(**left, Expression::Local(first) if first == local) || adds_to(left, local, added);
            added.push((*element, right));

            found
        }
        _ => false,
    }
}

/// The object of a place, where no other holder keeps it.
fn owned(object: Option<Lent<'_>>) -> impl Iterator<Item = BasicValueEnum<'_>> {
    object.into_iter().filter(|(_, lent)| !lent).map(|(object, _)| object)
}

/// The functions that give as many bytes as they are asked for, and take them back. LLVM knows them for what they are,
/// so it leaves both out for an object that nothing reads.
fn allocator<'context>(
    context: &'context Context,
    module: &Module<'context>,
    [allocate, free]: [&str; 2],
) -> [FunctionValue<'context>; 2] {
    // LLVM's `AllocFnKind`: `Alloc` with `Uninitialized`, and `Free`.
    const ALLOCATES: u64 = 1 | 8;
    const FREES: u64 = 4;
    let pointer = context.ptr_type(AddressSpace::default());
    let taken = module.add_function(allocate, pointer.fn_type(&[context.i64_type().into()], false), None);
    let given = module.add_function(free, context.void_type().fn_type(&[pointer.into()], false), None);
    let named = |name: &str, value| context.create_enum_attribute(Attribute::get_named_enum_kind_id(name), value);
    for (function, kind) in [(taken, ALLOCATES), (given, FREES)] {
        function.add_attribute(AttributeLoc::Function, named("allockind", kind));
        function.add_attribute(AttributeLoc::Function, context.create_string_attribute("alloc-family", allocate));
        for always in ["nounwind", "willreturn"] {
            function.add_attribute(AttributeLoc::Function, named(always, 0));
        }
    }
    taken.add_attribute(AttributeLoc::Return, named("noalias", 0));
    given.add_attribute(AttributeLoc::Param(0), named("allocptr", 0));

    [taken, given]
}

/// The runtime's `sharp_alone`, whether one thread holds every object.
fn alone<'context>(context: &'context Context, module: &Module<'context>) -> PointerValue<'context> {
    let name = "sharp_alone";
    let held = module.get_global(name).unwrap_or_else(|| module.add_global(context.i8_type(), None, name));

    held.as_pointer_value()
}

/// Makes the load of the value an atomic one that orders nothing.
fn relaxed(loaded: BasicValueEnum<'_>) -> Result<(), Failure> {
    let Some(load) = loaded.as_instruction_value() else {
        return Ok(());
    };

    load.set_atomic_ordering(AtomicOrdering::Monotonic).map_err(|_| Failure::new("a load takes no ordering"))
}

/// The functions that count the holders of an object. Both take the null a slot holds before its first write.
struct Counting<'context, 'module> {
    context: &'context Context,
    module: &'module Module<'context>,
    retain: FunctionValue<'context>,
    release: FunctionValue<'context>,
    free: FunctionValue<'context>,
    forget: FunctionValue<'context>,
    /// Takes PHP's number of a new object.
    take: FunctionValue<'context>,
    /// Gives a number back, and nothing for 0.
    give: FunctionValue<'context>,
}

impl<'context, 'module> Counting<'context, 'module> {
    fn new(
        context: &'context Context,
        module: &'module Module<'context>,
        runtime: &Runtime<'context>,
        shared: bool,
    ) -> Result<Self, Failure> {
        let pointer = context.ptr_type(AddressSpace::default());
        let integer = context.i64_type();
        let signature = context.void_type().fn_type(&[pointer.into()], false);
        let retain = module.add_function("retain", signature, Some(Linkage::Internal));
        let release = module.add_function("release", signature, Some(Linkage::Internal));
        let header = layouts::header(context);
        for (function, step) in [(retain, 1i64), (release, -1)] {
            let builder = context.create_builder();
            let entry = context.append_basic_block(function, "entry");
            let counts = context.append_basic_block(function, "counts");
            let done = context.append_basic_block(function, "done");
            builder.position_at_end(entry);
            let object = function.get_nth_param(0).ok_or(Failure::new("a count takes no object"))?.into_pointer_value();
            let missing = builder.build_is_null(object, "")?;
            builder.build_conditional_branch(missing, done, counts)?;
            builder.position_at_end(counts);
            let by = integer.const_int(step.cast_unsigned(), true);
            // A text the source writes and a case are never freed, so no thread writes their counts.
            let held = builder.build_load(integer, object, "")?;
            relaxed(held)?;
            let held = held.into_int_value();
            let lasting = integer.const_int(1 << 61, false);
            let lasts = builder.build_int_compare(IntPredicate::SGE, held, lasting, "")?;
            let changes = context.append_basic_block(function, "changes");
            builder.build_conditional_branch(lasts, done, changes)?;
            builder.position_at_end(changes);
            // Any thread may hold an object, so each count is atomic but where the runtime says that one thread runs, as
            // `Header::count` of sharp/runtime counts.
            let order = if step < 0 { AtomicOrdering::Release } else { AtomicOrdering::Monotonic };
            let count = if shared {
                let before = builder.build_atomicrmw(AtomicRMWBinOp::Add, object, by, order)?;
                builder.build_int_add(before, by, "")?
            } else {
                let [at_once, atomic, counted] =
                    ["at_once", "atomic", "counted"].map(|name| context.append_basic_block(function, name));
                let alone = builder.build_load(context.i8_type(), alone(context, module), "")?;
                relaxed(alone)?;
                let none = context.i8_type().const_zero();
                let alone = builder.build_int_compare(IntPredicate::NE, alone.into_int_value(), none, "")?;
                builder.build_conditional_branch(alone, at_once, atomic)?;
                builder.position_at_end(at_once);
                let here = builder.build_int_add(held, by, "")?;
                builder
                    .build_store(object, here)?
                    .set_atomic_ordering(AtomicOrdering::Monotonic)
                    .map_err(|_| Failure::new("a store takes no ordering"))?;
                builder.build_unconditional_branch(counted)?;
                builder.position_at_end(atomic);
                let before = builder.build_atomicrmw(AtomicRMWBinOp::Add, object, by, order)?;
                let there = builder.build_int_add(before, by, "")?;
                builder.build_unconditional_branch(counted)?;
                builder.position_at_end(counted);
                let count = builder.build_phi(integer, "")?;
                count.add_incoming(&[(&here, at_once), (&there, atomic)]);
                count.as_basic_value().into_int_value()
            };
            if step < 0 {
                let dies = context.append_basic_block(function, "dies");
                let lives = context.append_basic_block(function, "lives");
                let roots = context.append_basic_block(function, "roots");
                let entries = layouts::table(context);
                // Bit 60 says the collector holds the object as a root, and bit 59 that it is app state, as
                // sharp/runtime lays the count out.
                let holders = builder.build_and(count, integer.const_int(!(BUFFERED | APP), false), "")?;
                let last = builder.build_int_compare(IntPredicate::EQ, holders, integer.const_zero(), "")?;
                builder.build_conditional_branch(last, dies, lives)?;
                builder.position_at_end(dies);
                // What frees the object sees every write its other holders made.
                builder.build_fence(AtomicOrdering::Acquire, false, "")?;
                let slot = builder.build_struct_gep(header, object, 1, "")?;
                let table = builder.build_load(pointer, slot, "")?.into_pointer_value();
                let own = if shared { layouts::SHARED_DROP } else { 0 };
                let drop = builder.build_struct_gep(entries, table, own, "")?;
                let drop = builder.build_load(pointer, drop, "")?.into_pointer_value();
                builder.build_indirect_call(signature, drop, &[object.into()], "")?;
                builder.build_unconditional_branch(done)?;
                builder.position_at_end(lives);
                let slot = builder.build_struct_gep(header, object, 1, "")?;
                let table = builder.build_load(pointer, slot, "")?.into_pointer_value();
                let entry = builder.build_struct_gep(entries, table, 1, "")?;
                let visit = builder.build_load(pointer, entry, "")?.into_pointer_value();
                let alone = builder.build_is_null(visit, "")?;
                builder.build_conditional_branch(alone, done, roots)?;
                builder.position_at_end(roots);
                builder.build_call(runtime.cycle_root, &[object.into()], "")?;
            }
            builder.build_unconditional_branch(done)?;
            builder.position_at_end(done);
            builder.build_return(None)?;
        }

        let (take, give) = numbers(context, module, shared)?;

        Ok(Self { context, module, retain, release, free: runtime.free, forget: runtime.cycle_forget, take, give })
    }

    /// Writes what tells the collector that the object at `held` goes, where it holds the object as a root.
    fn forget_root(
        &self,
        builder: &Builder<'context>,
        drop: FunctionValue<'context>,
        held: PointerValue<'context>,
    ) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let count = builder.build_load(integer, held, "")?;
        relaxed(count)?;
        let marked = builder.build_and(count.into_int_value(), integer.const_int(BUFFERED, false), "")?;
        let root = builder.build_int_compare(IntPredicate::NE, marked, integer.const_zero(), "")?;
        let [forgets, goes_on] = ["forgets", "goes_on"].map(|name| self.context.append_basic_block(drop, name));
        builder.build_conditional_branch(root, forgets, goes_on)?;
        builder.position_at_end(forgets);
        builder.build_call(self.forget, &[held.into()], "")?;
        builder.build_unconditional_branch(goes_on)?;
        builder.position_at_end(goes_on);

        Ok(())
    }

    /// Writes what gives the number of the object at `held` back, once what it held is released.
    fn give_number(
        &self,
        builder: &Builder<'context>,
        object: StructType<'context>,
        held: PointerValue<'context>,
    ) -> Result<(), Failure> {
        let slot = builder.build_struct_gep(object, held, NUMBER, "")?;
        // The number, then the flags.
        let word = builder.build_load(self.context.i64_type(), slot, "")?;
        builder.build_call(self.give, &[word.into()], "")?;

        Ok(())
    }

    /// Releases the object the value of any type in the field holds, if it holds one.
    fn release_any(
        &self,
        builder: &Builder<'context>,
        object: StructType<'context>,
        held: PointerValue<'context>,
        index: u32,
    ) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let slot = builder.build_struct_gep(object, held, index, "")?;
        let value = builder.build_load(value_type(self.context, Type::Mixed), slot, "")?.into_struct_value();
        let word = builder.build_extract_value(value, 0, "")?.into_int_value();
        let tag = builder.build_extract_value(value, 1, "")?.into_int_value();
        let first = self.context.i64_type().const_int(COUNTED_TAG, false);
        let counted = builder.build_int_compare(IntPredicate::UGE, tag, first, "")?;
        let word = builder.build_int_to_ptr(word, pointer, "")?;
        let field = builder.build_select(counted, word, pointer.const_null(), "")?;
        builder.build_call(self.release, &[field.into()], "")?;

        Ok(())
    }

    /// The layout of a class's objects, and the function that releases its object fields and frees one.
    fn class(&self, name: &str, before: u32, class: &Class) -> Result<Layout<'context>, Failure> {
        let (fields, cyclic, numbered) = (class.fields.as_slice(), class.cyclic, class.numbered);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let header = if before == EXCEPTION_HEADER {
            layouts::exception(self.context)
        } else {
            let mut header = layouts::header(self.context).get_field_types();
            header.extend(numbered.then(|| BasicTypeEnum::from(self.context.i64_type())));

            header
        };
        let slots: Vec<BasicTypeEnum<'context>> =
            header.into_iter().chain(fields.iter().map(|kind| value_type(self.context, *kind))).collect();
        let object = self.context.struct_type(&slots, false);
        let signature = self.context.void_type().fn_type(&[pointer.into()], false);
        let drop = self.module.add_function(&format!("drop.{name}"), signature, Some(Linkage::Internal));
        let builder = self.context.create_builder();
        builder.position_at_end(self.context.append_basic_block(drop, "entry"));
        let held = drop.get_nth_param(0).ok_or(Failure::new("a drop takes no object"))?.into_pointer_value();
        // An object whose `__destruct` holds on to it lives on, with all it holds.
        if class.destructs {
            let destruct = self.module.get_function("sharp_destruct").unwrap_or_else(|| {
                let signature = self.context.bool_type().fn_type(&[pointer.into()], false);
                self.module.add_function("sharp_destruct", signature, None)
            });
            let held_on = builder.build_call(destruct, &[held.into()], "")?.try_as_basic_value().basic();
            let held_on = held_on.ok_or(Failure::new("nothing says whether an object is held on to"))?.into_int_value();
            let (lives, dies) =
                (self.context.append_basic_block(drop, "lives"), self.context.append_basic_block(drop, "dies"));
            builder.build_conditional_branch(held_on, lives, dies)?;
            builder.position_at_end(lives);
            builder.build_return(None)?;
            builder.position_at_end(dies);
        }
        let exception = before == EXCEPTION_HEADER;
        // An exception's cause can lead back to it, so its visit starts at the cause, the slot before its fields.
        let visit = if exception {
            self.forget_root(&builder, drop, held)?;
            let visited: Vec<Type> = std::iter::once(Type::Object).chain(fields.iter().copied()).collect();
            self.visit(name, object, ExceptionLayout::PREVIOUS, &visited)?
        } else if cyclic {
            self.forget_root(&builder, drop, held)?;
            self.visit(name, object, before, fields)?
        } else {
            pointer.const_null()
        };
        let own = [(ExceptionLayout::MESSAGE, Type::Text), (ExceptionLayout::PREVIOUS, Type::Object)];
        let own = own.into_iter().filter(|_| exception);
        for (index, kind) in own.chain((before..).zip(fields.iter().copied())) {
            if kind == Type::Mixed {
                self.release_any(&builder, object, held, index)?;
            } else if kind.is_counted() {
                let slot = builder.build_struct_gep(object, held, index, "")?;
                let field = builder.build_load(pointer, slot, "")?;
                builder.build_call(self.release, &[field.into()], "")?;
            }
        }
        if before > HEADER {
            self.give_number(&builder, object, held)?;
        }
        builder.build_call(self.free, &[held.into()], "")?;
        builder.build_return(None)?;

        Ok(Layout {
            object,
            header: before,
            fields: fields.to_vec(),
            late: Vec::new(),
            drop,
            visit,
            numbered,
            shared: false,
            table: pointer.const_null(),
            cases: Vec::new(),
        })
    }
}

/// The functions that take a number from the thread's list and give one back, inline but where the list grows.
fn numbers<'context>(
    context: &'context Context,
    module: &Module<'context>,
    shared: bool,
) -> Result<(FunctionValue<'context>, FunctionValue<'context>), Failure> {
    let number = context.i32_type();
    let layout = layouts::handles(context);
    let list = module.get_global("sharp_handles").unwrap_or_else(|| {
        let list = module.add_global(layout, None, "sharp_handles");
        list.set_thread_local(true);
        list
    });
    let list = list.as_pointer_value();
    let grow = module
        .get_function("sharp_handles_grow")
        .unwrap_or_else(|| module.add_function("sharp_handles_grow", context.void_type().fn_type(&[], false), None));

    let take = module.add_function("take_number", number.fn_type(&[], false), Some(Linkage::Internal));
    let builder = context.create_builder();
    let entry = context.append_basic_block(take, "entry");
    builder.position_at_end(entry);
    // The threads of a `parallel()` take from one list, which sharp/runtime holds them to in turn.
    if shared {
        let taken = module.add_function("sharp_number_take", number.fn_type(&[], false), None);
        let taken = builder.build_call(taken, &[], "")?.try_as_basic_value().basic();
        let taken = taken.ok_or(Failure::new("a number is missing"))?;
        builder.build_return(Some(&taken))?;
    } else {
        let highest = module
            .get_global("sharp_handles_last")
            .unwrap_or_else(|| module.add_global(number, None, "sharp_handles_last"));
        take_own(context, &builder, take, layout, list, highest.as_pointer_value())?;
    }

    let word = context.i64_type();
    let signature = context.void_type().fn_type(&[word.into()], false);
    let give = module.add_function("give_number", signature, Some(Linkage::Internal));
    let freed = module.get_function("sharp_weak_freed").unwrap_or_else(|| {
        module.add_function("sharp_weak_freed", context.void_type().fn_type(&[number.into()], false), None)
    });
    let entry = context.append_basic_block(give, "entry");
    let watched = context.append_basic_block(give, "watched");
    let listed = context.append_basic_block(give, "listed");
    let holds = context.append_basic_block(give, "holds");
    let grows = context.append_basic_block(give, "grows");
    let room_for = context.append_basic_block(give, "room_for");
    let done = context.append_basic_block(give, "done");
    builder.position_at_end(entry);
    let both = give.get_nth_param(0).ok_or(Failure::new("a number is missing"))?.into_int_value();
    let value = builder.build_int_truncate(both, number, "")?;
    let none = builder.build_int_compare(IntPredicate::EQ, value, number.const_zero(), "")?;
    builder.build_conditional_branch(none, done, listed)?;
    builder.position_at_end(listed);
    let flags = builder.build_right_shift(both, word.const_int(32, false), false, "")?;
    let unwatched = builder.build_int_compare(IntPredicate::EQ, flags, word.const_zero(), "")?;
    builder.build_conditional_branch(unwatched, holds, watched)?;
    builder.position_at_end(watched);
    builder.build_call(freed, &[value.into()], "")?;
    builder.build_unconditional_branch(holds)?;
    builder.position_at_end(holds);
    if shared {
        let given = context.void_type().fn_type(&[number.into()], false);
        let given = module.add_function("sharp_number_give", given, None);
        builder.build_call(given, &[value.into()], "")?;
        builder.build_unconditional_branch(done)?;
        grows.remove_from_function().map_err(|()| Failure::new("a block stands in no function"))?;
        room_for.remove_from_function().map_err(|()| Failure::new("a block stands in no function"))?;
    } else {
        give_own(context, &builder, layout, list, grow, value, [grows, room_for, done])?;
    }
    builder.position_at_end(done);
    builder.build_return(None)?;

    Ok((take, give))
}

/// Writes the rest of `give`, which puts the number on the thread's list.
fn give_own<'context>(
    context: &'context Context,
    builder: &Builder<'context>,
    layout: StructType<'context>,
    list: PointerValue<'context>,
    grow: FunctionValue<'context>,
    value: IntValue<'context>,
    [grows, room_for, done]: [BasicBlock<'context>; 3],
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let number = context.i32_type();
    let one = number.const_int(1, false);
    let count = builder.build_struct_gep(layout, list, 0, "")?;
    let room = builder.build_struct_gep(layout, list, 1, "")?;
    let given = builder.build_load(number, count, "")?.into_int_value();
    let has = builder.build_load(number, room, "")?.into_int_value();
    let full = builder.build_int_compare(IntPredicate::EQ, given, has, "")?;
    builder.build_conditional_branch(full, grows, room_for)?;
    builder.position_at_end(grows);
    builder.build_call(grow, &[], "")?;
    builder.build_unconditional_branch(room_for)?;
    builder.position_at_end(room_for);
    let numbers = builder.build_struct_gep(layout, list, 2, "")?;
    let numbers = builder.build_load(pointer, numbers, "")?.into_pointer_value();
    // SAFETY: the list has room for one more than it holds.
    let slot = unsafe { builder.build_gep(number, numbers, &[given], "")? };
    builder.build_store(slot, value)?;
    builder.build_store(count, builder.build_int_add(given, one, "")?)?;
    builder.build_unconditional_branch(done)?;

    Ok(())
}

/// Writes the body of `take`, which takes a number from the thread's list.
fn take_own<'context>(
    context: &'context Context,
    builder: &Builder<'context>,
    take: FunctionValue<'context>,
    layout: StructType<'context>,
    list: PointerValue<'context>,
    highest: PointerValue<'context>,
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let number = context.i32_type();
    let one = number.const_int(1, false);
    let new = context.append_basic_block(take, "new");
    let back = context.append_basic_block(take, "back");
    let count = builder.build_struct_gep(layout, list, 0, "")?;
    let given = builder.build_load(number, count, "")?.into_int_value();
    let none = builder.build_int_compare(IntPredicate::EQ, given, number.const_zero(), "")?;
    builder.build_conditional_branch(none, new, back)?;
    builder.position_at_end(new);
    // One counter for the process, so two threads never give their objects the same number.
    let before = builder.build_atomicrmw(AtomicRMWBinOp::Add, highest, one, AtomicOrdering::Monotonic)?;
    let next = builder.build_int_add(before, one, "")?;
    builder.build_return(Some(&next))?;
    builder.position_at_end(back);
    let given = builder.build_int_sub(given, one, "")?;
    builder.build_store(count, given)?;
    let numbers = builder.build_struct_gep(layout, list, 2, "")?;
    let numbers = builder.build_load(pointer, numbers, "")?.into_pointer_value();
    // SAFETY: the list holds `count` numbers that were given.
    let slot = unsafe { builder.build_gep(number, numbers, &[given], "")? };
    let taken = builder.build_load(number, slot, "")?;
    builder.build_return(Some(&taken))?;

    Ok(())
}

/// Writes one function's body.
struct Writer<'context, 'program, 'body> {
    /// The number of the program's function being written.
    id: usize,
    lambdas: &'program lambdas::Known,
    context: &'context Context,
    debug: &'program DebugInfoBuilder<'context>,
    /// Whether the function being written keeps what it was called with, and its name.
    framed: bool,
    name: &'body [u8],
    module: &'program Module<'context>,
    builder: Builder<'context>,
    function: FunctionValue<'context>,
    runtime: Runtime<'context>,
    functions: &'program [FunctionValue<'context>],
    counting: &'program Counting<'context, 'program>,
    copies: &'program Copies<'context, 'program>,
    /// Whether it writes a copy.
    shared: bool,
    classes: &'program [Layout<'context>],
    declared: &'program [Class],
    /// The locals that hold an object, with the type of each, which each return releases.
    objects: Vec<(PointerValue<'context>, BasicTypeEnum<'context>)>,
    locals: Vec<PointerValue<'context>>,
    /// The type of the value each local holds.
    kinds: Vec<BasicTypeEnum<'context>>,
    /// Each loop and `try` around the statement being written, the innermost last.
    scopes: Vec<Scope<'context, 'body>>,
    jumps: goto::Jumps<'context, 'body>,
    /// The objects the expression being written holds, which a throw releases.
    kept: Vec<BasicValueEnum<'context>>,
    /// The statics whose write lock the code being written holds.
    locked: Vec<PointerValue<'context>>,
    /// How many of `kept` were kept before the statement being written began.
    mark: usize,
    /// Where the source writes the expression being written.
    site: Option<&'body Site>,
    /// Where PHP's code makes the call by name whose value is being worked out.
    called_at: Option<&'body Site>,
    exception: &'program ExceptionLayout<'context>,
    /// The table of a literal `string`'s object.
    literal: PointerValue<'context>,
    /// The table of each class value's record.
    facts: PointerValue<'context>,
    /// The coroutine of an `async` method.
    coroutine: Option<coroutine::Frame<'context>>,
    /// What the function lends, in a function of the program's.
    lender: Option<borrow::Lender<'body>>,
    /// Whether a web program's request runs the function, which `request-timeout` ends.
    served: bool,
    /// Whether a release can run a `finally`, whose throw the next statement takes on.
    closes: bool,
    /// Whether the statements being written run as their paused body is closed.
    closing: bool,
    /// The block each throw to the caller ends in, and the exception it takes, once one is written.
    unwinds: Cell<Option<(BasicBlock<'context>, PhiValue<'context>)>>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    fn write(mut self, function: &'body Function) -> Result<(), Failure> {
        let entry = self.block("entry");
        self.builder.position_at_end(entry);
        // A method with `yield` keeps its locals in its `Async`, where the cycle collector reads them while it is
        // paused.
        let generator = match function.yields {
            Some(gives) => Some(self.generator(gives, &function.locals)?),
            None => None,
        };
        let mut given = Vec::new();
        for (index, kind) in function.locals.iter().enumerate() {
            let local = match generator {
                Some(frame) => self.kept_local(frame, index)?,
                None => self.builder.build_alloca(value_type(self.context, *kind), "local")?,
            };
            let parameter = self.function.get_nth_param(u32::try_from(index).unwrap_or(u32::MAX));
            if let Some(parameter) = parameter {
                given.push((local, parameter));
            }
            if kind.is_counted() {
                if parameter.is_none() {
                    let nothing = value_type(self.context, *kind).const_zero();
                    self.builder.build_store(local, nothing)?;
                }
                // A local that only holds what another holder keeps is never released.
                if !self.lender.as_ref().is_some_and(|lender| lender.local(Local(index))) {
                    self.objects.push((local, value_type(self.context, *kind)));
                }
            }
            self.locals.push(local);
            self.kinds.push(value_type(self.context, *kind));
        }
        for (index, (local, parameter)) in given.into_iter().enumerate() {
            self.builder.build_store(local, parameter)?;
            // The caller holds what it passes, so the function holds it once more only where it keeps it itself.
            if self.lender.as_ref().is_some_and(|lender| !lender.local(Local(index))) {
                self.retain(parameter)?;
            }
        }
        if function.asynchronous {
            // An `Async` takes each value in one word.
            if function.locals[..function.parameters].contains(&Type::Mixed) {
                return Err(Failure::new("an `async` method that takes an `Any`"));
            }
            let given: Vec<(PointerValue<'context>, Type)> = self.locals[..function.parameters]
                .iter()
                .copied()
                .zip(function.locals.iter().copied())
                .filter(|(_, kind)| kind.is_counted())
                .collect();
            let kinds: Vec<Type> = given.iter().map(|(_, kind)| *kind).collect();
            let frame = self.coroutine(function.returns, &kinds)?;
            self.coroutine = Some(frame);
            self.wait_to_run(frame, &given)?;
        }
        if let Some(frame) = generator {
            self.coroutine = Some(frame);
            self.wait_to_be_read(frame)?;
        }
        self.end_if_timed_out()?;
        // A paused body's calls are on no stack, so it keeps nothing.
        self.framed = self.coroutine.is_none() && function.body.iter().any(|held| matches!(held, Statement::Frame(..)));
        self.name = trace::shown(function);
        self.jumps = goto::Jumps::of(&function.body).map_err(|refused| Failure::new(&refused))?;
        let goes_on = self.statements(&function.body).map_err(|failure| {
            Failure::new(&format!("{}, in {}", failure.0, String::from_utf8_lossy(&function.name)))
        })?;
        if self.jumps.blocks.keys().any(|name| !self.jumps.placed.contains(name)) {
            return Err(Failure::new("A label only a statement no run reaches holds"));
        }
        match function.returns {
            _ if !goes_on => {}
            // The checker refuses a method that can end without a value, so no run reaches this.
            Some(_) => {
                self.builder.build_unreachable()?;
            }
            None => self.give(None)?,
        }
        if let Some(frame) = self.coroutine {
            self.end_coroutine(frame)?;
        }

        Ok(())
    }

    /// The block of the label.
    fn labelled(&mut self, name: &'body [u8]) -> BasicBlock<'context> {
        if let Some(block) = self.jumps.blocks.get(name) {
            return *block;
        }
        let block = self.block("label");
        self.jumps.blocks.insert(name, block);

        block
    }

    fn block(&self, name: &str) -> BasicBlock<'context> {
        self.context.append_basic_block(self.function, name)
    }

    /// In a web program, ends the request here once it ran past `request-timeout`: it throws what no `catch` takes and
    /// no `finally` runs for.
    fn end_if_timed_out(&self) -> Result<(), Failure> {
        if !self.served {
            return Ok(());
        }
        let (ending, ended) = web::interrupts(self.context, self.module);
        let integer = self.context.i64_type();
        let (asks, ends, goes_on) = (self.block("asks"), self.block("ends"), self.block("goes_on"));
        let count = self.builder.build_load(integer, ending.as_pointer_value(), "")?.into_int_value();
        if let Some(load) = count.as_instruction() {
            load.set_atomic_ordering(AtomicOrdering::Monotonic)
                .map_err(|_| Failure::new("a load takes no ordering"))?;
        }
        let none = self.builder.build_int_compare(IntPredicate::EQ, count, integer.const_zero(), "")?;
        self.builder.build_conditional_branch(none, goes_on, asks)?;
        self.builder.position_at_end(asks);
        let answer = self.builder.build_call(ended, &[], "")?.try_as_basic_value().basic();
        let answer = answer.ok_or(Failure::new("a request says nothing of its end"))?.into_int_value();
        self.builder.build_conditional_branch(answer, ends, goes_on)?;
        self.builder.position_at_end(ends);
        let message = self.literal(b"Maximum execution time exceeded");
        let exception = self.exception_of(web::ENDED, b"TimeoutException", message)?;
        self.raise(exception)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// In a web program, throws `exception` on past every `catch` and `finally` when it ends the request.
    fn pass_end(&self, exception: PointerValue<'context>, kind: IntValue<'context>) -> Result<(), Failure> {
        if !self.served {
            return Ok(());
        }
        let (passes, stays) = (self.block("passes"), self.block("stays"));
        let ended = self.context.i64_type().const_int(web::ENDED, false);
        let is_end = self.builder.build_int_compare(IntPredicate::EQ, kind, ended, "")?;
        self.builder.build_conditional_branch(is_end, passes, stays)?;
        self.builder.position_at_end(passes);
        self.raise(exception)?;
        self.builder.position_at_end(stays);

        Ok(())
    }

    /// Throws on what a `finally` threw as the statement before closed its body. Hardly any does, which one count says.
    fn throw_pending(&self) -> Result<(), Failure> {
        const NAME: &str = "sharp_pending";
        let integer = self.context.i64_type();
        let held = self.module.get_global(NAME).unwrap_or_else(|| self.module.add_global(integer, None, NAME));
        let count = self.builder.build_load(integer, held.as_pointer_value(), "")?;
        relaxed(count)?;
        let count = count.into_int_value();
        let some = self.builder.build_int_compare(IntPredicate::NE, count, integer.const_zero(), "")?;
        let (takes, goes_on) = (self.block("takes"), self.block("goes_on"));
        self.builder.build_conditional_branch(some, takes, goes_on)?;
        self.builder.position_at_end(takes);
        let thrown = self.called(self.runtime.pending_take, &[])?.into_pointer_value();
        self.rethrow(thrown)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    fn current(&self) -> Result<BasicBlock<'context>, Failure> {
        self.builder.get_insert_block().ok_or(Failure::new("no block is being written"))
    }

    /// Writes each statement, and says whether the run goes on past the last one.
    fn statements(&mut self, statements: &'body [Statement]) -> Result<bool, Failure> {
        let mut goes_on = true;
        for statement in statements {
            // Past a statement that leaves, only a `goto` to a label reaches what follows.
            if !goes_on && !matches!(statement, Statement::Label(_)) {
                continue;
            }
            let outer = std::mem::replace(&mut self.mark, self.kept.len());
            goes_on = self.statement(statement)?;
            self.mark = outer;
            if goes_on && self.closes && !self.closing {
                self.throw_pending()?;
            }
        }

        Ok(goes_on)
    }

    /// Writes what follows as the line's code.
    fn located(&self, line: u32) {
        let Some(scope) = self.function.get_subprogram() else {
            return;
        };
        let scope = scope.as_debug_info_scope();
        let location = self.debug.create_debug_location(self.context, line, 0, scope, None);
        self.builder.set_current_debug_location(location);
    }

    fn statement(&mut self, statement: &'body Statement) -> Result<bool, Failure> {
        match statement {
            Statement::Yield(value) => self.yielded(value)?,
            Statement::Start(local) => self.start_reading(*local)?,
            Statement::Resume(local) => self.resume(*local)?,
            Statement::Line(site) => self.located(site.line),
            Statement::Instance | Statement::Shown(_) => {}
            Statement::Frame(object, arguments) if self.framed => self.enter_frame(object, arguments)?,
            Statement::Reframe(arguments) if self.framed => {
                self.call_runtime("sharp_frame_again", &[])?;
                self.keep_values(arguments)?;
            }
            Statement::Frame(..) | Statement::Reframe(_) => {}
            // Only a text holds these, and the interpreter runs every text.
            Statement::Global(_) => {}
            Statement::Label(name) => {
                let block = self.labelled(name);
                if self.builder.get_insert_block().is_some_and(|open| open.get_terminator().is_none()) {
                    self.builder.build_unconditional_branch(block)?;
                }
                self.builder.position_at_end(block);
                self.jumps.placed.insert(name);
                // A `goto` back to it loops.
                self.end_if_timed_out()?;
            }
            Statement::Goto(name) => {
                let kept = self.jumps.kept.get(&std::ptr::from_ref(statement)).copied();
                let kept = kept.ok_or(Failure::new("a `goto` with no label"))?;
                if self.leave(kept)? {
                    let block = self.labelled(name);
                    self.builder.build_unconditional_branch(block)?;
                }
                return Ok(false);
            }
            Statement::Set(local, value) => self.set(*local, value)?,
            Statement::Evaluate(expression) => self.effect(expression)?,
            Statement::WriteLine(parts) | Statement::Respond(parts) => {
                let line = matches!(statement, Statement::WriteLine(_));
                let (write, write_int) = if line {
                    (self.runtime.write, self.runtime.write_int)
                } else {
                    web::response_writers(self.context, self.module)
                };
                // Each value is worked out before the line starts, so a throw writes no half line.
                let mark = self.kept.len();
                let values = parts
                    .iter()
                    .map(|part| match part {
                        Part::Text(text) => Ok((None, Some(text))),
                        Part::Int(value) | Part::Value(value) => {
                            let value = self.value(value)?;
                            self.keep(value);
                            Ok((Some(value), None))
                        }
                    })
                    .collect::<Result<Vec<_>, Failure>>()?;
                self.kept.truncate(mark);
                if line {
                    self.builder.build_call(self.runtime.begin_line, &[], "")?;
                }
                for (value, text) in values {
                    match value {
                        Some(BasicValueEnum::PointerValue(object)) => {
                            let [bytes, length] = self.held_text(object)?;
                            self.builder.build_call(write, &[bytes, length], "")?;
                            self.release(object.into())?;
                        }
                        Some(value) => {
                            self.builder.build_call(write_int, &[value.into()], "")?;
                        }
                        None => {}
                    }
                    if let Some(text) = text {
                        let arguments = self.text(text);
                        self.builder.build_call(write, &arguments, "")?;
                    }
                }
                if line {
                    self.builder.build_call(self.runtime.end_line, &[], "")?;
                }
            }
            Statement::If { condition, then, otherwise } => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                let mut goes_on = false;
                for (block, statements) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    if self.statements(statements)? {
                        self.builder.build_unconditional_branch(after)?;
                        goes_on = true;
                    }
                }
                self.builder.position_at_end(after);
                if !goes_on {
                    self.builder.build_unreachable()?;
                    return Ok(false);
                }
            }
            Statement::Loop { condition, body, step, test_first } => {
                let (test, turn) = (self.block("test"), self.block("turn"));
                let (next, after) = (self.block("next"), self.block("after"));
                self.builder.build_unconditional_branch(if *test_first { test } else { turn })?;
                // A `??` in the condition may `continue` or `break` this loop.
                self.scopes.push(Scope::Loop { next, after });
                self.builder.position_at_end(test);
                let condition = self.condition(condition)?;
                self.builder.build_conditional_branch(condition, turn, after)?;
                self.builder.position_at_end(turn);
                self.end_if_timed_out()?;
                if self.statements(body)? {
                    self.builder.build_unconditional_branch(next)?;
                }
                self.builder.position_at_end(next);
                if self.statements(step)? {
                    self.builder.build_unconditional_branch(test)?;
                }
                self.scopes.pop();
                self.builder.position_at_end(after);
            }
            Statement::Break(out) | Statement::Continue(out) => {
                // The front end refuses either outside a loop, as the checker does.
                let Some((depth, next, after)) = self
                    .scopes
                    .iter()
                    .enumerate()
                    .rev()
                    .filter_map(|(depth, scope)| match scope {
                        Scope::Loop { next, after } => Some((depth, *next, *after)),
                        Scope::Try { .. } => None,
                    })
                    .nth(*out)
                else {
                    return Ok(true);
                };
                if self.leave(depth + 1)? {
                    let target = if matches!(statement, Statement::Break(_)) { after } else { next };
                    self.builder.build_unconditional_branch(target)?;
                }
                return Ok(false);
            }
            Statement::Return(value) => {
                let value = match value {
                    Some(Expression::Local(local)) if self.gives_up(*local) => Some(self.given_up(*local)?),
                    Some(value) => Some(self.value(value)?),
                    None => None,
                };
                // A throw in a `finally` releases the value in place of returning it.
                let mark = self.kept.len();
                if let Some(value) = value {
                    self.keep(value);
                }
                if self.leave(0)? {
                    self.give(value)?;
                }
                self.kept.truncate(mark);
                return Ok(false);
            }
            Statement::Throw(exception) => {
                let thrown = self.value(exception)?.into_pointer_value();
                self.raise(thrown)?;
                return Ok(false);
            }
            Statement::Try { body, catches, finally } => return self.attempt(body, catches, finally),
            Statement::Record { line, value, shape } => {
                let line = self.value(line)?;
                let value = self.value(value)?;
                let slot = self.array(value.get_type(), &[value])?;
                let [shape, length] = self.text(shape);
                self.builder.build_call(self.runtime.record, &[line.into(), slot.into(), shape, length], "")?;
                self.release(value)?;
            }
            Statement::Append(place, value) => self.append(place, value)?,
            Statement::ArraySet(local, key, value) => self.array_set(local, key, value)?,
            Statement::ArrayPush(local, value) => self.array_push(local, value)?,
            Statement::ArrayIncrement(local, key) => self.array_increment(local, key)?,
            Statement::ForEach { array, site, key, value, body } => {
                self.for_each(*array, site.as_ref(), *key, *value, body)?;
            }
            Statement::Clear(place) => {
                let (object, slot) = self.place_late(None, place)?;
                self.builder.build_call(self.runtime.tables.clear, &[slot.into()], "")?;
                self.place_end(place, (object, slot), &[])?;
                self.released(object)?;
            }
            Statement::Message(exception, message) => {
                let exception = self.value(exception)?;
                let mark = self.kept.len();
                self.keep(exception);
                let message = self.value(message)?;
                self.kept.truncate(mark);
                let slot = self.message_slot(exception.into_pointer_value())?;
                self.store(slot, message)?;
                self.release(exception)?;
            }
        }

        Ok(true)
    }

    /// Runs the `finally` of each `try` past the first `depth` scopes, the innermost first, and says whether the run
    /// goes on past the last one.
    fn leave(&mut self, depth: usize) -> Result<bool, Failure> {
        let scopes = self.scopes.clone();
        let mut goes_on = true;
        for (index, scope) in scopes.iter().enumerate().skip(depth).rev() {
            if let Scope::Try { finally, .. } = scope {
                self.scopes.truncate(index);
                goes_on = self.statements(finally)?;
                if !goes_on {
                    break;
                }
            }
        }
        self.scopes = scopes;

        Ok(goes_on)
    }

    /// Returns `value` to the caller, with no exception.
    fn give(&self, value: Option<BasicValueEnum<'context>>) -> Result<(), Failure> {
        let nothing = self.context.ptr_type(AddressSpace::default()).const_null();
        self.release_locals()?;
        if let Some(frame) = self.coroutine {
            return self.finish(frame, value, None);
        }
        match value {
            Some(value) => self.pair(value, nothing)?,
            None => {
                self.builder.build_return(Some(&nothing))?;
            }
        }

        Ok(())
    }

    fn pair(&self, value: BasicValueEnum<'context>, thrown: PointerValue<'context>) -> Result<(), Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let kind = self.context.struct_type(&[value.get_type(), pointer.into()], false);
        let pair = self.builder.build_insert_value(kind.get_undef(), value, 0, "")?.into_struct_value();
        let pair = self.builder.build_insert_value(pair, thrown, 1, "")?.into_struct_value();
        self.builder.build_return(Some(&pair))?;

        Ok(())
    }

    /// Throws `thrown`: to the innermost `try`, or else to the caller.
    /// The object of the class, where it holds statics that other threads change.
    fn shared(&self, class: ClassId) -> Option<PointerValue<'context>> {
        let layout = &self.classes[class.0];

        layout.shared.then(|| layout.cases.first().copied()).flatten()
    }

    fn lock(&mut self, statics: PointerValue<'context>) -> Result<(), Failure> {
        self.builder.build_call(self.runtime.statics_write, &[statics.into()], "")?;
        self.locked.push(statics);

        Ok(())
    }

    fn unlock(&mut self) -> Result<(), Failure> {
        let statics = self.locked.pop().ok_or(Failure::new("an unlock of no statics"))?;
        self.builder.build_call(self.runtime.statics_write_end, &[statics.into()], "")?;

        Ok(())
    }

    fn raise(&self, thrown: PointerValue<'context>) -> Result<(), Failure> {
        // No code of the program runs under the lock, so what throws there leaves every lock.
        for statics in &self.locked {
            self.builder.build_call(self.runtime.statics_write_end, &[(*statics).into()], "")?;
        }
        let handler = self.scopes.iter().rev().find_map(|scope| match scope {
            Scope::Try { handler, thrown, kept, .. } => Some((*handler, *thrown, *kept)),
            Scope::Loop { .. } => None,
        });
        let from = handler.map_or(0, |(_, _, kept)| kept);
        for value in self.kept[from..].iter().copied() {
            self.release(value)?;
        }
        if let Some((block, slot, _)) = handler {
            self.builder.build_store(slot, thrown)?;
            self.builder.build_unconditional_branch(block)?;
            return Ok(());
        }
        let (exit, taken) = self.unwinding()?;
        let from = self.builder.get_insert_block().ok_or(Failure::new("a throw is written nowhere"))?;
        taken.add_incoming(&[(&thrown, from)]);
        self.builder.build_unconditional_branch(exit)?;

        Ok(())
    }

    /// The block that releases the locals and gives the caller what was thrown, which every throw to the caller goes
    /// to, so a function holds the code of it once.
    fn unwinding(&self) -> Result<(BasicBlock<'context>, PhiValue<'context>), Failure> {
        if let Some(made) = self.unwinds.get() {
            return Ok(made);
        }
        let resume = self.builder.get_insert_block().ok_or(Failure::new("a throw is written nowhere"))?;
        let exit = self.block("unwinds");
        self.builder.position_at_end(exit);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let taken = self.builder.build_phi(pointer, "")?;
        let thrown = taken.as_basic_value().into_pointer_value();
        self.release_locals()?;
        if let Some(frame) = self.coroutine {
            self.finish(frame, None, Some(thrown))?;
        } else {
            match self.function.get_type().get_return_type() {
                Some(BasicTypeEnum::StructType(kind)) => {
                    let pair = self.builder.build_insert_value(kind.get_undef(), thrown, 1, "")?.into_struct_value();
                    self.builder.build_return(Some(&pair))?;
                }
                _ => {
                    self.builder.build_return(Some(&thrown))?;
                }
            }
        }
        self.builder.position_at_end(resume);
        self.unwinds.set(Some((exit, taken)));

        Ok((exit, taken))
    }

    /// Goes on when a call threw nothing, and throws on what it threw.
    fn rethrow(&self, raised: PointerValue<'context>) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("throws"), self.block("goes_on"));
        let fine = self.builder.build_is_null(raised, "")?;
        self.builder.build_conditional_branch(fine, goes_on, throws)?;
        self.builder.position_at_end(throws);
        self.raise(raised)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The value a call of a program's function gave, once what it threw is thrown on.
    fn result(&self, result: Option<BasicValueEnum<'context>>) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        match result {
            Some(BasicValueEnum::StructValue(pair)) => {
                let value = self.builder.build_extract_value(pair, 0, "")?;
                let thrown = self.builder.build_extract_value(pair, 1, "")?.into_pointer_value();
                self.place_call(thrown)?;
                self.placed(thrown)?;
                self.rethrow(thrown)?;
                Ok(Some(value))
            }
            Some(thrown) => {
                self.place_call(thrown.into_pointer_value())?;
                self.placed(thrown.into_pointer_value())?;
                self.rethrow(thrown.into_pointer_value())?;
                Ok(None)
            }
            None => Err(Failure::new("a function gives no result")),
        }
    }

    /// Gives what a sited call threw with no place of its own, as reflection does, the line of the call.
    fn placed(&self, thrown: PointerValue<'context>) -> Result<(), Failure> {
        let Some(site) = self.site else {
            return Ok(());
        };
        let function = self.module.get_function("sharp_thrown_at").unwrap_or_else(|| {
            let pointer = self.context.ptr_type(AddressSpace::default());
            let integer = self.context.i64_type();
            let parameters = [pointer.into(), pointer.into(), integer.into(), integer.into()];
            let signature = self.context.void_type().fn_type(&parameters, false);
            self.module.add_function("sharp_thrown_at", signature, None)
        });
        let (placing, placed) = (self.block("unplaced"), self.block("placed"));
        let fine = self.builder.build_is_null(thrown, "")?;
        self.builder.build_conditional_branch(fine, placed, placing)?;
        self.builder.position_at_end(placing);
        let [path, length] = self.text(site.file.as_bytes());
        let line = self.context.i64_type().const_int(u64::from(site.line), false);
        self.builder.build_call(function, &[thrown.into(), path, length, line.into()], "")?;
        self.builder.build_unconditional_branch(placed)?;
        self.builder.position_at_end(placed);

        Ok(())
    }

    fn attempt(
        &mut self,
        body: &'body [Statement],
        catches: &'body [Catch],
        finally: &'body [Statement],
    ) -> Result<bool, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let (handler, cleanup, after) = (self.block("catch"), self.block("cleanup"), self.block("after"));
        // A slot in the entry block is one slot however many times the `try` runs.
        let entry = self.function.get_first_basic_block().ok_or(Failure::new("a function has no block"))?;
        let slots = self.context.create_builder();
        match entry.get_first_instruction() {
            Some(first) => slots.position_before(&first),
            None => slots.position_at_end(entry),
        }
        let (thrown, rethrown) = (slots.build_alloca(pointer, "thrown")?, slots.build_alloca(pointer, "rethrown")?);
        let kept = self.kept.len();
        let mut goes_on = false;

        self.scopes.push(Scope::Try { handler, thrown, kept, finally });
        let ran = self.statements(body)?;
        self.scopes.pop();
        if ran && self.statements(finally)? {
            self.builder.build_unconditional_branch(after)?;
            goes_on = true;
        }

        self.builder.position_at_end(handler);
        let exception = self.builder.build_load(pointer, thrown, "")?.into_pointer_value();
        let slot = self.builder.build_struct_gep(self.exception.object, exception, ExceptionLayout::KIND, "")?;
        let kind = self.builder.build_load(self.context.i64_type(), slot, "")?.into_int_value();
        self.pass_end(exception, kind)?;
        let mut takes_every = false;
        for catch in catches {
            let (takes, next) = (self.block("takes"), self.block("next"));
            if catch.types.is_empty() {
                takes_every = true;
                self.builder.build_unconditional_branch(takes)?;
            } else {
                let cases: Vec<_> =
                    catch.types.iter().map(|taken| (self.context.i64_type().const_int(*taken, false), takes)).collect();
                self.builder.build_switch(kind, next, &cases)?;
            }
            self.builder.position_at_end(takes);
            match catch.local {
                Some(local) => self.store(self.locals[local.0], exception.into())?,
                None => self.release(exception.into())?,
            }
            // A throw in the `catch` runs the `finally`, and goes on out.
            self.scopes.push(Scope::Try { handler: cleanup, thrown: rethrown, kept, finally });
            let ran = self.statements(&catch.body)?;
            self.scopes.pop();
            if ran && self.statements(finally)? {
                self.builder.build_unconditional_branch(after)?;
                goes_on = true;
            }
            self.builder.position_at_end(next);
            if takes_every {
                break;
            }
        }
        if takes_every {
            self.builder.build_unreachable()?;
        } else {
            self.unwind(exception, finally)?;
        }

        self.builder.position_at_end(cleanup);
        let exception = self.builder.build_load(pointer, rethrown, "")?.into_pointer_value();
        let slot = self.builder.build_struct_gep(self.exception.object, exception, ExceptionLayout::KIND, "")?;
        let kind = self.builder.build_load(self.context.i64_type(), slot, "")?.into_int_value();
        self.pass_end(exception, kind)?;
        self.unwind(exception, finally)?;

        self.builder.position_at_end(after);
        if !goes_on {
            self.builder.build_unreachable()?;
        }

        Ok(goes_on)
    }

    /// Runs `finally`, then throws `exception` on.
    fn unwind(&mut self, exception: PointerValue<'context>, finally: &'body [Statement]) -> Result<(), Failure> {
        let mark = self.kept.len();
        self.keep(exception.into());
        let ran = self.statements(finally)?;
        self.kept.truncate(mark);
        if ran {
            self.raise(exception)?;
        }

        Ok(())
    }

    /// Holds `value`, an object or not, until the code that consumes it, so a throw before that releases it.
    fn keep(&mut self, value: BasicValueEnum<'context>) {
        if value.is_pointer_value() || is_mixed(value) {
            self.kept.push(value);
        }
    }

    /// The values of `expressions`, each kept while the ones after it are worked out.
    fn values(&mut self, expressions: &'body [Expression]) -> Result<Vec<BasicValueEnum<'context>>, Failure> {
        expressions
            .iter()
            .map(|expression| {
                let value = self.value(expression)?;
                self.keep(value);
                Ok(value)
            })
            .collect()
    }

    fn literal(&self, text: &[u8]) -> PointerValue<'context> {
        literal_object(self.context, self.module, self.literal, text)
    }

    /// The bytes and the length of the `string` `object` holds.
    fn held_text(&self, object: PointerValue<'context>) -> Result<[BasicMetadataValueEnum<'context>; 2], Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layouts::string(self.context);
        let start = self.builder.build_struct_gep(layout, object, 2, "")?;
        let start = self.builder.build_load(pointer, start, "")?;
        let length = self.builder.build_struct_gep(layout, object, 3, "")?;
        let length = self.builder.build_load(integer, length, "")?;

        Ok([start.into(), length.into()])
    }

    /// Raises what a check that `refused` threw. A check that holds leaves a pending exception where it is.
    fn crossed_when(&self, refused: IntValue<'context>) -> Result<(), Failure> {
        let (threw, goes_on) = (self.block("refused"), self.block("held"));
        self.builder.build_conditional_branch(refused, threw, goes_on)?;
        self.builder.position_at_end(threw);
        self.crossed()?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// Throws here what a call by name threw, which its result has no place for.
    fn crossed(&self) -> Result<(), Failure> {
        let function = self.module.get_function("sharp_thrown").unwrap_or_else(|| {
            let signature = self.context.ptr_type(AddressSpace::default()).fn_type(&[], false);
            self.module.add_function("sharp_thrown", signature, None)
        });
        let thrown = self.called(function, &[])?.into_pointer_value();
        let (raises, goes_on) = (self.block("threw"), self.block("returned"));
        let fine = self.builder.build_is_null(thrown, "")?;
        self.builder.build_conditional_branch(fine, goes_on, raises)?;
        self.builder.position_at_end(raises);
        self.place_call(thrown)?;
        self.placed(thrown)?;
        self.raise(thrown)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// Gives what a call by name of PHP's code threw, if anything, that code's file and line, where it has none.
    fn place_call(&self, thrown: PointerValue<'context>) -> Result<(), Failure> {
        let Some(site) = self.called_at else {
            return Ok(());
        };
        let file = self.literal(site.file.as_bytes());
        let line = self.context.i64_type().const_int(u64::from(site.line), false);
        let function = self.module.get_function("sharp_place_thrown").unwrap_or_else(|| {
            let taken = [thrown.get_type().into(), file.get_type().into(), line.get_type().into()];
            let signature = self.context.void_type().fn_type(&taken, false);
            self.module.add_function("sharp_place_thrown", signature, None)
        });
        self.builder.build_call(function, &[thrown.into(), file.into(), line.into()], "")?;

        Ok(())
    }

    /// What a runtime function that gives a value gives.
    fn called(
        &self,
        function: FunctionValue<'context>,
        arguments: &[BasicMetadataValueEnum<'context>],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let call = self.builder.build_call(function, arguments, "")?;
        call.try_as_basic_value().basic().ok_or(Failure::new("a runtime function gives no value"))
    }

    /// The `List`, `Map` or `Set` of constants `make` gives, which the program makes at its first use and keeps for good.
    /// What changes it changes a copy, as it does one with another holder.
    fn made_once(
        &mut self,
        make: impl FnOnce(&mut Self) -> Result<BasicValueEnum<'context>, Failure>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let place = self.module.add_global(pointer, None, "constant");
        place.set_initializer(&pointer.const_null());
        place.set_linkage(Linkage::Private);
        let place = place.as_pointer_value();
        // Two threads can both make it. Each uses its own then, and the later one stays.
        let held = self.builder.build_load(pointer, place, "")?;
        if let Some(load) = held.as_instruction_value() {
            load.set_atomic_ordering(AtomicOrdering::Acquire).map_err(|_| Failure::new("a load takes no ordering"))?;
        }
        let before = self.current()?;
        let (first, stands) = (self.block("first"), self.block("stands"));
        let none = self.builder.build_is_null(held.into_pointer_value(), "")?;
        self.builder.build_conditional_branch(none, first, stands)?;
        self.builder.position_at_end(first);
        let new = make(self)?;
        self.builder.build_store(new.into_pointer_value(), self.context.i64_type().const_int(1 << 62, false))?;
        self.builder
            .build_store(place, new)?
            .set_atomic_ordering(AtomicOrdering::Release)
            .map_err(|_| Failure::new("a store takes no ordering"))?;
        let after = self.current()?;
        self.builder.build_unconditional_branch(stands)?;
        self.builder.position_at_end(stands);
        let value = self.builder.build_phi(pointer, "")?;
        value.add_incoming(&[(&held, before), (&new, after)]);

        Ok(value.as_basic_value())
    }

    /// A new list of the values, which the runtime copies from an array.
    fn list(&mut self, element: Element, values: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let values = self.values(values)?;
        self.kept.truncate(mark);
        let slot = match element {
            Element::Word => self.context.i64_type().into(),
            Element::Byte => self.context.bool_type().into(),
            Element::Counted => BasicTypeEnum::from(self.context.ptr_type(AddressSpace::default())),
            Element::Mixed => value_type(self.context, Type::Mixed),
        };
        let array = self.array(slot, &values)?;
        let count = self.context.i64_type().const_int(values.len() as u64, false);

        // The list becomes the holder of each value.
        self.called(self.runtime.lists[element as usize], &[array.into(), count.into()])
    }

    fn list_join(
        &mut self,
        element: Element,
        left: &'body Expression,
        right: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let left = self.value(left)?;
        self.keep(left);
        let right = self.value(right)?;
        self.kept.truncate(mark);

        // The new list holds each element, and each of the two loses this holder.
        self.called(self.runtime.joins[element as usize], &[left.into(), right.into()])
    }

    /// The values, one after another, each in a slot of the type.
    fn array(
        &self,
        slot: BasicTypeEnum<'context>,
        values: &[BasicValueEnum<'context>],
    ) -> Result<PointerValue<'context>, Failure> {
        let count = u32::try_from(values.len()).map_err(|_| Failure::new("a value has too many parts"))?;
        // The array stands in the first block, so a loop takes no more stack on each turn.
        let first = self.function.get_first_basic_block().ok_or(Failure::new("a function has no block"))?;
        let builder = self.context.create_builder();
        match first.get_first_instruction() {
            Some(instruction) => builder.position_before(&instruction),
            None => builder.position_at_end(first),
        }
        let array = builder.build_alloca(slot.array_type(count), "parts")?;
        for (index, value) in values.iter().enumerate() {
            let position = self.context.i64_type().const_int(index as u64, false);
            // SAFETY: the array holds a slot for each value.
            let entry = unsafe { self.builder.build_gep(slot, array, &[position], "")? };
            self.builder.build_store(entry, *value)?;
        }

        Ok(array)
    }

    /// The first element's address and the number of elements of the list `object`.
    fn elements(
        &self,
        object: PointerValue<'context>,
    ) -> Result<(PointerValue<'context>, IntValue<'context>), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let layout = layouts::list(self.context);
        let start = self.builder.build_struct_gep(layout, object, 2, "")?;
        let start = self.builder.build_load(pointer, start, "")?.into_pointer_value();
        let length = self.builder.build_struct_gep(layout, object, 3, "")?;
        let length = self.builder.build_load(integer, length, "")?.into_int_value();

        Ok((start, length))
    }

    fn index(
        &mut self,
        list: &'body Expression,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if let Some(value) = self.entry_at(list, index, kind)? {
            return Ok(value);
        }
        // An index that runs no code is worked out with nothing else in between, so the list is read at once.
        let (list, lent) = if borrow::is_read(index) { self.glance(list)? } else { self.lend(list)? };
        let value = self.element_at(list, lent, index, kind)?;
        self.retain(value)?;
        self.let_go(list, lent)?;

        Ok(value)
    }

    /// The key or the value at the index of a table's `keys()` or `values()`, which needs no list of them all. None for
    /// another list.
    fn entry_at(
        &mut self,
        list: &'body Expression,
        index: &'body Expression,
        kind: Type,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let (table, function, of) = match list {
            Expression::Keys(table, of) if *of != Type::Mixed => {
                (table, self.runtime.tables.key_at, self.context.i8_type().const_int(key_kind(*of), false))
            }
            Expression::Values(table, of) => {
                (table, self.runtime.tables.value_at, self.context.i64_type().const_int(size_of(*of), false))
            }
            _ => return Ok(None),
        };
        if !borrow::is_read(index) {
            return Ok(None);
        }
        let (table, lent) = self.glance(table)?;
        let mark = self.kept.len();
        if !lent {
            self.keep(table);
        }
        let index = self.value(index)?.into_int_value();
        let length = self.size(table.into_pointer_value())?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        let one = self.called(function, &[table.into(), of.into(), index.into()])?;
        self.let_go(table, lent)?;
        let (start, _) = self.elements(one.into_pointer_value())?;
        let value = self.builder.build_load(value_type(self.context, kind), start, "")?;
        self.retain(value)?;
        self.release(one)?;

        Ok(Some(value))
    }

    /// The element of the list at the index, which the list still holds.
    fn element_at(
        &mut self,
        list: BasicValueEnum<'context>,
        lent: bool,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        if !lent {
            self.keep(list);
        }
        let index = self.value(index)?.into_int_value();
        let (start, length) = self.elements(list.into_pointer_value())?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        let held = value_type(self.context, kind);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.builder.build_gep(held, start, &[index], "")? };
        Ok(self.builder.build_load(held, slot, "")?)
    }

    /// The `T?` that holds `value`.
    fn some(&self, value: BasicValueEnum<'context>) -> Result<BasicValueEnum<'context>, Failure> {
        let there = self.context.bool_type();
        let kind = self.context.struct_type(&[value.get_type(), there.into()], false);
        let held = self.builder.build_insert_value(kind.get_undef(), value, 0, "")?.into_struct_value();
        let held = self.builder.build_insert_value(held, there.const_int(1, false), 1, "")?.into_struct_value();

        Ok(held.into())
    }

    /// Whether a `T?` is null: no object, or a value that is not there.
    fn missing(&self, value: BasicValueEnum<'context>) -> Result<IntValue<'context>, Failure> {
        if let BasicValueEnum::PointerValue(object) = value {
            return Ok(self.builder.build_is_null(object, "")?);
        }
        if is_mixed(value) {
            // The tag of null is 0.
            let [_, tag] = self.words(value)?;
            return Ok(self.builder.build_int_compare(IntPredicate::EQ, tag, tag.get_type().const_zero(), "")?);
        }
        let there = self.builder.build_extract_value(value.into_struct_value(), 1, "")?.into_int_value();

        Ok(self.builder.build_not(there, "")?)
    }

    /// The object a value holds: a reference itself, and the one a value of any type is when its tag says so, or null.
    fn counted(&self, value: BasicValueEnum<'context>) -> Result<Option<PointerValue<'context>>, Failure> {
        if let BasicValueEnum::PointerValue(object) = value {
            return Ok(Some(object));
        }
        if !is_mixed(value) {
            return Ok(None);
        }
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let [word, tag] = self.words(value)?;
        let first = integer.const_int(COUNTED_TAG, false);
        let counted = self.builder.build_int_compare(IntPredicate::UGE, tag, first, "")?;
        let object = self.builder.build_int_to_ptr(word, pointer, "")?;

        Ok(Some(self.builder.build_select(counted, object, pointer.const_null(), "")?.into_pointer_value()))
    }

    /// The two words of a value of any type.
    fn words(&self, value: BasicValueEnum<'context>) -> Result<[IntValue<'context>; 2], Failure> {
        let held = value.into_struct_value();
        let word = self.builder.build_extract_value(held, 0, "")?.into_int_value();
        let tag = self.builder.build_extract_value(held, 1, "")?.into_int_value();

        Ok([word, tag])
    }

    /// Whether two `T?`s are both null or hold equal values. A null one holds zero.
    fn both(
        &self,
        operator: Binary,
        lhs: BasicValueEnum<'context>,
        rhs: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mut equal = self.context.bool_type().const_int(1, false);
        for index in 0..2 {
            let left = self.builder.build_extract_value(lhs.into_struct_value(), index, "")?;
            let right = self.builder.build_extract_value(rhs.into_struct_value(), index, "")?;
            let same = match left {
                BasicValueEnum::FloatValue(left) => {
                    self.builder.build_float_compare(FloatPredicate::OEQ, left, right.into_float_value(), "")?
                }
                left => {
                    let (left, right) = (left.into_int_value(), right.into_int_value());
                    self.builder.build_int_compare(IntPredicate::EQ, left, right, "")?
                }
            };
            equal = self.builder.build_and(equal, same, "")?;
        }

        Ok(match operator {
            Binary::NotEqual => self.builder.build_not(equal, "")?.into(),
            _ => equal.into(),
        })
    }

    /// The element of the list at the index as a `T?`, which is null past the list's end.
    fn find(
        &mut self,
        list: &'body Expression,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (list, lent) = self.lend(list)?;
        let mark = self.kept.len();
        if !lent {
            self.keep(list);
        }
        let index = self.value(index)?.into_int_value();
        self.kept.truncate(mark);
        let (start, length) = self.elements(list.into_pointer_value())?;
        let held = value_type(self.context, kind);
        let has = self.builder.build_int_compare(IntPredicate::ULT, index, length, "")?;
        let before = self.current()?;
        let (found, after) = (self.block("found"), self.block("after"));
        self.builder.build_conditional_branch(has, found, after)?;
        self.builder.position_at_end(found);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.builder.build_gep(held, start, &[index], "")? };
        let mut value = self.builder.build_load(held, slot, "")?;
        self.retain(value)?;
        // A value of any type that is all zero is null already.
        if !value.is_pointer_value() && kind != Type::Mixed {
            value = self.some(value)?;
        }
        let found_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(value.get_type(), "")?;
        let nothing = value.get_type().const_zero();
        phi.add_incoming(&[(&value, found_end), (&nothing, before)]);
        self.let_go(list, lent)?;

        Ok(phi.as_basic_value())
    }

    /// Goes on for an index a list of the length has, and throws for any other.
    fn within(&self, index: IntValue<'context>, length: IntValue<'context>) -> Result<(), Failure> {
        // A negative index is past every length, unsigned.
        let missing = self.builder.build_int_compare(IntPredicate::UGE, index, length, "")?;
        let (fails, goes_on) = (self.block("fails"), self.block("goes_on"));
        self.builder.build_conditional_branch(missing, fails, goes_on)?;
        self.builder.position_at_end(fails);
        let message = self.called(self.runtime.undefined_key, &[index.into()])?.into_pointer_value();
        let exception = self.thrown(Exception::ArgumentOutOfRange, message)?;
        self.raise(exception)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The statics the place is in, or in a `List` of, where other threads change them.
    fn shared_place(&self, place: &Place) -> Option<PointerValue<'context>> {
        match place {
            Place::Local(_) => None,
            Place::Field(_, class, _) => self.shared(*class),
            Place::Element(outer, _) => self.shared_place(outer),
        }
    }

    /// The place of a change before its operands run, or none for one in statics, whose lock they run outside.
    fn place_early(&mut self, place: &'body Place) -> Result<Option<Placed<'context>>, Failure> {
        match self.shared_place(place) {
            Some(_) => Ok(None),
            None => Ok(Some(self.place(place)?)),
        }
    }

    fn keep_early(&mut self, early: Option<Placed<'context>>) {
        if let Some((Some((object, false)), _)) = early {
            self.keep(object);
        }
    }

    /// The place of a change once its operands have run, which [`Self::place_end`] follows.
    fn place_late(
        &mut self,
        early: Option<Placed<'context>>,
        place: &'body Place,
    ) -> Result<Placed<'context>, Failure> {
        if let Some(found) = early {
            return Ok(found);
        }
        if let Some(statics) = self.shared_place(place) {
            self.lock(statics)?;
        }

        self.place(place)
    }

    fn place_end(
        &mut self,
        place: &Place,
        placed: Placed<'context>,
        written: &[BasicValueEnum<'context>],
    ) -> Result<(), Failure> {
        self.published_place(place, placed, written)?;
        if self.shared_place(place).is_some() {
            self.unlock()?;
        }

        Ok(())
    }

    /// Makes app state of what a change wrote at the place, where the object that holds the place is app state: what
    /// the field and the changed slot hold now, either of which may be a new copy, and the values written there.
    fn published_place(
        &self,
        place: &Place,
        (object, slot): Placed<'context>,
        written: &[BasicValueEnum<'context>],
    ) -> Result<(), Failure> {
        let mut root = place;
        while let Place::Element(outer, _) = root {
            root = outer;
        }
        let (Place::Field(_, class, index), Some((object, _))) = (root, object) else {
            return Ok(());
        };
        if !self.shares() {
            return Ok(());
        }
        let layout = &self.classes[class.0];
        let holder = (!layout.shared).then(|| object.into_pointer_value());
        let kind = value_type(self.context, layout.fields[*index]);
        let field = self.slot(object.into_pointer_value(), *class, *index)?;
        let held = self.builder.build_load(kind, field, "")?;
        self.published(holder, held)?;
        if matches!(place, Place::Element(..)) {
            let pointer = self.context.ptr_type(AddressSpace::default());
            let held = self.builder.build_load(pointer, slot, "")?;
            self.published(holder, held)?;
        }
        for value in written {
            self.published(holder, *value)?;
        }

        Ok(())
    }

    /// Whether the threads of an app share anything in the program.
    fn shares(&self) -> bool {
        self.classes.iter().any(|class| class.shared)
    }

    /// Makes app state of the objects the value holds, where the object it was written into is app state. No holder
    /// stands for a class's statics, which always are.
    fn published(
        &self,
        holder: Option<PointerValue<'context>>,
        value: BasicValueEnum<'context>,
    ) -> Result<(), Failure> {
        if !self.shares() {
            return Ok(());
        }
        match value {
            BasicValueEnum::PointerValue(written) => self.call_published(holder, written, None),
            // A value of any type holds an object past the tag of a `string`.
            BasicValueEnum::StructValue(held) if is_mixed(value) => {
                let [word, tag] = self.words(held.into())?;
                let pointer = self.context.ptr_type(AddressSpace::default());
                let written = self.builder.build_int_to_ptr(word, pointer, "")?;
                let strings = tag.get_type().const_int(COUNTED_TAG, false);
                let counted = self.builder.build_int_compare(IntPredicate::UGT, tag, strings, "")?;
                self.call_published(holder, written, Some(counted))
            }
            _ => Ok(()),
        }
    }

    fn call_published(
        &self,
        holder: Option<PointerValue<'context>>,
        written: PointerValue<'context>,
        mut only_where: Option<IntValue<'context>>,
    ) -> Result<(), Failure> {
        if let Some(holder) = holder {
            let integer = self.context.i64_type();
            let count = self.builder.build_load(integer, holder, "")?.into_int_value();
            let marked = self.builder.build_and(count, integer.const_int(APP, false), "")?;
            let app = self.builder.build_int_compare(IntPredicate::NE, marked, integer.const_zero(), "")?;
            only_where = Some(match only_where {
                Some(before) => self.builder.build_and(before, app, "")?,
                None => app,
            });
        }
        let after = match only_where {
            Some(condition) => {
                let (publishes, after) = (self.block("publishes"), self.block("published"));
                self.builder.build_conditional_branch(condition, publishes, after)?;
                self.builder.position_at_end(publishes);
                Some(after)
            }
            None => None,
        };
        let holder = holder.unwrap_or_else(|| self.context.ptr_type(AddressSpace::default()).const_null());
        self.builder.build_call(self.runtime.app_written, &[holder.into(), written.into()], "")?;
        if let Some(after) = after {
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(after);
        }

        Ok(())
    }

    /// The slot that holds the list of the place, and the object the slot is in.
    fn place(&mut self, place: &'body Place) -> Result<Placed<'context>, Failure> {
        Ok(match place {
            Place::Local(local) => (None, self.locals[local.0]),
            Place::Field(object, class, index) => {
                let (object, lent, slot, _) = self.field(object, *class, *index)?;
                let classes = self.classes;
                if let Some(Unset { flag: Some(flag), exception, by_reference: Some(message), .. }) =
                    classes[class.0].late.iter().find(|unset| unset.field == *index)
                {
                    let unset = self.flag_is_clear(object, *class, *flag)?;
                    self.throw_unset(unset, object, lent, *exception, message)?;
                }
                (Some((object, lent)), slot)
            }
            Place::Element(outer, index) => {
                let index = self.value(index)?;
                self.element_slot(outer, index)?
            }
        })
    }

    /// The slot of the `List` at `index`, in the `List` at `outer`, which no other holder reads from then on.
    fn element_slot(
        &mut self,
        outer: &'body Place,
        index: BasicValueEnum<'context>,
    ) -> Result<Placed<'context>, Failure> {
        let (object, slot) = self.place(outer)?;
        let pointer = self.context.ptr_type(AddressSpace::default());
        let function = self.module.get_function("sharp_list_element").unwrap_or_else(|| {
            let signature = pointer.fn_type(&[pointer.into(), index.get_type().into()], false);
            self.module.add_function("sharp_list_element", signature, None)
        });
        let found = self.builder.build_call(function, &[slot.into(), index.into()], "")?;

        Ok((object, found.try_as_basic_value().unwrap_basic().into_pointer_value()))
    }

    /// The one word the runtime takes a key of the type as, and whether it is a `string`, which a key held as a value of
    /// any type says in its tag.
    fn word(
        &self,
        key: BasicValueEnum<'context>,
        kind: Type,
    ) -> Result<(IntValue<'context>, IntValue<'context>), Failure> {
        let of = self.context.i8_type();
        if kind == Type::Mixed {
            let held = key.into_struct_value();
            let word = self.builder.build_extract_value(held, 0, "")?.into_int_value();
            let tag = self.builder.build_extract_value(held, 1, "")?.into_int_value();
            let string = self.context.i64_type().const_int(COUNTED_TAG, false);
            let text = self.builder.build_int_compare(IntPredicate::EQ, tag, string, "")?;

            return Ok((word, self.builder.build_int_z_extend(text, of, "")?));
        }
        let word = match key {
            BasicValueEnum::PointerValue(object) => {
                self.builder.build_ptr_to_int(object, self.context.i64_type(), "")?
            }
            key => key.into_int_value(),
        };

        Ok((word, of.const_int(key_kind(kind), false)))
    }

    /// The sixteen bytes the runtime holds a `Map`'s value in, all zero past the value.
    fn slot_type(&self) -> BasicTypeEnum<'context> {
        layouts::slot(self.context)
    }

    fn table(
        &mut self,
        key: Type,
        held: Element,
        entries: &'body [(Expression, Option<Expression>)],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mark = self.kept.len();
        let mut keys = Vec::new();
        let mut values = Vec::new();
        for (held, value) in entries {
            let held = self.value(held)?;
            self.keep(held);
            keys.push(if key == Type::Mixed { held } else { self.word(held, key)?.0.into() });
            if let Some(value) = value {
                let value = self.value(value)?;
                self.keep(value);
                values.push(value);
            }
        }
        self.kept.truncate(mark);
        let count = self.context.i64_type().const_int(keys.len() as u64, false);
        let held_as = if key == Type::Mixed { value_type(self.context, key) } else { self.context.i64_type().into() };
        let keys = self.array(held_as, &keys)?;
        let values = if values.is_empty() {
            pointer.const_null()
        } else {
            let slots = self.array(self.slot_type(), &vec![self.slot_type().const_zero(); values.len()])?;
            for (index, value) in values.into_iter().enumerate() {
                let position = self.context.i64_type().const_int(index as u64, false);
                // SAFETY: the array holds a slot for each value.
                let slot = unsafe { self.builder.build_gep(self.slot_type(), slots, &[position], "")? };
                self.builder.build_store(slot, value)?;
            }
            slots
        };
        // As `sharp_table_new` reads it.
        let kind = match held {
            Element::Word | Element::Byte => 0,
            Element::Counted => 1,
            Element::Mixed => 2,
        };
        let kind = self.context.i8_type().const_int(kind, false);
        // The table becomes the holder of each key and value.
        if key == Type::Mixed {
            let arguments = [keys.into(), values.into(), count.into(), kind.into()];

            return self.called(self.runtime.tables.new_any_keyed, &arguments);
        }
        let of = self.context.i8_type().const_int(key_kind(key), false);
        let arguments = [keys.into(), values.into(), count.into(), of.into(), kind.into()];
        let table = self.called(self.runtime.tables.new, &arguments)?;
        self.key_threw(key, &[table])?;

        Ok(table)
    }

    /// Throws here what an object's `==` or `hash()` threw while the runtime looked for it as a key. `held` is what
    /// this code holds then.
    fn key_threw(&mut self, key: Type, held: &[BasicValueEnum<'context>]) -> Result<(), Failure> {
        if key != Type::Object {
            return Ok(());
        }
        let mark = self.kept.len();
        for value in held {
            self.keep(*value);
        }
        self.crossed()?;
        self.kept.truncate(mark);

        Ok(())
    }

    /// The `Map` or `Set` and the key, each with whether it is lent, and the key's word.
    fn keyed(
        &mut self,
        table: &'body Expression,
        key: &'body Expression,
        kind: Type,
    ) -> Result<([Lent<'context>; 2], (IntValue<'context>, IntValue<'context>)), Failure> {
        let (table, lent) = self.lend(table)?;
        let mark = self.kept.len();
        if !lent {
            self.keep(table);
        }
        let key = self.lend(key)?;
        self.kept.truncate(mark);

        Ok(([(table, lent), key], self.word(key.0, kind)?))
    }

    /// The values of the two that are not lent, which a throw releases.
    fn counted_of(pair: [Lent<'context>; 2]) -> Vec<BasicValueEnum<'context>> {
        pair.into_iter().filter(|(_, lent)| !lent).map(|(value, _)| value).collect()
    }

    /// The slot of the key's value, or null.
    fn found(
        &self,
        table: BasicValueEnum<'context>,
        (word, text): (IntValue<'context>, IntValue<'context>),
    ) -> Result<PointerValue<'context>, Failure> {
        let arguments = [table.into(), word.into(), text.into()];

        Ok(self.called(self.runtime.tables.find, &arguments)?.into_pointer_value())
    }

    fn lookup(
        &mut self,
        table: &'body Expression,
        key: &'body Expression,
        kind: Type,
        value: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (pair, word) = self.keyed(table, key, kind)?;
        let [(table, lent), (key, key_lent)] = pair;
        let slot = self.found(table, word)?;
        self.key_threw(kind, &Self::counted_of(pair))?;
        self.let_go(key, key_lent)?;
        let held = value_type(self.context, value);
        let missing = self.builder.build_is_null(slot, "")?;
        let before = self.current()?;
        let (found, after) = (self.block("found"), self.block("after"));
        self.builder.build_conditional_branch(missing, after, found)?;
        self.builder.position_at_end(found);
        let mut read = self.builder.build_load(held, slot, "")?;
        self.retain(read)?;
        if !read.is_pointer_value() && !value.is_maybe() && value != Type::Mixed {
            read = self.some(read)?;
        }
        let found_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(read.get_type(), "")?;
        let nothing = read.get_type().const_zero();
        phi.add_incoming(&[(&read, found_end), (&nothing, before)]);
        self.let_go(table, lent)?;

        Ok(phi.as_basic_value())
    }

    fn has(
        &mut self,
        table: &'body Expression,
        key: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (pair, word) = self.keyed(table, key, kind)?;
        let [(table, lent), (key, key_lent)] = pair;
        let slot = self.found(table, word)?;
        self.key_threw(kind, &Self::counted_of(pair))?;
        self.let_go(key, key_lent)?;
        self.let_go(table, lent)?;

        Ok(self.builder.build_is_not_null(slot, "")?.into())
    }

    fn put(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        value: Option<&'body Expression>,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let key = self.value(key)?;
        self.keep(key);
        // The value is worked out first, so the table copies itself when the value holds it.
        let value = value.map(|value| self.value(value)).transpose()?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let held = match value {
            Some(value) => {
                // The table holds the value, and so does what reads the assignment.
                self.retain(value)?;
                let held = self.array(self.slot_type(), &[self.slot_type().const_zero()])?;
                self.builder.build_store(held, self.slot_type().const_zero())?;
                self.builder.build_store(held, value)?;
                held
            }
            None => self.context.ptr_type(AddressSpace::default()).const_null(),
        };
        let (word, text) = self.word(key, kind)?;
        let arguments = [slot.into(), word.into(), text.into(), held.into()];
        let new = self.called(self.runtime.tables.put, &arguments)?;
        let held: Vec<_> = owned(object).chain(value).collect();
        self.key_threw(kind, &held)?;
        let written: Vec<_> = value.into_iter().collect();
        self.place_end(place, (object, slot), &written)?;
        self.released(object)?;

        Ok(value.unwrap_or(new))
    }

    fn remove(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let key = self.value(key)?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let (word, text) = self.word(key, kind)?;
        let arguments = [slot.into(), word.into(), text.into()];
        let had = self.called(self.runtime.tables.remove, &arguments)?;
        let held: Vec<_> = owned(object).chain([key]).collect();
        self.key_threw(kind, &held)?;
        self.release(key)?;
        self.place_end(place, (object, slot), &[])?;
        self.released(object)?;

        Ok(had)
    }

    /// How many entries the `Map` or `Set` object holds, the first word of what follows its header.
    fn size(&self, object: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let layout = layouts::keyed(self.context);
        let length = self.builder.build_struct_gep(layout, object, 2, "")?;

        Ok(self.builder.build_load(integer, length, "")?.into_int_value())
    }

    /// The runtime's form of a value a list takes: how the list holds it, and a `float` as its bits.
    fn element(&self, value: BasicValueEnum<'context>) -> Result<(Element, BasicValueEnum<'context>), Failure> {
        Ok(match value {
            // The runtime reads the two words where they stand.
            _ if is_mixed(value) => (Element::Mixed, self.array(value.get_type(), &[value])?.into()),
            BasicValueEnum::PointerValue(_) => (Element::Counted, value),
            BasicValueEnum::IntValue(number) if number.get_type().get_bit_width() == 1 => (Element::Byte, value),
            BasicValueEnum::FloatValue(number) => {
                (Element::Word, self.builder.build_bit_cast(number, self.context.i64_type(), "")?)
            }
            _ => (Element::Word, value),
        })
    }

    /// Whether the object has one holder and no mark, so what holds it changes it where it is.
    fn held_once(&self, object: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let holders = self.builder.build_load(integer, object, "")?;
        // As the runtime reads the count: what the last other holder read, it read before it let go.
        if let Some(load) = holders.as_instruction_value() {
            load.set_atomic_ordering(AtomicOrdering::Acquire)
                .map_err(|_| Failure::new("the count of holders is read whole"))?;
        }

        let once = integer.const_int(1, false);
        Ok(self.builder.build_int_compare(IntPredicate::EQ, holders.into_int_value(), once, "")?)
    }

    fn set_element(
        &mut self,
        place: &'body Place,
        index: &'body Expression,
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let index = self.value(index)?.into_int_value();
        let value = self.value(value)?;
        self.keep(value);
        let (object, slot) = self.place_late(early, place)?;
        // The value may have grown the list, so the slot is read after it.
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let (start, length) = self.elements(list)?;
        self.within(index, length)?;
        self.kept.truncate(mark);
        // The list holds the value, and so does what reads the assignment.
        self.retain(value)?;
        let (element, held) = self.element(value)?;
        // An element that counts no holder is written over where it stands, when no other holder of the list reads it.
        let set = if matches!(element, Element::Word | Element::Byte) {
            let (at_once, by_call, set) = (self.block("at_once"), self.block("by_call"), self.block("set"));
            self.builder.build_conditional_branch(self.held_once(list)?, at_once, by_call)?;
            self.builder.position_at_end(at_once);
            // SAFETY: the index is one the list has.
            let place = unsafe { self.builder.build_gep(value.get_type(), start, &[index], "")? };
            self.builder.build_store(place, value)?;
            self.builder.build_unconditional_branch(set)?;
            self.builder.position_at_end(by_call);

            Some(set)
        } else {
            None
        };
        self.builder.build_call(self.runtime.sets[element as usize], &[slot.into(), index.into(), held.into()], "")?;
        if let Some(set) = set {
            self.builder.build_unconditional_branch(set)?;
            self.builder.position_at_end(set);
        }
        self.place_end(place, (object, slot), &[value])?;
        self.released(object)?;

        Ok(value)
    }

    fn append(&mut self, place: &'body Place, value: &'body Expression) -> Result<(), Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        // The value is worked out first, so the list copies itself when the value holds it.
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let (element, held) = self.element(value)?;
        let list = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), slot, "")?;
        let list = list.into_pointer_value();
        let (start, length) = self.elements(list)?;
        let room = self.builder.build_struct_gep(layouts::list(self.context), list, 4, "")?;
        let room = self.builder.build_load(self.context.i64_type(), room, "")?.into_int_value();
        let room = self.builder.build_int_compare(IntPredicate::NE, length, room, "")?;
        let ready = self.builder.build_and(self.held_once(list)?, room, "")?;
        let (at_once, by_call, added) = (self.block("at_once"), self.block("by_call"), self.block("added"));
        self.builder.build_conditional_branch(ready, at_once, by_call)?;
        self.builder.position_at_end(at_once);
        // SAFETY: the list has room for one more past its elements.
        let end = unsafe { self.builder.build_gep(value.get_type(), start, &[length], "")? };
        self.builder.build_store(end, value)?;
        let longer = self.builder.build_int_add(length, self.context.i64_type().const_int(1, false), "")?;
        let length = self.builder.build_struct_gep(layouts::list(self.context), list, 3, "")?;
        self.builder.build_store(length, longer)?;
        self.builder.build_unconditional_branch(added)?;
        self.builder.position_at_end(by_call);
        self.builder.build_call(self.runtime.adds[element as usize], &[slot.into(), held.into()], "")?;
        self.builder.build_unconditional_branch(added)?;
        self.builder.position_at_end(added);
        self.place_end(place, (object, slot), &[value])?;

        self.released(object)
    }

    fn join(&mut self, parts: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mark = self.kept.len();
        let mut values = Vec::with_capacity(parts.len());
        for part in parts {
            let (value, lent) = self.lend(part)?;
            if !lent {
                self.keep(value);
            }
            values.push(value);
        }
        let owned = self.kept.split_off(mark);
        let array = self.array(pointer.into(), &values)?;
        let count = self.context.i64_type().const_int(values.len() as u64, false);
        let joined = self.called(self.runtime.join, &[array.into(), count.into()])?;
        for value in owned {
            self.release(value)?;
        }

        Ok(joined)
    }

    /// Whether two `string`s hold, or don't hold, the same bytes.
    fn equals(
        &self,
        operator: Binary,
        lhs: BasicValueEnum<'context>,
        rhs: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if !matches!(operator, Binary::Equal | Binary::NotEqual) {
            let order = self.called(self.runtime.text_compare, &[lhs.into(), rhs.into()])?.into_int_value();

            return self.integer(operator, order, self.context.i64_type().const_zero());
        }
        let equal = self.called(self.runtime.text_equals, &[lhs.into(), rhs.into()])?.into_int_value();

        Ok(match operator {
            Binary::NotEqual => self.builder.build_not(equal, "")?.into(),
            _ => equal.into(),
        })
    }

    /// A new exception of `kind`, at the site being written.
    fn thrown(&self, kind: Exception, message: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        self.exception_of(kind.tag(), kind.name().as_bytes(), message)
    }

    /// A new exception object of the type `name` and its `tag`.
    fn exception_of(
        &self,
        tag: u64,
        name: &[u8],
        message: PointerValue<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let layout = *self.exception;
        let size = layout.object.size_of().ok_or(Failure::new("an exception has no size"))?;
        let object = self.memory(size)?;
        self.builder.build_store(object, self.context.i64_type().const_int(1, false))?;
        let table = self.builder.build_struct_gep(layout.object, object, 1, "")?;
        self.builder.build_store(table, layout.table)?;
        if self.declared.iter().any(|class| class.numbered) {
            self.number(layout.object, object)?;
        }
        self.describe(object, tag, name)?;
        let slot = self.message_slot(object)?;
        self.builder.build_store(slot, message)?;

        Ok(object)
    }

    /// The slot of an exception object that holds its message.
    fn message_slot(&self, object: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        Ok(self.builder.build_struct_gep(self.exception.object, object, ExceptionLayout::MESSAGE, "")?)
    }

    /// The slot of an exception object that holds the exception that caused it, or null.
    fn previous_slot(&self, object: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        Ok(self.builder.build_struct_gep(self.exception.object, object, ExceptionLayout::PREVIOUS, "")?)
    }

    /// Writes an exception's tag, its type's name, and the file and line of the site being written.
    fn describe(&self, object: PointerValue<'context>, tag: u64, name: &[u8]) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let layout = self.exception.object;
        let (file, line) = self.site.map_or(("", 0), |site| (site.file.as_str(), site.line));
        let slot = self.builder.build_struct_gep(layout, object, ExceptionLayout::KIND, "")?;
        self.builder.build_store(slot, integer.const_int(tag, false))?;
        self.write_text(object, ExceptionLayout::NAME, name)?;
        self.write_text(object, ExceptionLayout::FILE, file.as_bytes())?;
        let slot = self.builder.build_struct_gep(layout, object, ExceptionLayout::LINE, "")?;
        self.builder.build_store(slot, integer.const_int(u64::from(line), false))?;
        let slot = self.previous_slot(object)?;
        self.builder.build_store(slot, self.context.ptr_type(AddressSpace::default()).const_null())?;

        Ok(())
    }

    /// Writes the pointer and length of `text` to an exception's slot.
    fn write_text(&self, object: PointerValue<'context>, position: u32, text: &[u8]) -> Result<(), Failure> {
        let [pointer, length] = self.text(text);
        let slot = self.builder.build_struct_gep(self.exception.object, object, position, "")?;
        let bytes = self.builder.build_struct_gep(layouts::text(self.context), slot, 0, "")?;
        self.builder.build_store(bytes, pointer.into_pointer_value())?;
        let count = self.builder.build_struct_gep(layouts::text(self.context), slot, 1, "")?;
        self.builder.build_store(count, length.into_int_value())?;

        Ok(())
    }

    /// `size` bytes of zeroed memory.
    fn memory(&self, size: IntValue<'context>) -> Result<PointerValue<'context>, Failure> {
        let memory = self
            .builder
            .build_call(self.runtime.allocate, &[size.into()], "")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value();
        let (fails, goes_on) = (self.block("fails"), self.block("goes_on"));
        let missing = self.builder.build_is_null(memory, "")?;
        self.builder.build_conditional_branch(missing, fails, goes_on)?;
        self.builder.position_at_end(fails);
        self.builder.build_call(self.runtime.out_of_memory, &[], "")?;
        self.builder.build_unreachable()?;
        self.builder.position_at_end(goes_on);
        // LLVM leaves out the zeros that the object's own fields are then written over.
        self.builder.build_memset(memory, 8, self.context.i8_type().const_zero(), size)?;

        Ok(memory)
    }

    /// The pointer and length of `text`, as a constant of the object.
    fn text(&self, text: &[u8]) -> [BasicMetadataValueEnum<'context>; 2] {
        constant_text(self.context, self.module, text)
    }

    /// Throws the exception `of` names when `fails` holds.
    fn throw_if(&self, fails: IntValue<'context>, of: (Exception, &str)) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("throws"), self.block("goes_on"));
        self.builder.build_conditional_branch(fails, throws, goes_on)?;
        self.builder.position_at_end(throws);
        let exception = self.thrown(of.0, self.literal(of.1.as_bytes()))?;
        self.raise(exception)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The value of an expression that has one.
    fn value(&mut self, expression: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        // The checker refuses a `void` call where a value is read.
        self.expression(expression)?.ok_or(Failure::new("a `void` call has no value"))
    }

    fn condition(&mut self, expression: &'body Expression) -> Result<IntValue<'context>, Failure> {
        Ok(self.value(expression)?.into_int_value())
    }

    fn expression(&mut self, expression: &'body Expression) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let integer = self.context.i64_type();
        Ok(Some(match expression {
            Expression::Int(value) => integer.const_int(value.cast_unsigned(), true).into(),
            Expression::Float(value) => self.context.f64_type().const_float(*value).into(),
            Expression::Bool(value) => self.context.bool_type().const_int(u64::from(*value), false).into(),
            Expression::Text(text) => self.literal(text).into(),
            Expression::ArrayOf(values) => self.array_of(values)?,
            Expression::ArrayGet(array, key) => self.array_get(array, key)?,
            Expression::ArrayIsset(array, key) => self.array_isset(array, key)?,
            Expression::ArrayCount(array) => {
                let array = self.value(array)?;
                let length = self.called(self.runtime.arrays.count, &[array.into()])?;
                self.release(array)?;
                length
            }
            Expression::TextLength(text) => {
                let (text, lent) = self.glance(text)?;
                let [_, length] = self.held_text(text.into_pointer_value())?;
                self.let_go(text, lent)?;
                length.into_int_value().into()
            }
            Expression::Boxed(kind, value) => self.boxed(*kind, value)?,
            Expression::Cast(kind, value) => self.cast(*kind, value)?,
            Expression::Mixed(operator, one, two) => self.mixed_operator(*operator, one, two)?,
            Expression::Checked(mask, value, told, named) => self.type_checked(*mask, value, told, named)?,
            Expression::InstanceOf(value, class) => self.instance_of(value, class)?.into(),
            Expression::Instance(value, classes, name, told) => self.instance(value, classes, name, told)?,
            Expression::Facts => self.facts.into(),
            Expression::Join(parts) => self.join(parts)?,
            Expression::List(element, values) if is_made_once(expression) => {
                self.made_once(|writer| writer.list(*element, values))?
            }
            Expression::List(element, values) => self.list(*element, values)?,
            Expression::ListJoin(element, left, right) => self.list_join(*element, left, right)?,
            Expression::Index(list, index, kind) => self.index(list, index, *kind)?,
            Expression::SetElement(place, index, value) => self.set_element(place, index, value)?,
            Expression::Find(list, index, kind) => self.find(list, index, *kind)?,
            Expression::Table { key, values, entries } if is_made_once(expression) => {
                self.made_once(|writer| writer.table(*key, *values, entries))?
            }
            Expression::Table { key, values, entries } => self.table(*key, *values, entries)?,
            Expression::Lookup(table, key, kind, value) => self.lookup(table, key, *kind, *value)?,
            Expression::Has(table, key, kind) => self.has(table, key, *kind)?,
            Expression::Put(place, key, value, kind) => self.put(place, key, value.as_deref(), *kind)?,
            Expression::Remove(place, key, kind) => self.remove(place, key, *kind)?,
            Expression::Size(table) => {
                let (table, lent) = self.glance(table)?;
                let length = self.size(table.into_pointer_value())?;
                self.let_go(table, lent)?;
                length.into()
            }
            Expression::Keys(table, kind) => {
                let (table, lent) = self.glance(table)?;
                let keys = if *kind == Type::Mixed {
                    self.called(self.runtime.tables.any_keys, &[table.into()])?
                } else {
                    let of = self.context.i8_type().const_int(key_kind(*kind), false);
                    self.called(self.runtime.tables.keys, &[table.into(), of.into()])?
                };
                self.let_go(table, lent)?;
                keys
            }
            Expression::Values(table, kind) => {
                let (table, lent) = self.glance(table)?;
                let size = self.context.i64_type().const_int(size_of(*kind), false);
                let values = self.called(self.runtime.tables.values, &[table.into(), size.into()])?;
                self.let_go(table, lent)?;
                values
            }
            Expression::Null(kind) => value_type(self.context, *kind).const_zero(),
            Expression::Some(value) => {
                let value = self.value(value)?;
                self.some(value)?
            }
            Expression::Unwrap(value) => {
                let value = self.value(value)?.into_struct_value();
                self.builder.build_extract_value(value, 0, "")?
            }
            Expression::Collected(shape, value) => self.collected(shape, value)?,
            Expression::Parsed(shape, value, read, problems) => self.parsed(shape, value, *read, *problems)?.into(),
            Expression::IsKind(kind, value) => self.is_kind(*kind, value)?.into(),
            Expression::IsOf(classes, value) => self.is_of(classes, value)?.into(),
            Expression::ThrownIs(tags, exception) => self.thrown_is(tags, exception)?.into(),
            Expression::Unboxed(kind, value) => self.unboxed(*kind, value)?,
            Expression::IsNull(value) => {
                let (value, lent) = self.glance(value)?;
                let missing = self.missing(value)?;
                self.let_go(value, lent)?;
                missing.into()
            }
            Expression::Count(list) => {
                let (list, lent) = self.glance(list)?;
                let (_, length) = self.elements(list.into_pointer_value())?;
                self.let_go(list, lent)?;
                length.into()
            }
            Expression::IntToText(value) => {
                let value = self.value(value)?;
                self.called(self.runtime.int_to_text, &[value.into()])?
            }
            Expression::Local(local) => {
                let value = self.load(local.0)?;
                self.retain(value)?;
                value
            }
            Expression::Assign(local, value) => {
                if self.lender.as_ref().is_some_and(|lender| lender.local(*local)) {
                    let (value, _) = self.lend(value)?;
                    self.builder.build_store(self.locals[local.0], value)?;
                    self.retain(value)?;
                    value
                } else {
                    let value = self.value(value)?;
                    self.retain(value)?;
                    self.store(self.locals[local.0], value)?;
                    value
                }
            }
            Expression::Then(first, second) => {
                self.effect(first)?;
                return self.expression(second);
            }
            Expression::Replace(local, value) => {
                let held = self.load(local.0)?;
                let mark = self.kept.len();
                self.keep(held);
                let value = self.value(value)?;
                self.kept.truncate(mark);
                self.builder.build_store(self.locals[local.0], value)?;
                held
            }
            Expression::Await(operand, gives) => return self.awaited(operand, *gives),
            Expression::Wait(time) => self.waited(time)?,
            Expression::Pause => self.paused_for_any()?,
            Expression::Begin(operand) => self.begun(operand)?,
            Expression::Poll(operand) => self.polled(operand)?,
            Expression::Failed(operand) => self.failed(operand)?,
            Expression::Taken(operand, gives) => return self.taken(operand, *gives),
            Expression::Cancel(operand) => self.cancelled(operand)?,
            Expression::Kept(operand, source) => self.kept_origin(operand, source)?,
            Expression::Origin(operand) => self.origin(operand)?,
            Expression::Valid(local) => self.valid(*local)?,
            Expression::Current(local, kind) => self.current_value(*local, *kind)?,
            Expression::Exception(kind, message) => {
                let message = self.value(message)?.into_pointer_value();
                self.thrown(*kind, message)?.into()
            }
            Expression::Statics(class) => {
                let held = self.classes[class.0].cases.first().copied();
                held.ok_or(Failure::new("a class with no statics"))?.into()
            }
            Expression::ExceptionClass(exception) => {
                let exception = self.value(exception)?;
                let name = self
                    .builder
                    .build_call(self.runtime.exception_class, &[exception.into()], "")?
                    .try_as_basic_value()
                    .basic()
                    .ok_or(Failure::new("an exception's class has no name"))?;
                self.release(exception)?;
                name
            }
            Expression::Caused(exception, cause) => {
                let exception = self.value(exception)?;
                let mark = self.kept.len();
                self.keep(exception);
                let cause = self.value(cause)?;
                self.kept.truncate(mark);
                let slot = self.previous_slot(exception.into_pointer_value())?;
                self.store(slot, cause)?;
                exception
            }
            Expression::ExceptionPrevious(exception) => {
                let exception = self.value(exception)?;
                let slot = self.previous_slot(exception.into_pointer_value())?;
                let pointer = self.context.ptr_type(AddressSpace::default());
                let previous = self.builder.build_load(pointer, slot, "")?;
                self.retain(previous)?;
                self.release(exception)?;
                previous
            }
            Expression::ExceptionMessage(exception) => {
                let exception = self.value(exception)?;
                let slot = self.message_slot(exception.into_pointer_value())?;
                let pointer = self.context.ptr_type(AddressSpace::default());
                let message = self.builder.build_load(pointer, slot, "")?;
                self.retain(message)?;
                self.release(exception)?;
                message
            }
            // Only a text holds these, and the interpreter runs every text.
            Expression::Gave(_, expression) => return self.expression(expression),
            Expression::Called(site, expression) => {
                let outer = self.called_at.replace(site);
                let value = self.expression(expression);
                self.called_at = outer;
                return value;
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let value = self.expression(expression);
                self.site = outer;
                return value;
            }
            Expression::Invoke(slot, returns, arguments) => return self.invoke(*slot, *returns, arguments),
            Expression::New(class, constructor, arguments) => self.object(*class, constructor.0, arguments)?,
            Expression::Allocate(class) => self.allocate(*class)?.into(),
            Expression::Case(class, index) => {
                let case = self.case(*class, *index)?;
                self.retain(case.into())?;
                case.into()
            }
            Expression::Copy(class, source) => self.copy(*class, source)?,
            Expression::Initialize(object, class, values) => {
                let object = self.value(object)?;
                let mark = self.kept.len();
                self.keep(object);
                for (index, value) in values {
                    let value = self.value(value)?;
                    let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                    self.store(slot, value)?;
                    self.flag_write(object.into_pointer_value(), *class, *index)?;
                }
                self.kept.truncate(mark);
                object
            }
            Expression::Field(object, class, index) => {
                let (object, lent, slot, kind) = self.field(object, *class, *index)?;
                // A counted value takes its holder while no thread can change the slot and release it.
                let read = self.shared(*class).filter(|_| kind.is_pointer_type() || kind.is_struct_type());
                if let Some(statics) = read {
                    self.builder.build_call(self.runtime.statics_read, &[statics.into()], "")?;
                }
                let value = self.builder.build_load(kind, slot, "")?;
                if let Some(statics) = read {
                    self.retain(value)?;
                    self.builder.build_call(self.runtime.statics_read_end, &[statics.into()], "")?;
                    self.written(object, lent, value, *class, *index)?;
                    self.let_go(object, lent)?;
                    return Ok(Some(value));
                }
                self.written(object, lent, value, *class, *index)?;
                self.retain(value)?;
                self.let_go(object, lent)?;
                value
            }
            Expression::IsWritten(object, class, index) => {
                let (object, lent, slot, kind) = self.field(object, *class, *index)?;
                let value = self.builder.build_load(kind, slot, "")?;
                let flagged =
                    self.classes[class.0].late.iter().any(|unset| unset.field == *index && unset.flag.is_some());
                let written = match value {
                    BasicValueEnum::PointerValue(pointer) if !flagged => self.builder.build_is_not_null(pointer, "")?,
                    BasicValueEnum::StructValue(held) if !flagged => self.holds_something(held)?,
                    _ => self.written_flag(object, *class, *index)?,
                };
                self.let_go(object, lent)?;
                written.into()
            }
            Expression::ClassOf(object) => {
                let pointer = self.context.ptr_type(AddressSpace::default());
                let object = self.value(object)?;
                let header = layouts::header(self.context);
                let held = self.builder.build_struct_gep(header, object.into_pointer_value(), 1, "")?;
                let table = self.builder.build_load(pointer, held, "")?.into_pointer_value();
                let entries = layouts::table(self.context);
                let entry = self.builder.build_struct_gep(entries, table, layouts::CLASS_VALUE, "")?;
                let value = self.builder.build_load(pointer, entry, "")?;
                // The built-in exceptions share one table with no class value, and each object holds its class's name.
                let (unnamed, goes_on) = (self.block("unnamed"), self.block("classed"));
                let missing = self.builder.build_is_null(value.into_pointer_value(), "")?;
                let classed = self.block("table_class");
                self.builder.build_conditional_branch(missing, unnamed, classed)?;
                self.builder.position_at_end(classed);
                self.retain(value)?;
                let classed = self.current()?;
                self.builder.build_unconditional_branch(goes_on)?;
                self.builder.position_at_end(unnamed);
                let name = self
                    .builder
                    .build_call(self.runtime.exception_class_value, &[object.into()], "")?
                    .try_as_basic_value()
                    .basic()
                    .ok_or(Failure::new("an exception's class has no name"))?;
                let unnamed = self.current()?;
                self.builder.build_unconditional_branch(goes_on)?;
                self.builder.position_at_end(goes_on);
                let held = self.builder.build_phi(pointer, "")?;
                held.add_incoming(&[(&value, classed), (&name, unnamed)]);
                self.release(object)?;
                held.as_basic_value()
            }
            Expression::SetField(object, class, index, value) => {
                let (object, lent, slot, _) = self.field(object, *class, *index)?;
                let mark = self.kept.len();
                if !lent {
                    self.keep(object);
                }
                let value = self.value(value)?;
                self.kept.truncate(mark);
                self.retain(value)?;
                match self.shared(*class) {
                    Some(statics) => {
                        self.lock(statics)?;
                        // What the slot held is released once no thread waits for the lock, since that runs its code.
                        let held = self.builder.build_load(value.get_type(), slot, "")?;
                        self.builder.build_store(slot, value)?;
                        self.flag_write(object.into_pointer_value(), *class, *index)?;
                        self.published(None, value)?;
                        self.unlock()?;
                        self.release(held)?;
                    }
                    None => {
                        self.store(slot, value)?;
                        self.flag_write(object.into_pointer_value(), *class, *index)?;
                        self.published(Some(object.into_pointer_value()), value)?;
                    }
                }
                self.let_go(object, lent)?;
                value
            }
            Expression::Locked(object, class, value) => {
                let object = self.value(object)?;
                self.release(object)?;
                let statics = self.shared(*class);
                if let Some(statics) = statics {
                    self.lock(statics)?;
                }
                let value = self.value(value)?;
                if statics.is_some() {
                    self.unlock()?;
                }
                value
            }
            Expression::Unary(unary, operand) => {
                let operand = self.value(operand)?;
                match unary {
                    Unary::NegateInt => {
                        let zero = integer.const_zero();
                        self.checked("llvm.ssub.with.overflow", zero, operand.into_int_value())?.into()
                    }
                    Unary::NegateFloat => self.builder.build_float_neg(operand.into_float_value(), "")?.into(),
                    Unary::Not | Unary::BitwiseNot => self.builder.build_not(operand.into_int_value(), "")?.into(),
                    Unary::SquareRoot => self.square_root(operand.into_float_value())?.into(),
                }
            }
            Expression::Binary(operator, kind, lhs, rhs) => {
                let (lhs, left_lent) = self.lend(lhs)?;
                let mark = self.kept.len();
                if !left_lent {
                    self.keep(lhs);
                }
                let (rhs, right_lent) = self.glance(rhs)?;
                self.kept.truncate(mark);
                let result = match kind {
                    Type::Float => self.float(*operator, lhs.into_float_value(), rhs.into_float_value())?,
                    Type::Object => self.same(*operator, lhs, rhs)?,
                    Type::Text => self.equals(*operator, lhs, rhs)?,
                    Type::List(_)
                    | Type::Table { .. }
                    | Type::Function(_)
                    | Type::Tuple(_)
                    | Type::Async
                    | Type::Array
                    | Type::Mixed => {
                        return Err(Failure::new("an operator on collections, functions, an `Async` or an `Any`"));
                    }
                    Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => self.both(*operator, lhs, rhs)?,
                    Type::Int | Type::Bool => self.integer(*operator, lhs.into_int_value(), rhs.into_int_value())?,
                };
                self.let_go(lhs, left_lent)?;
                self.let_go(rhs, right_lent)?;
                result
            }
            Expression::And(lhs, rhs) => self.either(lhs, rhs, true)?,
            Expression::Or(lhs, rhs) => self.either(lhs, rhs, false)?,
            Expression::Conditional(condition, then, otherwise) => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                self.builder.position_at_end(yes);
                let first = self.value(then)?;
                let first_end = self.current()?;
                self.builder.build_unconditional_branch(after)?;
                self.builder.position_at_end(no);
                let second = self.value(otherwise)?;
                let second_end = self.current()?;
                self.builder.build_unconditional_branch(after)?;
                self.builder.position_at_end(after);
                let phi = self.builder.build_phi(first.get_type(), "")?;
                phi.add_incoming(&[(&first, first_end), (&second, second_end)]);
                phi.as_basic_value()
            }
            Expression::Call(id, arguments) => return self.call(*id, arguments),
            Expression::Parallel(id, arguments, count) => self.parallel(*id, arguments, count)?,
            Expression::Throw(exception, kind) => {
                let thrown = self.value(exception)?.into_pointer_value();
                self.raise(thrown)?;
                // Nothing runs here, and the code around the throw is still written.
                let after = self.block("after_throw");
                self.builder.position_at_end(after);
                value_type(self.context, *kind).const_zero()
            }
            Expression::Named(name, arguments) => self.named(name, arguments)?,
            Expression::Address(local) => self.locals[local.0].into(),
            Expression::Around(before, value, after) => {
                self.statements(before)?;
                // A `void` call, whose variables are written back after it, has no value.
                let value = self.expression(value)?;
                let mark = self.kept.len();
                if let Some(value) = value {
                    self.keep(value);
                }
                self.statements(after)?;
                self.kept.truncate(mark);
                // After the text's variables are read back, what it threw goes on from here.
                self.crossed()?;
                return Ok(value);
            }
            Expression::Leave(statement, kind) => {
                // What the statement so far kept is released here, as a throw releases it.
                let kept = self.kept.split_off(self.mark);
                for &value in &kept {
                    self.release(value)?;
                }
                self.statement(statement)?;
                self.kept.extend(kept);
                let after = self.block("after_leave");
                self.builder.position_at_end(after);
                value_type(self.context, *kind).const_zero()
            }
            Expression::Given(symbol, returns, arguments) => {
                let mark = self.kept.len();
                let arguments = self.values(arguments)?;
                self.kept.truncate(mark);
                let function = self.module.get_function(symbol).unwrap_or_else(|| {
                    let parameters: Vec<BasicMetadataTypeEnum<'context>> =
                        arguments.iter().map(|argument| argument.get_type().into()).collect();
                    let signature = value_type(self.context, *returns).fn_type(&parameters, false);
                    self.module.add_function(symbol, signature, None)
                });
                let passed: Vec<BasicMetadataValueEnum<'context>> = arguments.into_iter().map(Into::into).collect();
                let call = self.builder.build_call(function, &passed, "")?;
                return Ok(call.try_as_basic_value().basic());
            }
            Expression::Runtime(symbol @ ("sharp_call_value" | "sharp_new_of"), _, arguments) => {
                self.value_called(symbol, arguments)?
            }
            Expression::Runtime(symbol @ ("sharp_library_row" | "sharp_library_row_from"), _, arguments) => {
                self.row_called(symbol, arguments)?
            }
            Expression::Runtime("sharp_new_built_in" | "sharp_new", _, arguments) => self.made_by_name(arguments)?,
            Expression::Runtime("sharp_call_static", _, arguments) => self.called_static(arguments)?,
            Expression::Runtime("sharp_mb_strlen", _, arguments)
                if let [text, Expression::Text(encoding)] = arguments.as_slice()
                    && encoding == b"UTF-8" =>
            {
                let (text, lent) = self.lend(text)?;
                let encoding = self.literal(encoding);
                let counted = self.called(self.runtime.text_length, &[text.into(), encoding.into()])?;
                if !lent {
                    self.release(text)?;
                }

                counted
            }
            Expression::Runtime(symbol, returns, arguments) => {
                // A read of a property runs none of the program's code until it warns, so it reads a local where it is:
                // the local stays the one holder, and the cycle collector hears of no holder lost.
                let lent = matches!(*symbol, "sharp_property" | "sharp_property_isset") && arguments.iter().all(steady);
                let runs_code = runs_code(symbol);
                let mark = self.kept.len();
                let mut read = Vec::with_capacity(arguments.len());
                let mut held = Vec::with_capacity(arguments.len());
                for argument in arguments {
                    let (value, lent) = match argument {
                        Expression::Local(local) if lent => (self.load(local.0)?, true),
                        argument if runs_code => (self.value(argument)?, false),
                        argument => self.lend(argument)?,
                    };
                    if !lent {
                        self.keep(value);
                        held.push(value);
                    }
                    read.push(value);
                }
                self.kept.truncate(mark);
                let arguments = read;
                // An `Any` is two words, which the runtime reads where they are.
                let mut given = Vec::with_capacity(arguments.len());
                for &argument in &arguments {
                    given.push(if is_mixed(argument) {
                        self.array(argument.get_type(), &[argument])?.into()
                    } else {
                        argument
                    });
                }
                // Each place in the code that reads a property keeps where it last found it.
                if matches!(*symbol, "sharp_property" | "sharp_property_isset") {
                    let integer = self.context.i64_type();
                    let kept = self.module.add_global(integer, None, "kept");
                    kept.set_initializer(&integer.const_zero());
                    kept.set_linkage(Linkage::Private);
                    given.push(kept.as_pointer_value().into());
                }
                let function = self.module.get_function(symbol).unwrap_or_else(|| {
                    let parameters: Vec<BasicMetadataTypeEnum<'context>> =
                        given.iter().map(|argument| argument.get_type().into()).collect();
                    let signature = value_type(self.context, *returns).fn_type(&parameters, false);
                    self.module.add_function(symbol, signature, None)
                });
                let passed: Vec<BasicMetadataValueEnum<'context>> = given.iter().copied().map(Into::into).collect();
                let call = self.builder.build_call(function, &passed, "")?;
                for argument in held {
                    self.release(argument)?;
                }
                // These throw, and their result has no place for what they threw: `exit` throws a request's end.
                if runs_code {
                    self.crossed()?;
                }
                let result = call.try_as_basic_value().basic();
                // A read by name throws for a property nothing wrote, and gives null then: only a null is asked about.
                if *symbol == "sharp_property"
                    && let Some(read) = result
                {
                    let [_, tag] = self.words(read)?;
                    let null = tag.get_type().const_zero();
                    self.crossed_when(self.builder.build_int_compare(IntPredicate::EQ, tag, null, "")?)?;
                }
                return Ok(result);
            }
            Expression::Mutate(symbol, place, arguments, returns) => {
                let (object, slot, arguments) = match place.as_ref() {
                    // What the method takes is worked out before the slot, which a change of the outer `List` moves.
                    Place::Element(outer, index) => {
                        let index = self.value(index)?;
                        let arguments = self.values(arguments)?;
                        let (object, slot) = self.element_slot(outer, index)?;
                        (object, slot, arguments)
                    }
                    _ => {
                        let (object, slot) = self.place(place)?;
                        let mark = self.kept.len();
                        if let Some((object, false)) = object {
                            self.keep(object);
                        }
                        let arguments = self.values(arguments)?;
                        self.kept.truncate(mark);
                        (object, slot, arguments)
                    }
                };
                let passed: Vec<BasicValueEnum<'context>> =
                    std::iter::once(slot.into()).chain(arguments.iter().copied()).collect();
                let function = self.module.get_function(symbol).unwrap_or_else(|| {
                    let parameters: Vec<BasicMetadataTypeEnum<'context>> =
                        passed.iter().map(|argument| argument.get_type().into()).collect();
                    let signature = match returns {
                        Some(returns) => value_type(self.context, *returns).fn_type(&parameters, false),
                        None => self.context.void_type().fn_type(&parameters, false),
                    };
                    self.module.add_function(symbol, signature, None)
                });
                let passed: Vec<BasicMetadataValueEnum<'context>> = passed.into_iter().map(Into::into).collect();
                let call = self.builder.build_call(function, &passed, "")?;
                self.published_place(place, (object, slot), &arguments)?;
                // The function keeps what it takes by holding it once more.
                for argument in arguments {
                    self.release(argument)?;
                }
                self.released(object)?;
                if symbol.starts_with("sharp_offset_") {
                    self.crossed()?;
                }
                return Ok(call.try_as_basic_value().basic());
            }
            Expression::IntToFloat(value) => {
                let value = self.value(value)?.into_int_value();
                self.builder.build_signed_int_to_float(value, self.context.f64_type(), "")?.into()
            }
            Expression::FloatToInt(value) => {
                let value = self.value(value)?.into_float_value();
                let float = self.context.f64_type();
                // Neither NaN nor a value past the `int` range is at least -2^63 and below 2^63.
                let (lowest, past) = ((-2.0f64).powi(63), 2.0f64.powi(63));
                let low =
                    self.builder.build_float_compare(FloatPredicate::OGE, value, float.const_float(lowest), "")?;
                let high = self.builder.build_float_compare(FloatPredicate::OLT, value, float.const_float(past), "")?;
                let held = self.builder.build_and(low, high, "")?;
                let fails = self.builder.build_not(held, "")?;
                self.throw_if(fails, OVERFLOW)?;
                self.builder.build_float_to_signed_int(value, integer, "")?.into()
            }
        }))
    }

    /// The value of the expression, and whether another holder keeps it: then it is not counted, and no code releases
    /// it.
    fn lend(&mut self, expression: &'body Expression) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        // A static may change on another thread, so nothing borrows it.
        let shared = matches!(expression, Expression::Field(_, class, _) if self.shared(*class).is_some());
        if shared || !self.lender.as_ref().is_some_and(|lender| lender.lends(expression)) {
            return Ok((self.value(expression)?, false));
        }
        let value = match expression {
            Expression::Local(local) => self.load(local.0)?,
            Expression::Case(class, index) => self.case(*class, *index)?.into(),
            Expression::Field(object, class, index) => {
                let (object, lent, slot, kind) = self.field(object, *class, *index)?;
                let value = self.builder.build_load(kind, slot, "")?;
                self.written(object, lent, value, *class, *index)?;
                value
            }
            Expression::Index(list, index, kind) => {
                let (list, lent) = self.lend(list)?;
                self.element_at(list, lent, index, *kind)?
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let value = self.lend(expression);
                self.site = outer;
                return value;
            }
            Expression::Then(first, second) => {
                self.effect(first)?;
                return self.lend(second);
            }
            Expression::Boxed(kind, value) => {
                let (value, lent) = self.lend(value)?;
                return Ok((self.boxed_value(*kind, value)?, lent));
            }
            Expression::Conditional(condition, then, otherwise) => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                let mut held = Vec::with_capacity(2);
                for (block, expression) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    let (value, _) = self.lend(expression)?;
                    held.push((value, self.current()?));
                    self.builder.build_unconditional_branch(after)?;
                }
                self.builder.position_at_end(after);
                let phi = self.builder.build_phi(held[0].0.get_type(), "")?;
                for (value, block) in &held {
                    phi.add_incoming(&[(value, *block)]);
                }
                phi.as_basic_value()
            }
            // A text the source writes, the statics of a class and null have no count to take.
            _ => self.value(expression)?,
        };

        Ok((value, true))
    }

    /// As [`Self::lend`], for a value the code reads at once, before it works out anything else: a local holds it until
    /// then, whatever changes the local later.
    fn glance(&mut self, expression: &'body Expression) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        match expression {
            Expression::Local(local) => Ok((self.load(local.0)?, true)),
            Expression::Then(first, second) => {
                self.effect(first)?;
                self.glance(second)
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let value = self.glance(expression);
                self.site = outer;

                value
            }
            // Another thread may write a field of app state, so nothing reads one without a holder.
            Expression::Field(object, class, index) if !self.shares() => {
                let (object, lent) = self.glance(object)?;
                let kind = value_type(self.context, self.classes[class.0].fields[*index]);
                let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                let value = self.builder.build_load(kind, slot, "")?;
                self.written(object, lent, value, *class, *index)?;
                if !lent {
                    self.retain(value)?;
                    self.release(object)?;
                }

                Ok((value, lent))
            }
            Expression::Index(list, index, kind) if borrow::is_read(index) => {
                let (list, lent) = self.glance(list)?;
                let value = self.element_at(list, lent, index, *kind)?;
                if !lent {
                    self.retain(value)?;
                    self.release(list)?;
                }

                Ok((value, lent))
            }
            expression => self.lend(expression),
        }
    }

    /// Works the expression out for what it does, and keeps no holder of its value.
    fn effect(&mut self, expression: &'body Expression) -> Result<(), Failure> {
        match expression {
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let done = self.effect(expression);
                self.site = outer;
                done
            }
            Expression::Assign(local, value) => self.set(*local, value),
            expression => match self.expression(expression)? {
                Some(value) => self.release(value),
                None => Ok(()),
            },
        }
    }

    /// Gives the local the value, whose holder it becomes unless it only holds what another holder keeps.
    fn set(&mut self, local: Local, value: &'body Expression) -> Result<(), Failure> {
        if self.lender.as_ref().is_some_and(|lender| lender.local(local)) {
            let (value, _) = self.lend(value)?;
            self.builder.build_store(self.locals[local.0], value)?;

            return Ok(());
        }
        let mut added = Vec::new();
        if self.lender.as_ref().is_some_and(|lender| lender.gives_up(local)) && adds_to(value, local, &mut added) {
            return self.add_to(local, &added);
        }
        let value = self.value(value)?;

        self.store(self.locals[local.0], value)
    }

    /// Gives the local its own list with the elements of the others after it. The local gives its holder up to the
    /// join, so a list nothing else holds takes them where it is.
    fn add_to(&mut self, local: Local, added: &[(Element, &'body Expression)]) -> Result<(), Failure> {
        let mark = self.kept.len();
        let mut lists = Vec::with_capacity(added.len());
        for (element, list) in added {
            let list = self.value(list)?;
            self.keep(list);
            lists.push((*element, list));
        }
        self.kept.truncate(mark);
        let mut joined = self.load(local.0)?;
        for (element, list) in lists {
            joined = self.called(self.runtime.joins[element as usize], &[joined.into(), list.into()])?;
        }
        self.builder.build_store(self.locals[local.0], joined)?;

        Ok(())
    }

    /// Whether a `return` of the local takes the holder the local is, since no code reads the local after it.
    fn gives_up(&self, local: Local) -> bool {
        let runs_on = self.scopes.iter().any(|scope| matches!(scope, Scope::Try { .. }));

        self.coroutine.is_none() && !runs_on && self.lender.as_ref().is_some_and(|lender| lender.gives_up(local))
    }

    /// The value of the local, which holds nothing from then on.
    fn given_up(&self, local: Local) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.load(local.0)?;
        self.builder.build_store(self.locals[local.0], value.get_type().const_zero())?;

        Ok(value)
    }

    /// Releases a value that [`Self::lend`] gave, unless another holder keeps it.
    fn let_go(&self, value: BasicValueEnum<'context>, lent: bool) -> Result<(), Failure> {
        if lent { Ok(()) } else { self.release(value) }
    }

    /// The values a call passes, which the function borrows. The caller holds each until the call returns.
    fn passed(&mut self, expressions: &'body [Expression]) -> Result<Vec<BasicValueEnum<'context>>, Failure> {
        expressions
            .iter()
            .map(|expression| {
                let (value, lent) = self.lend(expression)?;
                if !lent {
                    self.keep(value);
                }
                Ok(value)
            })
            .collect()
    }

    /// Releases what the caller held for the call whose values are kept since `mark`.
    fn returned(&mut self, mark: usize) -> Result<(), Failure> {
        for value in self.kept.split_off(mark) {
            self.release(value)?;
        }

        Ok(())
    }

    fn retain(&self, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        if let Some(object) = self.counted(value)? {
            self.builder.build_call(self.counting.retain, &[object.into()], "")?;
        }

        Ok(())
    }

    fn release(&self, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        if let Some(object) = self.counted(value)? {
            self.builder.build_call(self.counting.release, &[object.into()], "")?;
        }

        Ok(())
    }

    /// Writes `value`, whose holder the slot becomes, and releases the object the slot held.
    fn store(&self, slot: PointerValue<'context>, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        let held = if value.is_pointer_value() || is_mixed(value) {
            Some(self.builder.build_load(value.get_type(), slot, "")?)
        } else {
            None
        };
        self.builder.build_store(slot, value)?;
        if let Some(held) = held {
            self.release(held)?;
        }

        Ok(())
    }

    fn enter_frame(&mut self, object: &'body Expression, arguments: &'body Expression) -> Result<(), Failure> {
        let object = self.value(object)?;
        let length = self.context.i64_type().const_int(self.name.len() as u64, false);
        let name = self.builder.build_global_string_ptr(&String::from_utf8_lossy(self.name), "name")?;
        let name = name.as_pointer_value().into();
        self.call_runtime("sharp_frame_enter", &[name, length.into(), object])?;

        self.keep_values(arguments)
    }

    /// Gives the runtime the arguments to keep, one at a time where the function writes each.
    fn keep_values(&mut self, arguments: &'body Expression) -> Result<(), Failure> {
        let listed = match arguments {
            Expression::ArrayOf(items) if items.iter().all(|item| matches!(item, Item::Next(_))) => items,
            _ => {
                let arguments = self.value(arguments)?;
                return self.call_runtime("sharp_frame_values", &[arguments]);
            }
        };
        for item in listed {
            if let Item::Next(value) = item {
                let value = self.value(value)?;
                self.call_runtime("sharp_frame_value", &[value])?;
            }
        }

        Ok(())
    }

    fn call_runtime(&self, symbol: &str, passed: &[BasicValueEnum<'context>]) -> Result<(), Failure> {
        let function = self.module.get_function(symbol).unwrap_or_else(|| {
            let parameters: Vec<BasicMetadataTypeEnum<'context>> =
                passed.iter().map(|argument| argument.get_type().into()).collect();
            let signature = self.context.void_type().fn_type(&parameters, false);
            self.module.add_function(symbol, signature, None)
        });
        let passed: Vec<BasicMetadataValueEnum<'context>> = passed.iter().copied().map(Into::into).collect();
        self.builder.build_call(function, &passed, "")?;

        Ok(())
    }

    fn release_locals(&self) -> Result<(), Failure> {
        if self.framed {
            self.call_runtime("sharp_frame_leave", &[])?;
        }
        let paused = self.coroutine.is_some_and(|frame| frame.generates());
        for (local, kind) in &self.objects {
            let held = self.builder.build_load(*kind, *local, "")?;
            // The collector reads and writes a paused body's locals, so each is read from its slot again, and emptied
            // before its object is let go.
            if paused {
                if let Some(load) = held.as_instruction_value() {
                    load.set_volatile(true).map_err(|_| Failure::new("a local is read by other than a load"))?;
                }
                self.builder.build_store(*local, kind.const_zero())?;
            }
            self.release(held)?;
        }

        Ok(())
    }

    /// Room for one value of any type that the runtime writes.
    fn out(&self) -> Result<PointerValue<'context>, Failure> {
        self.room(value_type(self.context, Type::Mixed))
    }

    /// Room on the stack for one value of the type, taken once however often the code around it runs.
    fn room(&self, kind: BasicTypeEnum<'context>) -> Result<PointerValue<'context>, Failure> {
        let entry = self.function.get_first_basic_block().ok_or(Failure::new("a function has no entry"))?;
        let builder = self.context.create_builder();
        match entry.get_first_instruction() {
            Some(first) => builder.position_before(&first),
            None => builder.position_at_end(entry),
        }

        Ok(builder.build_alloca(kind, "room")?)
    }

    /// A call of the method of a name, with the object and the arguments as one run of values of any type.
    fn named(
        &mut self,
        name: &'body Expression,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let name = self.value(name)?;
        self.keep(name);
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let result = self.called_by_name("sharp_call_method", &[name], values)?;
        self.release(name)?;
        self.crossed()?;

        Ok(result)
    }

    /// A call of the static method of a class, by the names of the class and the method, the first two arguments, with
    /// the others as one run of values of any type.
    fn called_static(&mut self, arguments: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let Some(([class, method], arguments)) = arguments.split_first_chunk() else {
            return Err(Failure::new("a call of a static method names no class and method"));
        };
        let mark = self.kept.len();
        let class = self.value(class)?;
        self.keep(class);
        let method = self.value(method)?;
        self.keep(method);
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let result = self.called_by_name("sharp_call_static", &[class, method], values)?;
        self.release(method)?;
        self.release(class)?;
        self.crossed()?;

        Ok(result)
    }

    /// `new` of a class the runtime writes, by its name, the first argument, with the others as one run of values.
    fn made_by_name(&mut self, arguments: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let (name, arguments) = arguments.split_first().ok_or(Failure::new("a `new` names no class"))?;
        let mark = self.kept.len();
        let name = self.value(name)?;
        self.keep(name);
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let result = self.called_by_name("sharp_new_built_in", &[name], values)?;
        self.release(name)?;
        self.crossed()?;

        Ok(result)
    }

    /// Calls the runtime's function that takes the first of the values as what to call or make, with the others.
    fn value_called(
        &mut self,
        symbol: &str,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let result = self.called_by_name(symbol, &[], values)?;
        self.crossed()?;

        Ok(result)
    }

    /// Calls the function of the library's row the first value numbers, which takes the holder of each other one. The
    /// symbol that says its caller takes the two classes of it first.
    fn row_called(
        &mut self,
        symbol: &str,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let Some((Expression::Int(number), arguments)) = arguments.split_first() else {
            return Err(Failure::new("a call of the library names no row"));
        };
        let callers = if symbol == "sharp_library_row_from" { 2 } else { 0 };
        let Some((callers, arguments)) = arguments.split_at_checked(callers) else {
            return Err(Failure::new("a call of the library names no caller"));
        };
        let number = u64::try_from(*number).map_err(|_| Failure::new("a row's number is below zero"))?;
        let mark = self.kept.len();
        let values = self.values(arguments)?;
        self.kept.truncate(mark);
        let (held, count) = self.held(values)?;
        // The classes are texts of the program, which nothing releases.
        let callers = self.values(callers)?;
        self.kept.truncate(mark);
        let pointer = self.context.ptr_type(AddressSpace::default());
        let row = self.context.i32_type();
        let integer = self.context.i64_type();
        let mut passed: Vec<BasicMetadataValueEnum<'context>> =
            vec![row.const_int(number, false).into(), held.into(), integer.const_int(count, false).into()];
        passed.extend(callers.iter().map(|class| BasicMetadataValueEnum::from(*class)));
        let function = self.module.get_function(symbol).unwrap_or_else(|| {
            let mut taken: Vec<BasicMetadataTypeEnum<'context>> = vec![row.into(), pointer.into(), integer.into()];
            taken.extend(callers.iter().map(|class| BasicMetadataTypeEnum::from(class.get_type())));
            let signature = value_type(self.context, Type::Mixed).fn_type(&taken, false);
            self.module.add_function(symbol, signature, None)
        });
        let result = self.called(function, &passed)?;
        self.crossed()?;

        Ok(result)
    }

    /// Stores the values side by side, for a call that takes them as an array, and gives where and how many.
    fn held(&mut self, values: Vec<BasicValueEnum<'context>>) -> Result<(PointerValue<'context>, u64), Failure> {
        let count = u32::try_from(values.len()).map_err(|_| Failure::new("a call has too many arguments"))?;
        let run = value_type(self.context, Type::Mixed).array_type(count);
        let held = self.room(run.into())?;
        let integer = self.context.i64_type();
        for (place, argument) in (0..).zip(values) {
            let index = [integer.const_zero(), integer.const_int(place, false)];
            // SAFETY: `place` is below the array's length.
            let slot = unsafe { self.builder.build_in_bounds_gep(run, held, &index, "") }?;
            self.builder.build_store(slot, argument)?;
        }

        Ok((held, u64::from(count)))
    }

    /// A call the table of names answers, which takes the holder of each value.
    fn called_by_name(
        &mut self,
        symbol: &str,
        names: &[BasicValueEnum<'context>],
        values: Vec<BasicValueEnum<'context>>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = value_type(self.context, Type::Mixed);
        let (held, count) = self.held(values)?;
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        // The class whose method this code is, which decides what it may call.
        let written = self.function.get_name().to_bytes();
        let from = written.windows(2).position(|pair| pair == b"::").map_or(&[][..], |at| &written[..at]);
        let from = self.literal(from);
        let count = integer.const_int(count, false);
        let mut passed: Vec<BasicMetadataValueEnum<'context>> = Vec::with_capacity(5);
        passed.extend(names.iter().copied().map(BasicMetadataValueEnum::from));
        passed.extend([BasicMetadataValueEnum::from(held), count.into(), from.into()]);
        let function = self.module.get_function(symbol).unwrap_or_else(|| {
            let mut taken: Vec<BasicMetadataTypeEnum<'context>> = vec![pointer.into(); names.len()];
            taken.extend([BasicMetadataTypeEnum::from(pointer), integer.into(), pointer.into()]);
            self.module.add_function(symbol, value.fn_type(&taken, false), None)
        });

        self.called(function, &passed)
    }

    fn array_of(&mut self, items: &'body [Item]) -> Result<BasicValueEnum<'context>, Failure> {
        // A call for each entry of a data file makes a function LLVM takes minutes on, so a large array of literals is
        // one constant, which the runtime reads.
        let mut stored = Vec::new();
        if store_array(items, &mut stored).is_some_and(|entries| entries > STORED_PAST) {
            return self.called(self.runtime.arrays.literal, &self.text(&stored));
        }
        let slot = self.room(self.context.ptr_type(AddressSpace::default()).into())?;
        let array = self.called(self.runtime.arrays.new, &[])?;
        self.builder.build_store(slot, array)?;
        let mark = self.kept.len();
        self.keep(array);
        for item in items {
            match item {
                Item::Next(value) => self.add(self.runtime.arrays.push, slot, value)?,
                Item::Spread(values) => self.add(self.runtime.arrays.spread, slot, values)?,
                Item::At(key, value) => {
                    let key = self.value(key)?;
                    let held = self.kept.len();
                    self.keep(key);
                    let value = self.value(value)?;
                    self.kept.truncate(held);
                    let [word, tag] = self.words(key)?;
                    let [value_word, value_tag] = self.words(value)?;
                    let arguments = [slot.into(), word.into(), tag.into(), value_word.into(), value_tag.into()];
                    self.builder.build_call(self.runtime.arrays.set, &arguments, "")?;
                    self.release(key)?;
                }
            }
        }
        self.kept.truncate(mark);

        Ok(array)
    }

    /// Gives the runtime's function the value, which it takes, to add to the array the slot holds.
    fn add(
        &mut self,
        function: FunctionValue<'context>,
        slot: PointerValue<'context>,
        value: &'body Expression,
    ) -> Result<(), Failure> {
        let value = self.value(value)?;
        let [word, tag] = self.words(value)?;
        self.builder.build_call(function, &[slot.into(), word.into(), tag.into()], "")?;

        Ok(())
    }

    /// The array and the key of a read, each released once the runtime has answered.
    fn entry(
        &mut self,
        array: &'body Expression,
        key: &'body Expression,
    ) -> Result<(BasicValueEnum<'context>, BasicValueEnum<'context>), Failure> {
        let array = self.value(array)?;
        let mark = self.kept.len();
        self.keep(array);
        let key = self.value(key)?;
        self.kept.truncate(mark);

        Ok((array, key))
    }

    fn array_get(
        &mut self,
        array: &'body Expression,
        key: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (array, key) = self.entry(array, key)?;
        let [word, tag] = self.words(key)?;
        let out = self.out()?;
        self.builder.build_call(self.runtime.arrays.get, &[array.into(), word.into(), tag.into(), out.into()], "")?;
        let value = self.builder.build_load(value_type(self.context, Type::Mixed), out, "")?;
        self.release(key)?;
        self.release(array)?;

        Ok(value)
    }

    fn array_isset(
        &mut self,
        array: &'body Expression,
        key: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (array, key) = self.entry(array, key)?;
        let [word, tag] = self.words(key)?;
        let found = self.called(self.runtime.arrays.isset, &[array.into(), word.into(), tag.into()])?;
        self.release(key)?;
        self.release(array)?;

        Ok(found)
    }

    fn array_set(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        value: &'body Expression,
    ) -> Result<(), Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let key = self.value(key)?;
        self.keep(key);
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let [word, tag] = self.words(key)?;
        let [value_word, value_tag] = self.words(value)?;
        let arguments = [slot.into(), word.into(), tag.into(), value_word.into(), value_tag.into()];
        self.builder.build_call(self.runtime.arrays.set, &arguments, "")?;
        self.release(key)?;
        self.place_end(place, (object, slot), &[value])?;

        self.released(object)
    }

    fn array_push(&mut self, place: &'body Place, value: &'body Expression) -> Result<(), Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let [word, tag] = self.words(value)?;
        self.builder.build_call(self.runtime.arrays.push, &[slot.into(), word.into(), tag.into()], "")?;
        self.place_end(place, (object, slot), &[value])?;

        self.released(object)
    }

    fn array_increment(&mut self, place: &'body Place, key: &'body Expression) -> Result<(), Failure> {
        let early = self.place_early(place)?;
        let mark = self.kept.len();
        self.keep_early(early);
        let key = self.value(key)?;
        self.kept.truncate(mark);
        let (object, slot) = self.place_late(early, place)?;
        let [word, tag] = self.words(key)?;
        self.builder.build_call(self.runtime.arrays.increment, &[slot.into(), word.into(), tag.into()], "")?;
        self.release(key)?;
        self.place_end(place, (object, slot), &[])?;

        self.released(object)
    }

    fn released(&self, object: Option<Lent<'context>>) -> Result<(), Failure> {
        object.map_or(Ok(()), |(object, lent)| self.let_go(object, lent))
    }

    /// A value of the type as one of any type, which takes its holder.
    fn boxed(&mut self, kind: Type, value: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;

        self.boxed_value(kind, value)
    }

    /// The value as one of any type, which has the holder the value has.
    fn boxed_value(
        &self,
        mut kind: Type,
        mut value: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        // A `T?` of a number or a `bool` is its value and whether it is there.
        let mut there = None;
        if kind.is_maybe() {
            let held = value.into_struct_value();
            value = self.builder.build_extract_value(held, 0, "")?;
            there = Some(self.builder.build_extract_value(held, 1, "")?.into_int_value());
            kind = match kind {
                Type::MaybeInt => Type::Int,
                Type::MaybeFloat => Type::Float,
                _ => Type::Bool,
            };
        }
        let (word, tag) = match kind {
            Type::Bool => (self.builder.build_int_z_extend(value.into_int_value(), integer, "")?, 1),
            Type::Int => (value.into_int_value(), 2),
            Type::Float => (self.builder.build_bit_cast(value, integer, "")?.into_int_value(), 3),
            Type::Text => (self.builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?, COUNTED_TAG),
            Type::Array => (self.builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?, COUNTED_TAG + 1),
            Type::Object => (self.builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?, COUNTED_TAG + 2),
            Type::Mixed => return Ok(value),
            _ => return Err(Failure::new("a value of this type is no PHP value")),
        };
        let mut tag = integer.const_int(tag, false);
        // A counted `T?` is the pointer a `T` is, null for none.
        if value.is_pointer_value() {
            let none = self.builder.build_is_null(value.into_pointer_value(), "")?;
            tag = self.builder.build_select(none, integer.const_zero(), tag, "")?.into_int_value();
        }
        if let Some(there) = there {
            tag = self.builder.build_select(there, tag, integer.const_zero(), "")?.into_int_value();
        }
        let empty = value_type(self.context, Type::Mixed).into_struct_type().const_zero();
        let held = self.builder.build_insert_value(empty, word, 0, "")?;
        let held = self.builder.build_insert_value(held, tag, 1, "")?;

        Ok(held.into_struct_value().into())
    }

    fn cast(&mut self, kind: Type, value: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;
        let [word, tag] = self.words(value)?;
        let function = match kind {
            Type::Int => self.runtime.arrays.int,
            Type::Text => self.runtime.arrays.text,
            Type::Bool => self.runtime.arrays.bool,
            Type::Float => self.runtime.arrays.float,
            // A checked value is an array or an object already, so its holder becomes that one's.
            Type::Array | Type::Object => {
                let pointer = self.context.ptr_type(AddressSpace::default());
                return Ok(self.builder.build_int_to_ptr(word, pointer, "")?.into());
            }
            _ => return Err(Failure::new("a cast to this type")),
        };
        let cast = self.called(function, &[word.into(), tag.into()])?;
        self.release(value)?;
        // An object's `__toString` runs, and throws.
        if kind == Type::Text {
            self.crossed()?;
        }

        Ok(cast)
    }

    fn mixed_operator(
        &mut self,
        operator: MixedOperator,
        one: &'body Expression,
        two: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let one = self.value(one)?;
        self.keep(one);
        let two = self.value(two)?;
        self.kept.truncate(mark);
        let [one_word, one_tag] = self.words(one)?;
        let [two_word, two_tag] = self.words(two)?;
        let number = self.context.i64_type().const_int(operator as u64, false);
        let out = self.out()?;
        let arguments = [number.into(), one_word.into(), one_tag.into(), two_word.into(), two_tag.into(), out.into()];
        self.builder.build_call(self.runtime.arrays.operator, &arguments, "")?;
        self.release(one)?;
        self.release(two)?;
        self.crossed()?;

        Ok(self.builder.build_load(value_type(self.context, Type::Mixed), out, "")?)
    }

    fn type_checked(
        &mut self,
        mask: u64,
        value: &'body Expression,
        told: &[u8],
        classes: &[u8],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;
        let [word, tag] = self.words(value)?;
        if !classes.is_empty() {
            let (classes, told) = (self.literal(classes), self.literal(told));
            let arguments = [word.into(), tag.into(), classes.into(), told.into()];
            let refused = self.called(self.runtime.arrays.check_classes, &arguments)?.into_int_value();
            let zero = self.context.i64_type().const_zero();
            let refused = self.builder.build_int_compare(IntPredicate::NE, refused, zero, "")?;
            self.crossed_when(refused)?;
        }
        let mask = self.context.i64_type().const_int(mask, false);
        let out = self.out()?;
        let told = self.literal(told);
        let arguments = [word.into(), tag.into(), mask.into(), out.into(), told.into()];
        let refused = self.called(self.runtime.arrays.check, &arguments)?.into_int_value();
        let zero = self.context.i64_type().const_zero();
        let refused = self.builder.build_int_compare(IntPredicate::NE, refused, zero, "")?;
        self.crossed_when(refused)?;

        Ok(self.builder.build_load(value_type(self.context, Type::Mixed), out, "")?)
    }

    fn instance(
        &mut self,
        value: &'body Expression,
        classes: &[ClassId],
        name: &[u8],
        told: &[u8],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.value(value)?;
        let [word, tag] = self.words(value)?;
        let (tables, count) = self.tables(classes);
        let (name, told) = (self.literal(name), self.literal(told));
        let arguments = [word.into(), tag.into(), tables.into(), count.into(), name.into(), told.into()];
        let object = self.called(self.runtime.arrays.instance, &arguments)?;
        let refused = self.builder.build_is_null(object.into_pointer_value(), "")?;
        self.crossed_when(refused)?;

        Ok(object)
    }

    fn instance_of(
        &mut self,
        value: &'body Expression,
        class: &'body Expression,
    ) -> Result<IntValue<'context>, Failure> {
        let value = self.value(value)?;
        let [word, tag] = self.words(value)?;
        let zero = self.context.i64_type().const_zero();
        let written = match class {
            Expression::Boxed(_, name) => match &**name {
                Expression::Text(name) => Some(name),
                _ => None,
            },
            _ => None,
        };
        let is = if let Some(name) = written {
            let is_it = |held: &Vec<u8>| held.eq_ignore_ascii_case(name);
            let classes: Vec<_> = (0..self.declared.len())
                .map(ClassId)
                .filter(|class| {
                    let held = &self.declared[class.0];
                    !held.interface && (is_it(&held.name) || held.above.iter().any(is_it))
                })
                .collect();
            let (tables, count) = self.tables(&classes);
            let name = self.literal(name);
            let arguments = [word.into(), tag.into(), tables.into(), count.into(), name.into()];
            self.called(self.runtime.arrays.instance_of, &arguments)?.into_int_value()
        } else {
            let class = self.value(class)?;
            let [named, kind] = self.words(class)?;
            let arguments = [word.into(), tag.into(), named.into(), kind.into()];
            let is = self.called(self.runtime.arrays.instance_of_named, &arguments)?.into_int_value();
            let two = self.context.i64_type().const_int(2, false);
            let refused = self.builder.build_int_compare(IntPredicate::EQ, is, two, "")?;
            self.release(class)?;
            self.crossed_when(refused)?;
            is
        };
        self.release(value)?;

        Ok(self.builder.build_int_compare(IntPredicate::NE, is, zero, "")?)
    }

    fn tables(&self, classes: &[ClassId]) -> (PointerValue<'context>, IntValue<'context>) {
        let tables: Vec<_> = classes.iter().map(|class| self.classes[class.0].table).collect();
        let tables = self.context.ptr_type(AddressSpace::default()).const_array(&tables);
        let global = self.module.add_global(tables.get_type(), None, "classes");
        global.set_initializer(&tables);
        global.set_constant(true);
        global.set_linkage(Linkage::Private);

        (global.as_pointer_value(), self.context.i64_type().const_int(classes.len() as u64, false))
    }

    fn for_each(
        &mut self,
        array: Local,
        site: Option<&(Vec<u8>, u32)>,
        key: Option<Local>,
        value: Local,
        body: &'body [Statement],
    ) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mixed = value_type(self.context, Type::Mixed);
        // Room in the first block, so a loop in a loop takes no more stack on each turn.
        let position = self.room(integer.into())?;
        self.builder.build_store(position, integer.const_zero())?;
        let (key_out, value_out) = (self.out()?, self.out()?);
        let (test, turn, after) = (self.block("each"), self.block("turn"), self.block("done"));
        self.builder.build_unconditional_branch(test)?;
        self.builder.position_at_end(test);
        let more = if let Some((file, line)) = site {
            // The runtime reads the value where the local holds it, so no turn takes a holder of it.
            let function = self.module.get_function("sharp_iteration_next").unwrap_or_else(|| {
                let parameters: [BasicMetadataTypeEnum<'context>; 7] = [
                    pointer.into(),
                    pointer.into(),
                    pointer.into(),
                    pointer.into(),
                    pointer.into(),
                    integer.into(),
                    pointer.into(),
                ];
                let signature = self.context.bool_type().fn_type(&parameters, false);
                self.module.add_function("sharp_iteration_next", signature, None)
            });
            let keys = if key.is_some() { key_out } else { pointer.const_null() };
            let file = self.literal(file);
            let line = integer.const_int(u64::from(*line), false);
            // The class whose method this code is, which decides which properties the loop reads.
            let written = self.function.get_name().to_bytes();
            let scope = written.windows(2).position(|pair| pair == b"::").map_or(&[][..], |at| &written[..at]);
            let scope = self.literal(scope);
            let held = self.locals[array.0].into();
            let arguments =
                [held, position.into(), keys.into(), value_out.into(), file.into(), line.into(), scope.into()];
            let more = self.called(function, &arguments)?.into_int_value();
            // An object's own `next` may throw, which the step has no place for.
            self.crossed()?;
            more
        } else {
            let held = self.builder.build_load(pointer, self.locals[array.0], "")?;
            let arguments = [held.into(), position.into(), key_out.into(), value_out.into()];
            self.called(self.runtime.arrays.next, &arguments)?.into_int_value()
        };
        self.builder.build_conditional_branch(more, turn, after)?;
        self.builder.position_at_end(turn);
        // A walk of a value of any type gives no key to a loop that names none.
        if key.is_some() || site.is_none() {
            let read = self.builder.build_load(mixed, key_out, "")?;
            match key {
                Some(local) => self.store(self.locals[local.0], read)?,
                None => self.release(read)?,
            }
        }
        let read = self.builder.build_load(mixed, value_out, "")?;
        self.store(self.locals[value.0], read)?;
        self.scopes.push(Scope::Loop { next: test, after });
        let goes_on = self.statements(body)?;
        self.scopes.pop();
        if goes_on {
            self.builder.build_unconditional_branch(test)?;
        }
        self.builder.position_at_end(after);

        Ok(())
    }

    /// Whether two references are, or are not, one object.
    fn same(
        &self,
        operator: Binary,
        lhs: BasicValueEnum<'context>,
        rhs: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let predicate = match operator {
            Binary::Equal => IntPredicate::EQ,
            Binary::NotEqual => IntPredicate::NE,
            _ => return Err(Failure::new("an operator on two objects")),
        };
        let same = self.builder.build_int_compare(predicate, lhs.into_pointer_value(), rhs.into_pointer_value(), "")?;

        Ok(same.into())
    }

    /// A new object of the class, with one holder and every field zero.
    fn allocate(&self, class: ClassId) -> Result<PointerValue<'context>, Failure> {
        let integer = self.context.i64_type();
        let layout = &self.classes[class.0];
        let size = layout.object.size_of().ok_or(Failure::new("a class has no size"))?;
        let (table, header) = (layout.table, layout.object);
        let object = self.memory(size)?;
        self.builder.build_store(object, integer.const_int(1, false))?;
        let slot = self.builder.build_struct_gep(header, object, 1, "")?;
        self.builder.build_store(slot, table)?;
        if self.classes[class.0].numbered {
            self.number(header, object)?;
        }

        Ok(object)
    }

    /// Gives the object at `object` a number of its own.
    fn number(&self, layout: StructType<'context>, object: PointerValue<'context>) -> Result<(), Failure> {
        let take = self.counting.take;
        let number = self.builder.build_call(take, &[], "")?.try_as_basic_value().unwrap_basic();
        let slot = self.builder.build_struct_gep(layout, object, NUMBER, "")?;
        self.builder.build_store(slot, number)?;

        Ok(())
    }

    /// The object of the case at `index`, which takes its number here where nothing has read it yet.
    fn case(&self, class: ClassId, index: usize) -> Result<PointerValue<'context>, Failure> {
        let layout = &self.classes[class.0];
        let (object, case, numbered) = (layout.object, layout.cases[index], layout.numbered);
        if numbered {
            let slot = self.builder.build_struct_gep(object, case, NUMBER, "")?;
            let number = self.builder.build_load(self.context.i32_type(), slot, "")?.into_int_value();
            let none = self.builder.build_int_compare(IntPredicate::EQ, number, number.get_type().const_zero(), "")?;
            let (first, read) = (self.block("first"), self.block("read"));
            self.builder.build_conditional_branch(none, first, read)?;
            self.builder.position_at_end(first);
            self.number(object, case)?;
            self.builder.build_unconditional_branch(read)?;
            self.builder.position_at_end(read);
        }

        Ok(case)
    }

    fn copy(&mut self, class: ClassId, source: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let source = self.value(source)?.into_pointer_value();
        let copy = self.allocate(class)?;
        for (index, kind) in self.classes[class.0].fields.clone().into_iter().enumerate() {
            let from = self.slot(source, class, index)?;
            let value = self.builder.build_load(value_type(self.context, kind), from, "")?;
            self.retain(value)?;
            let to = self.slot(copy, class, index)?;
            self.builder.build_store(to, value)?;
        }
        self.release(source.into())?;

        Ok(copy.into())
    }

    fn slot(
        &self,
        object: PointerValue<'context>,
        class: ClassId,
        index: usize,
    ) -> Result<PointerValue<'context>, Failure> {
        let position = self.classes[class.0].header
            + u32::try_from(index).map_err(|_| Failure::new("a class has too many fields"))?;

        Ok(self.builder.build_struct_gep(self.classes[class.0].object, object, position, "")?)
    }

    /// A new object, with one holder, once its constructor ran.
    fn object(
        &mut self,
        class: ClassId,
        constructor: usize,
        arguments: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let object = self.allocate(class)?;
        if self.declared[class.0].exception.is_some() {
            self.describe(object, Exception::tag_of(class), &self.declared[class.0].name)?;
        }
        let mark = self.kept.len();
        self.keep(object.into());
        let arguments = self.passed(arguments)?;
        let mut values: Vec<BasicMetadataValueEnum<'context>> = vec![object.into()];
        values.extend(arguments.into_iter().map(BasicMetadataValueEnum::from));
        let call = self.builder.build_call(self.program_function(constructor), &values, "")?;
        // The caller's own count of the object stays kept while the constructor runs.
        self.returned(mark + 1)?;
        self.result(call.try_as_basic_value().basic())?;
        self.kept.truncate(mark);

        Ok(object.into())
    }

    fn call(
        &mut self,
        id: FunctionId,
        arguments: &'body [Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let mark = self.kept.len();
        let arguments = self.passed(arguments)?;
        let arguments: Vec<BasicMetadataValueEnum<'context>> = arguments.into_iter().map(Into::into).collect();
        let call = self.builder.build_call(self.program_function(id.0), &arguments, "")?;
        self.returned(mark)?;

        self.result(call.try_as_basic_value().basic())
    }

    /// The function of the lambda a call of the slot runs, when the object is a parameter that always holds that one.
    fn known_lambda(&self, slot: usize, arguments: &[Expression]) -> Option<FunctionId> {
        let Some(Expression::Local(object)) = arguments.first().filter(|_| slot == 0) else {
            return None;
        };
        // A parameter that is given another value is no longer lent.
        self.lender.as_ref().filter(|lender| lender.local(*object))?;

        self.lambdas.get(&(self.id, object.0)).copied()
    }

    fn invoke(
        &mut self,
        slot: usize,
        returns: Option<Type>,
        arguments: &'body [Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        if let Some(lambda) = self.known_lambda(slot, arguments) {
            return self.call(lambda, arguments);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let mark = self.kept.len();
        let values = self.passed(arguments)?;
        let object = values.first().ok_or(Failure::new("a call of an interface method takes no object"))?;
        let header = layouts::header(self.context);
        let held = self.builder.build_struct_gep(header, object.into_pointer_value(), 1, "")?;
        let table = self.builder.build_load(pointer, held, "")?.into_pointer_value();
        // An object's table starts with `layouts::table`'s entries, so the slots start after them.
        let entries = layouts::table(self.context).count_fields();
        // The copies' methods come after all the program's.
        let row = if self.shared {
            self.copies.slots.borrow_mut().insert(slot);
            self.classes_width()
        } else {
            0
        };
        let position = self.context.i64_type().const_int((row + slot) as u64 + u64::from(entries), false);
        // SAFETY: every class's table holds an entry for each slot, and the front end numbers no other.
        let entry = unsafe { self.builder.build_gep(pointer, table, &[position], "")? };
        let method = self.builder.build_load(pointer, entry, "")?.into_pointer_value();
        let parameters: Vec<BasicMetadataTypeEnum<'context>> =
            values.iter().map(|value| value.get_type().into()).collect();
        let signature = signature(self.context, returns, &parameters);
        let values: Vec<BasicMetadataValueEnum<'context>> = values.iter().map(|value| (*value).into()).collect();
        let call = self.builder.build_indirect_call(signature, method, &values, "")?;
        self.returned(mark)?;

        self.result(call.try_as_basic_value().basic())
    }

    /// What [`Expression::Parallel`] gives. Each thread calls the function with its own holders of the values, which
    /// `context` holds while the run lasts.
    fn parallel(
        &mut self,
        id: FunctionId,
        arguments: &'body [Expression],
        count: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let mark = self.kept.len();
        let values = self.values(arguments)?;
        let count = self.value(count)?;
        let types: Vec<BasicTypeEnum<'context>> = values.iter().map(BasicValueEnum::get_type).collect();
        let held = self.context.struct_type(&types, false);

        let entry = self.function.get_first_basic_block().ok_or(Failure::new("a function has no entry"))?;
        let allocator = self.context.create_builder();
        match entry.get_first_instruction() {
            Some(first) => allocator.position_before(&first),
            None => allocator.position_at_end(entry),
        }
        let context = allocator.build_alloca(held, "")?;
        for (index, value) in values.iter().enumerate() {
            let slot = self.builder.build_struct_gep(
                held,
                context,
                u32::try_from(index).map_err(|_| Failure::new("a run takes too many values"))?,
                "",
            )?;
            self.builder.build_store(slot, *value)?;
        }

        let signature = pointer.fn_type(&[pointer.into(), integer.into()], false);
        let item = self.module.add_function("parallel.item", signature, Some(Linkage::Internal));
        let after = self.builder.get_insert_block().ok_or(Failure::new("a call stands in no block"))?;
        self.builder.position_at_end(self.context.append_basic_block(item, "entry"));
        let given = item.get_nth_param(0).ok_or(Failure::new("a run takes no values"))?.into_pointer_value();
        let index = item.get_nth_param(1).ok_or(Failure::new("a run takes no index"))?;
        let mut passed: Vec<BasicMetadataValueEnum<'context>> = Vec::new();
        for (place, kind) in types.iter().enumerate() {
            let slot = self.builder.build_struct_gep(
                held,
                given,
                u32::try_from(place).map_err(|_| Failure::new("a run takes too many values"))?,
                "",
            )?;
            let value = self.builder.build_load(*kind, slot, "")?;
            passed.push(value.into());
        }
        passed.push(index.into());
        let call = self.builder.build_call(self.copies.function(id), &passed, "")?;
        let pair = call.try_as_basic_value().basic().ok_or(Failure::new("a function gives no result"))?;
        let pair = pair.into_struct_value();
        let part = self.builder.build_extract_value(pair, 0, "")?;
        let thrown = self.builder.build_extract_value(pair, 1, "")?.into_pointer_value();
        let raising = self.context.append_basic_block(item, "throws");
        let returning = self.context.append_basic_block(item, "gives");
        let fine = self.builder.build_is_null(thrown, "")?;
        self.builder.build_conditional_branch(fine, returning, raising)?;
        self.builder.position_at_end(raising);
        let raise = self.module.get_function("sharp_raise").unwrap_or_else(|| {
            let signature = self.context.void_type().fn_type(&[pointer.into()], false);
            self.module.add_function("sharp_raise", signature, None)
        });
        self.builder.build_call(raise, &[thrown.into()], "")?;
        self.builder.build_return(Some(&pointer.const_null()))?;
        self.builder.position_at_end(returning);
        self.builder.build_return(Some(&part))?;
        self.builder.position_at_end(after);

        let run = self.module.get_function("sharp_parallel").unwrap_or_else(|| {
            let signature = pointer.fn_type(&[integer.into(), pointer.into(), pointer.into()], false);
            self.module.add_function("sharp_parallel", signature, None)
        });
        let item = item.as_global_value().as_pointer_value();
        let parts = self.called(run, &[count.into(), item.into(), context.into()])?;
        // The values are held until here, so a throw releases them.
        self.crossed()?;
        let kept = self.kept.split_off(mark);
        for value in kept {
            self.release(value)?;
        }

        Ok(parts)
    }

    /// How many methods each class's table holds.
    fn classes_width(&self) -> usize {
        self.declared.iter().map(|class| class.methods.len()).max().unwrap_or_default()
    }

    /// The function of the program's that the code being written calls: its copy, in a copy.
    fn program_function(&self, id: usize) -> FunctionValue<'context> {
        if self.shared { self.copies.function(FunctionId(id)) } else { self.functions[id] }
    }

    /// The object, the slot of its field, and the field's type.
    fn field(
        &mut self,
        object: &'body Expression,
        class: ClassId,
        index: usize,
    ) -> Result<(BasicValueEnum<'context>, bool, PointerValue<'context>, BasicTypeEnum<'context>), Failure> {
        let (object, lent) = self.lend(object)?;
        let kind = value_type(self.context, self.classes[class.0].fields[index]);
        let slot = self.slot(object.into_pointer_value(), class, index)?;

        Ok((object, lent, slot, kind))
    }

    /// Throws when `value`, read from the field `index` of `object`, is that of a field of [`mir::Class::late`] no code
    /// has written.
    fn written(
        &self,
        object: BasicValueEnum<'context>,
        lent: bool,
        value: BasicValueEnum<'context>,
        class: ClassId,
        index: usize,
    ) -> Result<(), Failure> {
        let classes = self.classes;
        let Some(found) = classes[class.0].late.iter().find(|unset| unset.field == index) else {
            return Ok(());
        };
        let Unset { flag, exception, message, .. } = found;
        let unset = match (flag, value) {
            (Some(flag), _) => self.flag_is_clear(object, class, *flag)?,
            (None, BasicValueEnum::PointerValue(pointer)) => self.builder.build_is_null(pointer, "")?,
            (None, BasicValueEnum::StructValue(held)) => {
                let written = self.holds_something(held)?;
                self.builder.build_not(written, "")?
            }
            (None, _) => {
                let flag = self.written_flag(object, class, index)?;
                self.builder.build_not(flag, "")?
            }
        };
        self.throw_unset(unset, object, lent, *exception, message)
    }

    /// Whether a value of any type that a field holds is one a write left there: a field nobody wrote is zero in both
    /// words.
    fn holds_something(&self, held: StructValue<'context>) -> Result<IntValue<'context>, Failure> {
        let word = self.builder.build_extract_value(held, 0, "")?.into_int_value();
        let tag = self.builder.build_extract_value(held, 1, "")?.into_int_value();
        let both = self.builder.build_or(word, tag, "")?;

        Ok(self.builder.build_int_compare(IntPredicate::NE, both, both.get_type().const_zero(), "")?)
    }

    /// Whether the `Bool` field `flag` of `object` is false.
    fn flag_is_clear(
        &self,
        object: BasicValueEnum<'context>,
        class: ClassId,
        flag: usize,
    ) -> Result<IntValue<'context>, Failure> {
        let slot = self.slot(object.into_pointer_value(), class, flag)?;
        let set = self.builder.build_load(self.context.bool_type(), slot, "")?.into_int_value();

        Ok(self.builder.build_not(set, "")?)
    }

    /// Lets `object` go and throws `exception` with `message` when `unset` holds.
    fn throw_unset(
        &self,
        unset: IntValue<'context>,
        object: BasicValueEnum<'context>,
        lent: bool,
        exception: Exception,
        message: &str,
    ) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("unset"), self.block("written"));
        self.builder.build_conditional_branch(unset, throws, goes_on)?;
        self.builder.position_at_end(throws);
        self.let_go(object, lent)?;
        let exception = self.thrown(exception, self.literal(message.as_bytes()))?;
        self.raise(exception)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The flag of a `late` number, the field after it, as it is now.
    fn written_flag(
        &self,
        object: BasicValueEnum<'context>,
        class: ClassId,
        index: usize,
    ) -> Result<IntValue<'context>, Failure> {
        let slot = self.slot(object.into_pointer_value(), class, index + 1)?;
        let kind = value_type(self.context, self.classes[class.0].fields[index + 1]);

        Ok(self.builder.build_load(kind, slot, "")?.into_int_value())
    }

    /// Flags a write of the field `index`, when a read of it looks at a flag.
    fn flag_write(&self, object: PointerValue<'context>, class: ClassId, index: usize) -> Result<(), Failure> {
        let late = &self.classes[class.0].late;
        if let Some(flag) = late.iter().find(|unset| unset.field == index).and_then(|unset| unset.flag) {
            let flag = self.slot(object, class, flag)?;
            self.store(flag, self.context.bool_type().const_int(1, false).into())?;
        }

        Ok(())
    }

    fn load(&self, local: usize) -> Result<BasicValueEnum<'context>, Failure> {
        Ok(self.builder.build_load(self.kinds[local], self.locals[local], "")?)
    }

    /// `&&` when `and` holds, or else `||`: the right side runs only when the left one doesn't decide.
    fn either(
        &mut self,
        lhs: &'body Expression,
        rhs: &'body Expression,
        and: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let left = self.condition(lhs)?;
        let left_end = self.current()?;
        let (right, after) = (self.block("right"), self.block("after"));
        let (yes, no) = if and { (right, after) } else { (after, right) };
        self.builder.build_conditional_branch(left, yes, no)?;
        self.builder.position_at_end(right);
        let second = self.condition(rhs)?;
        let right_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(self.context.bool_type(), "")?;
        phi.add_incoming(&[(&left, left_end), (&second, right_end)]);

        Ok(phi.as_basic_value())
    }

    fn square_root(&self, operand: FloatValue<'context>) -> Result<FloatValue<'context>, Failure> {
        let missing = || Failure::new("LLVM lacks the square root intrinsic");
        let declared = Intrinsic::find("llvm.sqrt")
            .and_then(|found| found.get_declaration(self.module, &[operand.get_type().into()]))
            .ok_or_else(missing)?;
        let call = self.builder.build_call(declared, &[operand.into()], "")?;

        Ok(call.try_as_basic_value().basic().ok_or_else(missing)?.into_float_value())
    }

    /// The result of an overflow intrinsic such as `llvm.sadd.with.overflow`, which throws when it overflows.
    fn checked(
        &self,
        intrinsic: &str,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let declared = Intrinsic::find(intrinsic)
            .and_then(|found| found.get_declaration(self.module, &[self.context.i64_type().into()]))
            .ok_or(Failure::new("LLVM lacks an overflow intrinsic"))?;
        let pair = self
            .builder
            .build_call(declared, &[lhs.into(), rhs.into()], "")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_struct_value();
        let value = self.builder.build_extract_value(pair, 0, "")?.into_int_value();
        let overflowed = self.builder.build_extract_value(pair, 1, "")?.into_int_value();
        self.throw_if(overflowed, OVERFLOW)?;

        Ok(value)
    }

    fn integer(
        &self,
        operator: Binary,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = lhs.get_type();
        let compare = |writer: &Self, predicate| writer.builder.build_int_compare(predicate, lhs, rhs, "");
        Ok(match operator {
            Binary::Add => self.checked("llvm.sadd.with.overflow", lhs, rhs)?,
            Binary::Subtract => self.checked("llvm.ssub.with.overflow", lhs, rhs)?,
            Binary::Multiply => self.checked("llvm.smul.with.overflow", lhs, rhs)?,
            Binary::Divide => {
                let zero = self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_zero(), "")?;
                self.throw_if(zero, DIVISION)?;
                let smallest = integer.const_int(i64::MIN.cast_unsigned(), true);
                let by_minus_one =
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_all_ones(), "")?;
                let from_smallest = self.builder.build_int_compare(IntPredicate::EQ, lhs, smallest, "")?;
                let past = self.builder.build_and(by_minus_one, from_smallest, "")?;
                self.throw_if(past, OVERFLOW)?;
                self.builder.build_int_signed_div(lhs, rhs, "")?
            }
            Binary::Remainder => {
                let zero = self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_zero(), "")?;
                self.throw_if(zero, MODULO)?;
                // Every number leaves 0 by -1, and LLVM's remainder of the smallest `int` by -1 is undefined.
                let by_minus_one =
                    self.builder.build_int_compare(IntPredicate::EQ, rhs, integer.const_all_ones(), "")?;
                let divisor =
                    self.builder.build_select(by_minus_one, integer.const_int(1, false), rhs, "")?.into_int_value();
                self.builder.build_int_signed_rem(lhs, divisor, "")?
            }
            Binary::Power => self.power(lhs, rhs)?,
            Binary::BitwiseAnd => self.builder.build_and(lhs, rhs, "")?,
            Binary::BitwiseOr => self.builder.build_or(lhs, rhs, "")?,
            Binary::BitwiseXor => self.builder.build_xor(lhs, rhs, "")?,
            Binary::ShiftLeft | Binary::ShiftRight => return self.shift(operator, lhs, rhs),
            Binary::Equal => compare(self, IntPredicate::EQ)?,
            Binary::NotEqual => compare(self, IntPredicate::NE)?,
            Binary::Less => compare(self, IntPredicate::SLT)?,
            Binary::LessOrEqual => compare(self, IntPredicate::SLE)?,
            Binary::Greater => compare(self, IntPredicate::SGT)?,
            Binary::GreaterOrEqual => compare(self, IntPredicate::SGE)?,
            Binary::Compare => {
                let side = |predicate| {
                    let holds = self.builder.build_int_compare(predicate, lhs, rhs, "")?;
                    self.builder.build_int_z_extend(holds, self.context.i64_type(), "")
                };
                let (greater, less) = (side(IntPredicate::SGT)?, side(IntPredicate::SLT)?);
                self.builder.build_int_sub(greater, less, "")?
            }
        }
        .into())
    }

    /// A shift drops the bits it shifts out, so one of 64 or more leaves only the sign, or nothing.
    fn shift(
        &self,
        operator: Binary,
        lhs: IntValue<'context>,
        count: IntValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = lhs.get_type();
        let negative = self.builder.build_int_compare(IntPredicate::SLT, count, integer.const_zero(), "")?;
        self.throw_if(negative, SHIFT)?;
        let past = self.builder.build_int_compare(IntPredicate::SGT, count, integer.const_int(63, false), "")?;
        let last = integer.const_int(63, false);
        let count = self.builder.build_select(past, last, count, "")?.into_int_value();
        if operator == Binary::ShiftRight {
            return Ok(self.builder.build_right_shift(lhs, count, true, "")?.into());
        }
        let shifted = self.builder.build_left_shift(lhs, count, "")?;

        Ok(self.builder.build_select(past, integer.const_zero(), shifted, "")?)
    }

    /// `base` raised to `exponent`, by squaring, which throws once a product passes an `int`.
    fn power(&self, base: IntValue<'context>, exponent: IntValue<'context>) -> Result<IntValue<'context>, Failure> {
        let integer = base.get_type();
        let (zero, one) = (integer.const_zero(), integer.const_int(1, false));
        let negative = self.builder.build_int_compare(IntPredicate::SLT, exponent, zero, "")?;
        self.throw_if(negative, POWER)?;
        let entry = self.builder.get_insert_block().ok_or(Failure::new("code outside a block"))?;
        let (head, body) = (self.block("power"), self.block("power_bit"));
        let (times, joined) = (self.block("power_times"), self.block("power_joined"));
        let (square, latch) = (self.block("power_square"), self.block("power_next"));
        let done = self.block("power_done");
        self.builder.build_unconditional_branch(head)?;

        self.builder.position_at_end(head);
        let result = self.builder.build_phi(integer, "")?;
        let factor = self.builder.build_phi(integer, "")?;
        let left = self.builder.build_phi(integer, "")?;
        let int_of = |phi: &PhiValue<'context>| phi.as_basic_value().into_int_value();
        let ended = self.builder.build_int_compare(IntPredicate::EQ, int_of(&left), zero, "")?;
        self.builder.build_conditional_branch(ended, done, body)?;

        self.builder.position_at_end(body);
        let bit = self.builder.build_and(int_of(&left), one, "")?;
        let odd = self.builder.build_int_compare(IntPredicate::NE, bit, zero, "")?;
        self.builder.build_conditional_branch(odd, times, joined)?;
        self.builder.position_at_end(times);
        let multiplied = self.checked("llvm.smul.with.overflow", int_of(&result), int_of(&factor))?;
        let from_times = self.builder.get_insert_block().ok_or(Failure::new("code outside a block"))?;
        self.builder.build_unconditional_branch(joined)?;

        self.builder.position_at_end(joined);
        let product = self.builder.build_phi(integer, "")?;
        product.add_incoming(&[(&multiplied, from_times), (&int_of(&result), body)]);
        let next = self.builder.build_right_shift(int_of(&left), one, false, "")?;
        let more = self.builder.build_int_compare(IntPredicate::NE, next, zero, "")?;
        self.builder.build_conditional_branch(more, square, latch)?;
        // The factor is squared only when a bit of the exponent is left to take it.
        self.builder.position_at_end(square);
        let squared = self.checked("llvm.smul.with.overflow", int_of(&factor), int_of(&factor))?;
        let from_square = self.builder.get_insert_block().ok_or(Failure::new("code outside a block"))?;
        self.builder.build_unconditional_branch(latch)?;

        self.builder.position_at_end(latch);
        let carried = self.builder.build_phi(integer, "")?;
        carried.add_incoming(&[(&squared, from_square), (&int_of(&factor), joined)]);
        self.builder.build_unconditional_branch(head)?;
        result.add_incoming(&[(&one, entry), (&int_of(&product), latch)]);
        factor.add_incoming(&[(&base, entry), (&int_of(&carried), latch)]);
        left.add_incoming(&[(&exponent, entry), (&next, latch)]);

        self.builder.position_at_end(done);

        Ok(int_of(&result))
    }

    fn float(
        &self,
        operator: Binary,
        lhs: FloatValue<'context>,
        rhs: FloatValue<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let compare = |writer: &Self, predicate| writer.builder.build_float_compare(predicate, lhs, rhs, "");
        Ok(match operator {
            Binary::Add => self.builder.build_float_add(lhs, rhs, "")?.into(),
            Binary::Subtract => self.builder.build_float_sub(lhs, rhs, "")?.into(),
            Binary::Multiply => self.builder.build_float_mul(lhs, rhs, "")?.into(),
            Binary::Divide => {
                let zero = self.context.f64_type().const_zero();
                let by_zero = self.builder.build_float_compare(FloatPredicate::OEQ, rhs, zero, "")?;
                self.throw_if(by_zero, DIVISION)?;
                self.builder.build_float_div(lhs, rhs, "")?.into()
            }
            Binary::Equal => compare(self, FloatPredicate::OEQ)?.into(),
            Binary::NotEqual => compare(self, FloatPredicate::UNE)?.into(),
            Binary::Less => compare(self, FloatPredicate::OLT)?.into(),
            Binary::LessOrEqual => compare(self, FloatPredicate::OLE)?.into(),
            Binary::Greater => compare(self, FloatPredicate::OGT)?.into(),
            Binary::GreaterOrEqual => compare(self, FloatPredicate::OGE)?.into(),
            // The front end writes no other operator on two floats.
            _ => return Err(Failure::new("an operator that takes two `int`s")),
        })
    }
}
