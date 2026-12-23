//! ext/standard/base64.c.

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// PHP's `base64_encode`.
#[must_use]
pub fn base64_encode(data: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let bits = (0..3).fold(0u32, |bits, at| (bits << 8) | u32::from(chunk.get(at).copied().unwrap_or(0)));
        for at in 0..4 {
            encoded.push(if at <= chunk.len() { ALPHABET[((bits >> (18 - 6 * at)) & 63) as usize] } else { b'=' });
        }
    }

    encoded
}

/// PHP's `base64_decode` in strict mode: it skips spaces, tabs and line breaks, and answers `None` for any other byte
/// outside the alphabet, for data after the padding, and for a wrong length.
#[must_use]
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut digits, mut padding) = (0u32, 0usize, 0usize);
    for &byte in text {
        let digit = match byte {
            b'=' => {
                padding += 1;
                continue;
            }
            b' ' | b'\t' | b'\n' | b'\r' => continue,
            _ => ALPHABET.iter().position(|&letter| letter == byte)? as u32,
        };
        if padding > 0 {
            return None;
        }
        bits = ((bits << 6) | digit) & 0x00FF_FFFF;
        digits += 1;
        if digits % 4 != 1 {
            decoded.push((bits >> (6 - (digits - 1) % 4 * 2)) as u8);
        }
    }
    let padded = padding == 0 || (padding <= 2 && (digits + padding).is_multiple_of(4));

    (digits % 4 != 1 && padded).then_some(decoded)
}
