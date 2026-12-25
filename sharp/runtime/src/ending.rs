//! Whether the request a thread answers has to end, which a web program's compiled code and its interpreter ask at
//! each function and each turn of a loop. Nothing else sets it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

thread_local! {
    /// Whether the request this thread answers has to end.
    pub static ENDED: AtomicBool = const { AtomicBool::new(false) };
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
