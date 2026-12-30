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

unsafe extern "C" {
    fn sharp_split_runtime(
        machine: LLVMTargetMachineRef,
        path: *const c_char,
        object: *const c_char,
        inlined: *const c_char,
    ) -> *mut c_char;
    fn sharp_take_runtime(program: LLVMModuleRef, path: *const c_char) -> *mut c_char;
}

/// Splits the bitcode of a runtime into `object`, which holds all of it, and `inlined`, which holds what programs take
/// in. A program finds the second beside the runtime's archive, under the archive's name with `.bc`.
///
/// # Errors
///
/// Returns LLVM's message when it can't read the bitcode or write a file.
pub fn split(bitcode: &Path, object: &Path, inlined: &Path) -> Result<(), String> {
    let (_, machine) = super::machine()?;
    let [bitcode, object, inlined] = [bitcode, object, inlined].map(text);
    let (bitcode, object, inlined) = (bitcode?, object?, inlined?);

    // SAFETY: the machine is live, and each text ends in zero and outlives the call.
    said(unsafe { sharp_split_runtime(machine.as_mut_ptr(), bitcode.as_ptr(), object.as_ptr(), inlined.as_ptr()) })
}

/// Takes what `module` calls of the bitcode beside the `runtime` archive into it, where there is one.
pub(super) fn take(module: &Module<'_>, runtime: &Path) -> Result<(), String> {
    let code = runtime.with_extension("bc");
    if !code.exists() {
        return Ok(());
    }
    let code = text(&code)?;

    // SAFETY: the module is live, and the text ends in zero and outlives the call.
    said(unsafe { sharp_take_runtime(module.as_mut_ptr(), code.as_ptr()) })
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
