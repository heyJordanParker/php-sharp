//! The process's streams, the body `Sharp.IO.SystemConsole` has in a native executable.

use std::cell::RefCell;
use std::io::Write;
use std::sync::OnceLock;

use crate::Warn;
use crate::lines;
use crate::value::INT_MOST;
use crate::value::digits_in;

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
    let mut room = [0; INT_MOST];
    let digits = digits_in(&mut room, value);
    log(|output| output.write_all(digits));
}

thread_local! {
    /// The line that this thread writes in parts.
    static LINE: RefCell<Line> = const { RefCell::new(Line { begun: false, bytes: Vec::new() }) };
}

struct Line {
    begun: bool,
    bytes: Vec<u8>,
}

/// The most room that a line leaves for the next one.
const LONG: usize = 4096;

/// Starts a line, which goes to standard output as a whole at `sharp_console_end_line`, so no other thread writes into it.
///
/// The compiler takes a call of it to change nothing that a program sees, which its code inside of a program is not true
/// of.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn sharp_console_begin_line() {
    LINE.with_borrow_mut(|line| line.begun = true);
}

/// Ends the line, with a newline where it `breaks`, and sends it on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_end_line(breaks: bool) {
    if breaks {
        log(|output| output.write_all(b"\n"));
    }
    let is_taken = LINE.with_borrow_mut(|line| {
        line.begun = false;
        // A buffer of the program took all of it where there is one.
        let is_taken = line.bytes.is_empty() || lines::write(&line.bytes).is_ok();
        line.bytes.clear();
        if line.bytes.capacity() > LONG {
            line.bytes = Vec::new();
        }

        is_taken
    });
    if !is_taken {
        closed();
    }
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
    buffered(true, written, |written| {
        lines::after_echo(|| drop(std::io::stdout().lock().flush()));
        lines::send_kept().is_ok() && written(&mut std::io::stdout().lock()).is_ok()
    });
}

/// Writes what goes past the response, such as a line of `Console` or a warning: to the innermost output buffer, or to
/// standard output.
pub fn log(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    buffered(false, written, |written| {
        LINE.with_borrow_mut(|line| {
            if line.begun {
                return written(&mut line.bytes).is_ok();
            }
            let mut bytes = Vec::new();

            written(&mut bytes).is_ok() && lines::write(&bytes).is_ok()
        })
    });
}

/// `written` to where it goes before standard output, or what `sends` does with it, which says whether that took it.
fn buffered<W>(answers: bool, written: W, sends: impl FnOnce(W) -> bool)
where
    W: FnOnce(&mut dyn Write) -> std::io::Result<()>,
{
    let is_taken = BUFFERS.with_borrow_mut(|buffers| match buffers.last_mut() {
        Some(buffer) => written(buffer).is_ok(),
        None => PAGE.with_borrow_mut(|page| match page {
            Some(page) if answers => written(page).is_ok(),
            _ => sends(written),
        }),
    });
    if !is_taken {
        closed();
    }
}

/// Sends on the lines that are kept as the program ends, which tells it where standard output took no more.
pub(crate) fn end_lines() {
    if lines::send_kept().is_err() {
        closed();
    }
}

/// Ends the process where standard output takes no more.
pub(crate) fn closed() -> ! {
    end("error: IOException: Console.writeLine: standard output is closed")
}

/// Writes what the buffers hold that a program leaves open, once it opened one. A program that never does has no code for
/// it.
static LEFT_OPEN: OnceLock<fn()> = OnceLock::new();

/// Writes what the buffers hold that are open as the program ends.
pub(crate) fn end_buffers() {
    if let Some(end) = LEFT_OPEN.get() {
        end();
    }
}

/// PHP's `ob_start` with no callback: what is written from now on is kept.
pub fn ob_start() {
    LEFT_OPEN.get_or_init(|| {
        || {
            while let Some(held) = ob_get_clean() {
                write(|output| output.write_all(&held));
            }
        }
    });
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
pub(crate) fn end(message: &str) -> ! {
    // What the program wrote before comes first. With both closed, the exit code alone tells.
    drop(lines::send_kept());
    let _ = writeln!(std::io::stderr(), "{message}");
    crate::process::leave(101)
}

/// PHP's `flush`, which sends on what was written and no buffer of the program holds.
pub fn flush() {
    // A closed output takes nothing, as PHP's does.
    drop(lines::send_all());
}
