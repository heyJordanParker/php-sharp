//! The page's console, the body `Sharp.IO.SystemConsole` has in the browser.

use std::cell::RefCell;
use std::io::Write;

use crate::words::Size;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes a line to the browser's console.
    #[link_name = "log"]
    safe fn log_line(text: *const u8, length: usize);
    /// Ends the program, as an exception no code catches does.
    safe fn end_with(text: *const u8, length: usize) -> !;
}

thread_local! {
    /// What the program wrote after its last newline, since the browser's console takes whole lines.
    static LINE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn put(text: &[u8]) {
    LINE.with_borrow_mut(|line| {
        line.extend_from_slice(text);
        if let Some(end) = memchr::memrchr(b'\n', line) {
            log_line(line.as_ptr(), end);
            line.drain(..=end);
        }
    });
}

/// Writes what PHP writes, as natively.
pub fn write(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    log_written(written);
}

/// Writes a line of `Console` or a warning, as natively.
pub fn log(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    log_written(written);
}

fn log_written(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    let mut held = Vec::new();
    // A `Vec` takes every write.
    drop(written(&mut held));
    put(&held);
}

/// Writes `length` bytes at `text`.
///
/// # Safety
///
/// `text` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_console_write(text: *const u8, length: Size) {
    // SAFETY: the caller's contract above.
    put(unsafe { std::slice::from_raw_parts(text, length.get()) });
}

/// Writes `value` in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_int(value: i64) {
    put(itoa::Buffer::new().format(value).as_bytes());
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_begin_line() {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_end_line() {
    put(b"\n");
}

/// Ends the program as an exception nothing catches does, with `message`.
pub(crate) fn end(message: &str) -> ! {
    end_with(message.as_ptr(), message.len())
}
