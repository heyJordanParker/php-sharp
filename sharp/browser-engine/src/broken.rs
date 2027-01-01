//! Keeps a fault of the browser to the one page it happened in. Its test fails with what broke and where, and every
//! other page goes on.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

thread_local! {
    static LAST: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Notes each fault instead of printing it.
pub fn keep() {
    std::panic::set_hook(Box::new(|fault| {
        let why = fault.payload_as_str().unwrap_or("it gave no reason");
        let place = fault.location().map_or_else(String::new, |place| format!(" at {}:{}", place.file(), place.line()));
        let told = format!("PHP#'s browser broke{place}, which is a bug of its own: {why}");
        LAST.with_borrow_mut(|last| last.get_or_insert(told).len());
    }));
}

pub fn take() -> Option<String> {
    LAST.take()
}

/// Runs what a script called, and ends the script when it broke.
pub fn called(isolate: v8::IsolateHandle, run: impl FnOnce()) {
    if catch_unwind(AssertUnwindSafe(run)).is_err() {
        isolate.terminate_execution();
    }
}

/// Runs a command of a test.
pub fn caught<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let done = catch_unwind(AssertUnwindSafe(run));
    match take() {
        Some(told) => Err(told),
        None => done.unwrap_or_else(|_| Err("PHP#'s browser broke, which is a bug of its own".to_owned())),
    }
}
