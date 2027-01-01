//! The objects compiled code and sharp/runtime both write or read, as compiled code lays them out. A test compares each
//! with the runtime's own struct.

use inkwell::AddressSpace;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::types::BasicTypeEnum;
use inkwell::types::IntType;
use inkwell::types::StructType;
use inkwell::values::BasicValueEnum;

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
    let objects: [(&'static str, BasicTypeEnum<'_>); 11] = [
        ("header", header(&context).into()),
        ("table", table(&context).into()),
        ("handles", handles(&context).into()),
        ("string", string(&context).into()),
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

/// The count and table every object starts with. The table takes the eight bytes of an `int` where an address is
/// narrower too, as in sharp/runtime, so what follows starts at one place on every machine.
fn start(context: &Context) -> [BasicTypeEnum<'_>; 2] {
    [context.i64_type().into(), context.i64_type().into()]
}

/// The [`start`] of every object.
pub(super) fn header(context: &Context) -> StructType<'_> {
    context.struct_type(&start(context), false)
}

/// The count of an object that is never freed, as sharp/runtime's `HELD_FOR_GOOD` says it.
pub(super) const HELD_FOR_GOOD: u64 = 1 << 62;

/// The first entries of an object's table, each as wide as an address: what frees it, what visits what it holds, whether
/// it is numbered, what `Json.encode` writes, how it is compared as a key, its class value, and what frees it while
/// threads share it.
pub(super) fn table(context: &Context) -> StructType<'_> {
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(&[pointer.into(); 7], false)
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

/// A `string`: a word of its length and what is known of its bytes, then the bytes, or where they are.
pub(super) fn string(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();
    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(&[start(context).as_slice(), &[integer.into(), pointer.into()]].concat(), false)
}

/// The bits of a [`string`]'s word that hold its length.
pub(super) const TEXT_LENGTH: u64 = (1 << 35) - 1;

/// The bit of it that says its bytes are elsewhere.
pub(super) const TEXT_APART: u64 = 1 << 36;

/// The bits of it that say its bytes are UTF-8, and that each character is one byte.
pub(super) const TEXT_UTF8: u64 = 1 << 38;
pub(super) const TEXT_ASCII: u64 = 1 << 37;

/// What is known of the bytes, as the bits of the word of their `string` say it.
pub(super) fn known(bytes: &[u8]) -> u64 {
    match std::str::from_utf8(bytes) {
        Ok(_) if bytes.is_ascii() => TEXT_UTF8 | TEXT_ASCII,
        Ok(_) => TEXT_UTF8,
        Err(_) => 0,
    }
}

/// A `List`: its elements, their number, the number there is room for, and the number of places before the first one.
pub(super) fn list(context: &Context) -> StructType<'_> {
    let (integer, half) = (context.i64_type(), context.i32_type());
    let pointer = context.ptr_type(AddressSpace::default());
    let elements = [pointer.into(), integer.into(), half.into(), half.into()];

    context.struct_type(&[start(context).as_slice(), &elements].concat(), false)
}

/// What follows the table in the constant of an object, where an address is narrower than the eight bytes it takes.
pub(super) fn after_table<'context>(
    context: &'context Context,
    module: &Module<'context>,
) -> Option<BasicValueEnum<'context>> {
    super::wasm::is_target(module).then(|| context.i32_type().const_zero().into())
}

/// The type of a length the runtime takes or gives, as wide as an address.
pub(super) fn length<'context>(context: &'context Context, module: &Module<'context>) -> IntType<'context> {
    if super::wasm::is_target(module) { context.i32_type() } else { context.i64_type() }
}

/// The start of a `Map` or a `Set`, which compiled code reads: the number of its entries, and the places that hold them.
pub(super) fn keyed(context: &Context) -> StructType<'_> {
    let integer = context.i64_type();

    let pointer = context.ptr_type(AddressSpace::default());

    context.struct_type(&[start(context).as_slice(), &[integer.into(), pointer.into(), integer.into()]].concat(), false)
}

/// An entry of a `Map` or a `Set`: its value, the word of its key, what tells its key's hash, and the next one of its
/// chain.
pub(super) fn entry(context: &Context) -> StructType<'_> {
    let (integer, half) = (context.i64_type(), context.i32_type());

    context.struct_type(&[slot(context), integer.into(), half.into(), half.into()], false)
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
    let said = [word, integer.into(), text.into(), pointer.into(), text.into(), integer.into(), pointer.into()];

    start(context).into_iter().chain(said).collect()
}
