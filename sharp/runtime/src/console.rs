//! The process's streams, the body `Sharp.IO.SystemConsole` has in a native executable.

use std::io::Write;

/// Writes `length` bytes at `text` to standard output. A closed standard output ends the process with the exit code of
/// an uncaught exception.
///
/// # Safety
///
/// `text` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_console_write(text: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    write(|output| output.write_all(text));
}

/// Writes `value` to standard output in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_int(value: i64) {
    write(|output| write!(output, "{value}"));
}

/// Writes a newline to standard output, and sends the line on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_end_line() {
    write(|output| output.write_all(b"\n").and_then(|()| output.flush()));
}

pub(crate) fn write(written: impl FnOnce(&mut std::io::StdoutLock<'static>) -> std::io::Result<()>) {
    if written(&mut std::io::stdout().lock()).is_err() {
        end("error: IOException: Console.writeLine: standard output is closed");
    }
}

/// Ends the process as an exception nothing catches does, with `message` on standard error.
pub(crate) fn end(message: &str) -> ! {
    // With standard error closed too, the exit code alone tells.
    let _ = writeln!(std::io::stderr(), "{message}");
    #[expect(clippy::exit, reason = "an uncaught exception ends the program, and no caller can handle it")]
    std::process::exit(101);
}
