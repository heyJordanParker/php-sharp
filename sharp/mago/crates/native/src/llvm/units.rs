//! Writes a module as one archive of objects. The module splits into units, and each unit is optimized and written by a
//! thread of its own, in a context of its own.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;

use inkwell::GlobalVisibility;
use inkwell::context::Context;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::FileType;
use mago_hash::HashMap;

use super::machine;
use super::trace;

unsafe extern "C" {
    fn sharp_plan(source: LLVMModuleRef, most: usize, least: usize, outside: *const c_char) -> *mut Plan;
    fn sharp_plan_units(plan: *const Plan) -> usize;
    fn sharp_plan_free(plan: *mut Plan);
    fn sharp_unit(plan: *const Plan, unit: usize, bytes: *mut *mut c_char, length: *mut usize) -> c_int;
    fn sharp_unit_free(bytes: *mut c_char);
    fn sharp_archive(
        path: *const c_char,
        names: *const *const c_char,
        bytes: *const *const c_char,
        lengths: *const usize,
        count: usize,
        darwin: c_int,
    ) -> c_int;
}

/// The units of a module, which split.cpp holds. Each unit is cut out of it by a thread of its own.
#[repr(C)]
struct Plan {
    _private: [u8; 0],
}

// SAFETY: a plan is only read once it is made, and each thread cuts a unit of it in a context of its own.
unsafe impl Sync for Plan {}

/// How many instructions a unit holds at the least, so that a small program is one unit.
const LEAST: usize = 100_000;

/// The global the trace table is read from, which no unit defines.
const TABLE: &str = "sharp.trace";

/// A unit once its code is written: the object, and what its debug information says of each function in it.
struct Written {
    object: Vec<u8>,
    functions: Vec<trace::Sampled>,
}

fn stamp() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis())
}

/// The bitcode of one unit, cut out of the plan.
fn cut(plan: &Plan, unit: usize) -> Result<Vec<u8>, String> {
    let mut bytes: *mut c_char = std::ptr::null_mut();
    let mut length = 0;
    // SAFETY: the plan is whole, and the call writes the buffer and its length.
    let failed = unsafe { sharp_unit(plan, unit, &raw mut bytes, &raw mut length) };
    if failed != 0 {
        return Err(format!("LLVM can't cut unit {unit} out of the module."));
    }
    // SAFETY: the buffer holds `length` bytes, until it is freed.
    let held = unsafe { std::slice::from_raw_parts(bytes.cast::<u8>(), length) }.to_vec();
    // SAFETY: the buffer came from `sharp_unit`, and nothing reads it now.
    unsafe { sharp_unit_free(bytes) };

    Ok(held)
}

/// Optimizes the unit, and writes its object.
fn compile(plan: &Plan, unit: usize) -> Result<Written, String> {
    let at = stamp();
    let bitcode = cut(plan, unit)?;
    let cut_at = stamp();
    let bitcode = bitcode.as_slice();
    let (_, machine) = machine()?;
    let context = Context::create();
    let buffer = MemoryBuffer::create_from_memory_range(bitcode, "unit");
    let module = Module::parse_bitcode_from_buffer(&buffer, &context).map_err(|message| message.to_string())?;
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

    eprintln!("UNIT {unit} bytes={} start={at} cut={} rest={}", bitcode.len(), cut_at - at, stamp() - cut_at);

    Ok(Written { object: object.as_slice().to_vec(), functions })
}

/// Writes `module`, which holds no table of the code, as the archive `object`. The units split off it are written on a
/// thread each, and one more object holds the table, which says where the code of each is.
pub(super) fn write(module: Module<'_>, listed: &HashMap<String, trace::Listed>, object: &Path) -> Result<(), String> {
    let cores = std::env::var("SHARP_UNITS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from).min(64));
    eprintln!("STEP plan-begin {}", stamp());
    let outside = CString::new(TABLE).map_err(|error| error.to_string())?;
    // SAFETY: the module is whole and nothing else reads it while it is planned.
    let plan = unsafe { sharp_plan(module.as_mut_ptr(), cores, LEAST, outside.as_ptr()) };
    eprintln!("STEP plan-end {}", stamp());
    // Each unit is cut out of the plan's own copy, so the module's memory is free for the units to use.
    drop(module);
    if plan.is_null() {
        return Err("LLVM can't split the module into units.".to_owned());
    }
    // SAFETY: the plan is made.
    let units = unsafe { sharp_plan_units(plan) };
    // SAFETY: the plan is made, and nothing frees it before the threads end.
    let held = unsafe { &*plan };
    let written = std::thread::scope(|scope| -> Result<Vec<Written>, String> {
        let mut running = Vec::new();
        for unit in 0..units {
            let thread = std::thread::Builder::new().name(format!("native-unit-{unit}"));
            running.push(thread.spawn_scoped(scope, move || compile(held, unit)).map_err(|error| error.to_string())?);
        }
        running.into_iter().map(|handle| handle.join().map_err(|_| "a unit's thread panicked".to_owned())?).collect()
    });
    // SAFETY: each thread is joined, so nothing reads the plan.
    unsafe { sharp_plan_free(plan) };
    eprintln!("STEP units-joined {}", stamp());
    let mut written = written?;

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
