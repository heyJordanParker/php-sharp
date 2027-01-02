//! Whether the request a thread answers has to end.
//!
//! A web program's compiled code and its interpreter ask at
//! each function and each turn of a loop. Nothing else sets it. A request also ends where its code calls `exit`.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::parallel;

thread_local! {
    /// Whether the request this thread answers has to end.
    pub static ENDED: AtomicBool = const { AtomicBool::new(false) };
    /// Whether the request this thread answers called `exit`, and is on its way out.
    static EXITING: Cell<bool> = const { Cell::new(false) };
}

/// Whether the program answers requests, so `exit` ends a request and not the program.
static SERVING: AtomicBool = AtomicBool::new(false);

/// Says that the program answers requests from here on.
pub fn serve() {
    SERVING.store(true, Ordering::Relaxed);
    parallel::thread_starts();
}

#[must_use]
pub fn serving() -> bool {
    SERVING.load(Ordering::Relaxed)
}

/// Whether this thread's request is on its way out of an `exit`.
///
/// No `catch` and no `finally` sees it.
#[must_use]
pub fn exiting() -> bool {
    EXITING.get()
}

pub fn set_exiting(value: bool) {
    EXITING.set(value);
}

/// How many threads answer a request that has to end, which compiled code reads.
#[unsafe(export_name = "sharp_ending")]
pub static SHARP_ENDING: AtomicUsize = AtomicUsize::new(0);

/// Whether the request this thread answers has to end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_ended() -> bool {
    ENDED.with(|ended| ended.load(Ordering::Relaxed))
}

/// Ends the request of the thread that `ended` belongs to, or clears what ended its last one.
pub fn set_ended(ended: &AtomicBool, value: bool) {
    if ended.swap(value, Ordering::Relaxed) == value {
        return;
    }
    if value {
        SHARP_ENDING.fetch_add(1, Ordering::Relaxed);
    } else {
        SHARP_ENDING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether this thread's request has to end, read from one word while no request does.
#[inline]
#[must_use]
pub fn asked() -> bool {
    SHARP_ENDING.load(Ordering::Relaxed) != 0 && sharp_request_ended()
}
