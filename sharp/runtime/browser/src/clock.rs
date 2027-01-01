//! The browser's clock.

use std::time::Duration;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// The milliseconds since the page opened.
    safe fn now() -> f64;
}

/// A moment, as the standard library's `Instant`, which a browser has none of.
#[derive(Debug, Clone, Copy)]
pub struct Instant(f64);

impl Instant {
    pub fn now() -> Self {
        Self(now())
    }

    pub fn elapsed(&self) -> Duration {
        Duration::from_secs_f64((now() - self.0).max(0.0) / 1000.0)
    }
}

pub fn milliseconds() -> f64 {
    now()
}

/// The nanoseconds since the page opened.
pub fn hrtime() -> i64 {
    (now() * 1_000_000.0) as i64
}
