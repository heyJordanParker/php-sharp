//! ext/standard/type.c's `intval`, on a string, `is_numeric` and `strval`, with the casts of zend_operators.c they run.

use crate::Scalar;
use crate::Warn;

/// PHP's `strval`.
#[must_use]
pub fn strval(value: Scalar<'_>, warn: &mut Warn<'_>) -> Vec<u8> {
    value.to_text(warn)
}

impl Scalar<'_> {
    /// zval_get_string.
    pub(crate) fn to_text(self, warn: &mut Warn<'_>) -> Vec<u8> {
        match self {
            Scalar::Null | Scalar::Bool(false) => Vec::new(),
            Scalar::Bool(true) => b"1".to_vec(),
            Scalar::Int(value) => itoa::Buffer::new().format(value).as_bytes().to_vec(),
            Scalar::Float(value) => {
                if value.is_nan() {
                    warn("unexpected NAN value was coerced to string");
                }
                float_text(value, Some(14)).into_bytes()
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
    warn(&format!("The float {} is not representable as an int, cast occurred", float_text(value, None)));
    if exponent == 0x7FF {
        return 0;
    }
    let digits = (value.to_bits() & ((1 << 52) - 1)) | (1 << 52);
    let low = digits.checked_shl(exponent - 1075).unwrap_or(0) as i64;

    if value.is_sign_negative() { low.wrapping_neg() } else { low }
}

/// zend_gcvt: `value` in `precision` digits, or in the fewest that read back as it.
fn float_text(value: f64, precision: Option<usize>) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-INF" } else { "INF" }.to_owned();
    }
    let sign = if value.is_sign_negative() { "-" } else { "" };
    let written = match precision {
        Some(precision) => format!("{:.*e}", precision - 1, value.abs()),
        None => format!("{:e}", value.abs()),
    };
    let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
    let digits = mantissa.replace('.', "");
    let digits = match digits.trim_end_matches('0') {
        "" => "0",
        kept => kept,
    };
    // Where the decimal point is, counted from the first digit.
    let point = exponent.parse::<i32>().unwrap_or(0) + 1;
    if !(-3..=precision.map_or(17, |precision| precision as i32)).contains(&point) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() { "0" } else { rest };
        let exponent = point - 1;
        let direction = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{first}.{rest}E{direction}{}", exponent.unsigned_abs())
    } else if point < 0 {
        format!("{sign}0.{}{digits}", "0".repeat(point.unsigned_abs() as usize))
    } else {
        let point = point as usize;
        if digits.len() <= point {
            format!("{sign}{digits}{}", "0".repeat(point - digits.len()))
        } else {
            let (whole, fraction) = digits.split_at(point);
            let whole = if whole.is_empty() { "0" } else { whole };
            format!("{sign}{whole}.{fraction}")
        }
    }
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
fn numeric_prefix(text: &[u8]) -> Option<(&str, bool)> {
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
    let number = std::str::from_utf8(&number[..sign.len() + end]).ok()?;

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
