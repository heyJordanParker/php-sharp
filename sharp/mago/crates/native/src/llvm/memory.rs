//! What each read and write of memory is of, which tells LLVM that a write of one kind leaves every other as it was.
//!
//! LLVM keeps a list's length in a register over a loop that writes its elements, since no element is a length. The
//! runtime's own code says nothing of what it reads and writes, so LLVM takes it to touch anything.

use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::basic_block::BasicBlock;
use inkwell::context::AsContextRef;
use inkwell::context::Context;
use inkwell::llvm_sys::core::LLVMCreateConstantRangeAttribute;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::CallSiteValue;
use inkwell::values::FunctionValue;
use inkwell::values::InstructionOpcode;
use inkwell::values::InstructionValue;
use inkwell::values::IntValue;
use inkwell::values::MetadataValue;

use super::Failure;
use super::borrow::is_plain;
use crate::mir::Program;
use crate::mir::Type;
use crate::presence::Presence;
use crate::range::Range;
use crate::ranges::Ranges;
use crate::ranges::Sure;

/// What a place in memory holds.
#[derive(Debug, Clone, Copy)]
pub(super) enum Memory<'context> {
    /// How many hold an object.
    Holders,
    /// Where a list's elements start.
    Start,
    /// How many elements a list has.
    Length,
    /// How many elements a list has room for.
    Capacity,
    /// An element of a list, by its type.
    Element(BasicTypeEnum<'context>),
    /// How many bytes a text has, with what is known of them.
    Word,
    /// Where the bytes of a text start that does not end in them.
    Bytes,
    /// A byte of a text.
    Byte,
    /// How many threads have something to throw that a `finally` threw as its body was let go.
    Pending,
    /// An object that a list or a field holds.
    Held,
    /// A field of an object, by its place and its type.
    Field(usize, BasicTypeEnum<'context>),
}

/// A list has fewer elements than this, as no process holds more bytes.
pub(super) const LONGEST: u64 = 1 << 47;

/// Says that the `int` a load gives is from 0 on and below `end`.
pub(super) fn below<'context>(
    context: &'context Context,
    load: InstructionValue<'context>,
    end: u64,
) -> Result<(), Failure> {
    let integer = context.i64_type();
    let range = context.metadata_node(&[integer.const_zero().into(), integer.const_int(end, false).into()]);

    load.set_metadata(range, context.get_kind_id("range")).map_err(|_| Failure::new("a load takes no metadata"))
}

/// Says that the `int` a load gives is one of the numbers.
pub(super) fn among<'context>(
    context: &'context Context,
    value: BasicValueEnum<'context>,
    range: Range,
) -> Result<(), Failure> {
    let load = value.as_instruction_value().filter(|load| load.get_opcode() == InstructionOpcode::Load);
    let (Some(load), BasicTypeEnum::IntType(kind)) = (load, value.get_type()) else {
        return Ok(());
    };
    if kind.get_bit_width() == 1 || !range.is_known() {
        return Ok(());
    }
    let end = |end: i64| kind.const_int(end.cast_unsigned(), true).into();
    let ends = [end(range.least), end(range.most.wrapping_add(1))];
    // Every number of the type says nothing.
    if ends[0] == ends[1] {
        return Ok(());
    }

    load.set_metadata(context.metadata_node(&ends), context.get_kind_id("range"))
        .map_err(|_| Failure::new("a load takes no metadata"))
}

/// Says that the object a load gives is there.
pub(super) fn present<'context>(context: &'context Context, value: BasicValueEnum<'context>) -> Result<(), Failure> {
    let load = value.as_instruction_value().filter(|load| load.get_opcode() == InstructionOpcode::Load);
    let Some(load) = load.filter(|_| value.is_pointer_value()) else {
        return Ok(());
    };

    load.set_metadata(context.metadata_node(&[]), context.get_kind_id("nonnull"))
        .map_err(|_| Failure::new("a load takes no metadata"))
}

/// Says how large the number is that the division divides, which `divisions.cpp` reads.
pub(super) fn divided<'context>(
    context: &'context Context,
    result: IntValue<'context>,
    sure: Sure,
) -> Result<BasicValueEnum<'context>, Failure> {
    if let Some(division) = result.as_instruction_value().filter(|_| sure.most < i64::MAX) {
        let most = context.i64_type().const_int(sure.most.cast_unsigned(), false);
        division
            .set_metadata(context.metadata_node(&[most.into()]), context.get_kind_id("sharp.most"))
            .map_err(|_| Failure::new("a division takes no metadata"))?;
    }

    Ok(result.into())
}

/// Says of each parameter of the program's functions that is an `int` which numbers it can be, and of each that is an
/// object whether it is always there.
pub(super) fn take<'context>(
    context: &'context Context,
    program: &Program,
    functions: &[FunctionValue<'context>],
    (ranges, presence): (&Ranges, &Presence),
) {
    let kind = Attribute::get_named_enum_kind_id("range");
    let there = context.create_enum_attribute(Attribute::get_named_enum_kind_id("nonnull"), 0);
    for (id, (function, value)) in program.functions.iter().zip(functions).enumerate() {
        if value.count_params() as usize != function.parameters {
            continue;
        }
        for (index, parameter) in (0u32..).zip(&function.locals[..function.parameters]) {
            if value.get_nth_param(index).is_some_and(|given| given.is_pointer_value())
                && presence.parameter(id, index as usize)
            {
                value.add_attribute(AttributeLoc::Param(index), there);
            }
            let range = ranges.parameter(id, index as usize);
            if *parameter != Type::Int || !range.is_known() {
                continue;
            }
            let ends = [range.least, range.most.wrapping_add(1)].map(i64::cast_unsigned);
            let context = context.as_ctx_ref();
            // SAFETY: the context is live, and each end is one word, as a number of 64 bits is.
            let made =
                unsafe { LLVMCreateConstantRangeAttribute(context, kind, 64, &raw const ends[0], &raw const ends[1]) };
            // SAFETY: LLVM just made the attribute, which lives as long as the context.
            let attribute = unsafe { Attribute::new(made) };
            value.add_attribute(AttributeLoc::Param(index), attribute);
        }
    }
}

impl<'context> Memory<'context> {
    fn name(self) -> Option<String> {
        Some(match self {
            Self::Holders => "holders".to_owned(),
            Self::Start => "start".to_owned(),
            Self::Length => "length".to_owned(),
            Self::Capacity => "capacity".to_owned(),
            Self::Word => "word".to_owned(),
            Self::Bytes => "bytes".to_owned(),
            Self::Byte => "byte".to_owned(),
            Self::Pending => "pending".to_owned(),
            Self::Held => "object".to_owned(),
            Self::Element(kind) => format!("element {}", kind_of(kind)?),
            Self::Field(index, kind) => format!("field {index} {}", kind_of(kind)?),
        })
    }

    /// Says that `access`, a load or a store, is of this.
    pub(super) fn tag(self, context: &'context Context, access: InstructionValue<'context>) -> Result<(), Failure> {
        let integer = context.i64_type();
        let Some(name) = self.name() else {
            return Ok(());
        };
        let set = |kind: &str, parts: &[BasicMetadataValueEnum<'context>]| {
            access
                .set_metadata(context.metadata_node(parts), context.get_kind_id(kind))
                .map_err(|_| Failure::new("an access takes no metadata"))
        };
        let root = context.metadata_node(&[context.metadata_string("sharp").into()]);
        let start = integer.const_zero();
        let part =
            |name: &str, whole| context.metadata_node(&[context.metadata_string(name).into(), whole, start.into()]);
        let is_held = matches!(self, Self::Element(kind) | Self::Field(_, kind) if kind.is_pointer_type());
        let whole = if is_held { part("object", root.into()) } else { root };
        let of = part(&name, whole.into());
        set("tbaa", &[of.into(), of.into(), start.into()])?;
        // Only the program's own code writes these, but for the counts of the holders.
        if access.get_opcode() == InstructionOpcode::Load && !matches!(self, Self::Holders | Self::Pending) {
            set("alias.scope", &[own_scope(context).into()])?;
        }
        if matches!(self, Self::Holders) && access.get_type().is_int_type() {
            let most = integer.const_int(i64::MAX.cast_unsigned(), false);
            set("range", &[integer.const_zero().into(), most.into()])?;
        }
        if matches!(self, Self::Length) && access.get_type().is_int_type() {
            set("range", &[start.into(), integer.const_int(LONGEST, false).into()])?;
        }

        Ok(())
    }

    /// Says that `value`, just read from memory, is of this.
    pub(super) fn read<V>(self, context: &'context Context, value: V) -> Result<V, Failure>
    where
        V: BasicValue<'context>,
    {
        if let Some(load) = value.as_instruction_value() {
            self.tag(context, load)?;
        }

        Ok(value)
    }
}

/// What LLVM calls the memory that the program's own code writes, and no function of the runtime that leaves it alone.
pub(super) fn own_scope(context: &Context) -> MetadataValue<'_> {
    let domain = context.metadata_node(&[context.metadata_string("sharp").into()]);

    context.metadata_node(&[context.metadata_string("own").into(), domain.into()])
}

/// Says of each call of a function of the runtime that leaves the lists and the fields of the program as they are that it
/// does, so what the program read of them before the call is still so after it. Where the program has no `__destruct`,
/// what lets go of an object is such a call too.
pub(super) fn leave_alone<'context>(
    context: &'context Context,
    module: &Module<'context>,
    destructs: bool,
) -> Result<(), Failure> {
    let own = context.metadata_node(&[own_scope(context).into()]);
    let kind = context.get_kind_id("noalias");
    for function in module.get_functions() {
        let releases = !destructs && function.get_name().to_bytes().starts_with(b"release");
        for instruction in function.get_basic_block_iter().flat_map(BasicBlock::get_instructions) {
            if instruction.get_opcode() != InstructionOpcode::Call {
                continue;
            }
            let called = CallSiteValue::try_from(instruction).ok().and_then(CallSiteValue::get_called_fn_value);
            let leaves = called.map_or(releases, |called| called.get_name().to_str().is_ok_and(leaves_alone));
            if leaves {
                instruction.set_metadata(own, kind).map_err(|_| Failure::new("a call takes no metadata"))?;
            }
        }
    }

    Ok(())
}

/// Whether the runtime's function only reads what it is given, or makes a value of its own.
fn leaves_alone(symbol: &str) -> bool {
    const LEAVE: [&str; 5] =
        ["sharp_list_own_", "sharp_list_index_of_", "sharp_packed_find", "sharp_table_find", "sharp_packed_hash_"];
    const CHANGE: [&str; 3] = ["sharp_list_", "sharp_text_splice", "sharp_text_set_offset"];
    let is_one = |starts: &[&str]| starts.iter().any(|start| symbol.starts_with(start));

    is_one(&LEAVE) || is_plain(symbol) && !is_one(&CHANGE)
}

/// The type of a value in one register. Every other one is read and written in parts, which stay without a tag.
fn kind_of(kind: BasicTypeEnum<'_>) -> Option<String> {
    match kind {
        BasicTypeEnum::IntType(kind) => Some(format!("i{}", kind.get_bit_width())),
        BasicTypeEnum::FloatType(_) => Some("float".to_owned()),
        BasicTypeEnum::PointerType(_) => Some("object".to_owned()),
        _ => None,
    }
}
