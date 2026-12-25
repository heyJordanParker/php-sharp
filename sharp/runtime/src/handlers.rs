//! PHP's error and exception handlers, which `set_error_handler` and `set_exception_handler` keep.

use std::cell::Cell;
use std::cell::RefCell;
use std::io::Write as _;

use crate::console;
use crate::ini;
use crate::mixed::Mixed;
use crate::names;

pub const E_WARNING: i64 = 2;
pub const E_USER_ERROR: i64 = 256;
pub const E_USER_WARNING: i64 = 512;
pub const E_USER_NOTICE: i64 = 1024;
pub const E_USER_DEPRECATED: i64 = 0x4000;

thread_local! {
    /// Each error handler set and the levels it takes, the one in use last. A null one takes nothing.
    static ERRORS: RefCell<Vec<(Mixed, i64)>> = const { RefCell::new(Vec::new()) };
    /// Each exception handler set, the one in use last.
    static EXCEPTIONS: RefCell<Vec<Mixed>> = const { RefCell::new(Vec::new()) };
    /// Whether an error handler runs, during which PHP has none.
    static HANDLING: Cell<bool> = const { Cell::new(false) };
}

/// PHP's `get_error_handler`.
#[must_use]
pub fn get_error_handler() -> Mixed {
    ERRORS.with_borrow(|set| set.last().map_or(Mixed::Null, |(handler, _)| handler.clone()))
}

/// PHP's `set_error_handler`, which gives the handler it takes the place of.
#[must_use = "PHP gives the handler it replaces"]
pub fn set_error_handler(handler: Mixed, levels: i64) -> Mixed {
    let was = get_error_handler();
    ERRORS.with_borrow_mut(|set| set.push((handler, levels)));

    was
}

/// PHP's `restore_error_handler`.
pub fn restore_error_handler() {
    // The handler drops once the list is free again, since its destructor may set one.
    let dropped = ERRORS.with_borrow_mut(Vec::pop);
    drop(dropped);
}

/// PHP's `get_exception_handler`.
#[must_use]
pub fn get_exception_handler() -> Mixed {
    EXCEPTIONS.with_borrow(|set| set.last().cloned().unwrap_or(Mixed::Null))
}

/// PHP's `set_exception_handler`, which gives the handler it takes the place of.
#[must_use = "PHP gives the handler it replaces"]
pub fn set_exception_handler(handler: Mixed) -> Mixed {
    let was = get_exception_handler();
    EXCEPTIONS.with_borrow_mut(|set| set.push(handler));

    was
}

/// PHP's `restore_exception_handler`.
pub fn restore_exception_handler() {
    let dropped = EXCEPTIONS.with_borrow_mut(Vec::pop);
    drop(dropped);
}

/// Gives an error of `level` to the handler that takes it, and otherwise writes it as PHP does, where
/// `error_reporting` asks for its level.
pub fn report(level: i64, message: &str, file: &[u8], line: i64) {
    if !HANDLING.get() {
        let handler = ERRORS.with_borrow(|set| {
            set.last()
                .filter(|(handler, levels)| !matches!(handler, Mixed::Null) && levels & level != 0)
                .map(|(handler, _)| handler.clone())
        });
        if let Some(handler) = handler {
            HANDLING.set(true);
            let given = vec![Mixed::Int(level), Mixed::text(message.as_bytes()), Mixed::text(file), Mixed::Int(line)];
            let answer = names::call_value(&handler, given);
            HANDLING.set(false);
            // Only `false` asks for PHP's own report.
            if crate::throw::throwing() || !matches!(answer, Some(Mixed::Bool(false))) {
                return;
            }
        }
    }
    if ini::error_reporting(None) & level == 0 {
        return;
    }
    let kind = match level {
        E_USER_NOTICE => "Notice",
        E_USER_DEPRECATED => "Deprecated",
        _ => "Warning",
    };
    console::write(|output| {
        write!(output, "\n{kind}: {message} in ")?;
        output.write_all(file)?;
        writeln!(output, " on line {line}")
    });
}

/// Gives the exception no code catches to the handler set for it, and ends the program as PHP does once the handler
/// returns. It returns where no handler is set.
pub(crate) fn uncaught(exception: impl FnOnce() -> Mixed) {
    // The handler leaves the list, so an exception it throws is not its to take.
    let handler = EXCEPTIONS.with_borrow_mut(Vec::pop);
    let Some(handler) = handler.filter(|handler| !matches!(handler, Mixed::Null)) else {
        return;
    };
    drop(names::call_value(&handler, vec![exception()]));
    if crate::throw::throwing() {
        return;
    }
    while let Some(held) = console::ob_get_clean() {
        console::write(|output| output.write_all(&held));
    }
    // With standard output closed, there is nothing to tell it.
    let _ = std::io::stdout().flush();
    #[expect(clippy::exit, reason = "PHP ends the program once the handler of an uncaught exception returns")]
    std::process::exit(0);
}
