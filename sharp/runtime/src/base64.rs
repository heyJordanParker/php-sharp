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

    #[cfg(target_arch = "x86_64")]
    if data.len() >= avx512::ENCODED && avx512::usable() {
        // SAFETY: the processor has the features `usable` asks for.
        return unsafe { avx512::encode(data) };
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
    #[cfg(target_arch = "x86_64")]
    if text.len() >= avx512::ENCODED && avx512::usable() {
        // SAFETY: the processor has the features `usable` asks for.
        let (mut decoded, read) = unsafe { avx512::decode(text) };
        avx512::append(&mut decoded, &text[read..])?;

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

/// The blocks of ext/standard/base64.c's AVX-512 VBMI loop: 64 digits at a time, which hold 48 bytes.
#[cfg(target_arch = "x86_64")]
mod avx512 {
    use std::arch::x86_64::_mm512_loadu_si512;
    use std::arch::x86_64::_mm512_madd_epi16;
    use std::arch::x86_64::_mm512_maddubs_epi16;
    use std::arch::x86_64::_mm512_movepi8_mask;
    use std::arch::x86_64::_mm512_multishift_epi64_epi8;
    use std::arch::x86_64::_mm512_or_si512;
    use std::arch::x86_64::_mm512_permutex2var_epi8;
    use std::arch::x86_64::_mm512_permutexvar_epi8;
    use std::arch::x86_64::_mm512_set1_epi32;
    use std::arch::x86_64::_mm512_set1_epi64;
    use std::arch::x86_64::_mm512_storeu_si512;

    use base64_simd::AsOut as _;
    use base64_simd::STANDARD;

    use super::ALPHABET;
    use super::DIGITS;

    pub(super) const DECODED: usize = 48;
    pub(super) const ENCODED: usize = 64;

    /// The bytes of each 3 of 48, in the order each 4 of the 64 take their 6 bits from.
    const SPLIT: [u8; 64] = {
        let mut split = [0; 64];
        let (mut at, mut first) = (0, 0);
        while at < split.len() {
            [split[at], split[at + 1], split[at + 2], split[at + 3]] = [first + 1, first, first + 2, first + 1];
            (at, first) = (at + 4, first + 3);
        }

        split
    };

    /// The bytes 16 joined 24-bit words hold, in order, out of the 64 that hold them.
    const PACKED: [u8; 64] = {
        let mut packed = [0; 64];
        let (mut at, mut first) = (0, 0);
        while at < 48 {
            [packed[at], packed[at + 1], packed[at + 2]] = [first + 2, first + 1, first];
            (at, first) = (at + 3, first + 4);
        }

        packed
    };

    /// Each character's digit, with the high bit on a character outside the alphabet.
    const MARKED: [u8; 128] = {
        let mut marked = [0; 128];
        let mut at = 0;
        while at < marked.len() {
            marked[at] = if DIGITS[at] == 64 { 0x80 } else { DIGITS[at] };
            at += 1;
        }

        marked
    };

    /// Decodes `tail` onto `decoded`, which has the room, without an allocation of its own.
    pub(super) fn append(decoded: &mut Vec<u8>, tail: &[u8]) -> Option<()> {
        match STANDARD.decode(tail, decoded.spare_capacity_mut().as_out()).map(|written| written.len()) {
            // SAFETY: the decode wrote that many bytes past the end.
            Ok(written) => unsafe { decoded.set_len(decoded.len() + written) },
            Err(_) => decoded.extend_from_slice(&super::base64_decode_loose(tail)?),
        }

        Some(())
    }

    pub(super) fn usable() -> bool {
        is_x86_feature_detected!("avx512vbmi") && is_x86_feature_detected!("avx512bw")
    }

    #[target_feature(enable = "avx512f,avx512bw,avx512vbmi")]
    pub(super) fn encode(data: &[u8]) -> Vec<u8> {
        let mut encoded = Vec::with_capacity(data.len().div_ceil(3) * 4);
        // SAFETY: the table holds the 64 bytes read.
        let split = unsafe { _mm512_loadu_si512(SPLIT.as_ptr().cast()) };
        // SAFETY: as above.
        let alphabet = unsafe { _mm512_loadu_si512(ALPHABET.as_ptr().cast()) };
        let shifts = _mm512_set1_epi64(0x3036_242A_1016_040A);
        let mut rest = data;
        let mut blocks = 0;
        for written in encoded.spare_capacity_mut().as_chunks_mut::<ENCODED>().0 {
            // A block takes 48 bytes, and its load reads 64.
            let Some(block) = rest.first_chunk::<ENCODED>() else { break };
            // SAFETY: the load reads the block's 64 bytes.
            let bytes = unsafe { _mm512_loadu_si512(block.as_ptr().cast()) };
            let six = _mm512_multishift_epi64_epi8(shifts, _mm512_permutexvar_epi8(split, bytes));
            let characters = _mm512_permutexvar_epi8(six, alphabet);
            // SAFETY: the store writes the 64 bytes of `written`.
            unsafe { _mm512_storeu_si512(written.as_mut_ptr().cast(), characters) };
            rest = &rest[DECODED..];
            blocks += 1;
        }
        // SAFETY: the loop wrote that many blocks.
        unsafe { encoded.set_len(blocks * ENCODED) };
        encoded.extend_from_slice(&STANDARD.encode_type::<Vec<u8>>(rest));

        encoded
    }

    /// The bytes of the blocks `text` starts with that hold digits alone, and how much of `text` they are.
    #[target_feature(enable = "avx512f,avx512bw,avx512vbmi")]
    pub(super) fn decode(text: &[u8]) -> (Vec<u8>, usize) {
        // A store writes 64 bytes, so the last one needs room for 16 more than it keeps.
        let mut decoded: Vec<u8> = Vec::with_capacity(text.len() / 4 * 3 + ENCODED - DECODED);
        // SAFETY: the table holds 128 bytes, of which this reads the first 64.
        let low = unsafe { _mm512_loadu_si512(MARKED.as_ptr().cast()) };
        // SAFETY: as above, the next 64.
        let high = unsafe { _mm512_loadu_si512(MARKED[64..].as_ptr().cast()) };
        // SAFETY: the table holds the 64 bytes read.
        let packed = unsafe { _mm512_loadu_si512(PACKED.as_ptr().cast()) };
        let mut blocks = 0;
        for block in text.as_chunks::<ENCODED>().0 {
            // SAFETY: the load reads the block's 64 characters.
            let characters = unsafe { _mm512_loadu_si512(block.as_ptr().cast()) };
            // The permute takes 7 bits of a character, so one of 128 or more is refused by its own high bit.
            let digits = _mm512_permutex2var_epi8(low, characters, high);
            if _mm512_movepi8_mask(_mm512_or_si512(digits, characters)) != 0 {
                break;
            }
            let twelve = _mm512_maddubs_epi16(digits, _mm512_set1_epi32(0x0140_0140));
            let words = _mm512_madd_epi16(twelve, _mm512_set1_epi32(0x0001_1000));
            let bytes = _mm512_permutexvar_epi8(packed, words);
            // SAFETY: every block before this one kept 48 bytes, so its 64 end inside the capacity.
            unsafe { _mm512_storeu_si512(decoded.as_mut_ptr().wrapping_add(blocks * DECODED).cast(), bytes) };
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
