//! The objects compiled code and sharp/runtime both write or read, as compiled code lays them out. A test compares each
//! with the runtime's own struct.

use std::cell::Cell;

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::types::BasicTypeEnum;
use inkwell::types::IntType;
use inkwell::types::StructType;
use inkwell::values::BasicValueEnum;
use inkwell::values::PointerValue;

std::thread_local! {
    /// Whether this thread writes a program of the browser, whose addresses and counts of bytes take 32 bits.
    static BROWSER: Cell<bool> = const { Cell::new(false) };
}

/// Writes what `write` writes for the browser.
pub(super) fn for_browser<T>(write: impl FnOnce() -> T) -> T {
    BROWSER.set(true);
    let written = write();
    BROWSER.set(false);

    written
}

pub(super) fn is_browser() -> bool {
    BROWSER.get()
}

/// The integer a count of bytes or of elements takes where sharp/runtime reads it, its `usize`.
pub(super) fn size(context: &Context) -> IntType<'_> {
    if is_browser() { context.i32_type() } else { context.i64_type() }
}

/// What follows the header of an object sharp/runtime makes starts at 16 bytes, also where an address takes 4.
fn header_table(context: &Context) -> BasicTypeEnum<'_> {
    let pointer = context.ptr_type(AddressSpace::default()).into();
    if is_browser() {
        return context.struct_type(&[pointer, context.i32_type().into()], false).into();
    }

    pointer
}

/// The address of an object's table as the object's second field holds it.
pub(super) fn table_of<'context>(context: &'context Context, table: PointerValue<'context>) -> BasicValueEnum<'context> {
    if is_browser() {
        return context.const_struct(&[table.into(), context.i32_type().const_zero().into()], false).into();
    }

    table.into()
}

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
    let objects: [(&'static str, BasicTypeEnum<'_>); 10] = [
        ("header", header(&context).into()),
        ("table", table(&context).into()),
        ("handles", handles(&context).into()),
        ("string", string(&context).into()),
        ("List", list(&context).into()),
        ("Map and Set", keyed(&context).into()),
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

/// The count and table every object starts with.
pub(super) fn header(context: &Context) -> StructType<'_> {
    context.struct_type(&[context.i64_type().into(), context.ptr_type(AddressSpace::default()).into()], false)
}

/// The first entries of an object's table: what frees it, what visits what it holds, whether it is numbered,
/// what `Json.encode` writes, how it is compared as a key, and its class value.
pub(super) fn table(context: &Context) -> StructType<'_> {
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(
        &[
            pointer.into(),
            pointer.into(),
            size(context).into(),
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

    context.struct_type(&[number.into(), number.into(), context.ptr_type(AddressSpace::default()).into()], false)
}

/// Where [`table`] holds the class value.
pub(super) const CLASS_VALUE: u32 = 5;

/// A `string`: its bytes, their length, the `string` whose buffer it views, and its hash as a key.
pub(super) fn string(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(
        &[
            integer.into(),
            header_table(context),
            pointer.into(),
            size(context).into(),
            pointer.into(),
            integer.into(),
        ],
        false,
    )
}

/// The start of a `List`, which compiled code reads: its elements and their number.
pub(super) fn list(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(&[integer.into(), header_table(context), pointer.into(), size(context).into()], false)
}

/// The start of a `Map` or a `Set`, which compiled code reads: the number of its entries.
pub(super) fn keyed(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();

    context.struct_type(&[integer.into(), header_table(context), size(context).into()], false)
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
    context.struct_type(&[context.ptr_type(AddressSpace::default()).into(), size(context).into()], false)
}

/// The exception object: the header, its number's word, its type's tag, the type's name, its message, its file, its line
/// and the exception that caused it.
pub(super) fn exception(context: &Context) -> Vec<BasicTypeEnum<'_>> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());
    let text = text(context);

    let word = integer.into();
    let count = integer.into();

    vec![
        count,
        pointer.into(),
        word,
        integer.into(),
        text.into(),
        pointer.into(),
        text.into(),
        integer.into(),
        pointer.into(),
    ]
}
