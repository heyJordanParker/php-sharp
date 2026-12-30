//! What the allocator of a compiled program holds.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use crate::heap::held;

static PEAK_AT_RESET: AtomicUsize = AtomicUsize::new(0);
static PEAK_SINCE_RESET: AtomicUsize = AtomicUsize::new(0);

/// PHP's `memory_get_usage`.
#[must_use]
pub fn memory_get_usage() -> i64 {
    held().0 as i64
}

/// PHP's `memory_get_peak_usage`.
#[must_use]
pub fn memory_get_peak_usage() -> i64 {
    let (now, most) = held();
    if most > PEAK_AT_RESET.load(Ordering::Relaxed) {
        return most as i64;
    }

    PEAK_SINCE_RESET.fetch_max(now, Ordering::Relaxed).max(now) as i64
}

/// PHP's `memory_reset_peak_usage`.
pub fn memory_reset_peak_usage() {
    let (now, most) = held();
    PEAK_AT_RESET.store(most, Ordering::Relaxed);
    PEAK_SINCE_RESET.store(now, Ordering::Relaxed);
}
