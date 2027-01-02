//! Writes a middle form program as one object file for this machine.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::BTreeSet;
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
use inkwell::values::InstructionOpcode;
use inkwell::values::InstructionValue;
use inkwell::values::IntValue;
use inkwell::values::PhiValue;
use inkwell::values::PointerValue;
use mago_hash::HashMap;

use crate::link::MACOS;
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
use crate::mir::Json;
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

mod ahead;
mod any;
mod borrow;
mod called;
mod cased;
mod choose;
mod compared;
mod copied;
mod coroutine;
mod cycles;
mod decimal;
mod declared;
mod ending;
mod facts;
mod flattened;
mod flows;
mod fused;
mod given;
mod goto;
mod gotten;
mod grouped;
mod hollow;
mod joined;
mod keys;
mod known;
mod laid;
mod lanes;
mod last;
mod lasting;
mod late;
mod layouts;
mod lengths;
mod lettered;
mod letters;
mod listed;
mod loops;
mod made;
mod measured;
mod moves;
mod moving;
mod numbers;
mod opened;
mod parse;
mod parted;
mod parts;
mod patterned;
mod ranked;
mod ready;
mod rooms;
mod rows;
mod scattered;
mod settled;
mod signs;
mod single;
mod sliced;
mod sources;
mod spans;
mod spelled;
mod statics;
mod stored;
mod tally;
mod trace;
mod turns;
mod unused;
mod web;
mod wide;
mod written;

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
/// The last passes of `-O3` find that two reads of memory are one, and so that the same thing is asked twice.
const PASSES: &str = "default<O3>,function(early-cse<memssa>,simplifycfg)";

/// Writes `program` to `object`, optimized at `-O2`. The object's `main` calls the program's and returns its exit code.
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

/// Writes the program's LLVM IR to `file`, as it is before LLVM optimizes it, for a reader of what the compiler writes.
///
/// # Errors
///
/// As [`write_object`].
pub fn write_ir(program: &Program, settings: Option<&[u8]>, file: &Path) -> Result<(), String> {
    let (triple, machine) = machine()?;
    let context = Context::create();
    let module = context.create_module("program");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    emit(&context, &module, program, settings).map_err(|failure| failure.0)?;

    module.print_to_file(file).map_err(|message| message.to_string())
}

/// Runs LLVM's `passes` on the IR of `file`, and writes what they make of it to `optimized`.
///
/// # Errors
///
/// Returns LLVM's message when it can't read the file or knows none of the passes.
pub fn optimize_ir(file: &Path, passes: &str, optimized: &Path) -> Result<(), String> {
    let (_, machine) = machine()?;
    let context = Context::create();
    let read = MemoryBuffer::create_from_file(file).map_err(|message| message.to_string())?;
    let module = context.create_module_from_ir(read).map_err(|message| message.to_string())?;
    module.run_passes(passes, &machine, PassBuilderOptions::create()).map_err(|message| message.to_string())?;

    module.print_to_file(optimized).map_err(|message| message.to_string())
}

/// The machine the executable runs on, and its target triple.
fn machine() -> Result<(TargetTriple, TargetMachine), String> {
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
    let passes = PassBuilderOptions::create();
    module.run_passes(PASSES, &machine, passes).map_err(|message| message.to_string())?;
    if traces.lists {
        // The table says where the code is, so the code is written once to be read. Writing changes a module, so a copy
        // is.
        let written =
            machine.write_to_memory_buffer(&module.clone(), FileType::Object).map_err(|message| message.to_string())?;
        traces.write(&context, &module, written.as_slice())?;
    }
    machine.write_to_file(&module, FileType::Object, object).map_err(|message| message.to_string())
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
        Type::Numbers(numbers) => {
            let kinds: Vec<_> = numbers.kinds().map(|kind| value_type(context, kind)).collect();
            // Packed, which says it is no `Any`.
            context.struct_type(&kinds, true).into()
        }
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

/// The list whose length the expression adds a small number to, and that number. No list is so long that it overflows.
fn near_count(expression: &Expression) -> Option<(&Expression, i64)> {
    let Expression::Binary(operator, Type::Int, count, by) = borrow::without_site(expression) else {
        return None;
    };
    let (Expression::Count(list), Expression::Int(by @ 0..=0xffff)) = (borrow::without_site(count), by.as_ref()) else {
        return None;
    };

    match operator {
        Binary::Add => Some((list, *by)),
        Binary::Subtract => Some((list, -by)),
        _ => None,
    }
}

/// Whether a value is the numbers of an object, which only those are packed for.
fn is_numbers(value: BasicValueEnum<'_>) -> bool {
    matches!(value, BasicValueEnum::StructValue(held) if held.get_type().is_packed())
}

/// Whether a value is a PHP value of any type, the one struct of two words.
fn is_mixed(value: BasicValueEnum<'_>) -> bool {
    let BasicValueEnum::StructValue(held) = value else {
        return false;
    };

    let kind = held.get_type();

    !kind.is_packed()
        && kind
            .get_field_type_at_index(1)
            .is_some_and(|kind| matches!(kind, BasicTypeEnum::IntType(integer) if integer.get_bit_width() == 64))
}

/// The least tag of a value of any type that is a counted object, as sharp/runtime writes it.
const COUNTED_TAG: u64 = 4;

/// The functions of sharp/runtime a program calls.
#[derive(Clone, Copy)]
struct Runtime<'context> {
    write_line: FunctionValue<'context>,
    /// Keeps an object the collector has to look at, and forgets one that is freed, where the program has any.
    cycles: Option<[FunctionValue<'context>; 2]>,
    uncaught: FunctionValue<'context>,
    shutdown: FunctionValue<'context>,
    paused: FunctionValue<'context>,
    resumed: FunctionValue<'context>,
    pending_throw: FunctionValue<'context>,
    pending_take: FunctionValue<'context>,
    paused_end: FunctionValue<'context>,
    out_of_memory: FunctionValue<'context>,
    allocate: FunctionValue<'context>,
    /// As `allocate`, with every byte zero.
    allocate_zeroed: FunctionValue<'context>,
    /// Gives the running request its own copy of a class's statics.
    statics: FunctionValue<'context>,
    free: FunctionValue<'context>,
    join: FunctionValue<'context>,
    join_longer: FunctionValue<'context>,
    /// What adds to the text in a slot.
    append: FunctionValue<'context>,
    int_to_text: FunctionValue<'context>,
    text_equals: FunctionValue<'context>,
    text_compare: FunctionValue<'context>,
    exception_class: FunctionValue<'context>,
    exception_class_value: FunctionValue<'context>,
    /// By [`Element`]: what builds a list, and what adds to one.
    lists: [FunctionValue<'context>; Element::COUNT],
    adds: [FunctionValue<'context>; Element::COUNT],
    joins: [FunctionValue<'context>; Element::COUNT],
    sets: [FunctionValue<'context>; Element::COUNT],
    /// What makes a slot the only holder of its list.
    copies: [FunctionValue<'context>; Element::COUNT],
    undefined_key: FunctionValue<'context>,
    record: FunctionValue<'context>,
    tables: Tables<'context>,
    arrays: Arrays<'context>,
}

/// Adds the parts to `flat`, with those of a `string` among them in its place.
fn flatten<'body>(parts: &'body [Expression], flat: &mut Vec<&'body Expression>) {
    for part in parts {
        match borrow::without_site(part) {
            Expression::Join(inner) => flatten(inner, flat),
            _ => flat.push(part),
        }
    }
}

/// Whether working the part of a text out runs no code but its own and lets no object go.
fn is_quiet_part(part: &Expression) -> bool {
    match borrow::without_site(part) {
        Expression::IntToText(value) => borrow::is_quiet(value),
        part => borrow::is_quiet(letters::part(part).unwrap_or(part)),
    }
}

/// How many bytes the part of a text has at least.
fn least_length(part: &Expression) -> usize {
    match borrow::without_site(part) {
        Expression::Text(text) => text.len(),
        Expression::IntToText(_) => 1,
        _ => 0,
    }
}

/// Declares the function that gives memory of a size, so LLVM knows that nothing else names the memory, and leaves an
/// object out that no code reads. `kind` is LLVM's `AllocFnKind`.
fn allocator<'context>(
    context: &'context Context,
    module: &Module<'context>,
    name: &str,
    kind: u64,
) -> FunctionValue<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    let function = module.add_function(name, pointer.fn_type(&[context.i64_type().into()], false), None);
    let attribute = |name, value| context.create_enum_attribute(Attribute::get_named_enum_kind_id(name), value);
    function.add_attribute(AttributeLoc::Return, attribute("noalias", 0));
    // The size is the first argument, and no second one multiplies it.
    for (name, value) in [("allockind", kind), ("allocsize", u64::from(u32::MAX)), ("nounwind", 0), ("willreturn", 0)] {
        function.add_attribute(AttributeLoc::Function, attribute(name, value));
    }
    // It reads and writes no memory the program can name, which is the second of LLVM's kinds of memory.
    function.add_attribute(AttributeLoc::Function, attribute("memory", 3 << 2));
    function.add_attribute(AttributeLoc::Function, context.create_string_attribute("alloc-family", FAMILY));

    function
}

/// The word of a table that says whether its objects hold a number, and whether one can lead back to itself, as
/// sharp/runtime's `NUMBERED` and `LEADS` do.
fn kind_word<'context>(
    context: &'context Context,
    numbered: bool,
    visit: PointerValue<'context>,
) -> PointerValue<'context> {
    let word = u64::from(numbered) | if visit.is_null() { 0 } else { 2 };

    context.i64_type().const_int(word, false).const_to_pointer(context.ptr_type(AddressSpace::default()))
}

/// The number of the family each class is in. Classes of one name, and those above and below a class, are one family.
fn families(classes: &[Class]) -> Vec<usize> {
    let mut named: HashMap<&[u8], usize> = HashMap::default();
    let mut above: Vec<usize> = Vec::new();
    let find = |above: &[usize], mut family: usize| {
        while above[family] != family {
            family = above[family];
        }

        family
    };
    for class in classes {
        for name in std::iter::once(&class.name).chain(&class.above) {
            let next = above.len();
            let family = *named.entry(name.as_slice()).or_insert(next);
            if family == next {
                above.push(next);
            }
            let (own, other) = (find(&above, named[class.name.as_slice()]), find(&above, family));
            above[own.max(other)] = own.min(other);
        }
    }

    classes.iter().map(|class| find(&above, named[class.name.as_slice()])).collect()
}

/// Says that nearly no run calls the function. LLVM keeps each call of it apart, as code that a few of them share would
/// have what they differ in worked out ahead of each check.
fn mark_rare(context: &Context, function: FunctionValue<'_>) {
    for name in ["cold", "noinline", "nomerge", "nounwind"] {
        let held = context.create_enum_attribute(Attribute::get_named_enum_kind_id(name), 0);
        function.add_attribute(AttributeLoc::Function, held);
    }
}

/// The name LLVM pairs what allocates with what frees by.
const FAMILY: &str = "sharp";

/// Declares the function that frees what [`allocator`]'s gave.
fn deallocator<'context>(context: &'context Context, module: &Module<'context>, name: &str) -> FunctionValue<'context> {
    let pointer = context.ptr_type(AddressSpace::default());
    let function = module.add_function(name, context.void_type().fn_type(&[pointer.into()], false), None);
    let attribute = |name, value| context.create_enum_attribute(Attribute::get_named_enum_kind_id(name), value);
    function.add_attribute(AttributeLoc::Param(0), attribute("allocptr", 0));
    for (name, value) in [("allockind", 4), ("nounwind", 0), ("willreturn", 0), ("memory", 3 | (3 << 2))] {
        function.add_attribute(AttributeLoc::Function, attribute(name, value));
    }
    function.add_attribute(AttributeLoc::Function, context.create_string_attribute("alloc-family", FAMILY));

    function
}

/// The functions of sharp/runtime that read the bytes of the texts they are given, and give a number or a `bool`. They
/// keep none of the texts, and run none of the program's code.
const READS_BYTES: [&str; 13] = [
    "sharp_float_read",
    "sharp_hash_text",
    "sharp_int_read",
    "sharp_mb_strlen",
    "sharp_mb_strpos",
    "sharp_mb_strrpos",
    "sharp_str_contains",
    "sharp_str_ends_with",
    "sharp_str_starts_with",
    "sharp_strlen",
    "sharp_text_compare",
    "sharp_text_matches",
    "sharp_text_matches_short",
];

/// The runtime's functions that find a class, a method or a field by its name while the program runs.
const CALLED_BY_NAME: [&str; 37] = [
    "sharp_eval",
    "sharp_include",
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
    "sharp_spread",
    "sharp_method_target",
    "sharp_property",
    "sharp_property_isset",
    "sharp_new_of",
    "sharp_load_class",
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

fn emit<'context>(
    context: &'context Context,
    module: &Module<'context>,
    program: &Program,
    settings: Option<&[u8]>,
) -> Result<trace::Traces<'context>, Failure> {
    let mut program = program.clone();
    for change in [
        called::with_called,
        unused::with_used,
        sources::with_sources,
        statics::with_statics,
        given::with_given,
        grouped::with_grouped,
        made::with_allocated,
        spelled::with_spelled,
        patterned::with_patterned,
        written::with_written,
        last::with_last,
        joined::with_joined,
        parted::with_parted,
        rooms::with_rooms,
        copied::with_copied,
        flows::with_stored,
        lengths::with_lengths,
        letters::with_letters,
        opened::with_opened,
        |program| ready::with_ready(&program),
        |program| known::with_copies(&program),
        gotten::with_gotten,
        stored::with_stores,
        cased::with_cases,
        fused::with_fused,
        ranked::with_ranked,
        compared::with_compared,
        laid::with_laid,
        sliced::with_sliced,
        lanes::with_lanes,
        scattered::with_scattered,
        flattened::with_flattened,
        late::with_late,
        lasting::with_lasting,
        rows::with_rows,
        turns::with_turns,
        called::with_called,
        single::with_single,
        ahead::with_ahead,
        hollow::with_hollow,
    ] {
        program = change(program);
    }
    let program = &program;
    let runs = known::run_by_slot(program);
    let keys_throw = keys::may_throw(program);
    let queues = program.functions.iter().any(takes_first);
    let spans = spans::Spans::of(program);
    let settled = settled::settled(program);
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let nothing = context.void_type();
    let text = [pointer.into(), integer.into()];
    let lists = [
        "sharp_list_words",
        "sharp_list_bytes",
        "sharp_list_references",
        "sharp_list_mixed",
        "sharp_list_twos",
        "sharp_list_threes",
        "sharp_list_fours",
    ]
    .map(|name| module.add_function(name, pointer.fn_type(&text, false), None));
    let joins = [
        "sharp_list_join_words",
        "sharp_list_join_bytes",
        "sharp_list_join_references",
        "sharp_list_join_mixed",
        "sharp_list_join_twos",
        "sharp_list_join_threes",
        "sharp_list_join_fours",
    ]
    .map(|name| module.add_function(name, pointer.fn_type(&[pointer.into(), pointer.into()], false), None));
    let adds = [
        ("sharp_list_add_word", integer.into()),
        ("sharp_list_add_byte", context.bool_type().into()),
        ("sharp_list_add_reference", pointer.into()),
        ("sharp_list_add_mixed", pointer.into()),
        ("sharp_list_add_two", pointer.into()),
        ("sharp_list_add_three", pointer.into()),
        ("sharp_list_add_four", pointer.into()),
    ]
    .map(|(name, value): (&str, BasicMetadataTypeEnum<'context>)| {
        module.add_function(name, nothing.fn_type(&[pointer.into(), value], false), None)
    });
    let sets = [
        ("sharp_list_set_word", integer.into()),
        ("sharp_list_set_byte", context.bool_type().into()),
        ("sharp_list_set_reference", pointer.into()),
        ("sharp_list_set_mixed", pointer.into()),
        ("sharp_list_set_two", pointer.into()),
        ("sharp_list_set_three", pointer.into()),
        ("sharp_list_set_four", pointer.into()),
    ]
    .map(|(name, value): (&str, BasicMetadataTypeEnum<'context>)| {
        module.add_function(name, nothing.fn_type(&[pointer.into(), integer.into(), value], false), None)
    });
    let copies = [
        "sharp_list_own_word",
        "sharp_list_own_byte",
        "sharp_list_own_reference",
        "sharp_list_own_mixed",
        "sharp_list_own_two",
        "sharp_list_own_three",
        "sharp_list_own_four",
    ]
    .map(|name| module.add_function(name, nothing.fn_type(&[pointer.into()], false), None));
    // A web program counts what it holds against its heap-hard-limit.
    let counts = settings.is_some();
    let (malloc, zeroed, free) = if counts {
        ("sharp_budget_malloc", "sharp_budget_zalloc", "sharp_budget_free")
    } else {
        ("mi_malloc", "mi_zalloc", "mi_free")
    };
    let constructors = borrow::constructors(program);
    let mut written_fields = borrow::written(program, &constructors);
    let written_anywhere = written_fields.pop().unwrap_or_default();
    let cyclic = borrow::cyclic(program, &constructors, &written_anywhere);
    let collects = cycles::may_form(program, &cyclic);
    let runtime = Runtime {
        sets,
        copies,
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
        undefined_key: {
            let kind = pointer.fn_type(&[integer.into()], false);
            let function = module.add_function("sharp_text_undefined_key", kind, None);
            mark_rare(context, function);

            function
        },
        write_line: module.add_function(
            "sharp_console_write_line",
            nothing.fn_type(&[pointer.into(), integer.into()], false),
            None,
        ),
        cycles: collects.then(|| {
            ["sharp_cycle_root", "sharp_cycle_forget"]
                .map(|name| module.add_function(name, nothing.fn_type(&[pointer.into()], false), None))
        }),
        uncaught: module.add_function("sharp_uncaught", nothing.fn_type(&[pointer.into()], false), None),
        shutdown: module.add_function("sharp_shutdown", nothing.fn_type(&[], false), None),
        paused: module.add_function("sharp_paused", nothing.fn_type(&[pointer.into(), pointer.into()], false), None),
        resumed: module.add_function("sharp_resumed", nothing.fn_type(&[pointer.into()], false), None),
        pending_throw: module.add_function("sharp_pending_throw", nothing.fn_type(&[pointer.into()], false), None),
        pending_take: module.add_function("sharp_pending_take", pointer.fn_type(&[], false), None),
        paused_end: module.add_function("sharp_paused_end", nothing.fn_type(&[], false), None),
        out_of_memory: module.add_function("sharp_out_of_memory", nothing.fn_type(&[], false), None),
        allocate: allocator(context, module, malloc, 1 | 8),
        allocate_zeroed: allocator(context, module, zeroed, 1 | 16),
        statics: module.add_function("sharp_statics", pointer.fn_type(&[pointer.into(), integer.into()], false), None),
        free: deallocator(context, module, free),
        join: module.add_function(
            "sharp_text_join",
            pointer.fn_type(&[pointer.into(), integer.into(), integer.into()], false),
            None,
        ),
        join_longer: module.add_function(
            "sharp_text_join_longer",
            pointer.fn_type(&[pointer.into(), integer.into(), integer.into()], false),
            None,
        ),
        append: module.add_function(
            "sharp_text_append",
            nothing.fn_type(&[pointer.into(), pointer.into(), integer.into(), integer.into()], false),
            None,
        ),
        int_to_text: module.add_function("sharp_text_int", pointer.fn_type(&[integer.into()], false), None),
        exception_class: module.add_function("sharp_exception_class", pointer.fn_type(&[pointer.into()], false), None),
        exception_class_value: module.add_function(
            "sharp_exception_class_value",
            pointer.fn_type(&[pointer.into()], false),
            None,
        ),
        text_equals: module.add_function(
            "sharp_text_equals",
            context.bool_type().fn_type(&[pointer.into(), pointer.into()], false),
            None,
        ),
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
    let frees = flows::Frees::of(program, &written_fields);
    let quiet = borrow::quiet(program);
    let families = families(&program.classes);
    let mut classes = program
        .classes
        .iter()
        .zip(&cyclic)
        .map(|(class, &cyclic)| {
            let header = if class.exception.is_some() { EXCEPTION_HEADER } else { HEADER + u32::from(class.numbered) };
            let name = String::from_utf8_lossy(&class.name);
            counting.class(&name, header, class, cyclic)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let functions: Vec<_> = program.functions.iter().map(|function| declare(context, module, function)).collect();
    for (function, grows_little) in functions.iter().zip(borrow::grow_little(program)) {
        if grows_little {
            join_freely(context, *function);
        }
    }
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
        let numbered = kind_word(context, class.numbered, layout.visit);
        let drop_entry = layout.drop.as_global_value().as_pointer_value();
        // The table is written once the copy is, and takes the place of this one.
        layout.table = module.add_global(pointer, None, "table").as_pointer_value();
        described.push([drop_entry, layout.visit, numbered, json, pointer.const_null(), value]);
        layout.late.clone_from(&class.late);
        // A case's object lives as long as the program, so its count starts where no release can end it.
        let objects = class.cases.iter().map(|values| {
            let mut fields = layouts::constant_start(context, layouts::LASTS, layout.table).to_vec();
            fields.extend(class.numbered.then(|| BasicValueEnum::from(context.i64_type().const_zero())));
            // A field the case gives no value, as each of a class's statics, starts as zero or null.
            fields.extend(layout.fields.iter().enumerate().map(|(index, kind)| match values.get(index) {
                Some(CaseValue::Int(value)) => context.i64_type().const_int(value.cast_unsigned(), false).into(),
                Some(CaseValue::Text(text)) => literal_object(context, module, literal, text).into(),
                None => value_type(context, *kind).const_zero(),
            }));

            context.const_struct(&fields, false)
        });
        let objects: Vec<_> = objects.collect();
        // The cases of an enum lie one after the other, so where one lies says which it is.
        if let [first, _, ..] = objects.as_slice() {
            let row = module.add_global(first.get_type().array_type(objects.len() as u32), None, "cases");
            row.set_initializer(&first.get_type().const_array(&objects));
            row.set_linkage(Linkage::Private);
            let integer = context.i32_type();
            for (at, _) in objects.iter().enumerate() {
                let place = [integer.const_zero(), integer.const_int(at as u64, false)];
                // SAFETY: the row has an object at the place.
                let case = unsafe {
                    row.as_pointer_value().const_in_bounds_gep(row.get_value_type().into_array_type(), &place)
                };
                layouts::place_part_later(context, module, case, layout.table);
                layout.cases.push(case);
            }
        } else if let [object] = objects.as_slice() {
            let case = module.add_global(object.get_type(), None, "case");
            case.set_initializer(object);
            case.set_linkage(Linkage::Private);
            // Each thread that answers requests keeps its own singletons.
            let kept = program.worker.is_some_and(|worker| worker.kept.0 == index);
            case.set_thread_local(kept);
            // A web program's other object of this kind holds a class's statics, which each request starts anew.
            layout.per_request = settings.is_some() && !kept;
            layouts::place_later(context, module, case, layout.table);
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
    let traces = trace::Traces::new(module, program);
    for (function, value) in program.functions.iter().zip(&functions) {
        traces.declare(context, *value, function);
    }
    let wide: Vec<Option<FunctionValue<'context>>> = program
        .functions
        .iter()
        .zip(&functions)
        .zip(wide::gain(program))
        .map(|((function, first), gains)| {
            gains.then(|| {
                let second = declare(context, module, function);
                wide::keep(context, *first);
                wide::mark(context, second);
                traces.declare(context, second, function);

                second
            })
        })
        .collect();
    let writer = |value| Writer {
        copies: &copies,
        wide: &wide,
        is_wide: false,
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
        families: &families,
        declared: &program.classes,
        program: &program.functions,
        runs: &runs,
        keys_throw,
        queues,
        objects: Vec::new(),
        locals: Vec::new(),
        kinds: Vec::new(),
        types: &[],
        alone: Vec::new(),
        with_room: Vec::new(),
        growing: Vec::new(),
        moving: Vec::new(),
        walks: Vec::new(),
        aliases: Vec::new(),
        headers: Vec::new(),
        rows: Vec::new(),
        targets: Vec::new(),
        proven: loops::Proven::default(),
        spans: &spans,
        settled: &settled,
        makes: false,
        in_case: None,
        scopes: Vec::new(),
        jumps: goto::Jumps::default(),
        reads: Vec::new(),
        kept: Vec::new(),
        mark: 0,
        site: None,
        called_at: None,
        exception: &exception,
        literal,
        facts,
        coroutine: None,
        lender: None,
        parts: Vec::new(),
        framed: false,
        name: &[],
        served: settings.is_some(),
        closes,
        ends: false,
        closing: false,
        raises: RefCell::default(),
        again: None,
        looked_up: None,
    };
    writer(exception.make).write_exception_maker()?;
    let last = if closes || settings.is_some() { None } else { ending::last(program) };
    let reads = parts::Reads::of(program);
    for (id, (function, value)) in program.functions.iter().zip(&functions).enumerate() {
        let lender = Some(borrow::Lender::new(
            program,
            id,
            constructors.contains(&id),
            Some(&frees),
            (&written_fields[id], &quiet),
        ));
        let parts = lender.as_ref().map(|lender| reads.parts(program, id, lender)).unwrap_or_default();
        // LLVM puts no call of a function in place of itself, so a small one that calls itself is written a few times,
        // each calling the next, and the first then holds the code of all of them.
        let turns: Vec<FunctionValue<'context>> = if borrow::is_small(function) && borrow::calls_itself(function, id) {
            let copies = std::iter::repeat_with(|| {
                let copy = declare(context, module, function);
                traces.declare(context, copy, function);

                copy
            });

            std::iter::once(*value).chain(copies.take(AGAIN)).collect()
        } else {
            vec![*value]
        };
        for (place, turn) in turns.iter().enumerate() {
            let next = turns.get(place + 1).unwrap_or(value);
            let lender = lender.clone();
            let written = Writer {
                lender,
                parts: parts.clone(),
                again: Some((id, *next)),
                ends: last == Some(id),
                makes: settled.makes[id],
                ..writer(*turn)
            };
            // Every call of a function with a subprogram says where it is, also those before its first line.
            written.located(0);
            written.write(function)?;
        }
        if let Some(second) = wide[id] {
            let written = Writer {
                lender,
                parts,
                is_wide: true,
                again: None,
                ends: last == Some(id),
                makes: settled.makes[id],
                ..writer(second)
            };
            written.located(0);
            written.write(function)?;
        }
    }
    // Only a `parallel()` asks for a copy as the program is written, and only then does a run's thread call anything.
    let shares = copies.written.iter().any(|copy| copy.get().is_some());
    // Only a program that runs text, calls a method by name, or has the runtime throw an exception by its class's name
    // is called by name. `main` declares the names before anything else, since not every platform runs a list of
    // constructors.
    let mut names_declared = None;
    let checks_classes = ["sharp_check_classes", "sharp_instance_of_named"].iter().any(|name| {
        let held = module.get_function(name);
        held.is_some_and(|held| held.as_global_value().as_pointer_value().get_first_use().is_some())
    });
    if checks_classes || CALLED_BY_NAME.iter().any(|name| module.get_function(name).is_some()) {
        let constructor = module.add_function("declare.names", nothing.fn_type(&[], false), Some(Linkage::Internal));
        let builder = context.create_builder();
        builder.position_at_end(context.append_basic_block(constructor, "entry"));
        let names = writer(constructor);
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
            let writer = writer(value);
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
                builder.build_call(declare_interfaces, &[name.into(), above.into()], "")?;
                continue;
            }
            let builder_of = by_class.get(class.name.as_slice()).map(|at| &methods[*at]);
            let make = builder_of.map_or_else(|| pointer.const_null(), |(_, called)| *called);
            let parent = names.literal(&class.parent);
            let above = names.literal(&class.above.join(&b'|'));
            let none = pointer.const_null().into();
            let arguments = [name.into(), layout.table.into(), make.into(), none, parent.into(), above.into()];
            builder.build_call(declare_class, &arguments, "")?;
            for (used, traits) in &class.uses {
                let arguments = [names.literal(used).into(), names.literal(&traits.join(&b'|')).into()];
                builder.build_call(declare_uses, &arguments, "")?;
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
                let shape =
                    [held[0], held[1], visibility.into(), read.into(), written_as, write.into(), takes, state, writers];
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
                builder.build_call(declare_fields, &arguments, "")?;
            }
        }
        for class in &program.classes {
            for (method, function) in &class.inherited {
                let found = by_place.get(&function.0).map(|at| &methods[*at]);
                let Some((wrapper, called)) = found else {
                    continue;
                };
                let (class, method) = (names.literal(&class.name), names.literal(method));
                let arguments = [
                    class.into(),
                    method.into(),
                    (*called).into(),
                    pointer.const_null().into(),
                    shape(function.0).into(),
                    names.literal(&wrapper.class).into(),
                ];
                builder.build_call(declare_method, &arguments, "")?;
            }
        }
        // A text the program runs lets go of what it holds as its statements end only where a class has a destructor.
        if program.classes.iter().any(|class| class.destructs) {
            let declare = module.add_function("sharp_declare_destructors", nothing.fn_type(&[], false), None);
            builder.build_call(declare, &[], "")?;
        }
        let three_pointers = [pointer.into(); 3];
        let declare_function = nothing.fn_type(&three_pointers, false);
        let declare_function = module.add_function("sharp_declare_free_function", declare_function, None);
        let declare_signature = nothing.fn_type(&three_pointers, false);
        let declare_signature = module.add_function("sharp_declare_signature", declare_signature, None);
        for (wrapper, called) in methods {
            if let Some(signature) = &wrapper.signature {
                let parts = [wrapper.class.as_slice(), &wrapper.method, signature];
                builder.build_call(declare_signature, &parts.map(|part| names.literal(part).into()), "")?;
            }
            if wrapper.class.is_empty() {
                let name = names.literal(&wrapper.method);
                let arguments = [name.into(), called.into(), pointer.const_null().into()];
                builder.build_call(declare_function, &arguments, "")?;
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
            builder.build_call(declare_method, &arguments, "")?;
        }
        // A class of a file that does more than declare is declared when its first use runs the file.
        // Such a class's name ends in the file, after its second mark.
        let loaded = |name: &[u8]| name.contains(&2) || name.split(|byte| *byte == 1).count() > 2;
        if program.classes.iter().any(|class| loaded(&class.name)) {
            let load = module.add_function("sharp_load_files", nothing.fn_type(&[pointer.into()], false), None);
            let require = module
                .get_function("sharp_require")
                .unwrap_or_else(|| module.add_function("sharp_require", nothing.fn_type(&[], false), None));
            builder.build_call(load, &[require.as_global_value().as_pointer_value().into()], "")?;
        }
        builder.build_return(None)?;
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
            let lender =
                Some(borrow::Lender::new(program, id, constructors.contains(&id), None, (&written_fields[id], &quiet)));
            let parts = lender.as_ref().map(|lender| reads.parts(program, id, lender)).unwrap_or_default();
            let writer =
                Writer { shared: true, lender, parts, counting: &atomic, ..writer(copies.function(FunctionId(id))) };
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
    for (((class, layout), described), &cyclic) in program.classes.iter().zip(&mut classes).zip(described).zip(&cyclic)
    {
        let drop = if shares {
            let header = if class.exception.is_some() { EXCEPTION_HEADER } else { HEADER + u32::from(class.numbered) };
            let name = String::from_utf8_lossy(&class.name);
            atomic.class(&name, header, class, cyclic)?.drop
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

        let main = web::main(context, module, names_declared, functions[program.main.0], thread, settings, ends)?;
        let entry = main.get_first_basic_block().ok_or(Failure::new("main has no code"))?;
        let builder = context.create_builder();
        if let Some(first) = entry.get_first_instruction() {
            builder.position_before(&first);
        }
        starts(context, module, program, &builder, collects)?;

        return Ok(traces);
    }

    let status = context.i32_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let main = module.add_function("main", status.fn_type(&[status.into(), pointer.into()], false), None);
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(main, "entry"));
    traces.unlisted(context, &builder, main);
    starts(context, module, program, &builder, collects)?;
    keep_arguments(context, module, &builder, main)?;
    layouts::place_tables(context, module, &builder)?;
    if let Some(declare) = names_declared {
        names_by(context, module, &builder, declare)?;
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

/// Gives the runtime what declares the program's names, which it calls once something asks for one.
fn names_by<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
    declare: FunctionValue<'context>,
) -> Result<(), Failure> {
    let takes = context.void_type().fn_type(&[context.ptr_type(AddressSpace::default()).into()], false);
    let by = module.add_function("sharp_names_by", takes, None);
    builder.build_call(by, &[declare.as_global_value().as_pointer_value().into()], "")?;

    Ok(())
}

/// Asks the runtime for what only some programs need of it, so no other one links that.
fn starts<'context>(
    context: &'context Context,
    module: &Module<'context>,
    program: &Program,
    builder: &Builder<'context>,
    collects: bool,
) -> Result<(), Failure> {
    let ask = |symbol: &str| {
        let asked = module.add_function(symbol, context.void_type().fn_type(&[], false), None);

        builder.build_call(asked, &[], "").map(|_| ())
    };
    // Another process of the program spawns this one as the keeper of a terminal, and it ends here then.
    if module.get_function("sharp_terminal_start").is_some() {
        ask("sharp_keeper")?;
    }
    if names_encodings(program) {
        ask("sharp_encodings")?;
    }
    if collects {
        ask("sharp_collects")?;
    }
    if program.classes.iter().any(|class| matches!(class.json, Some(Json::Secret(_)))) {
        ask("sharp_seals")?;
    }

    Ok(())
}

/// Whether some code may name another encoding than UTF-8 to a function that takes an encoding's name last.
fn names_encodings(program: &Program) -> bool {
    let mut found = false;
    for function in &program.functions {
        borrow::each_in(&function.body, &mut |node| {
            if let borrow::Node::Expression(
                Expression::Runtime(symbol, _, given)
                | Expression::Given(symbol, _, given)
                | Expression::Mutate(symbol, _, given, _),
            ) = node
                && symbol.starts_with("sharp_mb_")
                && !symbol.ends_with("trim")
            {
                let encoding = given.last().map(borrow::without_site);
                found |= !matches!(encoding, Some(Expression::Text(name)) if name.as_slice() == b"UTF-8");
            }
        });
    }

    found
}

/// Hands `main`'s arguments to the runtime, and the table of what a trace lists, where the program has one.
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
    let Some(table) = trace::table(module) else {
        return Ok(());
    };
    let pointer = context.ptr_type(AddressSpace::default());
    let table = builder.build_load(pointer, table.as_pointer_value(), "")?;
    let takes = context.void_type().fn_type(&[pointer.into()], false);
    let handed = module.add_function("sharp_trace_table", takes, None);
    builder.build_call(handed, &[table.into()], "")?;

    Ok(())
}

/// Whether the function takes the first element out of a list.
fn takes_first(function: &Function) -> bool {
    let mut found = false;
    borrow::each_in(&function.body, &mut |node| {
        found |= matches!(node, borrow::Node::Expression(Expression::Mutate(symbol, _, given, Some(_)))
            if symbol.starts_with("sharp_list_remove_at_") && matches!(given.as_slice(), [Expression::Int(0)]));
    });

    found
}

/// Whether the `finally` runs code, and does more than let go of a paused body the method read. A method that is closed
/// lets go of its locals anyway.
fn runs_code(finally: &[Statement]) -> bool {
    !finally.iter().all(|statement| matches!(statement, Statement::Set(_, Expression::Null(Type::Async))))
}

/// Whether a `try` among the statements has a `finally` that runs code.
fn has_finally(statements: &[Statement]) -> bool {
    statements.iter().any(|statement| match statement {
        Statement::Try { body, catches, finally } => {
            runs_code(finally) || has_finally(body) || catches.iter().any(|catch| has_finally(&catch.body))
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
    /// The function that makes one.
    make: FunctionValue<'context>,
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
        let word = kind_word(context, numbered, visit);
        let drop_entry = drop.as_global_value().as_pointer_value();
        let none = pointer.const_null();
        let entries = pointer.const_array(&[drop_entry, visit, word, none, none, none, shared_drop]);
        let table = module.add_global(entries.get_type(), None, "table");
        table.set_initializer(&entries);
        table.set_constant(true);
        table.set_linkage(Linkage::Private);

        let drops = [drop_entry, shared_drop];
        let shape = pointer.fn_type(&[pointer.into(), pointer.into()], false);
        let make = module.add_function("exception.make", shape, Some(Linkage::Internal));
        mark_rare(context, make);

        Ok(Self { object, table: table.as_pointer_value(), drops, make })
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
        counting.forget(&builder, held)?;
        counting.give_number(&builder, object, held)?;
        builder.build_call(counting.free, &[held.into()], "")?;
        builder.build_return(None)?;

        Ok(drop)
    }
}

/// The bytes of `text` as a constant, and their length.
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
    // Equal literals are one object, as PHP's interned strings are, so a read knows a name by its pointer.
    let name = text.iter().fold(String::from("literal."), |name, byte| format!("{name}{byte:02x}"));
    if let Some(global) = module.get_global(&name).filter(|_| text.len() <= 64) {
        return global.as_pointer_value();
    }
    if text.len() <= WHOLE_WORDS {
        return short_literal(context, module, &name, text);
    }
    let [bytes, length] = constant_text(context, module, text);
    let [count, held_table] = layouts::constant_start(context, layouts::LASTS, table);
    let parts: [BasicValueEnum<'context>; 5] = [
        count,
        held_table,
        bytes.into_pointer_value().into(),
        length.into_int_value().into(),
        // The hash, which the runtime writes once a `Map` asks for it.
        integer.const_zero().into(),
    ];
    let object = context.const_struct(&parts, false);
    // Each holder writes the count, so the object is no constant.
    let global = module.add_global(object.get_type(), None, &name);
    global.set_initializer(&object);
    global.set_linkage(Linkage::Private);
    layouts::place_later(context, module, global, table);

    global.as_pointer_value()
}

/// The longest `string` whose bytes the runtime reads as whole words.
const WHOLE_WORDS: usize = 16;

/// The object of a literal `string` of a few bytes, which follow it up to a whole word, as those of a short `string` a
/// program makes do. The runtime then reads them with no look at how many they are.
fn short_literal<'context>(
    context: &'context Context,
    module: &Module<'context>,
    name: &str,
    text: &[u8],
) -> PointerValue<'context> {
    let (integer, half) = (context.i64_type(), context.i32_type());
    let table = measured::inline_text(context, module).as_pointer_value();
    let mut whole = text.to_vec();
    whole.resize(text.len().next_multiple_of(8), 0);
    let bytes = context.const_string(&whole, false);
    let pointer = context.ptr_type(AddressSpace::default());
    let shape = context
        .struct_type(&[half.into(), half.into(), pointer.into(), integer.into(), bytes.get_type().into()], false);
    // Each holder writes the count, so the object is no constant.
    let global = module.add_global(shape, None, name);
    let [count, held_table] = layouts::constant_start(context, layouts::LASTS, table);
    let at = [half.const_zero(), half.const_int(4, false)];
    // SAFETY: the shape has a fifth part.
    let start = unsafe { global.as_pointer_value().const_in_bounds_gep(shape, &at) };
    let length = integer.const_int(text.len() as u64, false);
    global.set_initializer(&shape.const_named_struct(&[count, held_table, start.into(), length.into(), bytes.into()]));
    global.set_linkage(Linkage::Private);
    global.set_alignment(8);
    layouts::place_later(context, module, global, table);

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
    if borrow::is_small(function) {
        join_freely(context, declared);
    }

    declared
}

/// Lets LLVM put the function's code where it is called. The checks the function makes on the way would keep LLVM from
/// inlining what a language without them inlines.
fn join_freely<'context>(context: &'context Context, function: FunctionValue<'context>) {
    let bound = context.create_string_attribute("function-inline-threshold", "600");
    function.add_attribute(AttributeLoc::Function, bound);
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
    /// `find` of a key that is a number, or a `string`.
    find_word: FunctionValue<'context>,
    find_text: FunctionValue<'context>,
    find_letter: FunctionValue<'context>,
    put: FunctionValue<'context>,
    put_word: FunctionValue<'context>,
    put_element: FunctionValue<'context>,
    put_text: FunctionValue<'context>,
    remove: FunctionValue<'context>,
    clear: FunctionValue<'context>,
    keys: FunctionValue<'context>,
    values: FunctionValue<'context>,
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
            find_word: declare("sharp_table_find_word", object.fn_type(&[pointer, integer], false)),
            find_text: declare("sharp_table_find_text", object.fn_type(&[pointer, integer], false)),
            find_letter: declare("sharp_table_find_letter", object.fn_type(&[pointer, integer], false)),
            put: declare("sharp_table_put", truth.fn_type(&[pointer, integer, flag, pointer], false)),
            put_word: declare("sharp_table_put_word", truth.fn_type(&[pointer, integer, pointer], false)),
            put_element: declare("sharp_set_put_word", truth.fn_type(&[pointer, integer], false)),
            put_text: declare("sharp_table_put_text", truth.fn_type(&[pointer, integer, pointer], false)),
            remove: declare("sharp_table_remove", truth.fn_type(&[pointer, integer, flag], false)),
            clear: declare("sharp_table_clear", context.void_type().fn_type(&[pointer], false)),
            keys: declare("sharp_table_keys", object.fn_type(&[pointer, flag], false)),
            values: declare("sharp_table_values", object.fn_type(&[pointer, integer], false)),
        }
    }
}

/// What sharp/runtime's `compiled` answers. A value of any type goes in and comes out as its two words.
#[derive(Clone, Copy)]
struct Arrays<'context> {
    new: FunctionValue<'context>,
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
    table: PointerValue<'context>,
    cases: Vec<PointerValue<'context>>,
    /// Whether each request has its own copy of the object `Expression::Statics` reads.
    per_request: bool,
}

/// The function that takes a holder from the object a field held, given the one it holds now. The collector has no reason
/// to look at one that the field holds again, since what leads to it stays as it was.
fn replace<'context>(
    context: &'context Context,
    module: &Module<'context>,
    release: FunctionValue<'context>,
) -> Result<FunctionValue<'context>, Failure> {
    let (pointer, integer) = (context.ptr_type(AddressSpace::default()), context.i32_type());
    let signature = context.void_type().fn_type(&[pointer.into(), pointer.into()], false);
    let replace = module.add_function("replace", signature, Some(Linkage::Internal));
    let builder = context.create_builder();
    let [entry, holds, same, other, done] =
        ["entry", "holds", "same", "other", "done"].map(|name| context.append_basic_block(replace, name));
    let parameter = |index| {
        let parameter = replace.get_nth_param(index).ok_or(Failure::new("a write takes two objects"))?;

        Ok::<_, Failure>(parameter.into_pointer_value())
    };
    let (held, value) = (parameter(0)?, parameter(1)?);
    builder.position_at_end(entry);
    builder.build_conditional_branch(builder.build_is_null(held, "")?, done, holds)?;
    builder.position_at_end(holds);
    let again = builder.build_int_compare(IntPredicate::EQ, held, value, "")?;
    builder.build_conditional_branch(again, same, other)?;
    builder.position_at_end(same);
    let count = builder.build_load(integer, held, "")?.into_int_value();
    builder.build_store(held, builder.build_int_sub(count, integer.const_int(1, false), "")?)?;
    builder.build_unconditional_branch(done)?;
    builder.position_at_end(other);
    builder.build_call(release, &[held.into()], "")?;
    builder.build_unconditional_branch(done)?;
    builder.position_at_end(done);
    builder.build_return(None)?;

    Ok(replace)
}

/// The functions that count the holders of an object. Both take the null a slot holds before its first write.
struct Counting<'context, 'module> {
    context: &'context Context,
    module: &'module Module<'context>,
    retain: FunctionValue<'context>,
    release: FunctionValue<'context>,
    free: FunctionValue<'context>,
    /// Releases what a slot held, given what it holds now. None in a program that forms no cycle.
    replace: Option<FunctionValue<'context>>,
    /// None in a program that forms no cycle.
    forget: Option<FunctionValue<'context>>,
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
        let integer = context.i32_type();
        let signature = context.void_type().fn_type(&[pointer.into()], false);
        let retain = module.add_function("retain", signature, Some(Linkage::Internal));
        let release = module.add_function("release", signature, Some(Linkage::Internal));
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
            if shared {
                let held = builder.build_load(integer, object, "")?.into_int_value();
                if let Some(load) = held.as_instruction() {
                    load.set_atomic_ordering(AtomicOrdering::Monotonic)
                        .map_err(|_| Failure::new("a load takes no ordering"))?;
                }
                let lasting = builder.build_and(held, integer.const_int(layouts::LASTING, false), "")?;
                let lasts = builder.build_int_compare(IntPredicate::NE, lasting, integer.const_zero(), "")?;
                let changes = context.append_basic_block(function, "changes");
                builder.build_conditional_branch(lasts, done, changes)?;
                builder.position_at_end(changes);
            }
            // A count of the copy that `parallel()` runs is atomic, since its threads share objects.
            let count = if shared {
                let before =
                    builder.build_atomicrmw(AtomicRMWBinOp::Add, object, by, AtomicOrdering::AcquireRelease)?;
                builder.build_int_add(before, by, "")?
            } else {
                let count = builder.build_load(integer, object, "")?.into_int_value();
                let count = builder.build_int_add(count, by, "")?;
                builder.build_store(object, count)?;
                count
            };
            if step < 0 {
                let dies = context.append_basic_block(function, "dies");
                let lives = if runtime.cycles.is_some() { context.append_basic_block(function, "lives") } else { done };
                let entries = layouts::table(context);
                // Bit 60 says the collector holds the object as a root, as sharp/runtime lays the count out.
                let holders = builder.build_and(count, integer.const_int(layouts::BUFFERED, false).const_not(), "")?;
                let last = builder.build_int_compare(IntPredicate::EQ, holders, integer.const_zero(), "")?;
                builder.build_conditional_branch(last, dies, lives)?;
                builder.position_at_end(dies);
                let held = layouts::held_table(context, &builder, object)?;
                let table = layouts::table_at(context, module, &builder, held)?;
                let own = if shared { layouts::SHARED_DROP } else { 0 };
                let drop = builder.build_struct_gep(entries, table, own, "")?;
                let drop = builder.build_load(pointer, drop, "")?.into_pointer_value();
                builder.build_indirect_call(signature, drop, &[object.into()], "")?;
                builder.build_unconditional_branch(done)?;
                let Some([root, _]) = runtime.cycles else {
                    builder.position_at_end(done);
                    builder.build_return(None)?;
                    continue;
                };
                let (looks, roots) =
                    (context.append_basic_block(function, "looks"), context.append_basic_block(function, "roots"));
                builder.position_at_end(lives);
                let buffered = builder.build_and(count, integer.const_int(layouts::BUFFERED, false), "")?;
                let is_root = builder.build_int_compare(IntPredicate::NE, buffered, integer.const_zero(), "")?;
                builder.build_conditional_branch(is_root, done, looks)?;
                builder.position_at_end(looks);
                let held = layouts::held_table(context, &builder, object)?;
                let table = layouts::table_at(context, module, &builder, held)?;
                let entry = builder.build_struct_gep(entries, table, 1, "")?;
                let visit = builder.build_load(pointer, entry, "")?.into_pointer_value();
                let alone = builder.build_is_null(visit, "")?;
                builder.build_conditional_branch(alone, done, roots)?;
                builder.position_at_end(roots);
                builder.build_call(root, &[object.into()], "")?;
            }
            builder.build_unconditional_branch(done)?;
            builder.position_at_end(done);
            builder.build_return(None)?;
        }

        let (take, give) = numbers(context, module, shared)?;

        let forget = runtime.cycles.map(|[_, forget]| forget);
        let replace = forget.filter(|_| !shared).map(|_| replace(context, module, release)).transpose()?;

        Ok(Self { context, module, retain, release, free: runtime.free, replace, forget, take, give })
    }

    /// Has the collector forget the object at `held`, which is about to be freed.
    fn forget(&self, builder: &Builder<'context>, held: PointerValue<'context>) -> Result<(), Failure> {
        if let Some(forget) = self.forget {
            builder.build_call(forget, &[held.into()], "")?;
        }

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
    fn class(&self, name: &str, before: u32, class: &Class, cyclic: bool) -> Result<Layout<'context>, Failure> {
        let (fields, numbered) = (class.fields.as_slice(), class.numbered);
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
            self.forget(&builder, held)?;
            let visited: Vec<Type> = std::iter::once(Type::Object).chain(fields.iter().copied()).collect();
            self.visit(name, object, ExceptionLayout::PREVIOUS, &visited)?
        } else if cyclic {
            self.forget(&builder, held)?;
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
            table: pointer.const_null(),
            cases: Vec::new(),
            per_request: false,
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
        take_own(context, &builder, take, layout, list)?;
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
    let count = builder.build_struct_gep(layout, list, 1, "")?;
    let room = builder.build_struct_gep(layout, list, 2, "")?;
    let given = builder.build_load(number, count, "")?.into_int_value();
    let has = builder.build_load(number, room, "")?.into_int_value();
    let full = builder.build_int_compare(IntPredicate::EQ, given, has, "")?;
    builder.build_conditional_branch(full, grows, room_for)?;
    builder.position_at_end(grows);
    builder.build_call(grow, &[], "")?;
    builder.build_unconditional_branch(room_for)?;
    builder.position_at_end(room_for);
    let numbers = builder.build_struct_gep(layout, list, 3, "")?;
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
) -> Result<(), Failure> {
    let pointer = context.ptr_type(AddressSpace::default());
    let number = context.i32_type();
    let one = number.const_int(1, false);
    let new = context.append_basic_block(take, "new");
    let back = context.append_basic_block(take, "back");
    let highest = builder.build_struct_gep(layout, list, 0, "")?;
    let count = builder.build_struct_gep(layout, list, 1, "")?;
    let given = builder.build_load(number, count, "")?.into_int_value();
    let none = builder.build_int_compare(IntPredicate::EQ, given, number.const_zero(), "")?;
    builder.build_conditional_branch(none, new, back)?;
    builder.position_at_end(new);
    let next = builder.build_int_add(builder.build_load(number, highest, "")?.into_int_value(), one, "")?;
    builder.build_store(highest, next)?;
    builder.build_return(Some(&next))?;
    builder.position_at_end(back);
    let given = builder.build_int_sub(given, one, "")?;
    builder.build_store(count, given)?;
    let numbers = builder.build_struct_gep(layout, list, 3, "")?;
    let numbers = builder.build_load(pointer, numbers, "")?.into_pointer_value();
    // SAFETY: the list holds `count` numbers that were given.
    let slot = unsafe { builder.build_gep(number, numbers, &[given], "")? };
    let taken = builder.build_load(number, slot, "")?;
    builder.build_return(Some(&taken))?;

    Ok(())
}

/// What memory an access reads or writes. No two of these are ever one place.
#[derive(Debug, Clone, Copy)]
enum Memory {
    /// How many hold an object.
    Holders,
    /// Where a list's elements are.
    Start,
    Length,
    Room,
    /// The table of an object, and what the table says of its objects.
    Table,
    TableWord,
    /// A list's elements of 8 bytes that are no object, of one byte, that are objects, and of any type.
    Words,
    Bytes,
    Objects,
    Values,
    /// The field of an index, in the objects of a class and of each class above and below it, which the number names.
    Field(usize, usize),
}

impl Memory {
    fn of_element(element: Element) -> Self {
        match element {
            Element::Word => Self::Words,
            Element::Byte => Self::Bytes,
            Element::Counted => Self::Objects,
            Element::Mixed | Element::Two | Element::Three | Element::Four => Self::Values,
        }
    }

    fn name(self) -> String {
        match self {
            Self::Field(family, index) => return format!("field {family} {index}"),
            Self::Holders => "holders",
            Self::Start => "start",
            Self::Length => "length",
            Self::Room => "room",
            Self::Table => "table",
            Self::TableWord => "table word",
            Self::Words => "words",
            Self::Bytes => "bytes",
            Self::Objects => "objects",
            Self::Values => "values",
        }
        .to_owned()
    }
}

/// Writes one function's body.
struct Writer<'context, 'program, 'body> {
    /// The second copy of each function that wide registers run in fewer steps.
    wide: &'body [Option<FunctionValue<'context>>],
    /// Whether the code is that of such a copy.
    is_wide: bool,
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
    /// The number of the family each class is in: the classes above and below it.
    families: &'program [usize],
    declared: &'program [Class],
    program: &'program [Function],
    /// The functions that each slot runs on an object the program makes.
    runs: &'program [BTreeSet<usize>],
    /// Whether an object's own `==` or `hash()` can throw as the runtime looks for it as a key.
    keys_throw: bool,
    /// Whether the program takes the first element out of a list, whose room is then written in another way.
    queues: bool,
    /// The locals that hold an object, with the type of each, which each return releases.
    objects: Vec<(PointerValue<'context>, BasicTypeEnum<'context>)>,
    locals: Vec<PointerValue<'context>>,
    /// The type of the value each local holds.
    kinds: Vec<BasicTypeEnum<'context>>,
    /// The type of each local, as the program says it.
    types: &'body [Type],
    /// The lists in locals that have no other holder for as long as the loop around the code runs.
    alone: Vec<loops::Held>,
    /// The lists in locals that the function makes with room for what a loop adds.
    with_room: Vec<Local>,
    /// The texts in locals that the loop around the code only adds to, with what says whether each has room of its own.
    growing: Vec<letters::Growing<'context>>,
    /// The lists whose length only a loop around the code knows.
    moving: Vec<moving::Moving<'context>>,
    /// The loops around the code that walk over the characters of a text.
    walks: Vec<letters::Walk<'context>>,
    /// The locals that hold in each turn of the loops around the code what another one does.
    aliases: Vec<(Local, Local)>,
    /// The lists that stay where they are for as long as the loop around the code runs.
    headers: Vec<loops::Header<'context>>,
    /// The rows a loop reads ahead where it is found to count.
    rows: Vec<loops::Held>,
    /// The methods the loops around the code call that are the same in every turn.
    targets: Vec<loops::Target<'context>>,
    /// The checks the code being written needs none of.
    proven: loops::Proven,
    /// What is known of the numbers of the whole program.
    spans: &'body spans::Spans,
    settled: &'body settled::Settled,
    /// Whether the function runs only as an object is made.
    makes: bool,
    /// What must hold for a sum being written to throw, where it is worked out in either case.
    in_case: Option<choose::Case<'context>>,
    /// Each loop and `try` around the statement being written, the innermost last.
    scopes: Vec<Scope<'context, 'body>>,
    jumps: goto::Jumps<'context, 'body>,
    /// The locals that hold what was read from a field to the function's end, and where each was read.
    reads: Vec<(PointerValue<'context>, &'body Expression)>,
    /// The objects the expression being written holds, which a throw releases.
    kept: Vec<BasicValueEnum<'context>>,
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
    /// The locals that hold a part of another text for code that only reads it.
    parts: Vec<Local>,
    /// Whether a web program's request runs the function, which `request-timeout` ends.
    served: bool,
    /// Whether a release can run a `finally`, whose throw the next statement takes on.
    closes: bool,
    /// Whether the program ends once the function does.
    ends: bool,
    /// Whether the statements being written run as their paused body is closed.
    closing: bool,
    /// The blocks that let go of what the function holds as it throws, which the throws that hold the same share.
    raises: RefCell<Vec<Raise<'context>>>,
    /// The table whose value at a key is being worked out from the old one, and where the slot of that is kept.
    looked_up: Option<(&'body Place, PointerValue<'context>)>,
    /// The function being written, and the one a call of it runs in its place.
    again: Option<(usize, FunctionValue<'context>)>,
}

/// The [`key_kind`] of a key that is a number, and of a `string`.
const WORD_KEY: u64 = 0;
const TEXT_KEY: u64 = 1;

/// The most functions a call through a table looks for before it runs what the table says.
const FEW: usize = 2;

/// How many more times a small function that calls itself is written.
const AGAIN: usize = 2;

/// A block that throws on what reaches it.
struct Raise<'context> {
    /// The handler the throw goes to, or none when it leaves the function.
    handler: Option<BasicBlock<'context>>,
    /// What the block releases before the locals.
    releases: Vec<BasicValueEnum<'context>>,
    block: BasicBlock<'context>,
    thrown: PhiValue<'context>,
}

impl<'context, 'body> Writer<'context, '_, 'body> {
    fn write(mut self, function: &'body Function) -> Result<(), Failure> {
        let entry = self.block("entry");
        self.builder.position_at_end(entry);
        let second = self.functions.iter().position(|first| *first == self.function).and_then(|id| self.wide[id]);
        if let Some(second) = second {
            self.go_on_wide(second)?;
        }
        self.types = &function.locals;
        self.with_room = loops::made_with_room(function);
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
        if self.counting.replace.is_some()
            && let Some(lender) = &self.lender
        {
            borrow::each_in(&function.body, &mut |node| {
                if let borrow::Node::Statement(Statement::Set(local, source)) = node
                    && lender.is_fixed(*local)
                {
                    self.reads.push((self.locals[local.0], source));
                }
            });
        }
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

    fn current(&self) -> Result<BasicBlock<'context>, Failure> {
        self.builder.get_insert_block().ok_or(Failure::new("no block is being written"))
    }

    /// Writes each statement, and says whether the run goes on past the last one.
    fn statements(&mut self, statements: &'body [Statement]) -> Result<bool, Failure> {
        let mut goes_on = true;
        // The new lists that have no other holder until the statement at the place.
        let mut alone: Vec<(usize, Local)> = Vec::new();
        for (at, statement) in statements.iter().enumerate() {
            alone.retain(|(end, local)| {
                let stays = *end > at;
                if !stays {
                    self.alone.retain(|held| *held != loops::Held::Local(*local));
                }

                stays
            });
            // Past a statement that leaves, only a `goto` to a label reaches what follows.
            if !goes_on && !matches!(statement, Statement::Label(_)) {
                continue;
            }
            let outer = std::mem::replace(&mut self.mark, self.kept.len());
            let whole = self.made_whole(statement)?;
            goes_on = self.statement(statement)?;
            for moving in whole {
                if goes_on {
                    self.moved_again(moving)?;
                }
                self.moving.push(moving);
            }
            self.mark = outer;
            if let Statement::Set(local, value) = statement
                && borrow::makes_list(value)
                && self.coroutine.is_none()
                && self.lender.as_ref().is_some_and(|lender| !lender.jumps())
                && !self.alone.contains(&loops::Held::Local(*local))
                && let Some(count) = borrow::alone_for(&statements[at + 1..], *local)
            {
                alone.push((at + 1 + count, *local));
                self.alone.push(loops::Held::Local(*local));
            }
            if goes_on && self.closes && !self.closing {
                let thrown = self.called(self.runtime.pending_take, &[])?.into_pointer_value();
                self.rethrow(thrown)?;
            }
        }
        for (_, local) in alone {
            self.alone.retain(|held| *held != loops::Held::Local(local));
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
            Statement::End(local) => self.end(*local)?,
            Statement::Evaluate(expression) => self.evaluate(expression)?,
            Statement::WriteLine(parts) | Statement::Respond(parts) => {
                let responds = matches!(statement, Statement::Respond(_));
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
                if responds {
                    self.respond(&values)?;
                } else {
                    self.write_line(&values)?;
                }
            }
            Statement::If { condition, then, otherwise } => {
                if self.chooses(condition, then, otherwise)? {
                    return Ok(true);
                }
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
                self.turns(loops::Turns { condition, body, step, test_first: *test_first })?;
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
                    Some(value) => Some(self.moved(value)?),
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
                let (object, slot) = self.place(place, &[])?;
                let moved = self.give_slot(slot)?;
                self.builder.build_call(self.runtime.tables.clear, &[moved.into()], "")?;
                self.take_slot(slot, moved)?;
                if let Some(object) = object {
                    self.release(object)?;
                }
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
    fn raise(&self, thrown: PointerValue<'context>) -> Result<(), Failure> {
        let handler = self.scopes.iter().rev().find_map(|scope| match scope {
            Scope::Try { handler, thrown, kept, .. } => Some((*handler, *thrown, *kept)),
            Scope::Loop { .. } => None,
        });
        let from = handler.map_or(0, |(_, _, kept)| kept);
        // A destructor can ask which line the code is at, and a paused body's locals are read where it threw.
        let shares = !self.closes && self.coroutine.is_none();
        let mut thrown = thrown;
        if shares {
            let block = handler.map(|(block, ..)| block);
            let at = self.current()?;
            for raise in self.raises.borrow().iter() {
                if raise.handler == block && raise.releases == self.kept[from..] {
                    raise.thrown.add_incoming(&[(&thrown, at)]);
                    self.builder.build_unconditional_branch(raise.block)?;
                    return Ok(());
                }
            }
            let raises = self.block("raises");
            self.builder.build_unconditional_branch(raises)?;
            self.builder.position_at_end(raises);
            let phi = self.builder.build_phi(thrown.get_type(), "")?;
            phi.add_incoming(&[(&thrown, at)]);
            thrown = phi.as_basic_value().into_pointer_value();
            let releases = self.kept[from..].to_vec();
            let raise = Raise { handler: block, releases, block: raises, thrown: phi };
            self.raises.borrow_mut().push(raise);
        }
        for value in self.kept[from..].iter().copied() {
            self.release(value)?;
        }
        if let Some((block, slot, _)) = handler {
            self.builder.build_store(slot, thrown)?;
            self.builder.build_unconditional_branch(block)?;
            return Ok(());
        }
        self.release_locals()?;
        if let Some(frame) = self.coroutine {
            return self.finish(frame, None, Some(thrown));
        }
        match self.function.get_type().get_return_type() {
            Some(BasicTypeEnum::StructType(kind)) => {
                let pair = self.builder.build_insert_value(kind.get_undef(), thrown, 1, "")?.into_struct_value();
                self.builder.build_return(Some(&pair))?;
            }
            _ => {
                self.builder.build_return(Some(&thrown))?;
            }
        }

        Ok(())
    }

    /// Goes on when a call threw nothing, and throws on what it threw.
    fn rethrow(&self, raised: PointerValue<'context>) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("throws"), self.block("goes_on"));
        let fine = self.builder.build_is_null(raised, "")?;
        self.expect(fine, goes_on, throws)?;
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

    /// A new list of the values, which the runtime copies from an array.
    fn list(&mut self, element: Element, values: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let mark = self.kept.len();
        let values = self.values(values)?;
        self.kept.truncate(mark);
        let slot = match (element, values.first()) {
            (Element::Two | Element::Three | Element::Four, Some(first)) => first.get_type(),
            (Element::Byte, _) => self.context.bool_type().into(),
            (Element::Counted, _) => BasicTypeEnum::from(self.context.ptr_type(AddressSpace::default())),
            (Element::Mixed, _) => value_type(self.context, Type::Mixed),
            _ => self.context.i64_type().into(),
        };
        let array = self.array(slot, &values)?;
        let count = self.context.i64_type().const_int(values.len() as u64, false);

        // The list becomes the holder of each value.
        self.called(self.runtime.lists[element as usize], &[array.into(), count.into()])
    }

    fn fixed(&mut self, element: Element, values: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        if lasting::is_written(element, values) {
            return self.lasting_list(element, values);
        }
        let integer = self.context.i64_type();
        let values = self.values(values)?;
        let slot: BasicTypeEnum<'context> =
            if element == Element::Byte { self.context.bool_type().into() } else { integer.into() };
        let array = self.array(slot, &values)?;
        let length = integer.const_int(values.len() as u64, false);
        let list = self.room(layouts::list(self.context).into())?;
        self.start_object(list, self.literal)?;
        self.builder.build_store(list, self.context.i32_type().const_int(layouts::LASTS, false))?;
        for (index, part) in [(2, array.into()), (3, BasicValueEnum::from(length)), (4, length.into())] {
            let slot = self.builder.build_struct_gep(layouts::list(self.context), list, index, "")?;
            self.builder.build_store(slot, part)?;
        }

        Ok(list.into())
    }

    /// The one object of a `List` of what the source writes.
    fn lasting_list(
        &mut self,
        element: Element,
        values: &'body [Expression],
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let length = values.len() as u64;
        if element.is_wide() {
            // Each number of an element is a word, as its bits are.
            let integer = self.context.i64_type();
            let numbers = values.iter().flat_map(|value| match borrow::without_site(value) {
                Expression::Numbers(_, numbers) => numbers.as_slice(),
                _ => &[],
            });
            let words: Vec<_> = numbers
                .map(|number| match borrow::without_site(number) {
                    Expression::Int(number) => integer.const_int(number.cast_unsigned(), false),
                    Expression::Float(number) => integer.const_int(number.to_bits(), false),
                    _ => integer.const_zero(),
                })
                .collect();
            let elements = integer.const_array(&words);

            return Ok(facts::lasting_list(self.context, self.module, self.literal, elements, length).into());
        }
        let mut held = Vec::with_capacity(values.len());
        for value in values {
            held.push(match borrow::without_site(value) {
                Expression::Case(class, index) => self.case(*class, *index)?.into(),
                value => self.value(value)?,
            });
        }
        let ints = |held: &[BasicValueEnum<'context>]| held.iter().map(|value| value.into_int_value()).collect();
        let elements = match (element, held.first()) {
            (Element::Counted, _) => {
                let texts: Vec<_> = held.iter().map(|value| value.into_pointer_value()).collect();

                self.context.ptr_type(AddressSpace::default()).const_array(&texts)
            }
            (Element::Byte, _) => {
                let bytes: Vec<IntValue<'context>> = ints(&held);

                self.context.bool_type().const_array(&bytes)
            }
            (_, Some(BasicValueEnum::FloatValue(_))) => {
                let floats: Vec<_> = held.iter().map(|value| value.into_float_value()).collect();

                self.context.f64_type().const_array(&floats)
            }
            _ => {
                let words: Vec<IntValue<'context>> = ints(&held);

                self.context.i64_type().const_array(&words)
            }
        };

        Ok(facts::lasting_list(self.context, self.module, self.literal, elements, length).into())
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
        let start = self.builder.build_load(pointer, start, "")?;
        self.tag(start, Memory::Start)?;
        let length = self.builder.build_struct_gep(layout, object, 3, "")?;
        let length = self.builder.build_load(integer, length, "")?;
        self.tag(length, Memory::Length)?;
        if let Some(read) = length.as_instruction_value() {
            // Memory has no room for a list that is longer than the highest `int` says.
            let [low, past] = [0, i64::MIN].map(|end| integer.const_int(end.cast_unsigned(), false).into());
            let range = self.context.metadata_node(&[low, past]);
            read.set_metadata(range, self.context.get_kind_id("range"))
                .map_err(|_| Failure::new("a length takes no range"))?;
        }

        Ok((start.into_pointer_value(), length.into_int_value()))
    }

    fn index(
        &mut self,
        list: &'body Expression,
        index: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if let Some(header) = self.known(list) {
            let at = self.value(index)?.into_int_value();
            let value = self.element_in((header.start, header.length), at, index, kind)?;
            self.retain(value)?;
            return Ok(value);
        }
        let (list, lent) = self.lend_beside(list, &[index], false)?;
        let value = self.element_at(list, lent, index, kind)?;
        self.retain(value)?;
        self.let_go(list, lent)?;

        Ok(value)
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
        let at = self.value(index)?.into_int_value();
        let elements = self.elements(list.into_pointer_value())?;
        let value = self.element_in(elements, at, index, kind)?;
        self.kept.truncate(mark);

        Ok(value)
    }

    /// The element `at` a place of the list that starts there and is that long, which the source writes as `index`.
    fn element_in(
        &self,
        (start, length): (PointerValue<'context>, IntValue<'context>),
        at: IntValue<'context>,
        index: &Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if !self.proven.is_inside(index) && !self.spans.is_inside(index) {
            self.within(at, length)?;
        }
        let held = value_type(self.context, kind);
        // SAFETY: the index is one the list has.
        let slot = unsafe { self.builder.build_in_bounds_gep(held, start, &[at], "")? };
        let value = self.builder.build_load(held, slot, "")?;
        self.tag(value, Memory::of_element(kind.element()))?;

        Ok(value)
    }

    /// The `T?` that holds `value`.
    fn some(&self, value: BasicValueEnum<'context>) -> Result<BasicValueEnum<'context>, Failure> {
        let there = self.context.bool_type();
        let kind = self.context.struct_type(&[value.get_type(), there.into()], false);
        let held = self.builder.build_insert_value(kind.get_undef(), value, 0, "")?.into_struct_value();
        let held = self.builder.build_insert_value(held, there.const_int(1, false), 1, "")?.into_struct_value();

        Ok(held.into())
    }

    /// Whether a `T?` is null: no object, or a value that is not there. Releases the object, unless it is lent.
    fn missing(&self, value: BasicValueEnum<'context>, lent: bool) -> Result<IntValue<'context>, Failure> {
        if let BasicValueEnum::PointerValue(object) = value {
            let missing = self.builder.build_is_null(object, "")?;
            self.let_go(value, lent)?;
            return Ok(missing);
        }
        if is_mixed(value) {
            // The tag of null is 0.
            let [_, tag] = self.words(value)?;
            let missing = self.builder.build_int_compare(IntPredicate::EQ, tag, tag.get_type().const_zero(), "")?;
            self.let_go(value, lent)?;
            return Ok(missing);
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
        let (list, lent) = self.lend_beside(list, &[index], false)?;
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
        self.expect(self.builder.build_not(missing, "")?, goes_on, fails)?;
        self.builder.position_at_end(fails);
        let message = self.called(self.runtime.undefined_key, &[index.into()])?.into_pointer_value();
        let exception = self.thrown(Exception::ArgumentOutOfRange, message)?;
        self.raise(exception)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// The slot that holds the list of the place, and the object the slot is in, which the caller releases. There is
    /// none where another holder keeps the object while the operands `after` the place are worked out.
    fn place(
        &mut self,
        place: &'body Place,
        after: &[&Expression],
    ) -> Result<(Option<BasicValueEnum<'context>>, PointerValue<'context>), Failure> {
        Ok(match place {
            Place::Local(local) => (None, self.locals[local.0]),
            Place::Field(object, class, index) => {
                let (object, lent, slot, _) = self.field(object, *class, *index, (after, true))?;
                let classes = self.classes;
                if let Some(Unset { flag: Some(flag), exception, by_reference: Some(message), .. }) =
                    classes[class.0].late.iter().find(|unset| unset.field == *index)
                {
                    let unset = self.flag_is_clear(object, *class, *flag)?;
                    self.throw_unset(unset, object, lent, *exception, message)?;
                }
                ((!lent).then_some(object), slot)
            }
            Place::Element(outer, index) => {
                let index = self.value(index)?;
                self.element_slot(outer, index, after)?
            }
        })
    }

    /// The slot of the `List` at `index`, in the `List` at `outer`, which no other holder reads from then on.
    fn element_slot(
        &mut self,
        outer: &'body Place,
        index: BasicValueEnum<'context>,
        after: &[&Expression],
    ) -> Result<(Option<BasicValueEnum<'context>>, PointerValue<'context>), Failure> {
        let (object, slot) = self.place(outer, after)?;
        let pointer = self.context.ptr_type(AddressSpace::default());
        let function = self.module.get_function("sharp_list_element").unwrap_or_else(|| {
            let signature = pointer.fn_type(&[pointer.into(), index.get_type().into()], false);
            self.module.add_function("sharp_list_element", signature, None)
        });
        // A list with one holder changes where it lies. The runtime copies any other first, and stops at an index the
        // list has not, as what is worked out since the index was looked at may have changed it.
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let index = index.into_int_value();
        let (start, length) = self.elements(list)?;
        let inside = self.builder.build_int_compare(IntPredicate::ULT, index, length, "")?;
        let stays =
            if self.is_own(outer) { inside } else { self.builder.build_and(self.held_alone(list)?, inside, "")? };
        let (lies, copies, after) = (self.block("lies"), self.block("copies"), self.block("after"));
        self.expect(stays, lies, copies)?;
        self.builder.position_at_end(lies);
        // SAFETY: the list has the element.
        let place = unsafe { self.builder.build_in_bounds_gep(pointer, start, &[index], "")? };
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(copies);
        let moved = self.give_slot(slot)?;
        let found = self.builder.build_call(function, &[moved.into(), index.into()], "")?;
        self.take_slot(slot, moved)?;
        let found = found.try_as_basic_value().unwrap_basic();
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(pointer, "")?;
        phi.add_incoming(&[(&place, lies), (&found, copies)]);

        Ok((object, phi.as_basic_value().into_pointer_value()))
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
            _ => 2,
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
        if key != Type::Object || !self.keys_throw {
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

    /// The slot of the key's value in the `Map` or `Set`, or null, with the table and whether another holder keeps it.
    fn keyed(
        &mut self,
        table: &'body Expression,
        key: &'body Expression,
        kind: Type,
    ) -> Result<(PointerValue<'context>, BasicValueEnum<'context>, bool), Failure> {
        // An object's own `==` and `hash()` run as the runtime looks for it.
        let calls = kind == Type::Object;
        let (table, lent) = self.lend_beside(table, &[key], calls)?;
        let mark = self.kept.len();
        if !lent {
            self.keep(table);
        }
        // A character that is held as its number is looked for by it.
        if kind == Type::Text
            && let Some(letter) = letters::part(key)
        {
            let letter = self.value(letter)?;
            self.kept.truncate(mark);
            let slot = self.called(self.runtime.tables.find_letter, &[table.into(), letter.into()])?;

            return Ok((slot.into_pointer_value(), table, lent));
        }
        let (key, key_lent) =
            if kind == Type::Text { self.read_beside(key, &[])? } else { self.lend_beside(key, &[], calls)? };
        self.kept.truncate(mark);
        let word = self.word(key, kind)?;
        let slot = self.found(table, word)?;
        let held = [(table, lent), (key, key_lent)];
        let held: Vec<_> = held.into_iter().filter(|(_, lent)| !lent).map(|(value, _)| value).collect();
        self.key_threw(kind, &held)?;
        self.let_go(key, key_lent)?;

        Ok((slot, table, lent))
    }

    /// The slot of the key's value, or null.
    fn found(
        &self,
        table: BasicValueEnum<'context>,
        (word, text): (IntValue<'context>, IntValue<'context>),
    ) -> Result<PointerValue<'context>, Failure> {
        let tables = &self.runtime.tables;
        let found = match text.get_zero_extended_constant() {
            Some(WORD_KEY) => self.called(tables.find_word, &[table.into(), word.into()])?,
            Some(TEXT_KEY) => self.called(tables.find_text, &[table.into(), word.into()])?,
            _ => self.called(tables.find, &[table.into(), word.into(), text.into()])?,
        };

        Ok(found.into_pointer_value())
    }

    fn lookup(
        &mut self,
        table: &'body Expression,
        key: &'body Expression,
        kind: Type,
        value: Type,
        lends: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let of = table;
        let (slot, table, lent) = self.keyed(table, key, kind)?;
        if let Some((place, looked_up)) = self.looked_up
            && borrow::reads(of, place)
        {
            self.builder.build_store(looked_up, slot)?;
        }
        let held = value_type(self.context, value);
        let missing = self.builder.build_is_null(slot, "")?;
        let before = self.current()?;
        let (found, after) = (self.block("found"), self.block("after"));
        self.builder.build_conditional_branch(missing, after, found)?;
        self.builder.position_at_end(found);
        let mut read = self.builder.build_load(held, slot, "")?;
        if !lends {
            self.retain(read)?;
        }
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
        let (slot, table, lent) = self.keyed(table, key, kind)?;
        self.let_go(table, lent)?;

        Ok(self.builder.build_is_not_null(slot, "")?.into())
    }

    /// Has the table a slot holds take the key and the value at `held`, null for a `Set`, and gives whether the key is
    /// new. `is_any` says whether the value is of any type.
    fn added(
        &self,
        table: PointerValue<'context>,
        (word, text): (IntValue<'context>, IntValue<'context>),
        (held, is_any): (PointerValue<'context>, bool),
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let tables = &self.runtime.tables;
        match text.get_zero_extended_constant() {
            Some(WORD_KEY) if held.is_null() => self.called(tables.put_element, &[table.into(), word.into()]),
            Some(WORD_KEY) if !is_any => self.called(tables.put_word, &[table.into(), word.into(), held.into()]),
            Some(TEXT_KEY) => self.called(tables.put_text, &[table.into(), word.into(), held.into()]),
            _ => self.called(tables.put, &[table.into(), word.into(), text.into(), held.into()]),
        }
    }

    fn put(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        value: Option<&'body Expression>,
        kind: Type,
        gives: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if let Some(value) = value
            && borrow::updates(place, key, value, (kind, self.keys_throw))
        {
            return self.update(place, key, value, kind);
        }
        let after: Vec<&Expression> = std::iter::once(key).chain(value).collect();
        let (object, slot) = self.place(place, &after)?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        if value.is_none()
            && kind == Type::Text
            && let Some(letter) = letters::part(key)
        {
            let letter = self.value(letter)?;
            self.kept.truncate(mark);
            let moved = self.give_slot(slot)?;
            let passed = [moved.into(), letter];
            let put = self.letter_function("sharp_set_put_letter", &passed, Some(Type::Bool));
            let new = self.called(put, &passed.map(Into::into))?;
            self.take_slot(slot, moved)?;
            if let Some(object) = object {
                self.release(object)?;
            }

            return Ok(new);
        }
        let key = self.value(key)?;
        self.keep(key);
        // The value is worked out first, so the table copies itself when the value holds it.
        let value = value.map(|value| self.value(value)).transpose()?;
        self.kept.truncate(mark);
        let held = match value {
            Some(value) => {
                // The table holds the value, and so does what reads the assignment.
                if gives {
                    self.retain(value)?;
                }
                let held = self.array(self.slot_type(), &[self.slot_type().const_zero()])?;
                self.builder.build_store(held, self.slot_type().const_zero())?;
                self.builder.build_store(held, value)?;
                held
            }
            None => self.context.ptr_type(AddressSpace::default()).const_null(),
        };
        let (word, text) = self.word(key, kind)?;
        let moved = self.give_slot(slot)?;
        let is_any = value.is_some_and(|value| value.get_type() == layouts::any(self.context).into());
        let new = self.added(moved, (word, text), (held, is_any))?;
        self.take_slot(slot, moved)?;
        let held: Vec<_> = object.into_iter().chain(value.filter(|_| gives)).collect();
        self.key_threw(kind, &held)?;
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(value.unwrap_or(new))
    }

    /// `table[key] = value` for a number worked out from what the table holds at the key. The one lookup that reads it
    /// finds where it goes too, except for a new key and for a table another holder reads.
    fn update(
        &mut self,
        table: &'body Place,
        key: &'body Expression,
        value: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, held_in) = self.place(table, &[key, value])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let looked_up = self.array(pointer.into(), &[pointer.const_null().into()])?;
        let outer = self.looked_up.replace((table, looked_up));
        let value = self.value(value);
        self.looked_up = outer;
        let value = value?;
        let slot = self.builder.build_load(pointer, looked_up, "")?.into_pointer_value();
        let (found, places) = (self.block("found"), self.block("places"));
        let (puts, after) = (self.block("puts"), self.block("after"));
        self.builder.build_conditional_branch(self.builder.build_is_not_null(slot, "")?, found, puts)?;
        self.builder.position_at_end(found);
        let held = self.builder.build_load(pointer, held_in, "")?.into_pointer_value();
        self.expect(self.held_alone(held)?, places, puts)?;
        self.builder.position_at_end(places);
        self.builder.build_store(slot, self.slot_type().const_zero())?;
        self.builder.build_store(slot, value)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(puts);
        let key = self.value(key)?;
        let held = self.array(self.slot_type(), &[self.slot_type().const_zero()])?;
        self.builder.build_store(held, value)?;
        let (word, text) = self.word(key, kind)?;
        let moved = self.give_slot(held_in)?;
        let is_any = value.get_type() == layouts::any(self.context).into();
        self.added(moved, (word, text), (held, is_any))?;
        self.take_slot(held_in, moved)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        self.kept.truncate(mark);
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(value)
    }

    /// Moves the local to the first entry at the place it holds or after it, and gives whether there is one.
    fn next_entry(&mut self, table: &'body Expression, place: Local) -> Result<IntValue<'context>, Failure> {
        const GONE: u64 = u32::MAX as u64 - 1;

        let integer = self.context.i64_type();
        let (entries, count, stride) = self.entries(table)?;
        let first = self.load(place.0)?.into_int_value();
        let before = self.current()?;
        let (looks, reads, passes, done) =
            (self.block("looks"), self.block("reads"), self.block("passes"), self.block("done"));
        self.builder.build_unconditional_branch(looks)?;
        self.builder.position_at_end(looks);
        let at = self.builder.build_phi(integer, "")?;
        let here = at.as_basic_value().into_int_value();
        let there = self.builder.build_int_compare(IntPredicate::ULT, here, count, "")?;
        self.builder.build_conditional_branch(there, reads, done)?;
        self.builder.position_at_end(reads);
        let entry = self.entry_after(entries, here, stride)?;
        let next = self.builder.build_struct_gep(layouts::entry(self.context), entry, 2, "")?;
        let half = self.context.i32_type();
        let next = self.builder.build_load(half, next, "")?.into_int_value();
        let gone = self.builder.build_int_compare(IntPredicate::EQ, next, half.const_int(GONE, false), "")?;
        self.expect_not(gone, passes, done)?;
        self.builder.position_at_end(passes);
        // The first entry says how many were removed from it on, and each other one says 0.
        let word = self.builder.build_struct_gep(layouts::entry(self.context), entry, 0, "")?;
        let removed = self.builder.build_load(integer, word, "")?.into_int_value();
        let after = self.builder.build_int_nuw_add(here, integer.const_int(1, false), "")?;
        let further = self.builder.build_int_compare(IntPredicate::UGT, removed, after, "")?;
        let after = self.builder.build_select(further, removed, after, "")?.into_int_value();
        self.builder.build_unconditional_branch(looks)?;
        at.add_incoming(&[(&first, before), (&after, passes)]);
        self.builder.position_at_end(done);
        self.builder.build_store(self.locals[place.0], here)?;

        Ok(there)
    }

    /// The key, or the value, of the entry at the place the local holds, which the table goes on holding.
    fn entry_part(
        &mut self,
        table: &'body Expression,
        place: Local,
        kind: Type,
        is_key: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (entries, _, stride) = self.entries(table)?;
        let at = self.load(place.0)?.into_int_value();
        let part = if is_key {
            self.entry_after(entries, at, stride)?
        } else {
            let from = self.builder.build_int_nuw_mul(at, stride, "")?;
            // SAFETY: the place is one the table has.
            unsafe { self.builder.build_in_bounds_gep(self.context.i8_type(), entries, &[from], "")? }
        };

        Ok(self.builder.build_load(value_type(self.context, kind), part, "")?)
    }

    /// The entry at the place, which ends where the next place starts.
    fn entry_after(
        &self,
        entries: PointerValue<'context>,
        place: IntValue<'context>,
        stride: IntValue<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        const ENTRY: u64 = 16;

        let integer = self.context.i64_type();
        let next = self.builder.build_int_nuw_add(place, integer.const_int(1, false), "")?;
        let end = self.builder.build_int_nuw_mul(next, stride, "")?;
        let from = self.builder.build_int_nuw_sub(end, integer.const_int(ENTRY, false), "")?;

        // SAFETY: the place is one the table has.
        Ok(unsafe { self.builder.build_in_bounds_gep(self.context.i8_type(), entries, &[from], "")? })
    }

    /// Where the entries of a table that a local of the loop holds are, how many places they take, and the bytes of one.
    fn entries(
        &mut self,
        table: &'body Expression,
    ) -> Result<(PointerValue<'context>, IntValue<'context>, IntValue<'context>), Failure> {
        let table = self.borrowed(table)?.into_pointer_value();
        let layout = layouts::keyed(self.context);
        let start = self.builder.build_struct_gep(layout, table, 3, "")?;
        let start = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), start, "")?;
        let count = self.builder.build_struct_gep(layout, table, 4, "")?;
        let count = self.builder.build_load(self.context.i64_type(), count, "")?;

        let stride = self.builder.build_struct_gep(layout, table, 5, "")?;
        let stride = self.builder.build_load(self.context.i64_type(), stride, "")?;

        Ok((start.into_pointer_value(), count.into_int_value(), stride.into_int_value()))
    }

    fn remove(
        &mut self,
        place: &'body Place,
        key: &'body Expression,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, slot) = self.place(place, &[key])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let key = self.value(key)?;
        self.kept.truncate(mark);
        let (word, text) = self.word(key, kind)?;
        let moved = self.give_slot(slot)?;
        let arguments = [moved.into(), word.into(), text.into()];
        let had = self.called(self.runtime.tables.remove, &arguments)?;
        self.take_slot(slot, moved)?;
        let held: Vec<_> = object.into_iter().chain([key]).collect();
        self.key_threw(kind, &held)?;
        self.release(key)?;
        if let Some(object) = object {
            self.release(object)?;
        }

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
            BasicValueEnum::StructValue(numbers) => {
                let element = Element::of_numbers(numbers.get_type().count_fields() as usize);

                (element.unwrap_or(Element::Word), self.array(value.get_type(), &[value])?.into())
            }
            BasicValueEnum::PointerValue(_) => (Element::Counted, value),
            BasicValueEnum::IntValue(number) if number.get_type().get_bit_width() == 1 => (Element::Byte, value),
            BasicValueEnum::FloatValue(number) => {
                (Element::Word, self.builder.build_bit_cast(number, self.context.i64_type(), "")?)
            }
            _ => (Element::Word, value),
        })
    }

    /// Writes the number at the index of a list in a field or in another list, which the loop around the code owns.
    fn write_alone(
        &mut self,
        list: loops::Header<'context>,
        object: Option<&'body Expression>,
        source: &'body Expression,
        value: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if let Some(Expression::Assign(local, object)) = object.map(borrow::without_site) {
            self.set(*local, object)?;
        }
        let index = self.value(source)?.into_int_value();
        let value = self.value(value)?;
        if !self.proven.is_inside(source) {
            self.within(index, list.length)?;
        }
        let (element, _) = self.element(value)?;
        // SAFETY: the index is one the list has.
        let place = unsafe { self.builder.build_in_bounds_gep(value.get_type(), list.start, &[index], "")? };
        self.store_as(place, value, Memory::of_element(element))?;

        Ok(value)
    }

    fn set_element(
        &mut self,
        place: &'body Place,
        index: &'body Expression,
        value: &'body Expression,
        gives: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        if let Some(held @ (loops::Held::Field(..) | loops::Held::Row(..))) = self.held_at(place)
            && self.alone.contains(&held)
            && let Some(header) = self.headers.iter().find(|header| header.list == held).copied()
        {
            let object = match place {
                Place::Field(object, ..) => Some(object),
                _ => None,
            };

            return self.write_alone(header, object, index, value);
        }
        let (object, slot) = self.place(place, &[index, value])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let source = index;
        let index = self.value(index)?.into_int_value();
        let value = self.value(value)?;
        self.keep(value);
        // The value may have grown the list, so the slot is read after it.
        let pointer = self.context.ptr_type(AddressSpace::default());
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let known = match place {
            Place::Local(local) => self.known(&Expression::Local(*local)),
            _ => None,
        };
        let (start, length) = match known {
            Some(header) => (header.start, header.length),
            None => self.elements_in(slot, list)?,
        };
        if !self.proven.is_inside(source) {
            self.within(index, length)?;
        }
        self.kept.truncate(mark);
        // The list holds the value, and so does what reads the assignment.
        if gives {
            self.retain(value)?;
        }
        let (element, held) = self.element(value)?;
        self.lead(list, value)?;
        // A list no other holder reads is written where it is. The runtime copies any other first.
        if matches!(place, Place::Local(local) if self.alone.contains(&loops::Held::Local(*local)))
            || self.is_own(place)
        {
            // SAFETY: the index is one the list has.
            let place = unsafe { self.builder.build_in_bounds_gep(value.get_type(), start, &[index], "")? };
            self.store_as(place, value, Memory::of_element(element))?;
            if let Some(object) = object {
                self.release(object)?;
            }
            return Ok(value);
        }
        let alone = match self.moving_in(slot) {
            Some(moving) => self.moves_alone(moving)?,
            None => self.held_alone(list)?,
        };
        let (writes, copies, after) = (self.block("writes"), self.block("copies"), self.block("after"));
        self.expect(alone, writes, copies)?;
        self.builder.position_at_end(writes);
        // SAFETY: the index is one the list has.
        let place = unsafe { self.builder.build_in_bounds_gep(value.get_type(), start, &[index], "")? };
        self.store_as(place, value, Memory::of_element(element))?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(copies);
        let moved = self.give_slot(slot)?;
        let arguments = [moved.into(), index.into(), held.into()];
        self.builder.build_call(self.runtime.sets[element as usize], &arguments, "")?;
        self.take_slot(slot, moved)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(value)
    }

    fn append(&mut self, place: &'body Place, value: &'body Expression) -> Result<(), Failure> {
        let (object, slot) = self.place(place, &[value])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        // The value is worked out first, so the list copies itself when the value holds it.
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let (element, held) = self.element(value)?;
        // A list no other holder reads that has room takes it where it is. The runtime copies or grows any other.
        let (integer, pointer) = (self.context.i64_type(), self.context.ptr_type(AddressSpace::default()));
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        self.lead(list, value)?;
        let (start, length) = self.elements_in(slot, list)?;
        if let Place::Local(local) = place
            && self.proven.has_room(*local)
        {
            return self.add_at((slot, list), (start, length), value, element);
        }
        let room = self.room_in(slot, list)?;
        // The room of a list whose first elements went is negative, and holds more than how much is left.
        let has_room = self.builder.build_int_compare(IntPredicate::SLT, length, room, "")?;
        let fits = match place {
            Place::Local(local) if self.alone.contains(&loops::Held::Local(*local)) => has_room,
            place if self.is_own(place) => has_room,
            _ if self.moving_in(slot).is_some() => has_room,
            _ => self.builder.build_and(self.held_alone(list)?, has_room, "")?,
        };
        let (writes, grows, after) = (self.block("writes"), self.block("grows"), self.block("after"));
        if self.queues {
            let negative = self.block("negative");
            self.expect(fits, writes, negative)?;
            self.builder.position_at_end(negative);
            let is_queue = self.builder.build_int_compare(IntPredicate::SLT, room, integer.const_zero(), "")?;
            let left = self.builder.build_and(room, integer.const_int((1 << layouts::BEFORE) - 1, false), "")?;
            let has_room = self.builder.build_int_compare(IntPredicate::ULT, length, left, "")?;
            let fits = self.builder.build_and(is_queue, has_room, "")?;
            let fits = self.builder.build_and(fits, self.held_alone(list)?, "")?;
            self.expect(fits, writes, grows)?;
        } else {
            self.expect(fits, writes, grows)?;
        }
        self.builder.position_at_end(writes);
        self.add_at((slot, list), (start, length), value, element)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(grows);
        let moved = self.give_slot(slot)?;
        self.builder.build_call(self.runtime.adds[element as usize], &[moved.into(), held.into()], "")?;
        self.take_slot(slot, moved)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        if let Some(object) = object {
            self.release(object)?;
        }

        Ok(())
    }

    /// How many elements the list has room for where it is.
    fn room_of(&self, list: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let room = self.builder.build_struct_gep(layouts::list(self.context), list, 4, "")?;
        let room = self.builder.build_load(self.context.i64_type(), room, "")?;
        self.tag(room, Memory::Room)?;

        Ok(room.into_int_value())
    }

    /// Adds the value to the list in the slot, which has room for it, starts there and is that long.
    fn add_at(
        &self,
        (slot, list): (PointerValue<'context>, PointerValue<'context>),
        (start, length): (PointerValue<'context>, IntValue<'context>),
        value: BasicValueEnum<'context>,
        element: Element,
    ) -> Result<(), Failure> {
        // SAFETY: the list has room for one more past its last.
        let end = unsafe { self.builder.build_gep(value.get_type(), start, &[length], "")? };
        self.tag_store(self.builder.build_store(end, value)?, Memory::of_element(element))?;
        let longer = self.builder.build_int_nuw_add(length, self.context.i64_type().const_int(1, false), "")?;

        self.set_length(slot, list, longer)
    }

    /// Tells the collector of the list, once it is about to hold the value, where the value is the first in it that can
    /// lead to other objects. A list that is copied first is looked at as well, which costs a look and nothing more.
    fn lead(&self, list: PointerValue<'context>, value: BasicValueEnum<'context>) -> Result<(), Failure> {
        let BasicValueEnum::PointerValue(value) = value else {
            return Ok(());
        };
        let integer = self.context.i64_type();
        let word = |object: PointerValue<'context>, place: u64| -> Result<_, Failure> {
            let table = self.table_of(object)?;
            // SAFETY: a table holds more words than that.
            let slot = unsafe {
                let place = integer.const_int(place, false);
                self.builder.build_in_bounds_gep(integer, table, &[place], "")?
            };
            let word = self.builder.build_load(integer, slot, "")?;
            self.tag(word, Memory::TableWord)?;

            Ok(word.into_int_value())
        };
        let leads = self.builder.build_and(word(value, 2)?, integer.const_int(2, false), "")?;
        let leads = self.builder.build_int_compare(IntPredicate::NE, leads, integer.const_zero(), "")?;
        let (looks, tells, goes_on) = (self.block("looks"), self.block("tells"), self.block("goes_on"));
        self.builder.build_conditional_branch(leads, looks, goes_on)?;
        self.builder.position_at_end(looks);
        let known = self.builder.build_int_compare(IntPredicate::NE, word(list, 1)?, integer.const_zero(), "")?;
        self.expect(known, goes_on, tells)?;
        self.builder.position_at_end(tells);
        self.call_runtime("sharp_list_lead", &[list.into()])?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// Takes the element at an index the list in the slot has out of it. The last one of a list with one holder goes with
    /// its length alone.
    fn remove_at(
        &self,
        symbol: &str,
        slot: PointerValue<'context>,
        (alone, is_last): (bool, bool),
        index: IntValue<'context>,
        kind: Type,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let integer = self.context.i64_type();
        let held = value_type(self.context, kind);
        let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();
        let moving = self.moving_in(slot);
        let (start, length) = self.elements_in(slot, list)?;
        let rest = self.builder.build_int_sub(length, integer.const_int(1, false), "")?;
        let is_last = if is_last {
            self.context.bool_type().const_all_ones()
        } else {
            self.builder.build_int_compare(IntPredicate::EQ, index, rest, "")?
        };
        let (ends, shortens) = (self.block("ends"), self.block("shortens"));
        let (calls, after) = (self.block("calls"), self.block("after"));
        let is_first = index.is_const() && index.get_zero_extended_constant() == Some(0);
        let first = if is_first && moving.is_none() {
            Some(self.remove_first((list, alone), (start, length), kind, after)?)
        } else {
            None
        };
        self.builder.build_conditional_branch(is_last, ends, calls)?;
        self.builder.position_at_end(ends);
        if alone {
            self.builder.build_unconditional_branch(shortens)?;
        } else if let Some(moving) = moving {
            self.expect(self.moves_alone(moving)?, shortens, calls)?;
        } else {
            self.expect(self.held_alone(list)?, shortens, calls)?;
        }
        self.builder.position_at_end(shortens);
        // SAFETY: the list has the element.
        let place = unsafe { self.builder.build_in_bounds_gep(held, start, &[index], "")? };
        let taken = self.builder.build_load(held, place, "")?;
        self.tag(taken, Memory::of_element(kind.element()))?;
        self.set_length(slot, list, rest)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(calls);
        let moved = self.give_slot(slot)?;
        let function = self.module.get_function(symbol).unwrap_or_else(|| {
            // The runtime writes a few numbers where it is told, as they are no one value to a caller.
            let signature = if kind.element().is_wide() {
                self.context.void_type().fn_type(&[pointer.into(), integer.into(), pointer.into()], false)
            } else {
                held.fn_type(&[pointer.into(), integer.into()], false)
            };
            self.module.add_function(symbol, signature, None)
        });
        let called = if kind.element().is_wide() {
            let taken = self.room(held)?;
            self.builder.build_call(function, &[moved.into(), index.into(), taken.into()], "")?;
            self.take_slot(slot, moved)?;

            self.builder.build_load(held, taken, "")?
        } else {
            let called = self.builder.build_call(function, &[moved.into(), index.into()], "")?;
            self.take_slot(slot, moved)?;

            called.try_as_basic_value().unwrap_basic()
        };
        let calls = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let phi = self.builder.build_phi(held, "")?;
        phi.add_incoming(&[(&taken, shortens), (&called, calls)]);
        if let Some((taken, block)) = first {
            phi.add_incoming(&[(&taken, block)]);
        }

        Ok(phi.as_basic_value())
    }

    /// Takes the first element out of a list that lost its first one before, by its start alone, and goes to `after`.
    /// Goes on where the list is another one: the runtime notes the first that goes, and moves the others back once in a
    /// while. Gives the element and the block it comes from.
    fn remove_first(
        &self,
        (list, alone): (PointerValue<'context>, bool),
        (start, length): (PointerValue<'context>, IntValue<'context>),
        kind: Type,
        after: BasicBlock<'context>,
    ) -> Result<(BasicValueEnum<'context>, BasicBlock<'context>), Failure> {
        let integer = self.context.i64_type();
        let held = value_type(self.context, kind);
        let layout = layouts::list(self.context);
        let place = self.builder.build_struct_gep(layout, list, 4, "")?;
        let room = self.builder.build_load(integer, place, "")?;
        self.tag(room, Memory::Room)?;
        let room = room.into_int_value();
        let most = integer.const_int(layouts::MOST_ROOM, false);
        let goes = self.builder.build_int_compare(IntPredicate::SLT, room, most, "")?;
        let stays = self.builder.build_int_compare(IntPredicate::UGT, length, integer.const_int(1, false), "")?;
        let goes = self.builder.build_and(goes, stays, "")?;
        let goes = if alone { goes } else { self.builder.build_and(goes, self.held_alone(list)?, "")? };
        let (moves, other) = (self.block("moves"), self.block("other"));
        self.builder.build_conditional_branch(goes, moves, other)?;
        self.builder.position_at_end(moves);
        let taken = self.builder.build_load(held, start, "")?;
        self.tag(taken, Memory::of_element(kind.element()))?;
        // SAFETY: the list has another element after its first.
        let next = unsafe { self.builder.build_in_bounds_gep(held, start, &[integer.const_int(1, false)], "")? };
        let slot = self.builder.build_struct_gep(layout, list, 2, "")?;
        self.tag_store(self.builder.build_store(slot, next)?, Memory::Start)?;
        let rest = self.builder.build_int_sub(length, integer.const_int(1, false), "")?;
        let counted = self.builder.build_struct_gep(layout, list, 3, "")?;
        self.tag_store(self.builder.build_store(counted, rest)?, Memory::Length)?;
        let left = self.builder.build_int_add(room, integer.const_int((1 << layouts::BEFORE) - 1, false), "")?;
        self.tag_store(self.builder.build_store(place, left)?, Memory::Room)?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(other);

        Ok((taken, moves))
    }

    /// Makes the slot the only holder of the list in it, which becomes a copy where it has another.
    fn hold_alone(&self, slot: PointerValue<'context>, element: Element) -> Result<(), Failure> {
        let list = self.builder.build_load(self.context.ptr_type(AddressSpace::default()), slot, "")?;
        let (copies, goes_on) = (self.block("copies"), self.block("goes_on"));
        self.expect(self.held_alone(list.into_pointer_value())?, goes_on, copies)?;
        self.builder.position_at_end(copies);
        let moved = self.give_slot(slot)?;
        self.builder.build_call(self.runtime.copies[element as usize], &[moved.into()], "")?;
        self.take_slot(slot, moved)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);

        Ok(())
    }

    /// Writes the header of a new object, which has one holder.
    fn start_object(&self, object: PointerValue<'context>, table: PointerValue<'context>) -> Result<(), Failure> {
        self.builder.build_store(object, self.context.i32_type().const_int(1, false))?;
        let slot = self.builder.build_struct_gep(layouts::header(self.context), object, 1, "")?;
        let table = layouts::keep_table(self.context, self.module, &self.builder, table)?;
        self.builder.build_store(slot, table)?;

        Ok(())
    }

    /// The table of the object.
    fn table_of(&self, object: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        let held = layouts::held_table(self.context, &self.builder, object)?;
        self.tag(held, Memory::Table)?;

        Ok(layouts::table_at(self.context, self.module, &self.builder, held)?)
    }

    /// Whether the object has one holder, whatever the collector knows of it.
    fn held_alone(&self, object: PointerValue<'context>) -> Result<IntValue<'context>, Failure> {
        let integer = self.context.i32_type();
        let holders = self.builder.build_load(integer, object, "")?;
        self.tag(holders, Memory::Holders)?;
        let others = integer.const_int(layouts::BUFFERED, false).const_not();
        let holders = self.builder.build_and(holders.into_int_value(), others, "")?;

        Ok(self.builder.build_int_compare(IntPredicate::EQ, holders, integer.const_int(1, false), "")?)
    }

    /// Goes to `often` when `holds`, as nearly every run does, and else to `rarely`.
    fn expect(
        &self,
        holds: IntValue<'context>,
        often: BasicBlock<'context>,
        rarely: BasicBlock<'context>,
    ) -> Result<(), Failure> {
        let branch = self.builder.build_conditional_branch(holds, often, rarely)?;

        self.weigh(branch, [2000, 1])
    }

    /// Goes to `rarely` when `holds`, as nearly no run does, and else to `often`.
    fn expect_not(
        &self,
        holds: IntValue<'context>,
        rarely: BasicBlock<'context>,
        often: BasicBlock<'context>,
    ) -> Result<(), Failure> {
        let branch = self.builder.build_conditional_branch(holds, rarely, often)?;

        self.weigh(branch, [1, 2000])
    }

    fn weigh(&self, branch: InstructionValue<'context>, weights: [u64; 2]) -> Result<(), Failure> {
        let weight = |weight| self.context.i32_type().const_int(weight, false).into();
        let weights = [self.context.metadata_string("branch_weights").into(), weight(weights[0]), weight(weights[1])];
        branch
            .set_metadata(self.context.metadata_node(&weights), self.context.get_kind_id("prof"))
            .map_err(|_| Failure::new("a branch takes no weights"))
    }

    /// What is known of the field in this function. Threads that share an object may each change a list in it.
    fn field_of(&self, class: ClassId, index: usize) -> settled::Known {
        if self.shared { settled::Known::default() } else { self.settled.field(self.families[class.0], index) }
    }

    /// Whether nothing but the place, which is a field, ever holds the list in it.
    fn is_own(&self, place: &Place) -> bool {
        matches!(place, Place::Field(_, class, index) if self.field_of(*class, *index).is_own)
    }

    /// Makes the field the only holder of the list it was given, where the code that writes the list rests on that.
    fn own_given(
        &self,
        slot: PointerValue<'context>,
        class: ClassId,
        index: usize,
        given: Option<&Expression>,
    ) -> Result<(), Failure> {
        match self.classes[class.0].fields[index] {
            Type::List(element)
                if self.settled.field(self.families[class.0], index).is_own && !given.is_some_and(settled::is_new) =>
            {
                self.hold_alone(slot, element)
            }
            _ => Ok(()),
        }
    }

    /// Says that a load of the field reads the same value each time, where no code but the constructor writes it.
    fn settle(&self, read: BasicValueEnum<'context>, class: ClassId, index: usize) -> Result<(), Failure> {
        // A case and the statics of a class lie in the program itself, and LLVM looks for other loads of what does in
        // every function, though it may only use those of the one it reads.
        if self.makes || !self.classes[class.0].cases.is_empty() || !self.field_of(class, index).stays {
            return Ok(());
        }
        match read.as_instruction_value() {
            Some(read) if read.get_opcode() == InstructionOpcode::Load => read
                .set_metadata(self.context.metadata_node(&[]), self.context.get_kind_id("invariant.group"))
                .map_err(|_| Failure::new("a load takes no group")),
            _ => Ok(()),
        }
    }

    /// Says what kind of memory a load reads, so LLVM knows which writes can't change it.
    fn tag(&self, read: BasicValueEnum<'context>, memory: Memory) -> Result<(), Failure> {
        match read.as_instruction_value() {
            Some(read) if read.get_opcode() == InstructionOpcode::Load => self.tag_store(read, memory),
            _ => Ok(()),
        }
    }

    /// Says between which numbers the field that was read always is.
    fn bound(&self, read: BasicValueEnum<'context>, class: ClassId, field: usize) -> Result<(), Failure> {
        let (Some(span), Some(read)) = (self.spans.field(self.families[class.0], field), read.as_instruction_value())
        else {
            return Ok(());
        };
        if self.classes[class.0].fields[field] != Type::Int || read.get_opcode() != InstructionOpcode::Load {
            return Ok(());
        }
        // The range goes round from the highest `int` to the lowest.
        let [low, past] =
            [span.low, span.high + 1].map(|end| self.context.i64_type().const_int(end as u64, true).into());
        let range = self.context.metadata_node(&[low, past]);
        read.set_metadata(range, self.context.get_kind_id("range")).map_err(|_| Failure::new("a read takes no range"))
    }

    /// Says what kind of memory a store writes.
    fn tag_store(&self, access: InstructionValue<'context>, memory: Memory) -> Result<(), Failure> {
        let zero = self.context.i64_type().const_zero().into();
        let root = self.context.metadata_node(&[self.context.metadata_string("PHP#").into()]);
        let kind =
            self.context.metadata_node(&[self.context.metadata_string(&memory.name()).into(), root.into(), zero]);
        let tag = self.context.metadata_node(&[kind.into(), kind.into(), zero]);
        access.set_metadata(tag, self.context.get_kind_id("tbaa")).map_err(|_| Failure::new("an access takes no type"))
    }

    fn join(&mut self, parts: &'body [Expression]) -> Result<BasicValueEnum<'context>, Failure> {
        let mut flat = Vec::new();
        flatten(parts, &mut flat);
        let mark = self.kept.len();
        let [words, count, ints] = self.parts(&flat, true)?;
        let owned = self.kept.split_off(mark);
        // What the source writes says of most texts of more than two words that they are.
        let least: usize = flat.iter().map(|part| least_length(part)).sum();
        let join = if least > WHOLE_WORDS { self.runtime.join_longer } else { self.runtime.join };
        let joined = self.called(join, &[words.into(), count.into(), ints.into()])?;
        for value in owned {
            self.release(value)?;
        }

        Ok(joined)
    }

    /// Works the parts of a `string` out, and gives the words the runtime reads them from, their number, and which are
    /// `int`s. The parts to release once they are read are kept. `stays` says whether the texts that parts are cut from stay
    /// as they are until then.
    fn parts(&mut self, parts: &[&'body Expression], stays: bool) -> Result<[BasicValueEnum<'context>; 3], Failure> {
        let integer = self.context.i64_type();
        let mut words = Vec::with_capacity(parts.len());
        let mut ints = 0u64;
        for (place, part) in parts.iter().enumerate() {
            if place < 64
                && let Expression::IntToText(value) = borrow::without_site(part)
            {
                ints |= 1 << place;
                words.push(self.value(value)?);
                continue;
            }
            let after = &parts[place + 1..];
            let (value, lent) = if let Some(padded) = self.padded_to_read(part)? {
                (padded, false)
            } else if stays {
                self.read_beside(part, after)?
            } else {
                self.lend_beside(part, after, false)?
            };
            if !lent {
                self.keep(value);
            }
            let word = self.builder.build_ptr_to_int(value.into_pointer_value(), integer, "")?;
            words.push(word.into());
        }
        let count = integer.const_int(words.len() as u64, false);
        let array = self.array(integer.into(), &words)?;

        Ok([array.into(), count.into(), integer.const_int(ints, false).into()])
    }

    /// Adds to the text in the local what follows it in the `string` it is set to, and says whether the value is one.
    fn append_text(&mut self, local: Local, value: &'body Expression) -> Result<bool, Failure> {
        let Expression::Join(parts) = borrow::without_site(value) else {
            return Ok(false);
        };
        let mut flat = Vec::new();
        flatten(parts, &mut flat);
        let Some((first, added)) = flat.split_first() else {
            return Ok(false);
        };
        if *borrow::without_site(first) != Expression::Local(local)
            || added.iter().any(|part| borrow::writes(part, local))
        {
            return Ok(false);
        }
        let slot = self.locals[local.0];
        if !self.append_each(slot, added, local)? {
            self.append_together(slot, added)?;
        }

        Ok(true)
    }

    /// Adds the parts at the end of the text in the slot, once each is worked out.
    fn append_together(&mut self, slot: PointerValue<'context>, parts: &[&'body Expression]) -> Result<(), Failure> {
        if let [part] = parts
            && !matches!(borrow::without_site(part), Expression::IntToText(_))
        {
            let (text, lent) = self.lend_beside(part, &[], false)?;
            self.append_text_at(slot, text)?;

            return self.let_go(text, lent);
        }
        let mark = self.kept.len();
        let [words, count, ints] = self.parts(parts, false)?;
        let owned = self.kept.split_off(mark);
        let moved = self.give_slot(slot)?;
        let append = self.runtime.append;
        self.builder.build_call(append, &[moved.into(), words.into(), count.into(), ints.into()], "")?;
        self.take_slot(slot, moved)?;
        for value in owned {
            self.release(value)?;
        }

        Ok(())
    }

    /// Adds the text at the end of the one in the slot.
    fn append_text_at(&self, slot: PointerValue<'context>, text: BasicValueEnum<'context>) -> Result<(), Failure> {
        let written = self.write_at_end(slot, "sharp_text_write", &[text])?;
        let moved = self.give_slot(slot)?;
        let append = self.letter_function("sharp_text_append_one", &[moved.into(), text], None);
        self.builder.build_call(append, &[moved.into(), text.into()], "")?;
        self.take_slot(slot, moved)?;

        self.goes_on_at(written)
    }

    /// As [`Self::append_text`], for a text that the list of a local holds, where what follows it runs no other code.
    fn append_element(
        &mut self,
        place: &'body Place,
        index: &'body Expression,
        value: &'body Expression,
    ) -> Result<bool, Failure> {
        let (Expression::Join(parts), Place::Local(list)) = (borrow::without_site(value), place) else {
            return Ok(false);
        };
        let (held, at) = match borrow::without_site(index) {
            Expression::Assign(held, at) => (Some(*held), borrow::without_site(at)),
            at => (None, at),
        };
        let mut flat = Vec::new();
        flatten(parts, &mut flat);
        let Some((first, added)) = flat.split_first() else {
            return Ok(false);
        };
        let is_same = |other: &Expression| {
            matches!(borrow::without_site(other), Expression::Local(local) if Some(*local) == held)
                || borrow::without_site(other) == at
        };
        let reads = matches!(borrow::without_site(first), Expression::Index(of, other, Type::Text)
            if *borrow::without_site(of) == Expression::Local(*list) && is_same(other));
        let stays = |part: &Expression| {
            let mut names = false;
            borrow::each(part, &mut |node| borrow::each_named(node, &mut |local| names |= local == *list));

            is_quiet_part(part) && !names
        };
        if !reads
            || added.is_empty()
            || !matches!(at, Expression::Local(_) | Expression::Int(_))
            || !added.iter().all(|part| stays(part))
            || self.lender.as_ref().is_some_and(|lender| lender.local(*list))
        {
            return Ok(false);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let memory = Memory::of_element(Element::Counted);
        let at = self.value(index)?;
        let length = match self.known(&Expression::Local(*list)) {
            Some(header) => header.length,
            None => {
                let slot = self.locals[list.0];
                let list = self.builder.build_load(pointer, slot, "")?.into_pointer_value();

                self.elements_in(slot, list)?.1
            }
        };
        if !self.proven.is_inside(index) {
            self.within(at.into_int_value(), length)?;
        }
        let (_, slot) = self.element_slot(place, at, &[])?;
        let text = self.builder.build_load(pointer, slot, "")?;
        self.tag(text, memory)?;
        let given = self.room(pointer.into())?;
        self.builder.build_store(given, text)?;
        let is_added = match added {
            [part] => self.append_one(given, part, None)?,
            _ => false,
        };
        if !is_added {
            self.append_together(given, added)?;
        }
        let longer = self.builder.build_load(pointer, given, "")?;
        self.tag_store(self.builder.build_store(slot, longer)?, memory)?;

        Ok(true)
    }

    /// As [`Self::append_text`], for a text that a field holds. The object is one that a local holds.
    fn append_field(
        &mut self,
        object: &'body Expression,
        (class, index): (ClassId, usize),
        value: &'body Expression,
    ) -> Result<bool, Failure> {
        let (Expression::Join(parts), Expression::Local(local)) =
            (borrow::without_site(value), borrow::without_site(object))
        else {
            return Ok(false);
        };
        let mut flat = Vec::new();
        flatten(parts, &mut flat);
        let Some((first, added)) = flat.split_first() else {
            return Ok(false);
        };
        let reads = matches!(borrow::without_site(first), Expression::Field(held, of, at)
            if *borrow::without_site(held) == Expression::Local(*local) && *of == class && *at == index);
        if !reads
            || added.is_empty()
            || added.iter().any(|part| borrow::writes(part, *local))
            || self.classes[class.0].late.iter().any(|unset| unset.field == index)
        {
            return Ok(false);
        }
        let pointer = self.context.ptr_type(AddressSpace::default());
        let memory = Memory::Field(self.families[class.0], index);
        let (object, lent, slot, _) = self.field(object, class, index, (added, true))?;
        let mark = self.kept.len();
        if !lent {
            self.keep(object);
        }
        // The text is held while the parts are worked out, so what a call in them adds to the field goes to a copy.
        let text = self.builder.build_load(pointer, slot, "")?;
        self.tag(text, memory)?;
        let quiet = added.iter().all(|part| is_quiet_part(part));
        if !quiet {
            self.retain(text)?;
            self.keep(text);
        }
        let given = self.room(pointer.into())?;
        self.builder.build_store(given, text)?;
        if quiet
            && let [part] = added
            && self.append_one(given, part, None)?
        {
            self.kept.truncate(mark);
            let longer = self.builder.build_load(pointer, given, "")?;
            self.tag_store(self.builder.build_store(slot, longer)?, memory)?;
            self.flag_write(object.into_pointer_value(), class, index)?;
            self.let_go(object, lent)?;

            return Ok(true);
        }
        let from = self.kept.len();
        let [words, count, ints] = self.parts(added, false)?;
        let owned = self.kept.split_off(from);
        self.kept.truncate(mark);
        let changed = if quiet {
            None
        } else {
            let now = self.builder.build_load(pointer, slot, "")?;
            self.tag(now, memory)?;
            let (one, two) = (now.into_pointer_value(), text.into_pointer_value());
            let same = self.builder.build_int_compare(IntPredicate::EQ, one, two, "")?;
            let none = pointer.const_null();
            // The field is again the one holder, unless a call gave it another text.
            let again = self.builder.build_select(same, two, none, "")?;
            self.release(again)?;

            Some(self.builder.build_select(same, none, one, "")?)
        };
        let append = self.runtime.append;
        self.builder.build_call(append, &[given.into(), words.into(), count.into(), ints.into()], "")?;
        let longer = self.builder.build_load(pointer, given, "")?;
        self.tag_store(self.builder.build_store(slot, longer)?, memory)?;
        for value in owned.into_iter().chain(changed) {
            self.release(value)?;
        }
        self.flag_write(object.into_pointer_value(), class, index)?;
        self.let_go(object, lent)?;

        Ok(true)
    }

    /// Whether the operator never overflows, in the loop being written or anywhere.
    fn is_exact(&self, operator: &Expression) -> bool {
        self.proven.is_exact(operator) || self.spans.is_exact(operator)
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
        // One object is equal to itself, as the text of a character mostly is.
        let (asks, after) = (self.block("asks"), self.block("after"));
        let before = self.current()?;
        let (left, right) = (lhs.into_pointer_value(), rhs.into_pointer_value());
        let one = self.builder.build_int_compare(IntPredicate::EQ, left, right, "")?;
        self.builder.build_conditional_branch(one, after, asks)?;
        // Null is no text, and two of other lengths, as most that differ are, need none of their bytes read.
        self.builder.position_at_end(asks);
        let (first, both, compares) = (self.block("first"), self.block("both"), self.block("compares"));
        let missing = self.builder.build_is_null(left, "")?;
        self.builder.build_conditional_branch(missing, after, first)?;
        self.builder.position_at_end(first);
        let missing = self.builder.build_is_null(right, "")?;
        self.builder.build_conditional_branch(missing, after, both)?;
        self.builder.position_at_end(both);
        let ([_, one], [_, two]) = (self.held_text(left)?, self.held_text(right)?);
        let alike = self.builder.build_int_compare(IntPredicate::EQ, one.into_int_value(), two.into_int_value(), "")?;
        self.builder.build_conditional_branch(alike, compares, after)?;
        self.builder.position_at_end(compares);
        let asked = self.called(self.runtime.text_equals, &[lhs.into(), rhs.into()])?;
        let asked_end = self.current()?;
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let equal = self.builder.build_phi(self.context.bool_type(), "")?;
        let (yes, no) = (self.context.bool_type().const_all_ones(), self.context.bool_type().const_zero());
        equal.add_incoming(&[(&yes, before), (&no, asks), (&no, first), (&no, both), (&asked, asked_end)]);
        let equal = equal.as_basic_value().into_int_value();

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
        let (file, line) = self.site.map_or(("", 0), |site| (site.file.as_str(), site.line));
        let number = |value| self.context.i64_type().const_int(value, false).into();
        let text = |text: &[u8]| {
            let [pointer, length] = self.text(text);

            self.context.const_struct(&[pointer.into_pointer_value().into(), length.into_int_value().into()], false)
        };
        let fields = [number(tag), text(name).into(), text(file.as_bytes()).into(), number(u64::from(line))];
        let site = self.context.const_struct(&fields, false);
        let site = trace::private(self.module, site.get_type().into(), &site).as_pointer_value();

        Ok(self.called(self.exception.make, &[message.into(), site.into()])?.into_pointer_value())
    }

    /// Writes the function that makes each exception a program throws, from its message and what
    /// [`Self::exception_of`] says of it. It stands on its own, so a check that throws adds next to nothing to the
    /// code around it.
    fn write_exception_maker(self) -> Result<(), Failure> {
        self.builder.position_at_end(self.block("entry"));
        let missing = || Failure::new("the function that makes an exception takes a message and a site");
        let message = self.function.get_nth_param(0).ok_or_else(missing)?;
        let said = self.function.get_nth_param(1).ok_or_else(missing)?.into_pointer_value();
        let layout = *self.exception;
        let size = layout.object.size_of().ok_or(Failure::new("an exception has no size"))?;
        let object = self.memory(size)?;
        self.start_object(object, layout.table)?;
        if self.declared.iter().any(|class| class.numbered) {
            self.number(layout.object, object)?;
        }
        let (integer, text) = (self.context.i64_type().into(), layouts::text(self.context).into());
        let shape = self.context.struct_type(&[integer, text, text, integer], false);
        let fields = [ExceptionLayout::KIND, ExceptionLayout::NAME, ExceptionLayout::FILE, ExceptionLayout::LINE];
        for (from, to) in (0..).zip(fields) {
            let slot = self.builder.build_struct_gep(shape, said, from, "")?;
            let kind = shape.get_field_type_at_index(from).ok_or_else(missing)?;
            let held = self.builder.build_load(kind, slot, "")?;
            let slot = self.builder.build_struct_gep(layout.object, object, to, "")?;
            self.builder.build_store(slot, held)?;
        }
        self.builder.build_store(self.message_slot(object)?, message)?;
        self.builder.build_return(Some(&object))?;

        Ok(())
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
        self.memory_of(self.runtime.allocate_zeroed, size)
    }

    /// Memory of the size, as the function gives it.
    fn memory_of(
        &self,
        allocate: FunctionValue<'context>,
        size: IntValue<'context>,
    ) -> Result<PointerValue<'context>, Failure> {
        let memory = self
            .builder
            .build_call(allocate, &[size.into()], "")?
            .try_as_basic_value()
            .unwrap_basic()
            .into_pointer_value();
        let (fails, goes_on) = (self.block("fails"), self.block("goes_on"));
        let given = self.builder.build_is_not_null(memory, "")?;
        self.expect(given, goes_on, fails)?;
        self.builder.position_at_end(fails);
        self.builder.build_call(self.runtime.out_of_memory, &[], "")?;
        self.builder.build_unreachable()?;
        self.builder.position_at_end(goes_on);

        Ok(memory)
    }

    /// The pointer and length of `text`, as a constant of the object.
    fn text(&self, text: &[u8]) -> [BasicMetadataValueEnum<'context>; 2] {
        constant_text(self.context, self.module, text)
    }

    /// Adds each part to the response, a value or a text of the source.
    fn respond(&self, parts: &[(Option<BasicValueEnum<'context>>, Option<&Vec<u8>>)]) -> Result<(), Failure> {
        let (write, write_int) = web::response_writers(self.context, self.module);
        for (value, text) in parts {
            match value {
                Some(BasicValueEnum::PointerValue(object)) => {
                    let [bytes, length] = self.held_text(*object)?;
                    self.builder.build_call(write, &[bytes, length], "")?;
                    self.release((*object).into())?;
                }
                Some(value) => {
                    self.builder.build_call(write_int, &[(*value).into()], "")?;
                }
                None => {}
            }
            if let Some(text) = text {
                let arguments = self.text(text);
                self.builder.build_call(write, &arguments, "")?;
            }
        }

        Ok(())
    }

    /// Writes the parts and a newline to standard output, which sharp/runtime takes as two words each: where a text's
    /// bytes are and how many, or an `int` and -1.
    fn write_line(&self, parts: &[(Option<BasicValueEnum<'context>>, Option<&Vec<u8>>)]) -> Result<(), Failure> {
        let integer = self.context.i64_type();
        let mut words: Vec<BasicValueEnum<'context>> = Vec::new();
        for (value, text) in parts {
            let [start, length] = match (value, text) {
                (Some(BasicValueEnum::PointerValue(object)), _) => self.held_text(*object)?,
                (Some(value), _) => {
                    words.extend([*value, integer.const_all_ones().into()]);
                    continue;
                }
                (None, Some(text)) => self.text(text),
                (None, None) => continue,
            };
            let start = self.builder.build_ptr_to_int(start.into_pointer_value(), integer, "")?;
            words.extend::<[BasicValueEnum<'context>; 2]>([start.into(), length.into_int_value().into()]);
        }
        let count = integer.const_int(words.len() as u64 / 2, false);
        let words = self.array(integer.into(), &words)?;
        self.builder.build_call(self.runtime.write_line, &[words.into(), count.into()], "")?;
        for (value, _) in parts {
            if let Some(BasicValueEnum::PointerValue(object)) = value {
                self.release((*object).into())?;
            }
        }

        Ok(())
    }

    /// Throws the exception `of` names when `fails` holds.
    fn throw_if(&self, fails: IntValue<'context>, of: (Exception, &str)) -> Result<(), Failure> {
        let (throws, goes_on) = (self.block("throws"), self.block("goes_on"));
        self.expect_not(fails, throws, goes_on)?;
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

    /// Gives the local the value.
    fn set(&mut self, local: Local, value: &'body Expression) -> Result<(), Failure> {
        if self.lender.as_ref().is_some_and(|lender| lender.local(local)) {
            let value = self.lent_to(local, value)?;
            self.builder.build_store(self.locals[local.0], value)?;
            return Ok(());
        }
        if self.append_text(local, value)? {
            return Ok(());
        }
        let value = if self.parts.contains(&local) { self.part_to_read(value)? } else { self.value(value)? };

        self.store(self.locals[local.0], value)
    }

    /// Lets go of what the local holds, where the function counts it.
    fn end(&self, local: Local) -> Result<(), Failure> {
        let slot = self.locals[local.0];
        if !self.objects.iter().any(|(held, _)| *held == slot) {
            return Ok(());
        }
        let held = self.builder.build_load(self.kinds[local.0], slot, "")?;
        self.builder.build_store(slot, self.kinds[local.0].const_zero())?;

        self.release(held)
    }

    /// Works the expression out for what it does, with no holder of the value it gives.
    fn evaluate(&mut self, expression: &'body Expression) -> Result<(), Failure> {
        match expression {
            Expression::Assign(local, value) => self.set(*local, value),
            Expression::SetField(object, class, index, value) => {
                if self.append_field(object, (*class, *index), value)? {
                    return Ok(());
                }
                self.set_field(object, (*class, *index), value, false).map(drop)
            }
            Expression::SetElement(place, index, value) => {
                if self.append_element(place, index, value)? {
                    return Ok(());
                }

                self.set_element(place, index, value, false).map(drop)
            }
            Expression::Put(place, key, value, kind) => self.put(place, key, value.as_deref(), *kind, false).map(drop),
            Expression::Then(first, second) => {
                self.evaluate(first)?;
                self.evaluate(second)
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let done = self.evaluate(expression);
                self.site = outer;
                done
            }
            _ => match self.expression(expression)? {
                Some(value) => self.release(value),
                None => Ok(()),
            },
        }
    }

    /// Sets the field, and gives the value. The caller holds it too where `gives` says that it reads it.
    fn set_field(
        &mut self,
        object: &'body Expression,
        (class, index): (ClassId, usize),
        value: &'body Expression,
        gives: bool,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let (object, lent, slot, _) = self.field(object, class, index, (&[value], true))?;
        let mark = self.kept.len();
        if !lent {
            self.keep(object);
        }
        let source = value;
        let value = self.value(source)?;
        self.kept.truncate(mark);
        if gives {
            self.retain(value)?;
        }
        let memory = Memory::Field(self.families[class.0], index);
        match self.counting.replace {
            // A call may give the object that the field holds, as `node.left = Tree.with(node.left, key)` does.
            Some(replace)
                if self.classes[class.0].fields[index] == Type::Object
                    && matches!(borrow::without_site(source), Expression::Call(..)) =>
            {
                let held = self.builder.build_load(value.get_type(), slot, "")?;
                self.tag(held, memory)?;
                self.tag_store(self.builder.build_store(slot, value)?, memory)?;
                self.builder.build_call(replace, &[held.into(), value.into()], "")?;
            }
            _ => self.store_as(slot, value, memory)?,
        }
        self.own_given(slot, class, index, Some(source))?;
        self.flag_write(object.into_pointer_value(), class, index)?;
        self.let_go(object, lent)?;

        Ok(value)
    }

    /// The value a `return` gives. A local that holds it gives its own holder up, as nothing reads it again.
    fn moved(&mut self, expression: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let attempts = self.scopes.iter().any(|scope| matches!(scope, Scope::Try { .. }));
        match expression {
            Expression::At(site, value) => {
                let outer = self.site.replace(site);
                let value = self.moved(value);
                self.site = outer;
                value
            }
            Expression::Local(local)
                if !attempts
                    && self.coroutine.is_none()
                    && self.objects.iter().any(|(held, _)| *held == self.locals[local.0]) =>
            {
                let value = self.load(local.0)?;
                self.builder.build_store(self.locals[local.0], value.get_type().const_zero())?;

                Ok(value)
            }
            _ => self.value(expression),
        }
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
                let (array, lent) = self.lend_beside(array, &[], false)?;
                let length = self.called(self.runtime.arrays.count, &[array.into()])?;
                self.let_go(array, lent)?;
                length
            }
            Expression::Within(index, list) => {
                let index = self.value(index)?.into_int_value();
                if let Some(header) = self.known(list) {
                    self.within(index, header.length)?;
                } else {
                    let (list, lent) = self.lend_beside(list, &[], false)?;
                    let (_, length) = self.elements(list.into_pointer_value())?;
                    self.let_go(list, lent)?;
                    self.within(index, length)?;
                }
                index.into()
            }
            Expression::Numbers(kind, values) => {
                let mut numbers = value_type(self.context, Type::Numbers(*kind)).into_struct_type().get_undef();
                for (at, value) in values.iter().enumerate() {
                    let value = self.value(value)?;
                    let at = u32::try_from(at).map_err(|_| Failure::new("too many numbers in one value"))?;
                    numbers = self.builder.build_insert_value(numbers, value, at, "")?.into_struct_value();
                }
                numbers.into()
            }
            Expression::Number(numbers, at) => {
                let numbers = self.value(numbers)?.into_struct_value();
                let at = u32::try_from(*at).map_err(|_| Failure::new("too many numbers in one value"))?;
                self.builder.build_extract_value(numbers, at, "")?
            }
            Expression::TextLength(text) => {
                let (text, lent) = self.lend_beside(text, &[], false)?;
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
            Expression::List(element, values) => self.list(*element, values)?,
            Expression::Fixed(element, values) => self.fixed(*element, values)?,
            Expression::ListJoin(element, left, right) => self.list_join(*element, left, right)?,
            Expression::Index(list, index, kind) => self.index(list, index, *kind)?,
            Expression::Held(..) => {
                let value = self.borrowed(expression)?;
                self.retain(value)?;
                value
            }
            Expression::SetElement(place, index, value) => self.set_element(place, index, value, true)?,
            Expression::Find(list, index, kind) => self.find(list, index, *kind)?,
            Expression::Table { key, values, entries } => self.table(*key, *values, entries)?,
            Expression::Lookup(table, key, kind, value) => self.lookup(table, key, *kind, *value, false)?,
            Expression::Has(table, key, kind) => self.has(table, key, *kind)?,
            Expression::Put(place, key, value, kind) => self.put(place, key, value.as_deref(), *kind, true)?,
            Expression::Remove(place, key, kind) => self.remove(place, key, *kind)?,
            Expression::Size(table) => {
                let (table, lent) = self.lend_beside(table, &[], false)?;
                let length = self.size(table.into_pointer_value())?;
                self.let_go(table, lent)?;
                length.into()
            }
            Expression::NextEntry(table, place) => self.next_entry(table, *place)?.into(),
            Expression::EntryKey(table, place, kind) => {
                let key = self.entry_part(table, *place, *kind, true)?;
                self.retain(key)?;
                key
            }
            Expression::EntryValue(table, place, kind) => {
                let value = self.entry_part(table, *place, *kind, false)?;
                self.retain(value)?;
                value
            }
            Expression::Keys(table, kind) => {
                let (table, lent) = self.lend_beside(table, &[], false)?;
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
                let (table, lent) = self.lend_beside(table, &[], false)?;
                let size = self.context.i64_type().const_int(if *kind == Type::Bool { 1 } else { 8 }, false);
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
            Expression::TypedJson(text, plan, read) => self.typed_json(text, plan, *read)?.into(),
            Expression::Parsed(shape, value, read, problems) => self.parsed(shape, value, *read, *problems)?.into(),
            Expression::IsKind(kind, value) => self.is_kind(*kind, value)?.into(),
            Expression::IsOf(classes, value) => self.is_of(classes, value)?.into(),
            Expression::ThrownIs(tags, exception) => self.thrown_is(tags, exception)?.into(),
            Expression::Unboxed(kind, value) => self.unboxed(*kind, value)?,
            Expression::IsNull(value) => {
                let (value, lent) = self.lend_beside(value, &[], false)?;
                self.missing(value, lent)?.into()
            }
            Expression::Count(list) if let Some(header) = self.known(list) => header.length.into(),
            Expression::Count(list) => {
                let (list, lent) = self.lend_beside(list, &[], false)?;
                let (_, length) = self.elements(list.into_pointer_value())?;
                self.let_go(list, lent)?;
                length.into()
            }
            Expression::IntToText(value) => {
                let value = self.value(value)?;
                self.called(self.runtime.int_to_text, &[value.into()])?
            }
            // What keeps the text takes a copy of one that lies in the function's room.
            Expression::Local(local) if self.parts.contains(local) => {
                let text = self.load(local.0)?;
                let kept = self.letter_function("sharp_text_kept", &[text], Some(Type::Text));

                self.called(kept, &[text.into()])?
            }
            Expression::Local(local) => {
                let value = self.load(local.0)?;
                self.retain(value)?;
                value
            }
            Expression::Assign(local, value) => {
                if self.lender.as_ref().is_some_and(|lender| lender.local(*local)) {
                    let value = self.lent_to(*local, value)?;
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
                self.evaluate(first)?;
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
            Expression::Statics(class) => self.statics(*class)?.into(),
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
            Expression::Initialize(object, class, values)
                if matches!(object.as_ref(), Expression::Allocate(_)) && !self.classes[class.0].numbered =>
            {
                self.made_of(*class, values)?.into()
            }
            Expression::Initialize(object, class, values) => {
                let object = self.value(object)?;
                let mark = self.kept.len();
                self.keep(object);
                for (index, given) in values {
                    let value = self.value(given)?;
                    let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                    self.store(slot, value)?;
                    self.own_given(slot, *class, *index, Some(given))?;
                    self.flag_write(object.into_pointer_value(), *class, *index)?;
                }
                self.kept.truncate(mark);
                object
            }
            Expression::Field(object, class, index) => {
                let (object, lent, slot, kind) = self.field(object, *class, *index, (&[], false))?;
                let value = self.builder.build_load(kind, slot, "")?;
                self.tag(value, Memory::Field(self.families[class.0], *index))?;
                self.bound(value, *class, *index)?;
                self.settle(value, *class, *index)?;
                self.written(object, lent, value, *class, *index)?;
                self.retain(value)?;
                self.let_go(object, lent)?;
                value
            }
            Expression::IsWritten(object, class, index) => {
                let (object, lent, slot, kind) = self.field(object, *class, *index, (&[], false))?;
                let value = self.builder.build_load(kind, slot, "")?;
                let written = match value {
                    BasicValueEnum::PointerValue(pointer) => self.builder.build_is_not_null(pointer, "")?,
                    _ => self.written_flag(object, *class, *index)?,
                };
                self.let_go(object, lent)?;
                written.into()
            }
            Expression::ClassOf(object) => {
                let pointer = self.context.ptr_type(AddressSpace::default());
                let object = self.value(object)?;
                let table = self.table_of(object.into_pointer_value())?;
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
                self.set_field(object, (*class, *index), value, true)?
            }
            Expression::Unary(unary, operand) => {
                let operand = self.value(operand)?;
                match unary {
                    Unary::NegateInt if self.spans.is_exact(expression) => {
                        self.builder.build_int_nsw_neg(operand.into_int_value(), "")?.into()
                    }
                    Unary::NegateInt => {
                        let zero = integer.const_zero();
                        self.checked("llvm.ssub.with.overflow", zero, operand.into_int_value())?.into()
                    }
                    Unary::NegateFloat => self.builder.build_float_neg(operand.into_float_value(), "")?.into(),
                    Unary::Not | Unary::BitwiseNot => self.builder.build_not(operand.into_int_value(), "")?.into(),
                    Unary::SquareRoot => self.intrinsic("llvm.sqrt", &[operand.into()])?,
                }
            }
            Expression::Binary(operator, kind, lhs, rhs) => {
                if !self.is_exact(expression)
                    && let Some(value) = self.linear(expression)?
                {
                    return Ok(Some(value));
                }
                let (lhs, left_lent) = if *kind == Type::Text {
                    self.read_beside(lhs, &[rhs])?
                } else {
                    self.lend_beside(lhs, &[rhs], false)?
                };
                let mark = self.kept.len();
                if !left_lent {
                    self.keep(lhs);
                }
                let (rhs, right_lent) =
                    if *kind == Type::Text { self.read_beside(rhs, &[])? } else { self.lend_beside(rhs, &[], false)? };
                self.kept.truncate(mark);
                let compared = match kind {
                    Type::Object => Some(self.same(*operator, lhs, rhs)?),
                    Type::Text => Some(self.equals(*operator, lhs, rhs)?),
                    _ => None,
                };
                if let Some(compared) = compared {
                    self.let_go(lhs, left_lent)?;
                    self.let_go(rhs, right_lent)?;
                    return Ok(Some(compared));
                }
                match kind {
                    Type::Float => self.float(*operator, lhs.into_float_value(), rhs.into_float_value())?,
                    Type::Object
                    | Type::Text
                    | Type::List(_)
                    | Type::Table { .. }
                    | Type::Function(_)
                    | Type::Tuple(_)
                    | Type::Async
                    | Type::Array
                    | Type::Numbers(_)
                    | Type::Mixed => {
                        return Err(Failure::new("an operator on collections, functions, an `Async` or an `Any`"));
                    }
                    Type::MaybeInt | Type::MaybeFloat | Type::MaybeBool => self.both(*operator, lhs, rhs)?,
                    Type::Int if self.is_exact(expression) || near_count(expression).is_some() => {
                        let (lhs, rhs) = (lhs.into_int_value(), rhs.into_int_value());
                        match operator {
                            Binary::Add => self.builder.build_int_nsw_add(lhs, rhs, "")?,
                            Binary::Subtract => self.builder.build_int_nsw_sub(lhs, rhs, "")?,
                            _ => self.builder.build_int_nsw_mul(lhs, rhs, "")?,
                        }
                        .into()
                    }
                    Type::Int if let Some(is_half) = self.spans.natural(expression) => {
                        let (integer, half) = (self.context.i64_type(), self.context.i32_type());
                        let [mut lhs, mut rhs] = [lhs, rhs].map(BasicValueEnum::into_int_value);
                        // A number of 32 bits is divided in fewer steps.
                        if is_half {
                            lhs = self.builder.build_int_truncate(lhs, half, "")?;
                            rhs = self.builder.build_int_truncate(rhs, half, "")?;
                        }
                        let result = match operator {
                            Binary::Divide => self.builder.build_int_unsigned_div(lhs, rhs, "")?,
                            _ => self.builder.build_int_unsigned_rem(lhs, rhs, "")?,
                        };

                        self.builder.build_int_z_extend_or_bit_cast(result, integer, "")?.into()
                    }
                    // As the check of an index asks, so that one of the two goes.
                    Type::Int if self.spans.is_unsigned(expression) => {
                        let predicate = match operator {
                            Binary::Less => IntPredicate::ULT,
                            Binary::LessOrEqual => IntPredicate::ULE,
                            Binary::Greater => IntPredicate::UGT,
                            _ => IntPredicate::UGE,
                        };

                        self.builder
                            .build_int_compare(predicate, lhs.into_int_value(), rhs.into_int_value(), "")?
                            .into()
                    }
                    Type::Int | Type::Bool => self.integer(*operator, lhs.into_int_value(), rhs.into_int_value())?,
                }
            }
            Expression::And(lhs, rhs) => self.either(lhs, rhs, true)?,
            Expression::Or(lhs, rhs) => self.either(lhs, rhs, false)?,
            Expression::Conditional(condition, then, otherwise) => {
                if let Some(value) = self.listed(condition, then, otherwise)? {
                    return Ok(Some(value));
                }
                if let Some(value) = self.chosen(condition, then, otherwise)? {
                    return Ok(Some(value));
                }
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
            Expression::Call(id, arguments) => {
                let mark = self.kept.len();
                let is_quiet = self.lender.as_ref().is_some_and(|lender| lender.is_quiet(*id));
                let given = self.passed(arguments, !is_quiet)?;
                let passed: Vec<BasicMetadataValueEnum<'context>> = given.iter().copied().map(Into::into).collect();
                let function = match self.again {
                    Some((own, next)) if own == id.0 => next,
                    _ => self.program_function(id.0),
                };
                let call = self.builder.build_call(function, &passed, "")?;
                for value in self.kept.split_off(mark) {
                    let source =
                        given.iter().zip(arguments).find_map(|(one, source)| (*one == value).then_some(source));
                    self.release_read(value, source)?;
                }
                return self.result(call.try_as_basic_value().basic());
            }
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
            Expression::Runtime(symbol, _, arguments) if numbers::is_in_place(symbol) => {
                self.in_place(symbol, arguments)?
            }
            Expression::Runtime(symbol @ ("sharp_call_value" | "sharp_new_of"), _, arguments) => {
                self.value_called(symbol, arguments)?
            }
            Expression::Runtime(symbol @ ("sharp_library_row" | "sharp_library_row_from"), _, arguments) => {
                self.row_called(symbol, arguments)?
            }
            Expression::Runtime("sharp_new_built_in" | "sharp_new", _, arguments) => self.made_by_name(arguments)?,
            Expression::Runtime("sharp_call_static", _, arguments) => self.called_static(arguments)?,
            Expression::Runtime(symbol @ (letters::BYTE | letters::FIRST_POINT), _, arguments) => {
                let text = arguments.first().ok_or(Failure::new("no text has a first byte"))?;

                self.first_byte(text, *symbol == letters::BYTE)?
            }
            Expression::Runtime(symbol @ ("sharp_str_starts_with" | "sharp_str_ends_with"), _, arguments)
                if let [text, part] = arguments.as_slice()
                    && let Some(bytes) = measured::few_bytes(part) =>
            {
                let is_start = *symbol == "sharp_str_starts_with";

                self.holds_bytes(text, bytes, is_start)?.into()
            }
            Expression::Runtime(letters::AT, _, arguments) => {
                let [text, at] = arguments.as_slice() else {
                    return Err(Failure::new("a character at a place takes a text and the place"));
                };
                self.letter_at(text, at)?
            }
            Expression::Runtime(letters::OF_SHORT, _, arguments) => {
                let text = arguments.first().ok_or(Failure::new("no text has a number"))?;

                self.letter_of(text)?
            }
            Expression::Runtime(letters::ORDER, _, arguments) => {
                let letter = arguments.first().ok_or(Failure::new("no character has an order"))?;

                self.letter_order(letter)?
            }
            Expression::Runtime(letters::POINT, _, arguments) => {
                let [letter] = arguments.as_slice() else {
                    return Err(Failure::new("the code point of other than one character"));
                };
                self.letter_point(letter)?
            }
            Expression::Runtime(ahead::AHEAD, _, arguments) => {
                self.ask_ahead(arguments)?;
                return Ok(None);
            }
            Expression::Runtime(measured::LENGTH, _, arguments) if measured::is_plain(arguments) => {
                let [text, encoding] = arguments.as_slice() else {
                    return Err(Failure::new("the length of other than one text"));
                };
                self.length_of(text, encoding)?
            }
            Expression::Runtime(symbol, returns, arguments) => {
                // A read of a property runs none of the program's code until it warns, so it reads a local where it is:
                // the local stays the one holder, and the cycle collector hears of no holder lost.
                let lent = matches!(*symbol, "sharp_property" | "sharp_property_isset") && arguments.iter().all(steady);
                let mark = self.kept.len();
                let mut read = Vec::with_capacity(arguments.len());
                let mut held = Vec::with_capacity(arguments.len());
                for (place, argument) in arguments.iter().enumerate() {
                    let value = match argument {
                        Expression::Local(local) if lent => self.load(local.0)?,
                        argument => {
                            let after: Vec<&Expression> = arguments[place + 1..].iter().collect();
                            let (value, lent) = if READS_BYTES.contains(symbol) {
                                self.read_beside(argument, &after)?
                            } else {
                                self.lend_beside(argument, &after, true)?
                            };
                            if !lent {
                                self.keep(value);
                                held.push(value);
                            }
                            value
                        }
                    };
                    read.push(value);
                }
                self.kept.truncate(mark);
                let arguments = read;
                // An `Any` is two words, which the runtime reads where they are.
                let mut given = Vec::with_capacity(arguments.len());
                for &argument in &arguments {
                    given.push(if is_mixed(argument) || is_numbers(argument) {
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
                    let function = self.module.add_function(symbol, signature, None);
                    self.describe_number(symbol, function);

                    function
                });
                if symbol.starts_with("sharp_decimal_") {
                    let answer = self.of_numbers(symbol, &arguments, |writer| {
                        let mut passed: Vec<BasicMetadataValueEnum<'context>> = Vec::with_capacity(arguments.len());
                        for &argument in &arguments {
                            passed.push(if is_mixed(argument) {
                                writer.array(argument.get_type(), &[argument])?.into()
                            } else {
                                argument.into()
                            });
                        }
                        let call = writer.builder.build_call(function, &passed, "")?;

                        call.try_as_basic_value().basic().ok_or(Failure::new("a number's function gives nothing"))
                    })?;
                    for argument in held {
                        self.release(argument)?;
                    }
                    return Ok(Some(answer));
                }
                let passed: Vec<BasicMetadataValueEnum<'context>> = given.iter().copied().map(Into::into).collect();
                let call = self.builder.build_call(function, &passed, "")?;
                for argument in held {
                    self.release(argument)?;
                }
                // These throw, and their result has no place for what they threw: `exit` throws a request's end.
                if matches!(
                    *symbol,
                    "sharp_property_set"
                        | "sharp_property_write"
                        | "sharp_property_remove"
                        | "sharp_unpack"
                        | "sharp_constant"
                        | "sharp_define"
                        | "sharp_exit"
                        | "sharp_json_decode_as"
                        | "sharp_spread"
                        | "sharp_call_spread"
                        | "sharp_method_target"
                        | "sharp_debug_backtrace"
                        | "sharp_arguments_at"
                        | "sharp_debug_print_backtrace"
                        | "sharp_load_class"
                        | "sharp_clone_object"
                        | "sharp_extract"
                        | "sharp_generator"
                        | "sharp_suspend"
                        | "sharp_suspend_pair"
                        | "sharp_suspend_from"
                        | "sharp_object_equals"
                ) || symbol.starts_with("sharp_offset_")
                {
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
            Expression::Mutate("sharp_text_next_byte", place, arguments, _) => {
                let [text] = arguments.as_slice() else {
                    return Err(Failure::new("a walk over other than one text"));
                };
                self.next_byte(place, text)?
            }
            Expression::Mutate(symbol, place, arguments, _)
                if [letters::NEXT, letters::NEXT_POINT].contains(symbol) =>
            {
                let [text] = arguments.as_slice() else {
                    return Err(Failure::new("a walk over other than one text"));
                };
                self.next_letter(symbol, place, text)?
            }
            Expression::Mutate(symbol, place, given, returns) => {
                let arguments = given;
                let (object, slot, arguments) = match place.as_ref() {
                    // What the method takes is worked out before the slot, which a change of the outer `List` moves.
                    Place::Element(outer, index) => {
                        let index = self.value(index)?;
                        let mark = self.kept.len();
                        let arguments = self.lent_values(arguments)?;
                        let (object, slot) = self.element_slot(outer, index, &[])?;
                        self.kept.truncate(mark);
                        (object, slot, arguments)
                    }
                    _ => {
                        let after: Vec<&Expression> = arguments.iter().collect();
                        let (object, slot) = self.place(place, &after)?;
                        let mark = self.kept.len();
                        if let Some(object) = object {
                            self.keep(object);
                        }
                        let arguments = self.lent_values(arguments)?;
                        self.kept.truncate(mark);
                        (object, slot, arguments)
                    }
                };
                if let (Some(returns), [(index, _)]) = (returns, arguments.as_slice())
                    && symbol.starts_with("sharp_list_remove_at_")
                    && returns.element() != Element::Mixed
                {
                    let removed = {
                        let alone = self.is_own(place)
                            || matches!(place.as_ref(), Place::Local(local)
                                if self.alone.contains(&loops::Held::Local(*local)));
                        let is_last = given
                            .first()
                            .and_then(near_count)
                            .is_some_and(|(list, more)| more == -1 && borrow::reads(list, place));

                        self.remove_at(symbol, slot, (alone, is_last), index.into_int_value(), *returns)?
                    };
                    if let Some(object) = object {
                        self.release(object)?;
                    }
                    return Ok(Some(removed));
                }
                let moved = self.give_slot(slot)?;
                let mut passed: Vec<BasicValueEnum<'context>> = vec![moved.into()];
                for (value, _) in &arguments {
                    let is_apart = is_numbers(*value);
                    passed.push(if is_apart { self.array(value.get_type(), &[*value])?.into() } else { *value });
                }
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
                self.take_slot(slot, moved)?;
                // The function keeps what it takes by holding it once more.
                for (argument, lent) in arguments {
                    self.let_go(argument, lent)?;
                }
                if let Some(object) = object {
                    self.release(object)?;
                }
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

    /// The value of each expression as [`Self::lend`] gives it, where a throw in a later one lets go of the others.
    fn lent_values(
        &mut self,
        expressions: &'body [Expression],
    ) -> Result<Vec<(BasicValueEnum<'context>, bool)>, Failure> {
        let mut values = Vec::with_capacity(expressions.len());
        for expression in expressions {
            let (value, lent) = self.lend(expression)?;
            if !lent {
                self.keep(value);
            }
            values.push((value, lent));
        }

        Ok(values)
    }

    /// The value of the expression, and whether another holder keeps it: then it is not counted, and no code releases
    /// it.
    fn lend(&mut self, expression: &'body Expression) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        self.lend_beside(expression, &[], true)
    }

    /// The value of an expression for a local that is lent what it holds.
    fn lent_to(&mut self, local: Local, value: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        if self.lender.as_ref().is_some_and(|lender| lender.flows(local)) {
            return self.borrowed(value);
        }

        Ok(self.lend(value)?.0)
    }

    /// As [`Self::lend`], for an operator that works out the operands `after` this one before it reads it. `calls` says
    /// whether the operator runs code of the program's.
    fn lend_beside(
        &mut self,
        expression: &'body Expression,
        after: &[&Expression],
        calls: bool,
    ) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        if self.lender.as_ref().is_some_and(|lender| lender.lends_beside(expression, after, calls)) {
            Ok((self.borrowed(expression)?, true))
        } else {
            Ok((self.value(expression)?, false))
        }
    }

    /// The value of an expression another holder keeps, which this counts nowhere.
    fn borrowed(&mut self, expression: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        Ok(match expression {
            Expression::Local(local) => self.load(local.0)?,
            Expression::Assign(local, value) => {
                self.set(*local, value)?;
                self.load(local.0)?
            }
            Expression::Case(class, index) => self.case(*class, *index)?.into(),
            Expression::Field(object, class, index) => {
                let object = self.borrowed(object)?;
                let kind = value_type(self.context, self.classes[class.0].fields[*index]);
                let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                let value = self.builder.build_load(kind, slot, "")?;
                self.tag(value, Memory::Field(self.families[class.0], *index))?;
                self.bound(value, *class, *index)?;
                self.settle(value, *class, *index)?;
                self.written(object, true, value, *class, *index)?;
                value
            }
            Expression::Index(list, index, kind) => {
                if let Some(header) = self.known(list) {
                    let at = self.value(index)?.into_int_value();
                    self.element_in((header.start, header.length), at, index, *kind)?
                } else {
                    let list = self.borrowed(list)?;
                    self.element_at(list, true, index, *kind)?
                }
            }
            Expression::Held(_, address, kind) => {
                let address = self.value(address)?.into_int_value();
                let held =
                    self.builder.build_int_to_ptr(address, self.context.ptr_type(AddressSpace::default()), "")?;
                if !matches!(kind, Type::Numbers(_)) {
                    return Ok(held.into());
                }
                // The numbers stand in the list itself.
                let value = self.builder.build_load(value_type(self.context, *kind), held, "")?;
                self.tag(value, Memory::of_element(kind.element()))?;
                value
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let value = self.borrowed(expression);
                self.site = outer;
                return value;
            }
            Expression::Then(first, second) => {
                self.evaluate(first)?;
                return self.borrowed(second);
            }
            Expression::Conditional(condition, then, otherwise) => {
                if let Some(value) = self.listed(condition, then, otherwise)? {
                    return Ok(value);
                }
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                let mut held = Vec::with_capacity(2);
                for (block, expression) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    let value = self.borrowed(expression)?;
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
            Expression::EntryKey(table, place, kind) => self.entry_part(table, *place, *kind, true)?,
            Expression::EntryValue(table, place, kind) => self.entry_part(table, *place, *kind, false)?,
            Expression::Lookup(table, key, kind, value) => self.lookup(table, key, *kind, *value, true)?,
            // What is stored just now is held where it stands.
            Expression::SetField(object, class, index, value) => {
                self.set_field(object, (*class, *index), value, false)?
            }
            Expression::Put(place, key, value, kind) => self.put(place, key, value.as_deref(), *kind, false)?,
            // A text the source writes, the statics of a class and null have no count to take.
            _ => self.value(expression)?,
        })
    }

    /// Releases a value that [`Self::lend`] gave, unless another holder keeps it.
    fn let_go(&self, value: BasicValueEnum<'context>, lent: bool) -> Result<(), Failure> {
        if lent { Ok(()) } else { self.release(value) }
    }

    /// The values a call passes, which the function borrows. The caller holds each until the call returns. `calls` says
    /// whether the function may run other code or let an object go.
    fn passed(
        &mut self,
        expressions: &'body [Expression],
        calls: bool,
    ) -> Result<Vec<BasicValueEnum<'context>>, Failure> {
        expressions
            .iter()
            .enumerate()
            .map(|(place, expression)| {
                let after: Vec<&Expression> = expressions[place + 1..].iter().collect();
                let (value, lent) = self.lend_beside(expression, &after, calls)?;
                if !lent {
                    self.keep(value);
                }
                Ok(value)
            })
            .collect()
    }

    /// The field that the expression reads an object from, where the function holds the one with the field to its end.
    fn slot_read(&self, source: &Expression) -> Result<Option<PointerValue<'context>>, Failure> {
        let Expression::Field(object, class, index) = borrow::without_site(source) else {
            return Ok(None);
        };
        let Expression::Local(object) = borrow::without_site(object) else {
            return Ok(None);
        };
        let is_held = self.coroutine.is_none()
            && object.0 < self.function.count_params() as usize
            && self.lender.as_ref().is_some_and(|lender| lender.is_fixed(*object));
        if !is_held || self.classes[class.0].fields[*index] != Type::Object {
            return Ok(None);
        }
        let object = self.load(object.0)?.into_pointer_value();

        self.slot(object, *class, *index).map(Some)
    }

    /// Releases a value that was read from `source`. Most fields still hold what was read from them, so the collector need
    /// not look at it.
    fn release_read(&self, value: BasicValueEnum<'context>, source: Option<&Expression>) -> Result<(), Failure> {
        if let (Some(replace), Some(source)) = (self.counting.replace, source)
            && let Some(slot) = self.slot_read(source)?
        {
            let now = self.builder.build_load(value.get_type(), slot, "")?;
            self.builder.build_call(replace, &[value.into(), now.into()], "")?;

            return Ok(());
        }

        self.release(value)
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

    /// As [`Self::store`], in memory of the kind.
    fn store_as(
        &self,
        slot: PointerValue<'context>,
        value: BasicValueEnum<'context>,
        memory: Memory,
    ) -> Result<(), Failure> {
        let held = if value.is_pointer_value() || is_mixed(value) {
            let held = self.builder.build_load(value.get_type(), slot, "")?;
            self.tag(held, memory)?;
            Some(held)
        } else {
            None
        };
        self.tag_store(self.builder.build_store(slot, value)?, memory)?;
        if let Some(held) = held {
            self.release(held)?;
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
        if self.ends {
            return Ok(());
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
            let read = self.reads.iter().find_map(|(read, source)| (read == local).then_some(*source));
            self.release_read(held, read)?;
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

    /// The slot a runtime function changes in place of `slot`. A local whose own slot no function is given stays in a
    /// register, so what it holds is moved to one of the call's own.
    fn give_slot(&self, slot: PointerValue<'context>) -> Result<PointerValue<'context>, Failure> {
        if let Some(growing) = self.growing_in(slot) {
            self.grew(growing)?;
        }
        if let Some(moving) = self.moving_in(slot) {
            self.has_moved(moving)?;
        }
        let Some(local) = self.locals.iter().position(|local| *local == slot).filter(|_| self.coroutine.is_none())
        else {
            return Ok(slot);
        };
        let given = self.room(self.kinds[local])?;
        self.builder.build_store(given, self.load(local)?)?;

        Ok(given)
    }

    /// Moves what the function left in the slot [`Self::give_slot`] gave back.
    fn take_slot(&self, slot: PointerValue<'context>, given: PointerValue<'context>) -> Result<(), Failure> {
        if let Some(local) = self.locals.iter().position(|local| *local == slot).filter(|_| given != slot) {
            let held = self.builder.build_load(self.kinds[local], given, "")?;
            self.builder.build_store(slot, held)?;
        }
        if let Some(growing) = self.growing_in(slot) {
            self.grows_again(growing)?;
        }
        if let Some(moving) = self.moving_in(slot) {
            self.moved_again(moving)?;
        }

        Ok(())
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
        let (object, slot) = self.place(place, &[key, value])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let key = self.value(key)?;
        self.keep(key);
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let [word, tag] = self.words(key)?;
        let [value_word, value_tag] = self.words(value)?;
        let moved = self.give_slot(slot)?;
        let arguments = [moved.into(), word.into(), tag.into(), value_word.into(), value_tag.into()];
        self.builder.build_call(self.runtime.arrays.set, &arguments, "")?;
        self.take_slot(slot, moved)?;
        self.release(key)?;

        self.released(object)
    }

    fn array_push(&mut self, place: &'body Place, value: &'body Expression) -> Result<(), Failure> {
        let (object, slot) = self.place(place, &[value])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let value = self.value(value)?;
        self.kept.truncate(mark);
        let [word, tag] = self.words(value)?;
        let moved = self.give_slot(slot)?;
        self.builder.build_call(self.runtime.arrays.push, &[moved.into(), word.into(), tag.into()], "")?;
        self.take_slot(slot, moved)?;

        self.released(object)
    }

    fn array_increment(&mut self, place: &'body Place, key: &'body Expression) -> Result<(), Failure> {
        let (object, slot) = self.place(place, &[key])?;
        let mark = self.kept.len();
        if let Some(object) = object {
            self.keep(object);
        }
        let key = self.value(key)?;
        self.kept.truncate(mark);
        let [word, tag] = self.words(key)?;
        let moved = self.give_slot(slot)?;
        self.builder.build_call(self.runtime.arrays.increment, &[moved.into(), word.into(), tag.into()], "")?;
        self.take_slot(slot, moved)?;
        self.release(key)?;

        self.released(object)
    }

    fn released(&self, object: Option<BasicValueEnum<'context>>) -> Result<(), Failure> {
        object.map_or(Ok(()), |object| self.release(object))
    }

    /// A value of the type as one of any type, which takes its holder.
    fn boxed(&mut self, kind: Type, value: &'body Expression) -> Result<BasicValueEnum<'context>, Failure> {
        let integer = self.context.i64_type();
        let mut value = self.value(value)?;
        let mut kind = kind;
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
        let layout = &self.classes[class.0];
        let size = layout.object.size_of().ok_or(Failure::new("a class has no size"))?;
        let (table, header) = (layout.table, layout.object);
        let object = self.memory_of(self.runtime.allocate, size)?;
        // Each on its own, so LLVM leaves out those the constructor writes.
        for (index, kind) in header.get_field_types().into_iter().enumerate().skip(2) {
            let index = u32::try_from(index).map_err(|_| Failure::new("a class has too many fields"))?;
            let slot = self.builder.build_struct_gep(header, object, index, "")?;
            self.builder.build_store(slot, kind.const_zero())?;
        }
        self.start_object(object, table)?;
        if self.classes[class.0].numbered {
            self.number(header, object)?;
        }

        Ok(object)
    }

    /// The object that holds the class's statics: the program's one, or in a web program the running request's own.
    fn statics(&self, class: ClassId) -> Result<PointerValue<'context>, Failure> {
        let layout = &self.classes[class.0];
        let held = layout.cases.first().copied().ok_or(Failure::new("a class with no statics"))?;
        if !layout.per_request {
            return Ok(held);
        }
        let size = layout.object.size_of().ok_or(Failure::new("a class has no size"))?;
        let call = self.builder.build_call(self.runtime.statics, &[held.into(), size.into()], "")?;

        Ok(call.try_as_basic_value().unwrap_basic().into_pointer_value())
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
        if let Some(made) = self.made_here(class, constructor, arguments)? {
            return Ok(made);
        }
        let object = self.allocate(class)?;
        if self.declared[class.0].exception.is_some() {
            self.describe(object, Exception::tag_of(class), &self.declared[class.0].name)?;
        }
        let mark = self.kept.len();
        self.keep(object.into());
        let arguments = self.passed(arguments, true)?;
        let mut values: Vec<BasicMetadataValueEnum<'context>> = vec![object.into()];
        values.extend(arguments.into_iter().map(BasicMetadataValueEnum::from));
        let call = self.builder.build_call(self.program_function(constructor), &values, "")?;
        // The caller's own count of the object stays kept while the constructor runs.
        self.returned(mark + 1)?;
        self.result(call.try_as_basic_value().basic())?;
        self.kept.truncate(mark);

        Ok(object.into())
    }

    /// The method in the slot of the object's table.
    fn method(&self, object: PointerValue<'context>, slot: usize) -> Result<PointerValue<'context>, Failure> {
        let pointer = self.context.ptr_type(AddressSpace::default());
        let table = self.table_of(object)?;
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
        // No code changes a table.
        if let Some(read) = method.as_instruction() {
            read.set_metadata(self.context.metadata_node(&[]), self.context.get_kind_id("invariant.load"))
                .map_err(|_| Failure::new("a load takes no mark"))?;
        }

        Ok(method)
    }

    fn invoke(
        &mut self,
        slot: usize,
        returns: Option<Type>,
        arguments: &'body [Expression],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let mark = self.kept.len();
        let values = self.passed(arguments, true)?;
        let object = values.first().ok_or(Failure::new("a call of an interface method takes no object"))?;
        let method = match arguments.first().and_then(|object| self.target(object, slot)) {
            Some(method) => method,
            None => self.method(object.into_pointer_value(), slot)?,
        };
        let parameters: Vec<BasicMetadataTypeEnum<'context>> =
            values.iter().map(|value| value.get_type().into()).collect();
        let signature = signature(self.context, returns, &parameters);
        let values: Vec<BasicMetadataValueEnum<'context>> = values.iter().map(|value| (*value).into()).collect();
        // LLVM puts a function it knows in the code that calls it, so the few the slot can run are each called as such.
        let runs = self.runs.get(slot).filter(|_| !self.shared);
        let known: Vec<FunctionValue<'context>> = runs
            .into_iter()
            .flatten()
            .map(|id| self.functions[*id])
            .filter(|function| function.get_type() == signature)
            .take(FEW + 1)
            .collect();
        let given = if known.is_empty() || known.len() > FEW {
            self.builder.build_indirect_call(signature, method, &values, "")?.try_as_basic_value().basic()
        } else {
            self.invoke_known(signature, method, &values, &known)?
        };
        self.returned(mark)?;

        self.result(given)
    }

    /// A call of `method`, which is mostly one of the `known` ones.
    fn invoke_known(
        &self,
        signature: FunctionType<'context>,
        method: PointerValue<'context>,
        values: &[BasicMetadataValueEnum<'context>],
        known: &[FunctionValue<'context>],
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let after = self.block("invoked");
        let mut given = Vec::with_capacity(known.len() + 1);
        for function in known {
            let (runs, other) = (self.block("runs"), self.block("other"));
            let at = function.as_global_value().as_pointer_value();
            let is_it = self.builder.build_int_compare(IntPredicate::EQ, method, at, "")?;
            self.builder.build_conditional_branch(is_it, runs, other)?;
            self.builder.position_at_end(runs);
            given.push((self.builder.build_call(*function, values, "")?.try_as_basic_value().basic(), runs));
            self.builder.build_unconditional_branch(after)?;
            self.builder.position_at_end(other);
        }
        let other = self.builder.get_insert_block().ok_or(Failure::new("a call stands in no block"))?;
        let call = self.builder.build_indirect_call(signature, method, values, "")?;
        given.push((call.try_as_basic_value().basic(), other));
        self.builder.build_unconditional_branch(after)?;
        self.builder.position_at_end(after);
        let Some(kind) = signature.get_return_type() else {
            return Ok(None);
        };
        let phi = self.builder.build_phi(kind, "")?;
        for (value, from) in &given {
            if let Some(value) = value {
                phi.add_incoming(&[(value, *from)]);
            }
        }

        Ok(Some(phi.as_basic_value()))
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
        match self.wide[id] {
            _ if self.shared => self.copies.function(FunctionId(id)),
            Some(second) if self.is_wide => second,
            _ => self.functions[id],
        }
    }

    /// The object, the slot of its field, and the field's type, for an operator that works out the operands `after` it
    /// before it uses them.
    fn field(
        &mut self,
        object: &'body Expression,
        class: ClassId,
        index: usize,
        (after, calls): (&[&Expression], bool),
    ) -> Result<(BasicValueEnum<'context>, bool, PointerValue<'context>, BasicTypeEnum<'context>), Failure> {
        let (object, lent) = self.lend_beside(object, after, calls)?;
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
            (None, _) => {
                let flag = self.written_flag(object, class, index)?;
                self.builder.build_not(flag, "")?
            }
        };
        self.throw_unset(unset, object, lent, *exception, message)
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
        self.expect_not(unset, throws, goes_on)?;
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

    /// The result of an overflow intrinsic such as `llvm.sadd.with.overflow`, and whether it overflowed.
    fn overflowing(
        &self,
        intrinsic: &str,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<(IntValue<'context>, IntValue<'context>), Failure> {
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

        Ok((value, overflowed))
    }

    /// As [`Self::overflowing`], which throws where it overflowed.
    fn checked(
        &self,
        intrinsic: &str,
        lhs: IntValue<'context>,
        rhs: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let (value, overflowed) = self.overflowing(intrinsic, lhs, rhs)?;
        let overflowed = match self.in_case {
            Some(case) => self.only_where(case.holds, overflowed)?,
            None => overflowed,
        };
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
