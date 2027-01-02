//! Loops over many numbers, compiled twice on x86-64: once for every CPU, and once for one with AVX2, which takes four
//! numbers at a time. Each call asks which of them this CPU runs.

/// Declares functions of a slice whose loops run with AVX2 where the CPU has it.
macro_rules! loops {
    ($($(#[$note:meta])* fn $name:ident($values:ident: &[$element:ty] $(, $other:ident: $taken:ty)*) -> $gives:ty $body:block)*) => { $(
        $(#[$note])*
        pub(crate) fn $name($values: &[$element] $(, $other: $taken)*) -> $gives {
            #[inline(always)]
            fn run($values: &[$element] $(, $other: $taken)*) -> $gives $body

            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn run_wide($values: &[$element] $(, $other: $taken)*) -> $gives {
                    run($values $(, $other)*)
                }

                // A few numbers are done before a wide loop has started.
                if $values.len() >= FEW && is_x86_feature_detected!("avx2") {
                    // SAFETY: the CPU has AVX2.
                    return unsafe { run_wide($values $(, $other)*) };
                }
            }

            run($values $(, $other)*)
        }
    )* };
}

/// The numbers a wide loop is worth its start for.
const FEW: usize = 16;

/// How many numbers a search compares before it asks whether it found one. The compiler makes a loop of fewer no wide one.
const ROW: usize = 64;

loops! {
    /// Whether one of the values is `wanted`. A whole row is compared before the loop asks.
    fn has_int(values: &[i64], wanted: i64) -> bool {
        let (rows, rest) = values.as_chunks::<ROW>();

        rows.iter().any(|row| row.iter().map(|&value| u64::from(value == wanted)).sum::<u64>() > 0) || rest.contains(&wanted)
    }

    /// Whether one of the values equals `wanted`, as `==` of two `float`s does.
    fn has_float(values: &[f64], wanted: f64) -> bool {
        let (rows, rest) = values.as_chunks::<ROW>();

        rows.iter().any(|row| row.iter().map(|&value| u64::from(value == wanted)).sum::<u64>() > 0) || rest.contains(&wanted)
    }

    /// The greatest of the values, or none of no value.
    fn greatest(values: &[i64]) -> Option<i64> {
        values.iter().copied().reduce(i64::max)
    }

    /// The least of the values, or none of no value.
    fn least(values: &[i64]) -> Option<i64> {
        values.iter().copied().reduce(i64::min)
    }

    /// The values, last first.
    fn reversed(values: &[i64]) -> Vec<i64> {
        values.iter().rev().copied().collect()
    }

    /// The two hex digits of each byte.
    fn hex(bytes: &[u8]) -> Vec<[u8; 2]> {
        // `a` is 39 past the byte that follows `9`.
        let digit = |half: u8| half + b'0' + u8::from(half > 9) * 39;

        bytes.iter().map(|&byte| [digit(byte >> 4), digit(byte & 15)]).collect()
    }

    /// The byte that each two hex digits are, or none where one of them is no digit.
    fn unhex(pairs: &[[u8; 2]]) -> Option<Vec<u8>> {
        // Each digit's value, and 16 for any other byte.
        let value = |digit: u8| {
            let (number, letter) = (digit.wrapping_sub(b'0'), (digit | 0x20).wrapping_sub(b'a'));
            let letter = if letter < 6 { letter + 10 } else { 16 };

            if number < 10 { number } else { letter }
        };
        let mut wrong = 0;
        let bytes = pairs.iter().map(|&[high, low]| {
            let (high, low) = (value(high), value(low));
            wrong |= high | low;

            (high << 4) | (low & 15)
        });
        let bytes = bytes.collect();

        (wrong < 16).then_some(bytes)
    }

    /// Each byte as an `int`.
    fn widened(values: &[u8]) -> Vec<i64> {
        values.iter().map(|&byte| i64::from(byte)).collect()
    }
}

/// Calls `found` with each place of `byte` in the text, until it answers that no more are wanted.
#[inline]
pub(crate) fn each_place(text: &[u8], byte: u8, mut found: impl FnMut(usize) -> bool) {
    #[cfg(target_arch = "x86_64")]
    if text.len() >= 2 * FEW && is_x86_feature_detected!("avx2") && is_x86_feature_detected!("bmi1") {
        // SAFETY: the CPU has AVX2 and BMI1.
        unsafe { each_place_wide(text, byte, &mut found) };

        return;
    }
    if text.len() >= 2 * FEW {
        // Nothing is left to find once `found` wants no more.
        let _ = memchr::memchr_iter(byte, text).all(found);

        return;
    }
    for (at, &held) in text.iter().enumerate() {
        if held == byte && !found(at) {
            return;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,bmi1")]
fn each_place_wide(text: &[u8], byte: u8, found: &mut impl FnMut(usize) -> bool) {
    use std::arch::x86_64::__m256i;
    use std::arch::x86_64::_mm256_cmpeq_epi8;
    use std::arch::x86_64::_mm256_movemask_epi8;
    use std::arch::x86_64::_mm256_set1_epi8;

    let wanted = _mm256_set1_epi8(byte.cast_signed());
    let (blocks, rest) = text.as_chunks::<32>();
    for (number, block) in blocks.iter().enumerate() {
        // SAFETY: a block is as many bytes as the CPU reads at once, from any address.
        let held = unsafe { block.as_ptr().cast::<__m256i>().read_unaligned() };
        let mut places = _mm256_movemask_epi8(_mm256_cmpeq_epi8(held, wanted)).cast_unsigned();
        while places != 0 {
            if !found(number * 32 + places.trailing_zeros() as usize) {
                return;
            }
            places &= places - 1;
        }
    }
    let start = text.len() - rest.len();
    for (at, &held) in rest.iter().enumerate() {
        if held == byte && !found(start + at) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_place_of_a_byte_is_found_in_order() {
        for length in 0..140 {
            for step in 1..40 {
                let text: Vec<u8> = (0..length).map(|at| if at % step == 0 { b',' } else { b'-' }).collect();
                let expected: Vec<usize> = (0..length).step_by(step).collect();
                let mut places = Vec::new();
                super::each_place(&text, b',', |at| {
                    places.push(at);

                    true
                });
                assert_eq!(places, expected);
                let mut left = 2;
                let mut places = Vec::new();
                super::each_place(&text, b',', |at| {
                    places.push(at);
                    left -= 1;

                    left > 0
                });
                assert_eq!(places, expected[..expected.len().min(2)]);
            }
        }
    }

    use super::ROW;

    /// Lists of each length up to more than two rows, whose values differ.
    fn lists() -> impl Iterator<Item = Vec<i64>> {
        (0..=(2 * ROW as i64 + 3)).map(|length| (0..length).map(|at| (at * 37).rem_euclid(1009) - 500).collect())
    }

    #[test]
    fn a_value_is_found_at_each_place_of_a_list_of_each_length() {
        for values in lists() {
            assert!(!super::has_int(&values, 1000));
            let floats: Vec<f64> = values.iter().map(|&value| value as f64).collect();
            assert!(!super::has_float(&floats, f64::NAN));
            for (&value, &float) in values.iter().zip(&floats) {
                assert!(super::has_int(&values, value));
                assert!(super::has_float(&floats, float));
            }
        }
    }

    #[test]
    fn the_greatest_and_the_least_are_found_at_each_place() {
        for values in lists() {
            assert_eq!(super::greatest(&values), values.iter().copied().max());
            assert_eq!(super::least(&values), values.iter().copied().min());
            for at in 0..values.len() {
                let mut changed = values.clone();
                changed[at] = i64::MAX;
                assert_eq!(super::greatest(&changed), Some(i64::MAX));
                changed[at] = i64::MIN;
                assert_eq!(super::least(&changed), Some(i64::MIN));
            }
        }
    }

    #[test]
    fn a_list_of_each_length_is_reversed() {
        for values in lists() {
            let mut expected = values.clone();
            expected.reverse();
            assert_eq!(super::reversed(&values), expected);
        }
    }

    #[test]
    fn each_byte_reads_back_from_its_hex_digits() {
        let bytes: Vec<u8> = (0..=255).collect();
        let digits = super::hex(&bytes);
        let written = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat();
        assert_eq!(digits.as_flattened(), written.as_bytes());
        assert_eq!(super::unhex(&digits), Some(bytes));
        for digit in 0..=255u8 {
            for at in 0..40 {
                let mut pairs = vec![*b"a7"; 20];
                pairs.as_flattened_mut()[at] = digit;
                let read = std::str::from_utf8(pairs[at / 2].as_slice()).ok();
                let read = read.filter(|_| digit.is_ascii_hexdigit());
                let read = read.and_then(|pair| u8::from_str_radix(pair, 16).ok());
                assert_eq!(super::unhex(&pairs).map(|bytes| bytes[at / 2]), read, "{digit} at {at}");
            }
        }
    }

    #[test]
    fn each_byte_is_its_number() {
        let bytes: Vec<u8> = (0..=255).collect();
        assert_eq!(super::widened(&bytes), (0..=255).collect::<Vec<i64>>());
    }
}
