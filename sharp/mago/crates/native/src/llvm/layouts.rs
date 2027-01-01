//! The objects compiled code and sharp/runtime both write or read, as compiled code lays them out. A test compares each
//! with the runtime's own struct.

use inkwell::AddressSpace;
use inkwell::builder::Builder;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::types::StructType;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValueEnum;
use inkwell::values::GlobalValue;
use inkwell::values::PointerValue;

/// The size of one object as LLVM lays it out on the machine the executable runs on, and the offset of each field.
pub struct Measured {
    pub name: &'static str,
    pub offsets: Vec<u64>,
    pub size: u64,
}

/// Each object, named as sharp/runtime's `layout` names it.
///
/// # Errors
///
/// Returns LLVM's message when it has no machine for this target.
pub fn measured() -> Result<Vec<Measured>, String> {
    let context = Context::create();
    let (_, machine) = super::machine()?;
    let target = machine.get_target_data();
    let exception = context.struct_type(&exception(&context), false);
    let objects: [(&'static str, BasicTypeEnum<'_>); 12] = [
        ("header", header(&context).into()),
        ("table", table(&context).into()),
        ("handles", handles(&context).into()),
        ("string", string(&context).into()),
        ("string with room", grown_string(&context).into()),
        ("List", list(&context).into()),
        ("Map and Set", keyed(&context).into()),
        ("Map's entry", entry(&context).into()),
        ("Map value's slot", slot(&context)),
        ("Any", any(&context).into()),
        ("exception's text", text(&context).into()),
        ("exception", exception.into()),
    ];
    let measure = |(name, built): (&'static str, BasicTypeEnum<'_>)| {
        let offsets = match built {
            BasicTypeEnum::StructType(built) => {
                (0..built.count_fields()).filter_map(|field| target.offset_of_element(&built, field)).collect()
            }
            _ => Vec::new(),
        };

        Measured { name, offsets, size: target.get_abi_size(&built) }
    };

    Ok(objects.into_iter().map(measure).collect())
}

/// The count and table every object starts with, each half a word.
pub(super) fn header(context: &Context) -> StructType<'_> {
    context.struct_type(&start(context), false)
}

fn start(context: &Context) -> [BasicTypeEnum<'_>; 2] {
    let table = if STAYS { context.ptr_type(low()).into() } else { context.i32_type().into() };

    [context.i32_type().into(), table]
}

/// The bit of the count of an object that is never freed, and the count the compiler gives one, as far as can be from
/// where the bit would go.
pub(super) const LASTING: u64 = 1 << 28;
pub(super) const LASTS: u64 = LASTING | (LASTING >> 1);

/// The holders of a text in the room of a function, as sharp/runtime's `IN_ROOM` has them.
pub(super) const IN_ROOM: u64 = LASTING | (LASTING >> 2) | (LASTING >> 4) | (LASTING >> 5);

/// The bit of the count that says the collector holds the object as a root.
pub(super) const BUFFERED: u64 = 1 << 29;

/// The bits of what a `string` keeps beside its hash that say each of its bytes is ASCII, which no other `string` has.
pub(super) const ASCII: u64 = 0b11 << 55;

/// Whether the executable stays where the linker puts it, as one that links musl whole does. The low half of an address
/// then says where a table is, and LLVM sees through it to the table. Elsewhere a header holds how far the table is
/// from the start of the executable.
const STAYS: bool = cfg!(target_os = "linux");

/// LLVM's address space of the pointers that are the low half of an address.
fn low() -> AddressSpace {
    AddressSpace::from(271u16)
}

/// The name of the metadata that lists each object of the module with its table, where [`STAYS`] does not hold.
const UNPLACED: &str = "sharp.unplaced";

/// Where the executable starts, as sharp/runtime asks it.
fn executable<'context>(context: &'context Context, module: &Module<'context>) -> PointerValue<'context> {
    const START: &str = "\u{1}__mh_execute_header";

    module.get_global(START).unwrap_or_else(|| module.add_global(context.i8_type(), None, START)).as_pointer_value()
}

/// What the header of an object holds for its table.
pub(super) fn keep_table<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
    table: PointerValue<'context>,
) -> Result<BasicValueEnum<'context>, BuilderError> {
    if STAYS {
        return Ok(builder.build_address_space_cast(table, context.ptr_type(low()), "")?.into());
    }
    let start = builder.build_ptr_to_int(executable(context, module), context.i64_type(), "")?;
    let table = builder.build_ptr_to_int(table, context.i64_type(), "")?;
    let place = builder.build_int_sub(table, start, "")?;

    Ok(builder.build_int_truncate(place, context.i32_type(), "")?.into())
}

/// The half of a header that says the object's table.
pub(super) fn held_table<'context>(
    context: &'context Context,
    builder: &Builder<'context>,
    object: PointerValue<'context>,
) -> Result<BasicValueEnum<'context>, BuilderError> {
    let header = header(context);
    let slot = builder.build_struct_gep(header, object, 1, "")?;

    builder.build_load(start(context)[1], slot, "")
}

/// The table that half says.
pub(super) fn table_at<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
    held: BasicValueEnum<'context>,
) -> Result<PointerValue<'context>, BuilderError> {
    match held {
        BasicValueEnum::PointerValue(low) => {
            builder.build_address_space_cast(low, context.ptr_type(AddressSpace::default()), "")
        }
        place => {
            let place = builder.build_int_z_extend(place.into_int_value(), context.i64_type(), "")?;
            // LLVM takes what is reached from a symbol to lie in it, so the address is worked out as a number.
            let start = builder.build_ptr_to_int(executable(context, module), context.i64_type(), "")?;
            let table = builder.build_int_add(start, place, "")?;

            builder.build_int_to_ptr(table, context.ptr_type(AddressSpace::default()), "")
        }
    }
}

/// The two halves that the constant of an object with this count starts with.
pub(super) fn constant_start<'context>(
    context: &'context Context,
    count: u64,
    table: PointerValue<'context>,
) -> [BasicValueEnum<'context>; 2] {
    let half = context.i32_type();
    let table = if STAYS { table.const_to_int(half) } else { half.const_zero() };

    [half.const_int(count, false).into(), table.into()]
}

/// Has the start of the program write the table of the object, where its constant can't say it.
pub(super) fn place_later<'context>(
    context: &'context Context,
    module: &Module<'context>,
    object: GlobalValue<'context>,
    table: PointerValue<'context>,
) {
    if !STAYS {
        object.set_constant(false);
        place_part_later(context, module, object.as_pointer_value(), table);
    }
}

/// As [`place_later`], for an object that is a part of a global, which is no constant.
pub(super) fn place_part_later<'context>(
    context: &'context Context,
    module: &Module<'context>,
    object: PointerValue<'context>,
    table: PointerValue<'context>,
) {
    if !STAYS {
        // It takes every node, and refuses other metadata alone.
        drop(module.add_global_metadata(UNPLACED, &context.metadata_node(&[object.into(), table.into()])));
    }
}

/// Writes the table of each object [`place_later`] was given.
pub(super) fn place_tables<'context>(
    context: &'context Context,
    module: &Module<'context>,
    builder: &Builder<'context>,
) -> Result<(), BuilderError> {
    let pointer = |value: &BasicMetadataValueEnum<'context>| match value {
        BasicMetadataValueEnum::PointerValue(value) => Some(*value),
        _ => None,
    };
    for pair in module.get_global_metadata(UNPLACED) {
        let values = pair.get_node_values().unwrap_or_default();
        let [Some(object), Some(table)] = [0, 1].map(|at| values.get(at).and_then(pointer)) else {
            continue;
        };
        let slot = builder.build_struct_gep(header(context), object, 1, "")?;
        builder.build_store(slot, keep_table(context, module, builder, table)?)?;
    }

    Ok(())
}

/// The first entries of an object's table: what frees it, what visits what it holds, whether it is numbered,
/// what `Json.encode` writes, how it is compared as a key, and its class value.
pub(super) fn table(context: &Context) -> StructType<'_> {
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(
        &[
            pointer.into(),
            pointer.into(),
            context.i64_type().into(),
            pointer.into(),
            pointer.into(),
            pointer.into(),
            pointer.into(),
        ],
        false,
    )
}

/// Where [`table`] holds the function that frees an object while its holders are counted atomically.
pub(super) const SHARED_DROP: u32 = 6;

/// The thread's numbers of its objects: the last one, how many were given back and have room, and those.
pub(super) fn handles(context: &Context) -> StructType<'_> {
    let number = context.i32_type();

    context.struct_type(
        &[number.into(), number.into(), number.into(), context.ptr_type(AddressSpace::default()).into()],
        false,
    )
}

/// Where [`table`] holds the class value.
pub(super) const CLASS_VALUE: u32 = 5;

/// A `string`: its bytes, their length, the `string` whose buffer it views, and its hash as a key.
pub(super) fn string(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let [count, table] = start(context);

    context.struct_type(&[count, table, pointer.into(), integer.into(), integer.into()], false)
}

/// A `string` with room for more: as [`string`], and then how many bytes its room takes.
pub(super) fn grown_string(context: &Context) -> StructType<'_> {
    let mut slots = string(context).get_field_types();
    slots.push(context.i64_type().into());

    context.struct_type(&slots, false)
}

/// A `List`, which compiled code reads: its elements, their number, and how many it has room for.
pub(super) fn list(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let [count, table] = start(context);

    context.struct_type(&[count, table, pointer.into(), integer.into(), integer.into()], false)
}

/// The bit of a list's room from which on it says how many of the first elements went, where any did, which its sign
/// says. What is left of the room is below it.
pub(super) const BEFORE: u32 = 40;

/// The room of a list whose next first element is one the runtime takes, as a room holds no higher count.
pub(super) const MOST_ROOM: u64 = (1 << 63) | (((1 << (63 - BEFORE)) - 2) << BEFORE);

/// The start of a `Map` or a `Set`, which compiled code reads: the number of its entries, where they are, and how many
/// places they take, those of the removed ones among them, and the bytes from one to the next.
pub(super) fn keyed(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());

    let [count, table] = start(context);

    context.struct_type(&[count, table, integer.into(), pointer.into(), integer.into(), integer.into()], false)
}

/// An entry of a `Map` or a `Set`, which stands last in its place, after its value's slot in a `Map`: the word of its
/// key, what the word is, and the entry after it in its chain.
pub(super) fn entry(context: &Context) -> StructType<'_> {
    let half = context.i32_type();

    context.struct_type(&[context.i64_type().into(), half.into(), half.into()], false)
}

/// The bytes compiled code writes a value of a `Map` in.
pub(super) fn slot(context: &Context) -> BasicTypeEnum<'_> {
    context.i64_type().array_type(2).into()
}

/// A value of any type: its two words.
pub(super) fn any(context: &Context) -> StructType<'_> {
    context.struct_type(&[context.i64_type().into(), context.i64_type().into()], false)
}

/// A `string` an exception holds without counting: its bytes and their length.
pub(super) fn text(context: &Context) -> StructType<'_> {
    context.struct_type(&[context.ptr_type(AddressSpace::default()).into(), context.i64_type().into()], false)
}

/// The exception object: the header, its number's word, its type's tag, the type's name, its message, its file, its line
/// and the exception that caused it.
pub(super) fn exception(context: &Context) -> Vec<BasicTypeEnum<'_>> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let text = text(context);

    let word = integer.into();
    let [count, table] = start(context);

    vec![count, table, word, integer.into(), text.into(), pointer.into(), text.into(), integer.into(), pointer.into()]
}
