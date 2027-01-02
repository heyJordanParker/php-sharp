//! The process's streams, the body `Sharp.IO.SystemConsole` has in a native executable.

use std::cell::Cell;
use std::cell::RefCell;
use std::io::Write;

use crate::Warn;

/// Standard output and standard error.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod standard {
    use std::io::Stderr;
    use std::io::StdoutLock;

    pub(crate) type Output = StdoutLock<'static>;

    pub(crate) fn output() -> Output {
        std::io::stdout().lock()
    }

    pub(crate) fn errors() -> Stderr {
        std::io::stderr()
    }
}
#[cfg(target_arch = "wasm32")]
pub(crate) use crate::wasm::standard;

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
    log(|output| output.write_all(text));
}

/// Writes `value` to standard output in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_int(value: i64) {
    log(|output| output.write_all(itoa::Buffer::new().format(value).as_bytes()));
}

thread_local! {
    /// The hold on standard output while this thread writes a line in parts.
    static LINE: Cell<Option<standard::Output>> = const { Cell::new(None) };
}

/// Starts a line, so that no other thread writes into it until `sharp_console_end_line`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_begin_line() {
    LINE.set(Some(standard::output()));
}

/// Writes a newline where the line `breaks`, and sends it on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_end_line(breaks: bool) {
    let end: &[u8] = if breaks { b"\n" } else { b"" };
    log(|output| output.write_all(end).and_then(|()| output.flush()));
    LINE.take();
}

thread_local! {
    /// PHP's output buffers, the innermost last.
    static BUFFERS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The response of the request this thread answers.
    static PAGE: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Starts the response of a request, which holds what PHP writes until [`take_page`].
pub fn begin_page() {
    PAGE.set(Some(Vec::new()));
}

/// Ends the response of the request, and gives it.
#[must_use]
pub fn take_page() -> Vec<u8> {
    PAGE.take().unwrap_or_default()
}

/// What PHP has written for one request: its response and its open output buffers.
#[derive(Default)]
pub struct Output(Option<Vec<u8>>, Vec<Vec<u8>>);

/// Takes the running request's output off the thread.
#[must_use]
pub fn take_output() -> Output {
    Output(PAGE.take(), BUFFERS.take())
}

/// Gives the thread the output of the request that runs again.
pub fn put_output(output: Output) {
    PAGE.set(output.0);
    BUFFERS.set(output.1);
}

/// Writes what PHP writes: to the innermost output buffer, else to the response of the request this thread answers,
/// else to standard output.
pub fn write(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    buffered(true, written);
}

/// Writes what goes past the response, such as a line of `Console` or a warning: to the innermost output buffer, or to
/// standard output.
pub fn log(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    buffered(false, written);
}

fn buffered(answers: bool, written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    let written = BUFFERS.with_borrow_mut(|buffers| match buffers.last_mut() {
        Some(buffer) => written(buffer),
        None => PAGE.with_borrow_mut(|page| match page {
            Some(page) if answers => written(page),
            _ => written(&mut standard::output()),
        }),
    });
    if written.is_err() {
        end(b"error: IOException: Console.writeLine: standard output is closed");
    }
}

/// PHP's `ob_start` with no callback: what is written from now on is kept.
pub fn ob_start() {
    BUFFERS.with_borrow_mut(|buffers| buffers.push(Vec::new()));
}

/// PHP's `ob_get_level`.
#[must_use]
pub fn ob_get_level() -> i64 {
    BUFFERS.with_borrow(|buffers| buffers.len() as i64)
}

/// PHP's `ob_get_contents`, `None` where it returns false.
#[must_use]
pub fn ob_get_contents() -> Option<Vec<u8>> {
    BUFFERS.with_borrow(|buffers| buffers.last().cloned())
}

/// PHP's `ob_get_clean`: the innermost buffer's bytes, which ends it. `None` where it returns false.
#[must_use]
pub fn ob_get_clean() -> Option<Vec<u8>> {
    BUFFERS.with_borrow_mut(Vec::pop)
}

/// PHP's `ob_end_clean`, which drops the innermost buffer. False with a notice when there is none.
pub fn ob_end_clean(warn: &mut Warn<'_>) -> bool {
    let ended = ob_get_clean().is_some();
    if !ended {
        warn("ob_end_clean(): Failed to delete buffer. No buffer to delete");
    }

    ended
}

/// PHP's `ob_end_flush`, which writes the innermost buffer out. False with a notice when there is none.
pub fn ob_end_flush(warn: &mut Warn<'_>) -> bool {
    let Some(buffer) = ob_get_clean() else {
        warn("ob_end_flush(): Failed to delete and flush buffer. No buffer to delete or flush");
        return false;
    };
    write(|output| output.write_all(&buffer));

    true
}

/// Ends the process as an exception nothing catches does, with `message` on standard error.
pub(crate) fn end(message: &[u8]) -> ! {
    // With standard error closed too, the exit code alone tells.
    let _ = standard::errors().write_all(&[message, b"\n"].concat());
    crate::process::exit(101);
}

/// PHP's `flush`, which sends on what was written and no buffer of the program holds.
pub fn flush() {
    // A closed output takes nothing, as PHP's does.
    drop(standard::output().flush());
}
