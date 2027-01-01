//! Writes a module as one archive of objects. The module splits into units, and each unit is optimized and written by a
//! thread of its own, in a context of its own.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use inkwell::AddressSpace;
use inkwell::GlobalVisibility;
use inkwell::builder::BuilderError;
use inkwell::context::Context;
use inkwell::llvm_sys::prelude::LLVMContextRef;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::memory_buffer::MemoryBuffer;
use inkwell::module::Linkage;
use inkwell::module::Module;
use inkwell::passes::PassBuilderOptions;
use inkwell::targets::FileType;
use inkwell::targets::TargetMachine;
use inkwell::values::BasicMetadataValueEnum;
use inkwell::values::BasicValue;
use mago_hash::HashMap;

use super::Effort;
use super::Holds;
use super::PART;
use super::calls_by_name;
use super::emit;
use super::machine;
use super::trace;
use crate::mir::Program;
use crate::parts::Parts;

/// A module split into units, which split.cpp holds.
#[repr(C)]
struct Split {
    _held: [u8; 0],
}

unsafe extern "C" {
    fn sharp_split(
        source: LLVMModuleRef,
        most: usize,
        least: usize,
        outside: *const c_char,
        count: *mut usize,
    ) -> *mut Split;
    fn sharp_split_unit(split: *const Split, unit: usize, into: LLVMContextRef) -> LLVMModuleRef;
    fn sharp_split_free(split: *mut Split);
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

/// The split of a module, which each unit's thread reads its own part of.
struct Units(*mut Split);

// SAFETY: a split never changes once it is made, and a read of it writes only into the reader's own context.
unsafe impl Sync for Units {}

impl Drop for Units {
    fn drop(&mut self) {
        // SAFETY: `sharp_split` made the split, and nothing reads it once its one owner goes.
        unsafe { sharp_split_free(self.0) };
    }
}

/// Optimizes the unit `index`, and writes its object.
fn compile(units: &Units, index: usize, effort: Effort) -> Result<Written, String> {
    let (_, machine) = machine(effort)?;
    let context = Context::create();
    // SAFETY: the split outlives every unit's thread, and the module joins the context it was read into.
    let module = unsafe {
        let read = sharp_split_unit(units.0, index, context.raw());
        if read.is_null() {
            return Err(format!("LLVM can't read the unit {index}."));
        }

        Module::new(read)
    };

    finished(&module, &machine, effort, true)
}

/// Optimizes the module, and writes its object. `shows` says whether each of its functions gets a symbol, as the table
/// of another object names it by.
fn finished(module: &Module<'_>, machine: &TargetMachine, effort: Effort, shows: bool) -> Result<Written, String> {
    module.run_passes(effort.passes(), machine, PassBuilderOptions::create()).map_err(|message| message.to_string())?;
    // The table of another object names each function that stays by its symbol.
    for function in module.get_functions().filter(|_| shows) {
        if function.count_basic_blocks() > 0 && matches!(function.get_linkage(), Linkage::Internal | Linkage::Private) {
            function.set_linkage(Linkage::External);
            function.as_global_value().set_visibility(GlobalVisibility::Hidden);
        }
    }
    let object = machine.write_to_memory_buffer(module, FileType::Object).map_err(|message| message.to_string())?;
    // The object's own labels, such as the one that starts its code, are no function of the module.
    let held = |function: &trace::Sampled| {
        module
            .get_function(&function.name)
            .is_some_and(|held| held.count_basic_blocks() > 0 && held.get_linkage() == Linkage::External)
    };
    let functions = trace::read(object.as_slice())?.into_iter().filter(held).collect();

    Ok(Written { object: object.as_slice().to_vec(), functions })
}

/// Writes `module`, which holds no table of the code, as the archive `object`. The units split off it are written on a
/// thread each, and one more object holds the table, which says where the code of each is.
pub(super) fn write(
    module: Module<'_>,
    listed: &HashMap<String, trace::Listed>,
    effort: Effort,
    object: &Path,
) -> Result<(), String> {
    let cores = std::thread::available_parallelism().map_or(1, usize::from).min(64);
    let outside = CString::new(TABLE).map_err(|error| error.to_string())?;
    let mut count = 0;
    // SAFETY: the module is whole and nothing else reads it while it splits.
    let units = Units(unsafe { sharp_split(module.as_mut_ptr(), cores, LEAST, outside.as_ptr(), &raw mut count) });
    if units.0.is_null() {
        return Err("LLVM can't split the module into units.".to_owned());
    }
    // Each unit reads its own copy, and the whole module is let go beside them.
    let mut written = std::thread::scope(|scope| -> Result<Vec<Written>, String> {
        let running = (0..count)
            .map(|index| {
                let units = &units;

                std::thread::Builder::new()
                    .name(format!("native-unit-{index}"))
                    .spawn_scoped(scope, move || compile(units, index, effort))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        drop(module);

        running.into_iter().map(|handle| handle.join().map_err(|_| "a unit's thread panicked".to_owned())?).collect()
    })?;
    drop(units);

    let functions: Vec<trace::Sampled> =
        written.iter_mut().flat_map(|unit| std::mem::take(&mut unit.functions)).collect();
    let table = table(listed, &functions, effort)?;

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

/// The object of the runtime's image that starts a program: a `main` that calls the one whose address the slot holds.
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn start_object(slot: &str) -> Result<Vec<u8>, String> {
    let (triple, machine) = machine(Effort::Publish)?;
    let context = Context::create();
    let module = context.create_module("start");
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    let pointer = context.ptr_type(AddressSpace::default());
    let status = context.i32_type();
    let held = module.add_global(context.i64_type(), None, slot);
    // A value other than zero, so the slot has a place in the file.
    held.set_initializer(&context.i64_type().const_int(1, false));
    let main = module.add_function("main", status.fn_type(&[status.into(), pointer.into()], false), None);
    let builder = context.create_builder();
    builder.position_at_end(context.append_basic_block(main, "entry"));
    let called = || -> Result<(), BuilderError> {
        let found = builder.build_load(pointer, held.as_pointer_value(), "")?.into_pointer_value();
        let arguments: Vec<BasicMetadataValueEnum<'_>> = main.get_param_iter().map(Into::into).collect();
        let given = builder.build_indirect_call(main.get_type(), found, &arguments, "")?;
        let given = given.try_as_basic_value().basic();
        builder.build_return(given.as_ref().map(|given| given as &dyn BasicValue<'_>))?;

        Ok(())
    };
    called().map_err(|error| error.to_string())?;
    let object = machine.write_to_memory_buffer(&module, FileType::Object).map_err(|message| message.to_string())?;

    Ok(object.as_slice().to_vec())
}

/// The object of the table of `functions`.
fn table(
    listed: &HashMap<String, trace::Listed>,
    functions: &[trace::Sampled],
    effort: Effort,
) -> Result<MemoryBuffer<'static>, String> {
    let (triple, machine) = machine(effort)?;
    let context = Context::create();
    let table = context.create_module("trace");
    table.set_triple(&triple);
    table.set_data_layout(&machine.get_target_data().get_data_layout());
    trace::write(listed, &context, &table, functions)?;

    machine.write_to_memory_buffer(&table, FileType::Object).map_err(|message| message.to_string())
}

/// A part of a program as its object's folder keeps it beside the object: whether it calls anything by its name, then
/// what its debug information says of each function.
struct Kept {
    object: PathBuf,
    by_name: bool,
    functions: Vec<trace::Sampled>,
    listed: Vec<(String, trace::Listed)>,
}

/// How many objects the folder keeps for each that a build links, so the builds of a few programs of one project, and a
/// change that is taken back, find theirs.
const KEPT: usize = 4;

/// The paths of the object and of what is kept beside it of the part with this key.
fn paths(folder: &Path, key: &[u8]) -> (PathBuf, PathBuf) {
    let name: String = key.iter().map(|byte| format!("{byte:02x}")).collect();

    (folder.join(format!("{name}.o")), folder.join(format!("{name}.said")))
}

/// The part an earlier build left in `folder` under `key`.
fn kept(folder: &Path, key: &[u8]) -> Option<Kept> {
    let (object, beside) = paths(folder, key);
    let bytes = std::fs::read(beside).ok()?;
    let (by_name, rest) = bytes.split_first()?;
    let (functions, listed) = trace::said(rest)?;

    object.is_file().then_some(Kept { object, by_name: *by_name != 0, functions, listed })
}

/// Writes `bytes` to `path` in one step, so a build that is stopped leaves no half of a file.
fn write_whole(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let partial = path.with_extension(format!("{}.partial", std::process::id()));
    std::fs::write(&partial, bytes)
        .and_then(|()| std::fs::rename(&partial, path))
        .map_err(|error| format!("{} could not be written: {error}.", path.display()))
}

/// Writes the module of what `holds` says of the program, and keeps its object in `folder` under `key`.
fn write_part(
    program: &Program,
    settings: Option<&[u8]>,
    holds: &Holds<'_>,
    effort: Effort,
    (folder, key): (&Path, &[u8]),
) -> Result<Kept, String> {
    let (triple, machine) = machine(effort)?;
    let context = Context::create();
    let module = context.create_module(PART);
    module.set_triple(&triple);
    module.set_data_layout(&machine.get_target_data().get_data_layout());
    let traces = emit(&context, &module, program, settings, holds).map_err(|failure| failure.0)?;
    if cfg!(debug_assertions) {
        module.verify().map_err(|message| message.to_string())?;
    }
    let by_name = calls_by_name(&module);
    let listed = traces.into_listed();
    let written = finished(&module, &machine, effort, false)?;
    let (object, beside) = paths(folder, key);
    write_whole(&object, &written.object)?;
    let mut bytes = vec![u8::from(by_name)];
    trace::say(&written.functions, &listed, &mut bytes);
    write_whole(&beside, &bytes)?;

    Ok(Kept { object, by_name, functions: written.functions, listed: listed.into_iter().collect() })
}

/// Whether `folder` holds the object of each of the `parts` but those at `except`, and of what they share.
pub(super) fn holds(parts: &Parts, except: &[usize], folder: &Path) -> bool {
    let others = parts.parts.iter().enumerate().filter(|(place, _)| !except.contains(place));
    let keys = others.map(|(_, part)| part.key.to_vec());
    // What they share has one of two keys, as any of them calls by a name or none does.
    let shared = [0, 1].map(|by_name| paths(folder, &[parts.shared.as_slice(), &[by_name]].concat()).0.is_file());

    keys.into_iter().all(|key| paths(folder, &key).0.is_file()) && shared.contains(&true)
}

/// Writes the object of each part whose key `folder` holds none for, and gives the objects of the whole program. What
/// the parts share is written only where `is_whole` says the program holds the code of every function.
pub(super) fn write_parts(
    program: &Program,
    settings: Option<&[u8]>,
    parts: &Parts,
    is_whole: bool,
    folder: &Path,
) -> Result<Vec<PathBuf>, String> {
    let effort = Effort::Build;
    std::fs::create_dir_all(folder).map_err(|error| format!("{} could not be made: {error}.", folder.display()))?;
    let mut all: Vec<Option<Kept>> = parts.parts.iter().map(|part| kept(folder, &part.key)).collect();
    // The longest first, so no thread starts on one when the others are done.
    let mut missing: Vec<usize> = (0..all.len()).filter(|index| all[*index].is_none()).collect();
    missing.sort_by_key(|index| std::cmp::Reverse(parts.parts[*index].functions.len()));
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let next = AtomicUsize::new(0);
    let work = || -> Result<Vec<(usize, Kept)>, String> {
        let mut written = Vec::new();
        while let Some(&index) = missing.get(next.fetch_add(1, Ordering::Relaxed)) {
            let part = &parts.parts[index];
            let holds = Holds::Code { parts, functions: &part.functions };
            written.push((index, write_part(program, settings, &holds, effort, (folder, &part.key))?));
        }

        Ok(written)
    };
    std::thread::scope(|scope| -> Result<(), String> {
        let running = (1..cores.min(missing.len()))
            .map(|index| std::thread::Builder::new().name(format!("native-part-{index}")).spawn_scoped(scope, work))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let mut written = work()?;
        for thread in running {
            written.extend(thread.join().map_err(|_| "A part's compile ended early.".to_owned())??);
        }
        for (index, part) in written {
            all[index] = Some(part);
        }

        Ok(())
    })?;
    let mut all: Vec<Kept> = all.into_iter().flatten().collect();

    // What the parts share holds the names of the program where any of them calls by one.
    let by_name = all.iter().any(|part| part.by_name);
    let key = [parts.shared.as_slice(), &[u8::from(by_name)]].concat();
    all.push(match kept(folder, &key) {
        Some(shared) => shared,
        None if !is_whole => return Err("What the parts share is not written yet.".to_owned()),
        None => write_part(program, settings, &Holds::Shared { parts, by_name }, effort, (folder, &key))?,
    });
    let mut objects: Vec<PathBuf> = all.iter().map(|part| part.object.clone()).collect();
    objects.push(write_table(&mut all, effort, folder)?);
    forget(folder, &objects);

    Ok(objects)
}

/// Writes the object of the trace table of all the parts.
fn write_table(all: &mut [Kept], effort: Effort, folder: &Path) -> Result<PathBuf, String> {
    let mut said = Vec::new();
    for part in all.iter() {
        said.extend(part.object.as_os_str().as_encoded_bytes());
    }
    let (path, _) = paths(folder, &xxhash_rust::xxh3::xxh3_128(&said).to_be_bytes());
    if path.is_file() {
        return Ok(path);
    }
    let functions: Vec<trace::Sampled> = all.iter_mut().flat_map(|part| std::mem::take(&mut part.functions)).collect();
    let listed: HashMap<String, trace::Listed> =
        all.iter_mut().flat_map(|part| std::mem::take(&mut part.listed)).collect();
    write_whole(&path, table(&listed, &functions, effort)?.as_slice())?;

    Ok(path)
}

/// Deletes the objects no build used for the longest, once the folder holds [`KEPT`] for each of `linked`.
fn forget(folder: &Path, linked: &[PathBuf]) {
    let held: Vec<PathBuf> =
        std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    if held.len() <= linked.len() * 2 * KEPT {
        return;
    }
    let mut old: Vec<(std::time::SystemTime, PathBuf)> = held
        .into_iter()
        .filter(|path| !linked.contains(&path.with_extension("o")))
        .filter_map(|path| Some((std::fs::metadata(&path).ok()?.modified().ok()?, path)))
        .collect();
    old.sort();
    // One that can't be deleted stays for the next build.
    for (_, path) in old.iter().take(old.len().saturating_sub(linked.len() * 2)) {
        let _ = std::fs::remove_file(path);
    }
}
