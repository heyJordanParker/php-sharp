//! Floats as text, which the browser writes and reads.

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes the number as `d.ddde-7` with `digits` digits, or the fewest that read back as it for 0, to `out`, and
    /// gives how many bytes it wrote.
    safe fn write_number(number: f64, digits: usize, out: *mut u8) -> usize;
    /// Writes the number as PHP does with `digits` digits, or with the fewest for 0, as [`write_number`] does.
    safe fn write_float(number: f64, digits: usize, out: *mut u8) -> usize;
    safe fn read_number(text: *const u8, length: usize) -> f64;
}

/// Writes `value` as `d.ddde-7`, with `precision` digits or the fewest that read back as it, and gives its length.
pub(crate) fn scientific(value: f64, precision: Option<usize>, written: &mut [u8; 64]) -> usize {
    write_number(value, precision.unwrap_or(0), written.as_mut_ptr())
}

/// `value` as PHP writes it, with `precision` digits or the fewest that read back as it.
pub(crate) fn float_text(value: f64, precision: Option<usize>) -> Vec<u8> {
    let mut written = vec![0; 64];
    let length = write_float(value, precision.unwrap_or(0), written.as_mut_ptr());
    written.truncate(length);

    written
}

/// The float a number's text says.
#[allow(clippy::unnecessary_wraps, reason = "the server's gives none for a text that is no number")]
pub(crate) fn read_float(text: &str) -> Option<f64> {
    Some(read_number(text.as_ptr(), text.len()))
}
