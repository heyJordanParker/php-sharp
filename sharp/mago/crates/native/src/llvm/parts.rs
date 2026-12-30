//! Optimizes a program's module and writes its code: whole, or as parts that compile beside each other where it is
//! large.

use std::ffi::c_char;
use std::ffi::c_uint;
use std::ffi::c_void;
use std::path::Path;
use std::path::PathBuf;

use inkwell::GlobalVisibility;
use inkwell::context::Context;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::FileType;
use inkwell::targets::TargetMachine;

use super::machine;
use super::trace;

unsafe extern "C" {
    fn sharp_split(
        module: LLVMModuleRef,
        parts: c_uint,
        taken: *mut c_void,
        take: unsafe extern "C" fn(*mut c_void, *const c_char, usize),
    );
}

/// The instructions a part holds. A program with no more compiles whole, so each of its calls may be inlined.
const PART: usize = 500_000;

/// The most parts, as many as the threads worth running beside each other.
const MOST: usize = 32;

/// The object of the program's part at `place`, the first being `object` itself.
pub(super) fn path(object: &Path, place: usize) -> PathBuf {
    if place == 0 { object.to_owned() } else { object.with_extension(format!("{place}.o")) }
}

/// Writes the code of `module` beside `object`, and gives the objects with the functions they hold.
pub(super) fn compile(
    module: &Module<'_>,
    machine: &TargetMachine,
    object: &Path,
) -> Result<(Vec<PathBuf>, Vec<trace::Written>), String> {
    // A count of the program's size, not of the machine's processors, so a program compiles the same on each.
    let count = instructions(module).div_ceil(part_size()).clamp(1, MOST);
    if count == 1 {
        let functions = written(module, machine, object)?;

        return Ok((vec![object.to_owned()], functions));
    }
    let mut pieces: Vec<Vec<u8>> = Vec::with_capacity(count);
    let parts = c_uint::try_from(count).map_err(|error| error.to_string())?;
    // SAFETY: the module lives through the call, and `take` is given `pieces` back as it is passed here.
    unsafe { sharp_split(module.as_mut_ptr(), parts, (&raw mut pieces).cast(), take) };
    let objects: Vec<_> = (0..pieces.len()).map(|place| path(object, place)).collect();
    let compiled = std::thread::scope(|scope| {
        let threads: Vec<_> =
            pieces.into_iter().zip(&objects).map(|(piece, object)| scope.spawn(move || part(&piece, object))).collect();

        threads
            .into_iter()
            .map(|thread| thread.join().unwrap_or_else(|_| Err("A part of the program did not compile.".to_owned())))
            .collect::<Result<Vec<_>, _>>()
    })?;

    Ok((objects, compiled.into_iter().flatten().collect()))
}

/// Takes one part's bitcode into the parts `sharp_split` is given.
unsafe extern "C" fn take(taken: *mut c_void, bytes: *const c_char, length: usize) {
    // SAFETY: `compile` passes its parts, and the split gives `length` bytes that live through the call.
    let (pieces, bytes) =
        unsafe { (&mut *taken.cast::<Vec<Vec<u8>>>(), std::slice::from_raw_parts(bytes.cast(), length)) };
    pieces.push(bytes.to_vec());
}

/// Compiles one part, in a context of its own thread.
fn part(bitcode: &[u8], object: &Path) -> Result<Vec<trace::Written>, String> {
    let context = Context::create();
    let buffer = MemoryBuffer::create_from_memory_range_copy(bitcode, "part");
    let module = Module::parse_bitcode_from_buffer(&buffer, &context).map_err(|message| message.to_string())?;
    let (_, machine) = machine()?;

    written(&module, &machine, object)
}

/// Optimizes the module, writes its code to `object`, and reads the functions it holds.
fn written(module: &Module<'_>, machine: &TargetMachine, object: &Path) -> Result<Vec<trace::Written>, String> {
    let passes = PassBuilderOptions::create();
    module.run_passes("default<O2>", machine, passes).map_err(|message| message.to_string())?;
    // The table of the traces stands in a module of its own, which reaches each function it lists by its name.
    for function in module.get_functions() {
        let local = matches!(function.get_linkage(), Linkage::Internal | Linkage::Private);
        if local && function.get_subprogram().is_some() {
            function.set_linkage(Linkage::External);
            function.as_global_value().set_visibility(GlobalVisibility::Hidden);
        }
    }
    let code = machine.write_to_memory_buffer(module, FileType::Object).map_err(|message| message.to_string())?;
    std::fs::write(object, code.as_slice()).map_err(|error| format!("{}: {error}", object.display()))?;

    trace::read(code.as_slice())
}

fn instructions(module: &Module<'_>) -> usize {
    module
        .get_functions()
        .flat_map(|function| function.get_basic_blocks())
        .map(|block| block.get_instructions().count())
        .sum()
}

fn part_size() -> usize {
    std::env::var("SHARP_PART").ok().and_then(|size| size.parse().ok()).unwrap_or(PART)
}
