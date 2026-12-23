//! The process's streams, the body `Sharp.IO.SystemConsole` has in a native executable.

use std::io::Write;

/// Writes `length` bytes at `text` to standard output, then a newline. A closed standard output ends the process with
/// the exit code of an uncaught exception.
///
/// # Safety
///
/// `text` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_console_write_line(text: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    let mut output = std::io::stdout().lock();
    if output.write_all(text).and_then(|()| output.write_all(b"\n")).and_then(|()| output.flush()).is_err() {
        // With standard error closed too, the exit code alone tells.
        let _ = writeln!(std::io::stderr(), "Sharp.IOException: Console.writeLine: standard output is closed");
        #[expect(clippy::exit, reason = "an uncaught exception ends the program, and no caller can handle it")]
        std::process::exit(255);
    }
}
