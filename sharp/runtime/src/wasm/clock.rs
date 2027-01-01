//! `time` and `hrtime`, from the clocks of the module's host.

#![expect(clippy::float_arithmetic, reason = "the host counts time in milliseconds of any fraction")]

use std::time::Duration;

use crate::wasm::host;

/// How long it is since 1970 began, and nothing before it.
#[must_use]
pub fn since_1970() -> Duration {
    Duration::try_from_secs_f64(host::now() / 1000.0).unwrap_or_default()
}

/// Waits so long.
pub fn sleep(longest: Duration) {
    host::sleep(longest.as_secs_f64() * 1000.0);
}

/// PHP's `time`: the seconds since 1970.
#[must_use]
pub fn time() -> i64 {
    (host::now() / 1000.0).floor() as i64
}

/// PHP's `hrtime(true)`: the nanoseconds of a clock that never goes back.
#[must_use]
pub fn hrtime() -> i64 {
    (host::monotonic() * 1_000_000.0) as i64
}

/// A time of the clock that never goes back, in place of std's, which a module has none of.
#[derive(Clone, Copy)]
pub(crate) struct Instant(f64);

impl Instant {
    pub(crate) fn now() -> Self {
        Self(host::monotonic())
    }

    pub(crate) fn elapsed(&self) -> Duration {
        Duration::try_from_secs_f64((host::monotonic() - self.0) / 1000.0).unwrap_or_default()
    }
}
