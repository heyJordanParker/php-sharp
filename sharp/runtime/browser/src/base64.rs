//! PHP's `base64_encode` and `base64_decode`.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(text: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len().div_ceil(3) * 4);
    for group in text.chunks(3) {
        let held = [group[0], group.get(1).copied().unwrap_or(0), group.get(2).copied().unwrap_or(0)];
        let bits = u32::from(held[0]) << 16 | u32::from(held[1]) << 8 | u32::from(held[2]);
        for place in 0..4 {
            let letter = LETTERS[(bits >> (18 - 6 * place) & 63) as usize];
            written.push(if place <= group.len() { letter } else { b'=' });
        }
    }

    written
}

/// Reads strictly, as PHP does where it is asked to.
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    let mut written = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held, mut padding, mut letters) = (0u32, 0, 0, 0usize);
    for &byte in text {
        let value = match LETTERS.iter().position(|letter| *letter == byte) {
            Some(value) if padding == 0 => value as u32,
            Some(_) => return None,
            None if byte == b'=' => {
                padding += 1;
                continue;
            }
            None if byte.is_ascii_whitespace() => continue,
            None => return None,
        };
        letters += 1;
        bits = bits << 6 | value;
        held += 6;
        if held >= 8 {
            held -= 8;
            written.push((bits >> held) as u8);
        }
    }
    if letters % 4 == 1 || padding > 0 && (padding > 2 || (letters + padding) % 4 != 0) {
        return None;
    }

    Some(written)
}
