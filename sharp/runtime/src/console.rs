//! The process's streams, the body `Sharp.IO.SystemConsole` has in a native executable.

use std::borrow::Cow;
use std::cell::RefCell;
use std::io::BufRead;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::mem::MaybeUninit;

use crate::Warn;
use crate::process::posix_isatty;
use crate::value::Text;
use crate::value::copy_to;
use crate::value::decimal_length;
use crate::value::write_decimal;

/// The most bytes of a line that are put together on the stack.
const LINE: usize = 1024;

/// Writes a line and a newline to standard output at once, so no other thread writes into it, and sends it on.
///
/// A part of the line is two words: where a text's bytes are and how many, or an `int` and -1. A closed standard output ends
/// the process with the exit code of an uncaught exception.
///
/// # Safety
///
/// `parts` points at `count` parts, and the bytes of each text stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_console_write_line(parts: *const [u64; 2], count: usize) {
    // SAFETY: the caller's contract above.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    let length = |[word, length]: [u64; 2]| match length {
        u64::MAX => decimal_length(word.cast_signed()),
        length => length as usize,
    };
    let whole = parts.iter().map(|part| length(*part)).sum::<usize>() + 1;
    let mut short = [MaybeUninit::<u8>::uninit(); LINE];
    let mut long = Vec::new();
    let room = if whole <= LINE {
        short.as_mut_ptr().cast::<u8>()
    } else {
        long.reserve_exact(whole);
        long.as_mut_ptr()
    };
    let mut at = room;
    for part in parts {
        let [word, kind] = *part;
        let length = length(*part);
        if kind == u64::MAX {
            // SAFETY: the room takes the length of every part.
            unsafe { write_decimal(word.cast_signed(), at, length) };
        } else {
            let start = std::ptr::with_exposed_provenance(word as usize);
            // SAFETY: the caller's contract above.
            let text = unsafe { std::slice::from_raw_parts(start, length) };
            let text = styled(1, text);
            // SAFETY: as above. A text without its styles is no longer than with them.
            unsafe { copy_to(at, &text) };
            // SAFETY: as above.
            at = unsafe { at.add(text.len()) };
            continue;
        }
        // SAFETY: as above.
        at = unsafe { at.add(length) };
    }
    // SAFETY: the room takes the newline too.
    unsafe { at.write(b'\n') };
    // SAFETY: both are in the room.
    let written = unsafe { at.offset_from_unsigned(room) } + 1;
    // SAFETY: each byte up to the newline was written.
    let line = unsafe { std::slice::from_raw_parts(room, written) };
    log(|output| output.write_all(line).and_then(|()| output.flush()));
}

/// Writes `text` to standard output, and sends it on: `Console.write`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_text(text: ManuallyDrop<Text>) -> bool {
    buffered(false, "write", |output| output.write_all(&styled(1, &text)).and_then(|()| output.flush()));

    true
}

/// Writes `bytes` to standard output as they are: `Console.writeBytes`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_bytes(bytes: ManuallyDrop<Text>) -> bool {
    buffered(false, "writeBytes", |output| output.write_all(&bytes).and_then(|()| output.flush()));

    true
}

/// `text` as the stream `descriptor` takes it: without its styles where that is no terminal, or `NO_COLOR` is set.
fn styled(descriptor: i64, text: &[u8]) -> Cow<'_, [u8]> {
    if !text.contains(&0x1b)
        || posix_isatty(descriptor) && std::env::var_os("NO_COLOR").is_none_or(|set| set.is_empty())
    {
        return Cow::Borrowed(text);
    }
    let mut plain = Vec::with_capacity(text.len());
    let mut left = text;
    while let Some((&first, rest)) = left.split_first() {
        // A style is `ESC [`, numbers and `;`, and `m`.
        let style = left.strip_prefix(b"\x1b[").and_then(|parameters| {
            let end = parameters.iter().position(|byte| !byte.is_ascii_digit() && *byte != b';')?;

            parameters.get(end..)?.strip_prefix(b"m")
        });
        match style {
            Some(after) => left = after,
            None => {
                plain.push(first);
                left = rest;
            }
        }
    }

    Cow::Owned(plain)
}

/// Writes `text` to standard error: `Console.writeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_write_error(text: ManuallyDrop<Text>) -> bool {
    if std::io::stderr().lock().write_all(&styled(2, &text)).is_err() {
        end("error: IOException: Console.writeError: standard error is closed");
    }

    true
}

/// The next line of `input` without what ends it, or none once `input` ended. An input that can't be read has ended.
pub fn read_line(input: &mut dyn BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    if input.read_until(b'\n', &mut line).unwrap_or(0) == 0 {
        return None;
    }
    while matches!(line.last(), Some(b'\n' | b'\r')) {
        line.pop();
    }

    Some(line)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_input_is_redirected() -> bool {
    !posix_isatty(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_output_is_redirected() -> bool {
    !posix_isatty(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_console_error_is_redirected() -> bool {
    !posix_isatty(2)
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
    buffered(true, "writeLine", written);
}

/// Writes what goes past the response, such as a line of `Console` or a warning: to the innermost output buffer, or to
/// standard output.
pub fn log(written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    buffered(false, "writeLine", written);
}

fn buffered(answers: bool, member: &str, written: impl FnOnce(&mut dyn Write) -> std::io::Result<()>) {
    let written = BUFFERS.with_borrow_mut(|buffers| match buffers.last_mut() {
        Some(buffer) => written(buffer),
        None => PAGE.with_borrow_mut(|page| match page {
            Some(page) if answers => written(page),
            _ => written(&mut std::io::stdout().lock()),
        }),
    });
    if written.is_err() {
        end(&format!("error: IOException: Console.{member}: standard output is closed"));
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
pub(crate) fn end(message: &str) -> ! {
    // With standard error closed too, the exit code alone tells.
    let _ = writeln!(std::io::stderr(), "{message}");
    #[expect(clippy::exit, reason = "an uncaught exception ends the program, and no caller can handle it")]
    std::process::exit(101);
}

/// PHP's `flush`, which sends on what was written and no buffer of the program holds.
pub fn flush() {
    // A closed output takes nothing, as PHP's does.
    drop(std::io::stdout().lock().flush());
}
