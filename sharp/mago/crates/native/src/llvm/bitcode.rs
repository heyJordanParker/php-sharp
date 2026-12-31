//! The runtime's bitcode. A program takes the small functions of it that it calls into its own code before LLVM
//! optimizes it, so such a call costs what a call of the program's own code does. `src/bitcode.cpp` does both.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::path::Path;

use inkwell::llvm_sys::core::LLVMDisposeMessage;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::llvm_sys::target_machine::LLVMTargetMachineRef;
use inkwell::module::Module;
use inkwell::targets::TargetMachine;

unsafe extern "C" {
    fn sharp_split_runtime(
        machine: LLVMTargetMachineRef,
        path: *const c_char,
        object: *const c_char,
        ending: *const c_char,
        inlined: *const c_char,
    ) -> *mut c_char;
    fn sharp_optimize(machine: LLVMTargetMachineRef, program: LLVMModuleRef, path: *const c_char) -> *mut c_char;
}

/// Splits the bitcode of a runtime into `object`, which holds all of it, `ending`, which holds all of it for a program a
/// panic ends where it stands, and `inlined`, which holds what programs inline.
///
/// A program finds the last beside the runtime's archive, under the archive's name with `.bc`.
///
/// # Errors
///
/// Returns LLVM's message when it can't read the bitcode or write a file.
pub fn split(bitcode: &Path, object: &Path, ending: &Path, inlined: &Path) -> Result<(), String> {
    let (_, machine) = super::machine()?;
    let [bitcode, object, ending, inlined] = [bitcode, object, ending, inlined].map(text);
    let (bitcode, object, ending, inlined) = (bitcode?, object?, ending?, inlined?);

    // SAFETY: the machine is live, and each text ends in zero and outlives the call.
    said(unsafe {
        sharp_split_runtime(machine.as_mut_ptr(), bitcode.as_ptr(), object.as_ptr(), ending.as_ptr(), inlined.as_ptr())
    })
}

/// Optimizes `module`, with what it calls of the bitcode beside the `runtime` archive, where there is one.
pub(super) fn optimize(module: &Module<'_>, machine: &TargetMachine, runtime: &Path) -> Result<(), String> {
    let code = runtime.with_extension("bc");
    let code = if code.exists() { Some(text(&code)?) } else { None };
    let path = code.as_ref().map_or(std::ptr::null(), |code| code.as_ptr());

    // SAFETY: the module and the machine are live, and the text ends in zero and outlives the call.
    said(unsafe { sharp_optimize(machine.as_mut_ptr(), module.as_mut_ptr(), path) })
}

fn text(path: &Path) -> Result<CString, String> {
    CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "A path holds a zero byte.".to_owned())
}

/// What a call that gives null, or the message of its failure, came to.
fn said(message: *mut c_char) -> Result<(), String> {
    if message.is_null() {
        return Ok(());
    }
    // SAFETY: a failure is a text that ends in zero.
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();
    // SAFETY: LLVM made the text, and nothing reads it after this.
    unsafe { LLVMDisposeMessage(message) };

    Err(text)
}
