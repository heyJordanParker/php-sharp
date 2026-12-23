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
    #[cfg(target_arch = "aarch64")]
    if data.len() >= neon::DECODED {
        // SAFETY: every aarch64 target has NEON.
        return unsafe { neon::encode(data) };
    }

    STANDARD.encode_type::<Vec<u8>>(data)
}

/// PHP's `base64_decode` in strict mode: it skips spaces, tabs and line breaks, and answers `None` for any other byte
/// outside the alphabet, for data after the padding, and for a wrong length.
#[must_use]
pub fn base64_decode(text: &[u8]) -> Option<Vec<u8>> {
    #[cfg(target_arch = "aarch64")]
    if text.len() >= neon::ENCODED {
        // Whole blocks of digits leave no state behind, so the rest reads as a text of its own.
        // SAFETY: every aarch64 target has NEON.
        let (mut decoded, read) = unsafe { neon::decode(text) };
        decoded.extend_from_slice(&decode_short(&text[read..])?);

        return Some(decoded);
    }

    decode_short(text)
}

fn decode_short(text: &[u8]) -> Option<Vec<u8>> {
    // Padded text with nothing to skip decodes in SIMD. PHP also takes space and missing padding.
    STANDARD.decode_type::<Vec<u8>>(text).ok().or_else(|| base64_decode_loose(text))
}

/// The blocks of ext/standard/base64.c's NEON loop: 64 digits at a time, which hold 48 bytes.
#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::uint8x16_t;
    use std::arch::aarch64::uint8x16x3_t;
    use std::arch::aarch64::uint8x16x4_t;
    use std::arch::aarch64::vandq_u8;
    use std::arch::aarch64::vdupq_n_u8;
    use std::arch::aarch64::veorq_u8;
    use std::arch::aarch64::vld1q_u8_x4;
    use std::arch::aarch64::vld3q_u8;
    use std::arch::aarch64::vld4q_u8;
    use std::arch::aarch64::vmaxvq_u8;
    use std::arch::aarch64::vorrq_u8;
    use std::arch::aarch64::vqtbl4q_u8;
    use std::arch::aarch64::vqtbx4q_u8;
    use std::arch::aarch64::vshlq_n_u8;
    use std::arch::aarch64::vshrq_n_u8;
    use std::arch::aarch64::vst3q_u8;
    use std::arch::aarch64::vst4q_u8;

    use base64_simd::STANDARD;

    use super::ALPHABET;
    use super::DIGITS;

    pub(super) const DECODED: usize = 48;
    pub(super) const ENCODED: usize = 64;

    #[target_feature(enable = "neon")]
    pub(super) fn encode(data: &[u8]) -> Vec<u8> {
        let (blocks, rest) = data.as_chunks::<DECODED>();
        let tail = STANDARD.encode_type::<Vec<u8>>(rest);
        let length = blocks.len() * ENCODED;
        let mut encoded = Vec::with_capacity(length + tail.len());
        // SAFETY: the alphabet holds the 64 bytes read.
        let digits = unsafe { vld1q_u8_x4(ALPHABET.as_ptr()) };
        for (block, written) in blocks.iter().zip(encoded.spare_capacity_mut().as_chunks_mut::<ENCODED>().0) {
            // SAFETY: the load reads the block's 48 bytes.
            let bytes = unsafe { vld3q_u8(block.as_ptr()) };
            let six = vdupq_n_u8(0x3F);
            let first = vshrq_n_u8::<2>(bytes.0);
            let second = vandq_u8(vorrq_u8(vshlq_n_u8::<4>(bytes.0), vshrq_n_u8::<4>(bytes.1)), six);
            let third = vandq_u8(vorrq_u8(vshlq_n_u8::<2>(bytes.1), vshrq_n_u8::<6>(bytes.2)), six);
            let fourth = vandq_u8(bytes.2, six);
            let characters = uint8x16x4_t(
                vqtbl4q_u8(digits, first),
                vqtbl4q_u8(digits, second),
                vqtbl4q_u8(digits, third),
                vqtbl4q_u8(digits, fourth),
            );
            // SAFETY: the store writes the 64 bytes of `written`.
            unsafe { vst4q_u8(written.as_mut_ptr().cast(), characters) };
        }
        // SAFETY: the loop wrote every block's characters.
        unsafe { encoded.set_len(length) };
        encoded.extend_from_slice(&tail);

        encoded
    }

    /// The bytes of the blocks `text` starts with that hold digits alone, and how much of `text` they are.
    #[target_feature(enable = "neon")]
    pub(super) fn decode(text: &[u8]) -> (Vec<u8>, usize) {
        let mut decoded = Vec::with_capacity(text.len() / 4 * 3);
        // SAFETY: the table holds 256 bytes, of which this reads the first 64.
        let low = unsafe { vld1q_u8_x4(DIGITS.as_ptr()) };
        // SAFETY: as above, the next 64.
        let high = unsafe { vld1q_u8_x4(DIGITS[64..].as_ptr()) };
        let mut blocks = 0;
        let places = decoded.spare_capacity_mut().as_chunks_mut::<DECODED>().0;
        for (block, written) in text.as_chunks::<ENCODED>().0.iter().zip(places) {
            // SAFETY: the load reads the block's 64 characters.
            let characters = unsafe { vld4q_u8(block.as_ptr()) };
            // A character below 64 is found in the first table, and one below 128 in the second.
            let digit = |character: uint8x16_t| {
                vqtbx4q_u8(vqtbl4q_u8(low, character), high, veorq_u8(character, vdupq_n_u8(0x40)))
            };
            let (first, second) = (digit(characters.0), digit(characters.1));
            let (third, fourth) = (digit(characters.2), digit(characters.3));
            let any = vorrq_u8(vorrq_u8(characters.0, characters.1), vorrq_u8(characters.2, characters.3));
            let digits = vorrq_u8(vorrq_u8(first, second), vorrq_u8(third, fourth));
            if vmaxvq_u8(vorrq_u8(digits, vandq_u8(any, vdupq_n_u8(0x80)))) >= 64 {
                break;
            }
            let bytes = uint8x16x3_t(
                vorrq_u8(vshlq_n_u8::<2>(first), vshrq_n_u8::<4>(second)),
                vorrq_u8(vshlq_n_u8::<4>(second), vshrq_n_u8::<2>(third)),
                vorrq_u8(vshlq_n_u8::<6>(third), fourth),
            );
            // SAFETY: the store writes the 48 bytes of `written`.
            unsafe { vst3q_u8(written.as_mut_ptr().cast(), bytes) };
            blocks += 1;
        }
        // SAFETY: the loop wrote that many blocks.
        unsafe { decoded.set_len(blocks * DECODED) };

        (decoded, blocks * ENCODED)
    }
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
