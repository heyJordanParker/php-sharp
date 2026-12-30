//! What the allocator of a compiled program holds.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

unsafe extern "C" {
    fn mi_process_info(
        elapsed: *mut usize,
        user: *mut usize,
        system: *mut usize,
        resident: *mut usize,
        peak_resident: *mut usize,
        committed: *mut usize,
        peak_committed: *mut usize,
        faults: *mut usize,
    );
}

static PEAK_AT_RESET: AtomicUsize = AtomicUsize::new(0);
static PEAK_SINCE_RESET: AtomicUsize = AtomicUsize::new(0);

/// The bytes the allocator holds, and the most it held.
fn committed() -> (usize, usize) {
    let [mut held, mut most] = [0; 2];
    let [mut elapsed, mut user, mut system, mut resident, mut peak_resident, mut faults] = [0; 6];
    // SAFETY: each pointer is to a `usize` the call writes.
    unsafe {
        mi_process_info(
            &raw mut elapsed,
            &raw mut user,
            &raw mut system,
            &raw mut resident,
            &raw mut peak_resident,
            &raw mut held,
            &raw mut most,
            &raw mut faults,
        );
    }

    let (mapped, most_mapped) = crate::allocator::mapped();

    (held + mapped, most + most_mapped)
}

/// PHP's `memory_get_usage`.
#[must_use]
pub fn memory_get_usage() -> i64 {
    committed().0 as i64
}

/// PHP's `memory_get_peak_usage`.
#[must_use]
pub fn memory_get_peak_usage() -> i64 {
    let (held, most) = committed();
    if most > PEAK_AT_RESET.load(Ordering::Relaxed) {
        return most as i64;
    }

    PEAK_SINCE_RESET.fetch_max(held, Ordering::Relaxed).max(held) as i64
}

/// PHP's `memory_reset_peak_usage`.
pub fn memory_reset_peak_usage() {
    let (held, most) = committed();
    PEAK_AT_RESET.store(most, Ordering::Relaxed);
    PEAK_SINCE_RESET.store(held, Ordering::Relaxed);
}
