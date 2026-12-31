//! Writes a module as one archive of objects. The module splits into units, and each unit is optimized and written by a
//! thread of its own, in a context of its own, which reads only its functions from the bitcode of the module.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::path::Path;
use std::sync::Arc;
use std::thread::Scope;
use std::thread::ScopedJoinHandle;

use inkwell::GlobalVisibility;
use inkwell::context::AsContextRef;
use inkwell::context::Context;
use inkwell::llvm_sys::core::LLVMDisposeMessage;
use inkwell::llvm_sys::prelude::LLVMContextRef;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::FileType;
use mago_hash::HashMap;

use super::machine;
use super::trace;

unsafe extern "C" {
    fn sharp_split(
        source: LLVMModuleRef,
        most: usize,
        least: usize,
        outside: *const c_char,
        ready: unsafe extern "C" fn(*mut c_void, usize, *const c_char, usize, *const u32, usize),
        user: *mut c_void,
    ) -> usize;
    fn sharp_load(
        context: LLVMContextRef,
        bytes: *const c_char,
        length: usize,
        homes: *const u32,
        count: usize,
        unit: usize,
        failed: *mut *mut c_char,
    ) -> LLVMModuleRef;
    fn sharp_archive(
        path: *const c_char,
        names: *const *const c_char,
        bytes: *const *const c_char,
        lengths: *const usize,
        count: usize,
        darwin: c_int,
    ) -> c_int;
}

/// How many instructions a unit holds at the least, so that a small program is one unit.
const LEAST: usize = 100_000;

/// The global the trace table is read from, which no unit defines.
const TABLE: &str = "sharp.trace";

/// A unit once its code is written: the object, and what its debug information says of each function in it.
struct Written {
    object: Vec<u8>,
    functions: Vec<trace::Sampled>,
}

/// The threads of the units, as the split starts them.
struct Starting<'scope, 'env> {
    scope: &'scope Scope<'scope, 'env>,
    running: Vec<ScopedJoinHandle<'scope, Result<Written, String>>>,
    failed: Option<String>,
}

unsafe extern "C" fn start(
    user: *mut c_void,
    units: usize,
    bytes: *const c_char,
    length: usize,
    homes: *const u32,
    count: usize,
) {
    // SAFETY: `user` is the `Starting` that `write` hands the split, which nothing else holds while the split runs.
    let starting = unsafe { &mut *user.cast::<Starting<'_, '_>>() };
    // SAFETY: the split gives the bitcode's own bytes, as many as `length`, and the unit of as many as `count`.
    let (bitcode, homes) = unsafe {
        (
            Arc::<[u8]>::from(std::slice::from_raw_parts(bytes.cast::<u8>(), length)),
            Arc::<[u32]>::from(std::slice::from_raw_parts(homes, count)),
        )
    };
    for index in 0..units {
        let (bitcode, homes) = (Arc::clone(&bitcode), Arc::clone(&homes));
        let thread = std::thread::Builder::new().name(format!("native-unit-{index}"));
        match thread.spawn_scoped(starting.scope, move || compile(&bitcode, &homes, index)) {
            Ok(handle) => starting.running.push(handle),
            Err(error) => {
                starting.failed = Some(error.to_string());
                return;
            }
        }
    }
}

/// Optimizes unit `unit` of the module `bitcode` holds, and writes its object.
fn compile(bitcode: &[u8], homes: &[u32], unit: usize) -> Result<Written, String> {
    let (_, machine) = machine()?;
    let context = Context::create();
    let mut failed = std::ptr::null_mut();
    // SAFETY: the context is alive, and the bitcode and the units outlive the module, which this function drops.
    let raw = unsafe {
        sharp_load(
            (&context).as_ctx_ref(),
            bitcode.as_ptr().cast(),
            bitcode.len(),
            homes.as_ptr(),
            homes.len(),
            unit,
            &raw mut failed,
        )
    };
    if raw.is_null() {
        // SAFETY: a failed load gives a message that LLVM allocated, and nothing else holds.
        let message = unsafe { std::ffi::CStr::from_ptr(failed) }.to_string_lossy().into_owned();
        // SAFETY: the message came from `LLVMCreateMessage`.
        unsafe { LLVMDisposeMessage(failed) };

        return Err(message);
    }
    // SAFETY: the load gives a module of this context, which nothing else owns.
    let module = unsafe { Module::new(raw) };
    module.run_passes("default<O2>", &machine, PassBuilderOptions::create()).map_err(|message| message.to_string())?;
    // The table of another object names each function that stays by its symbol.
    for function in module.get_functions() {
        if function.count_basic_blocks() > 0 && matches!(function.get_linkage(), Linkage::Internal | Linkage::Private) {
            function.set_linkage(Linkage::External);
            function.as_global_value().set_visibility(GlobalVisibility::Hidden);
        }
    }
    let object = machine.write_to_memory_buffer(&module, FileType::Object).map_err(|message| message.to_string())?;
    // The object's own labels, such as the one that starts its code, are no function of the module.
    let held = |function: &trace::Sampled| {
        module.get_function(&function.name).is_some_and(|held| held.count_basic_blocks() > 0)
    };
    let functions = trace::read(object.as_slice())?.into_iter().filter(held).collect();

    Ok(Written { object: object.as_slice().to_vec(), functions })
}

/// Writes `module`, which holds no table of the code, as the archive `object`. The units split off it are written on a
/// thread each, and one more object holds the table, which says where the code of each is.
pub(super) fn write(module: Module<'_>, listed: &HashMap<String, trace::Listed>, object: &Path) -> Result<(), String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from).min(64);
    let outside = CString::new(TABLE).map_err(|error| error.to_string())?;
    let mut written = std::thread::scope(|scope| -> Result<Vec<Written>, String> {
        let mut starting = Starting { scope, running: Vec::new(), failed: None };
        // SAFETY: the module is whole and nothing else reads it while it splits.
        let units = unsafe {
            sharp_split(module.as_mut_ptr(), cores, LEAST, outside.as_ptr(), start, (&raw mut starting).cast())
        };
        // Each unit holds its own copy, so the module's memory is free for the units to use.
        drop(module);
        if units == 0 {
            return Err("LLVM can't split the module into units.".to_owned());
        }
        if let Some(failed) = starting.failed {
            return Err(failed);
        }
        starting
            .running
            .into_iter()
            .map(|handle| handle.join().map_err(|_| "a unit's thread panicked".to_owned())?)
            .collect()
    })?;

    let (triple, machine) = machine()?;
    let context = Context::create();
    let table = context.create_module("trace");
    table.set_triple(&triple);
    table.set_data_layout(&machine.get_target_data().get_data_layout());
    let functions: Vec<trace::Sampled> =
        written.iter_mut().flat_map(|unit| std::mem::take(&mut unit.functions)).collect();
    trace::write(listed, &context, &table, &functions)?;
    let table = machine.write_to_memory_buffer(&table, FileType::Object).map_err(|message| message.to_string())?;

    let mut members: Vec<(CString, &[u8])> = Vec::new();
    for (index, unit) in written.iter().enumerate() {
        members.push((CString::new(format!("unit-{index}.o")).map_err(|error| error.to_string())?, &unit.object));
    }
    members.push((CString::new("trace.o").map_err(|error| error.to_string())?, table.as_slice()));
    let names: Vec<*const c_char> = members.iter().map(|(name, _)| name.as_ptr()).collect();
    let bytes: Vec<*const c_char> = members.iter().map(|(_, bytes)| bytes.as_ptr().cast()).collect();
    let lengths: Vec<usize> = members.iter().map(|(_, bytes)| bytes.len()).collect();
    let path = CString::new(object.to_string_lossy().into_owned()).map_err(|error| error.to_string())?;
    // SAFETY: each name and each object stays alive until the call returns, and the lists are as long as `count`.
    let failed = unsafe {
        sharp_archive(
            path.as_ptr(),
            names.as_ptr(),
            bytes.as_ptr(),
            lengths.as_ptr(),
            members.len(),
            c_int::from(cfg!(target_os = "macos")),
        )
    };
    if failed != 0 {
        return Err(format!("LLVM can't write the archive {}.", object.display()));
    }

    Ok(())
}
