//! `time` and `hrtime`.

use std::time::SystemTime;
use std::time::UNIX_EPOCH;

/// PHP's `time`: the seconds since 1970.
#[must_use]
pub fn time() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(since) => since.as_secs() as i64,
        Err(before) => -(before.duration().as_secs() as i64),
    }
}

/// The clock Zend/zend_hrtime.h reads.
#[cfg(target_vendor = "apple")]
const MONOTONIC: libc::clockid_t = libc::CLOCK_UPTIME_RAW;
#[cfg(not(target_vendor = "apple"))]
const MONOTONIC: libc::clockid_t = libc::CLOCK_MONOTONIC;

/// PHP's `hrtime(true)`: the nanoseconds of a clock that never goes back.
#[must_use]
pub fn hrtime() -> i64 {
    let mut now = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the call writes only `now`.
    if unsafe { libc::clock_gettime(MONOTONIC, &raw mut now) } != 0 {
        return 0;
    }

    now.tv_sec.saturating_mul(1_000_000_000).saturating_add(now.tv_nsec)
}
