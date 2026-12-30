//! What LLVM is told of the two functions that give and take back an object's memory, `sharp_allocate` and `sharp_free`.
//!
//! LLVM drops an object no code reads as long as it sees both as calls, and it keeps the calls of the free list's code
//! apart from each other. Both stay calls of the runtime, which never inlines them, so each unit can only reason from
//! what is said here.

use inkwell::attributes::Attribute;
use inkwell::attributes::AttributeLoc;
use inkwell::context::Context;
use inkwell::values::FunctionValue;

/// The bits of LLVM's `allockind`: a function that gives new memory, one that takes memory back, and memory no byte of
/// which is set.
const ALLOCATES: u64 = 1;
const FREES: u64 = 4;
const UNINITIALIZED: u64 = 8;

/// LLVM's `memory`, where each of the locations `argmem` and `inaccessiblemem` takes two bits: 3 for read and write.
const INACCESSIBLE: u64 = 3 << 2;
const ARGUMENT: u64 = 3;

/// The number of the argument of `allocsize` that says how many bytes there are, with no argument that says how many
/// there are of them.
const SIZE_ARGUMENT: u64 = 0xFFFF_FFFF;

/// Says of `allocate`, which takes a size and gives new memory that nothing else points at, and of `free`, which takes
/// such memory back, what LLVM may rely on.
pub(super) fn describe<'context>(
    context: &'context Context,
    allocate: FunctionValue<'context>,
    free: FunctionValue<'context>,
) {
    let named = |name: &str, value: u64| context.create_enum_attribute(Attribute::get_named_enum_kind_id(name), value);
    let family = context.create_string_attribute("alloc-family", "sharp");
    for (attribute, at) in [
        (named("allockind", ALLOCATES | UNINITIALIZED), AttributeLoc::Function),
        (named("allocsize", SIZE_ARGUMENT), AttributeLoc::Function),
        (family, AttributeLoc::Function),
        (named("memory", INACCESSIBLE), AttributeLoc::Function),
        (named("willreturn", 0), AttributeLoc::Function),
        (named("nounwind", 0), AttributeLoc::Function),
        (named("noalias", 0), AttributeLoc::Return),
        (named("nonnull", 0), AttributeLoc::Return),
        (named("align", 8), AttributeLoc::Return),
    ] {
        allocate.add_attribute(at, attribute);
    }
    let family = context.create_string_attribute("alloc-family", "sharp");
    for (attribute, at) in [
        (named("allockind", FREES), AttributeLoc::Function),
        (family, AttributeLoc::Function),
        (named("memory", INACCESSIBLE | ARGUMENT), AttributeLoc::Function),
        (named("willreturn", 0), AttributeLoc::Function),
        (named("nounwind", 0), AttributeLoc::Function),
        (named("allocptr", 0), AttributeLoc::Param(0)),
        (named("captures", 0), AttributeLoc::Param(0)),
    ] {
        free.add_attribute(at, attribute);
    }
}
