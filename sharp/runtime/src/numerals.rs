//! The digits of a `float`.

/// `value` without its sign as `d.ddde-7`, in `precision` digits, or in the fewest that read back as it.
pub fn scientific(value: f64, precision: Option<usize>) -> String {
    match precision {
        Some(precision) => format!("{:.*e}", precision - 1, value.abs()),
        None => format!("{:e}", value.abs()),
    }
}

/// The `float` nearest to the number `text` writes in digits.
pub fn read(text: &str) -> Option<f64> {
    text.parse().ok()
}

/// Where [`plain`] writes a number.
pub type Room = zmij::Buffer;

/// `value` in the fewest digits that read back as it, as the plain decimal PHP writes, or none where PHP writes it with
/// an exponent.
pub fn plain(value: f64, room: &mut Room) -> Option<&[u8]> {
    (1e-4..1e15).contains(&value.abs()).then(|| room.format_finite(value).as_bytes())
}
