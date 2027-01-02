//! ext/standard/type.c's `intval`, on a string, `is_numeric` and `strval`, with the casts of zend_operators.c they run.

use std::io::Write;

use crate::Scalar;
use crate::Warn;
use crate::value::rank_bytes;

/// PHP's `strval`.
#[must_use]
#[inline]
pub fn strval(value: Scalar<'_>, warn: &mut Warn<'_>) -> Vec<u8> {
    value.to_text(warn)
}

impl Scalar<'_> {
    /// zval_get_string.
    #[inline]
    pub(crate) fn to_text(self, warn: &mut Warn<'_>) -> Vec<u8> {
        match self {
            Scalar::Null | Scalar::Bool(false) => Vec::new(),
            Scalar::Bool(true) => b"1".to_vec(),
            Scalar::Int(value) => itoa::Buffer::new().format(value).as_bytes().to_vec(),
            Scalar::Float(value) => {
                if value.is_nan() {
                    warn("unexpected NAN value was coerced to string");
                }
                float_text(value, Some(14))
            }
            Scalar::String(text) => text.to_vec(),
        }
    }

    /// zval_get_long.
    pub(crate) fn to_int(self, warn: &mut Warn<'_>) -> i64 {
        match self {
            Scalar::Null => 0,
            Scalar::Bool(value) => i64::from(value),
            Scalar::Int(value) => value,
            Scalar::Float(value) => float_to_int(value, warn),
            Scalar::String(text) => intval(text, 10),
        }
    }

    /// zval_get_double.
    pub(crate) fn to_float(self) -> f64 {
        match self {
            Scalar::Null => 0.0,
            Scalar::Bool(value) => f64::from(u8::from(value)),
            Scalar::Int(value) => value as f64,
            Scalar::Float(value) => value,
            Scalar::String(text) => numeric_prefix(text).map_or(0.0, |(number, _)| number.parse().unwrap_or(0.0)),
        }
    }
}

/// zend_dval_to_lval: a float outside an int wraps around, and one that is no number is 0, each with a warning.
fn float_to_int(value: f64, warn: &mut Warn<'_>) -> i64 {
    // The float's binary exponent once its 53 digits are read as a whole number.
    let exponent = ((value.to_bits() >> 52) & 0x7FF) as u32;
    // An exponent below 1086 keeps the float inside an int, which `as` cuts, as the least int's does.
    if exponent < 1086 || value == i64::MIN as f64 {
        return value as i64;
    }
    let text = float_text(value, None);
    let text = String::from_utf8_lossy(&text);
    warn(&format!("The float {text} is not representable as an int, cast occurred"));
    if exponent == 0x7FF {
        return 0;
    }
    let digits = (value.to_bits() & ((1 << 52) - 1)) | (1 << 52);
    let low = digits.checked_shl(exponent - 1075).unwrap_or(0) as i64;

    if value.is_sign_negative() { low.wrapping_neg() } else { low }
}

/// The `precision` digits of `value`, rounded half to even, and its decimal exponent, in one exact integer: the
/// value's 53 bits times a power of ten, then shifted down. None for a value that doesn't fit, such as one of 2^52 or more,
/// which Rust's formatter writes. The formatter alone takes longer than Rust takes to write a whole float.
fn exact_digits(value: f64, precision: usize) -> Option<(u64, i32)> {
    let bits = value.to_bits();
    let biased = i32::try_from((bits >> 52) & 0x7FF).ok()?;
    let shift = u32::try_from(1075 - biased).ok().filter(|shift| biased > 0 && (1..128).contains(shift))?;
    let mantissa = u128::from((bits & ((1 << 52) - 1)) | (1 << 52));
    let precision = i32::try_from(precision).ok()?;
    let limit = 10u128.pow(precision.unsigned_abs());
    // The floor of the binary exponent times log10(2), which is the decimal exponent or one below it.
    let mut exponent = ((biased - 1023) * 315_653) >> 20;
    let scaled = |exponent: i32| {
        let power = u32::try_from(precision - 1 - exponent).ok().filter(|&power| power <= 22)?;
        Some(mantissa * 10u128.pow(power))
    };
    let mut product = scaled(exponent)?;
    if product >> shift >= limit {
        exponent += 1;
        product = scaled(exponent)?;
    }
    let mut digits = product >> shift;
    let rest = product & ((1 << shift) - 1);
    let half = 1 << (shift - 1);
    if rest > half || (rest == half && digits & 1 == 1) {
        digits += 1;
    }
    if digits == limit {
        digits /= 10;
        exponent += 1;
    }

    Some((u64::try_from(digits).ok()?, exponent))
}

/// The digits of `value` as Rust's formatter writes them, moved together in `written`, with where they start and end
/// and the decimal exponent.
fn written_digits(value: f64, precision: Option<usize>, written: &mut [u8; 64]) -> (usize, usize, i32) {
    // Rust writes `d.ddde-7`, which is read back as its digits and the exponent.
    let mut rest = &mut written[..];
    let fits = match precision {
        Some(precision) => write!(rest, "{:.*e}", precision - 1, value.abs()),
        None => write!(rest, "{:e}", value.abs()),
    };
    debug_assert!(fits.is_ok(), "53 digits and an exponent fit");
    let length = 64 - rest.len();
    // An exponent takes five bytes at most, so its `e` is found from the end.
    let e = written[..length].iter().rposition(|&byte| byte == b'e').unwrap_or(length);
    let negative = written.get(e + 1) == Some(&b'-');
    let exponent = written[e..length].iter().skip(1).filter(|byte| byte.is_ascii_digit());
    let exponent = exponent.fold(0, |exponent, digit| exponent * 10 + i32::from(digit - b'0'));
    // The first digit moves over the `.`, so the digits lie together.
    let start = usize::from(written[1] == b'.');
    if start == 1 {
        written[1] = written[0];
    }

    (start, e, if negative { -exponent } else { exponent })
}

/// The shortest decimal that reads back as `value`, when it has three decimals at most, with `.0` for a whole number.
///
/// No two decimals of 15 digits are one float, so a thousandth that reads back as the value has the digits of the
/// shortest one.
#[allow(clippy::float_arithmetic, clippy::suboptimal_flops, reason = "the division says whether the digits are right")]
pub(crate) fn short_decimal(value: f64, out: &mut [u8; 24]) -> Option<&[u8]> {
    const THOUSAND: f64 = 1000.0;

    let size = value.abs();
    // No negative zero, and no thousandths of 16 digits.
    if value == 0.0 || size >= 1e12 {
        return None;
    }
    let thousandths = (size * THOUSAND + 0.5) as u64;
    if thousandths as f64 / THOUSAND != size {
        return None;
    }
    let mut buffer = itoa::Buffer::new();
    let whole = buffer.format(thousandths / 1000).as_bytes();
    let part = (thousandths % 1000) as u16;
    let mut end = 0;
    if value < 0.0 {
        out[0] = b'-';
        end = 1;
    }
    out[end..end + whole.len()].copy_from_slice(whole);
    end += whole.len();
    let digits = [b'.', b'0' + (part / 100) as u8, b'0' + (part / 10 % 10) as u8, b'0' + (part % 10) as u8];
    out[end..end + 4].copy_from_slice(&digits);
    end += 2;
    if !part.is_multiple_of(100) {
        end += 1;
        if !part.is_multiple_of(10) {
            end += 1;
        }
    }

    Some(&out[..end])
}

/// The decimal digits of a number below 100,000,000, and how many bytes of the eight they are.
#[inline]
pub(crate) fn few_digits(value: u32) -> ([u8; 8], usize) {
    let value = u64::from(value);
    // The digits are split by halves: two lanes of four digits, then four of two, then eight of one. The quotients come
    // from products that are exact for so few digits, and no lane reaches the next one.
    let fours = ((value / 10_000) << 32) | (value % 10_000);
    let hundreds = ((fours * 5243) >> 19) & 0x0000_007F_0000_007F;
    let twos = (hundreds << 16) | (fours - hundreds * 100);
    let tens = ((twos * 103) >> 10) & 0x000F_000F_000F_000F;
    let ones = (tens << 8) | (twos - tens * 10);
    let zeros = (ones.leading_zeros() / 8).min(7);
    let text = (ones | (u64::MAX / 0xFF * u64::from(b'0'))) << (zeros * 8);

    (rank_bytes(text), 8 - zeros as usize)
}

/// Appends the number as decimal digits, a negative one after a `-`.
#[inline]
pub(crate) fn append_int(out: &mut Vec<u8>, value: i64) {
    let Ok(size @ 0..100_000_000) = u32::try_from(value.unsigned_abs()) else {
        return out.extend_from_slice(itoa::Buffer::new().format(value).as_bytes());
    };
    if value < 0 {
        out.push(b'-');
    }
    let (digits, count) = few_digits(size);
    let end = out.len() + count;
    out.extend_from_slice(&digits);
    out.truncate(end);
}

/// [`float_text`] of a `float` below 10^11 that has three decimals or fewer.
#[inline]
pub(crate) fn short_text(value: f64, out: &mut [u8; 24]) -> Option<&[u8]> {
    // A thousandth then has 14 digits at most, which neither precision rounds.
    let written = if value.abs() < 1e11 { short_decimal(value, out) } else { None }?;

    Some(written.strip_suffix(b".0").unwrap_or(written))
}

/// zend_gcvt: `value` in `precision` digits, or in the fewest that read back as it.
pub(crate) fn float_text(value: f64, precision: Option<usize>) -> Vec<u8> {
    if value.is_nan() {
        return b"NAN".to_vec();
    }
    if value.is_infinite() {
        return if value < 0.0 { &b"-INF"[..] } else { b"INF" }.to_vec();
    }
    if matches!(precision, None | Some(14))
        && let Some(written) = short_text(value, &mut [0; 24])
    {
        return written.to_vec();
    }
    let mut written = [0; 64];
    let exact = precision.and_then(|precision| exact_digits(value, precision));
    let (start, mut end, exponent) = match exact {
        Some((digits, exponent)) => {
            let mut buffer = itoa::Buffer::new();
            let digits = buffer.format(digits).as_bytes();
            written[..digits.len()].copy_from_slice(digits);
            (0, digits.len(), exponent)
        }
        None => written_digits(value, precision, &mut written),
    };
    // zend_dtoa keeps the zeros of a tie it rounds down, which at 14 digits only an integer of 15 digits has.
    let magnitude = value.abs();
    let whole = magnitude as u64;
    let fifteen_digits = (100_000_000_000_000..1_000_000_000_000_000).contains(&whole) && magnitude.fract() == 0.0;
    // A last digit of five after an even one is the tie that rounds down.
    let keeps_zeros = precision == Some(14) && fifteen_digits && whole % 20 == 5;
    while !keeps_zeros && end > start + 1 && written[end - 1] == b'0' {
        end -= 1;
    }
    let (digits, count) = (&written[start..end], end - start);
    // Where the decimal point is, counted from the first digit.
    let point = exponent + 1;
    let mut text = Vec::with_capacity(32);
    if value.is_sign_negative() {
        text.push(b'-');
    }
    if !(-3..=precision.map_or(17, |precision| precision as i32)).contains(&point) {
        text.push(digits[0]);
        text.push(b'.');
        text.extend_from_slice(if count == 1 { b"0" } else { &digits[1..] });
        text.push(b'E');
        text.push(if exponent < 0 { b'-' } else { b'+' });
        text.extend_from_slice(itoa::Buffer::new().format(exponent.unsigned_abs()).as_bytes());
    } else if point < 0 {
        text.extend_from_slice(b"0.");
        text.resize(text.len() + point.unsigned_abs() as usize, b'0');
        text.extend_from_slice(digits);
    } else {
        let point = point as usize;
        if count <= point {
            text.extend_from_slice(digits);
            text.resize(text.len() + point - count, b'0');
        } else {
            if point == 0 {
                text.push(b'0');
            }
            text.extend_from_slice(&digits[..point]);
            text.push(b'.');
            text.extend_from_slice(&digits[point..]);
        }
    }

    text
}

/// PHP's `is_numeric` of a string: a decimal number, with whitespace before or after it.
#[must_use]
pub fn is_numeric(text: &[u8]) -> bool {
    numeric_prefix(text).is_some_and(|(number, _)| skip_whitespace(&skip_whitespace(text)[number.len()..]).is_empty())
}

/// PHP's `intval` of a string.
///
/// In base 10 it reads the leading number of the text, a float such as `1e3` among them. Another base reads digits of that base, as C's `strtoll` does, and base 0 takes the base from a `0x`, `0b` or `0`
/// prefix. A number outside an int is the nearest int.
#[must_use]
pub fn intval(text: &[u8], base: i64) -> i64 {
    if base == 10 {
        return leading_number(text);
    }
    if base == 0 || base == 2 {
        let trimmed = skip_whitespace(text);
        let (sign, unsigned) = split_sign(trimmed);
        if trimmed.len() > 2 && (unsigned.starts_with(b"0b") || unsigned.starts_with(b"0B")) {
            let digits = [sign, &unsigned[2..]].concat();
            return strtoll(&digits, 2);
        }
    }

    strtoll(text, base)
}

/// The whitespace of C's `isspace`, which is also what PHP skips before a number.
fn skip_whitespace(text: &[u8]) -> &[u8] {
    let start = text.iter().position(|byte| !matches!(byte, b' ' | b'\t'..=b'\r')).unwrap_or(text.len());

    &text[start..]
}

fn split_sign(text: &[u8]) -> (&[u8], &[u8]) {
    text.split_at(usize::from(matches!(text.first(), Some(b'+' | b'-'))))
}

fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// `zval_get_long` of a string: `is_numeric_string` with trailing text allowed, and a float cut to an int.
fn leading_number(text: &[u8]) -> i64 {
    // Most texts are digits alone, and 18 of them fit.
    if (1..=18).contains(&text.len())
        && let Some(number) = text.iter().try_fold(0, |number, &byte| {
            let digit = byte.wrapping_sub(b'0');

            (digit < 10).then(|| number * 10 + i64::from(digit))
        })
    {
        return number;
    }
    let Some((number, float)) = numeric_prefix(text) else {
        return 0;
    };
    if !float && let Ok(whole) = number.parse::<i64>() {
        return whole;
    }

    match number.parse::<f64>() {
        // `as` gives the nearest int, as zend_dval_to_lval_cap does.
        Ok(number) if number.is_finite() => number as i64,
        _ => 0,
    }
}

/// The number `text` starts with, and whether it is written as a float.
pub(crate) fn numeric_prefix(text: &[u8]) -> Option<(&str, bool)> {
    let number = skip_whitespace(text);
    let (sign, unsigned) = split_sign(number);
    let whole = digits(unsigned);
    let mut end = whole;
    let mut float = false;
    if unsigned.get(end) == Some(&b'.') {
        let fraction = digits(&unsigned[end + 1..]);
        if whole > 0 || fraction > 0 {
            end += 1 + fraction;
            float = true;
        }
    }
    if end == 0 {
        return None;
    }
    if let Some(b'e' | b'E') = unsigned.get(end) {
        let (exponent_sign, exponent) = split_sign(&unsigned[end + 1..]);
        let count = digits(exponent);
        if count > 0 {
            end += 1 + exponent_sign.len() + count;
            float = true;
        }
    }
    // SAFETY: each byte counted is a sign, a digit, a `.` or an `e`, all ASCII, so they are UTF-8.
    let number = unsafe { std::str::from_utf8_unchecked(&number[..sign.len() + end]) };

    Some((number, float))
}

/// C's `strtoll`, which `ZEND_STRTOL` is.
fn strtoll(text: &[u8], base: i64) -> i64 {
    if base != 0 && !(2..=36).contains(&base) {
        return 0;
    }
    let (sign, mut unsigned) = split_sign(skip_whitespace(text));
    let mut base = base as u32;
    let hexadecimal = matches!(unsigned, [b'0', b'x' | b'X', digit, ..] if digit.is_ascii_hexdigit());
    if hexadecimal && (base == 0 || base == 16) {
        unsigned = &unsigned[2..];
        base = 16;
    } else if base == 0 {
        base = if unsigned.first() == Some(&b'0') { 8 } else { 10 };
    }
    let negative = sign == b"-";
    let limit = if negative { i64::MIN } else { i64::MAX };
    let mut value: i64 = 0;
    for digit in unsigned.iter().map_while(|&byte| char::from(byte).to_digit(base)) {
        let digit = i64::from(digit);
        let next = value
            .checked_mul(i64::from(base))
            .and_then(|value| if negative { value.checked_sub(digit) } else { value.checked_add(digit) });
        let Some(next) = next else {
            return limit;
        };
        value = next;
    }

    value
}

#[cfg(test)]
mod tests {
    use super::append_int;

    #[test]
    fn a_number_is_appended_as_its_decimal_digits() {
        let edges = (0..=18).flat_map(|power| {
            let ten = 10i64.pow(power);

            [ten - 1, ten, ten + 1, 9 * ten, 5 * ten + 7]
        });
        let spread = (0..200_000i64).map(|step| step * 499 + (step & 7));
        let numbers = (0..20_000).chain(edges).chain(spread).chain([i64::MAX, i64::MIN, i64::MIN + 1]);
        for number in numbers {
            for number in [number, number.wrapping_neg()] {
                let mut out = b"n=".to_vec();
                append_int(&mut out, number);
                assert_eq!(out, format!("n={number}").as_bytes());
            }
        }
    }
}
