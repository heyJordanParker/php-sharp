//! What each read and write of memory is of, which tells LLVM that a write of one kind leaves every other as it was.
//!
//! LLVM keeps a list's length in a register over a loop that writes its elements, since no element is a length. The
//! runtime's own code says nothing of what it reads and writes, so LLVM takes it to touch anything.

use inkwell::context::Context;
use inkwell::types::BasicTypeEnum;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use inkwell::values::InstructionValue;

use super::Failure;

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
    /// A field of an object, by its place and its type.
    Field(usize, BasicTypeEnum<'context>),
}

/// A list has fewer elements than this, as no process holds more bytes.
pub(super) const LONGEST: u64 = 1 << 47;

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
        let of = context.metadata_node(&[context.metadata_string(&name).into(), root.into(), start.into()]);
        set("tbaa", &[of.into(), of.into(), start.into()])?;
        // An object that is read has a holder.
        if matches!(self, Self::Holders) && access.get_type().is_int_type() {
            let most = integer.const_int(i64::MAX.cast_unsigned(), false);
            set("range", &[integer.const_int(super::lists::HOLDER, false).into(), most.into()])?;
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

/// The type of a value in one register. Every other one is read and written in parts, which stay without a tag.
fn kind_of(kind: BasicTypeEnum<'_>) -> Option<String> {
    match kind {
        BasicTypeEnum::IntType(kind) => Some(format!("i{}", kind.get_bit_width())),
        BasicTypeEnum::FloatType(_) => Some("float".to_owned()),
        BasicTypeEnum::PointerType(_) => Some("object".to_owned()),
        _ => None,
    }
}
