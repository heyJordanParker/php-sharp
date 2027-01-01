//! `Console` in a page, which writes to the browser's console, a line at a time.

use std::cell::RefCell;
use std::io::Write;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes a line to the browser's console: as an error where `kind` is 1.
    #[link_name = "log"]
    fn write_log(text: *const u8, length: usize, kind: u32);
}

thread_local! {
    static LINE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

pub fn say(text: &[u8], kind: u32) {
    // SAFETY: the browser reads the text before the call returns.
    unsafe { write_log(text.as_ptr(), text.len(), kind) };
}

/// Adds `length` bytes at `text` to the line.
///
/// # Safety
///
/// `text` points at `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_console_write(text: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    LINE.with_borrow_mut(|line| line.extend_from_slice(text));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_int(value: i64) {
    LINE.with_borrow_mut(|line| line.extend_from_slice(itoa::Buffer::new().format(value).as_bytes()));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_begin_line() {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_end_line() {
    LINE.with_borrow_mut(|line| {
        say(line, 0);
        line.clear();
    });
}

/// Writes what a checked example claims, and what PHP logs, which no page does.
pub fn write(_: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {}

pub fn log(_: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {}

/// Stops the page's code with a message, which no code catches.
pub fn end(message: &str) -> ! {
    say(message.as_bytes(), 1);
    std::process::abort()
}
