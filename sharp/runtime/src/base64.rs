//! ext/standard/base64.c.

use base64_simd::STANDARD;

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The digit each byte writes, and 64 for a byte outside the alphabet.
const DIGITS: [u8; 256] = {
    let mut digits = [64; 256];
    let mut digit = 0;
    while digit < ALPHABET.len() {
        digits[ALPHABET[digit] as usize] = digit as u8;
        digit += 1;
    }

    digits
};

/// PHP's `base64_encode`.
#[must_use]
pub fn base64_encode(data: &[u8]) -> Vec<u8> {
    STANDARD.encode_type::<Vec<u8>>(data)
}

/// PHP's `base64_decode` in strict mode: it skips spaces, tabs and line breaks, and answers `None` for any other byte
/// outside the alphabet, for data after the padding, and for a wrong length.
#[must_use]
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    // Padded text with nothing to skip decodes in SIMD. PHP also takes space and missing padding.
    STANDARD.decode_type::<Vec<u8>>(text).ok().or_else(|| base64_decode_loose(text))
}

fn base64_decode_loose(text: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut digits, mut padding) = (0u32, 0usize, 0usize);
    for &byte in text {
        let digit = DIGITS[usize::from(byte)];
        if digit == 64 {
            match byte {
                b'=' => padding += 1,
                b' ' | b'\t' | b'\n' | b'\r' => {}
                _ => return None,
            }
            continue;
        }
        if padding > 0 {
            return None;
        }
        bits = ((bits << 6) | u32::from(digit)) & 0x00FF_FFFF;
        digits += 1;
        if digits % 4 != 1 {
            decoded.push((bits >> (6 - (digits - 1) % 4 * 2)) as u8);
        }
    }
    let padded = padding == 0 || (padding <= 2 && (digits + padding).is_multiple_of(4));

    (digits % 4 != 1 && padded).then_some(decoded)
}
