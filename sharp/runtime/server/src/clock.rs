//! The time to within a tick of the kernel, a few milliseconds, which costs no read of the processor's own clock. A
//! second in a header and a deadline that is seconds away need no more.

use std::cell::Cell;
use std::time::Instant;

thread_local! {
    /// The tick this thread last read the clock in, and what it read.
    static LAST: Cell<Option<(u64, Instant)>> = const { Cell::new(None) };
}

/// The seconds since 1970.
#[cfg(target_os = "linux")]
pub(crate) fn seconds() -> u64 {
    read(libc::CLOCK_REALTIME_COARSE).0
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// The time, at most a tick ago.
#[cfg(target_os = "linux")]
pub(crate) fn now() -> Instant {
    let (seconds, rest) = read(libc::CLOCK_MONOTONIC_COARSE);
    let tick = seconds * 1_000_000_000 + rest;
    match LAST.get() {
        Some((last, instant)) if last == tick => instant,
        _ => {
            let instant = Instant::now();
            LAST.set(Some((tick, instant)));

            instant
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn now() -> Instant {
    LAST.set(None);

    Instant::now()
}

#[cfg(target_os = "linux")]
fn read(clock: libc::clockid_t) -> (u64, u64) {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the kernel writes the time to this frame's own value.
    unsafe { libc::clock_gettime(clock, &raw mut time) };

    (time.tv_sec.cast_unsigned(), time.tv_nsec.cast_unsigned())
}
