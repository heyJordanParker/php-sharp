//! A float as its decimal digits, and digits as the float nearest to them, as Rust's own library has them. Its code is
//! larger than most modules, so wasm/digits.rs takes this one's place there.

use std::io::Result;
use std::io::Write;

/// Writes the float, which is finite, with so many digits after the first, as `d.ddde-7`, rounded half to even.
pub(crate) fn scientific(out: &mut dyn Write, value: f64, precision: usize) -> Result<()> {
    write!(out, "{value:.precision$e}")
}

/// Writes the float, which is finite, with so many digits after its point, rounded half to even.
pub(crate) fn fixed(out: &mut dyn Write, value: f64, precision: usize) -> Result<()> {
    write!(out, "{value:.precision$}")
}

/// The float nearest to the decimal number, or none where the text is not one.
pub(crate) fn read(number: &str) -> Option<f64> {
    number.parse().ok()
}
