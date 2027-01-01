//! The digits of a `float`, which the browser writes and reads: what Rust does it with takes as many bytes as the rest
//! of a small page.

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes the number in so many digits, or for 0 in the fewest that read back as it, and gives how many bytes that
    /// takes, for `read_held`.
    safe fn digits(value: f64, precision: u32) -> usize;
    fn float(text: *const u8, length: usize) -> f64;
    #[link_name = "read"]
    fn read_held(into: *mut u8);
}

/// The most digits JavaScript writes.
const MOST: usize = 101;

/// `value` without its sign as `d.ddde-7`, in `precision` digits, or in the fewest that read back as it.
pub fn scientific(value: f64, precision: Option<usize>) -> String {
    let length = digits(value.abs(), precision.map_or(0, |precision| precision.min(MOST)) as u32);
    let mut written = vec![0; length];
    // SAFETY: the browser writes the bytes it counted.
    unsafe { read_held(written.as_mut_ptr()) };

    String::from_utf8(written).unwrap_or_default()
}

/// The `float` nearest to the number `text` writes in digits.
pub fn read(text: &str) -> Option<f64> {
    let written = |byte: u8| byte.is_ascii_digit() || matches!(byte, b'+' | b'-' | b'.' | b'e' | b'E');
    if text.is_empty() || !text.bytes().all(written) {
        return None;
    }
    // SAFETY: the browser reads the text before the call returns.
    let value = unsafe { float(text.as_ptr(), text.len()) };

    (!value.is_nan()).then_some(value)
}

/// Where sharp/runtime's `plain` writes a number.
pub struct Room;

impl Room {
    pub fn new() -> Self {
        Self
    }
}

/// None, as `number::float_text` writes each number here.
pub fn plain(_: f64, _: &mut Room) -> Option<&[u8]> {
    None
}
