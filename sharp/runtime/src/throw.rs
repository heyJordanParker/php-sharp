//! An exception a program throws. Nothing catches one yet, so it ends the process.

/// Ends the process with the exception `length` bytes at `message` name.
///
/// # Safety
///
/// `message` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_throw(message: *const u8, length: usize) -> ! {
    // SAFETY: the caller's contract above.
    let message = unsafe { std::slice::from_raw_parts(message, length) };
    crate::console::end(&format!("Uncaught {}", String::from_utf8_lossy(message)));
}
