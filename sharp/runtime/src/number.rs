//! ext/standard/type.c's `intval`, on a string.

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
        return 0;
    }
    if let Some(b'e' | b'E') = unsigned.get(end) {
        let (exponent_sign, exponent) = split_sign(&unsigned[end + 1..]);
        let count = digits(exponent);
        if count > 0 {
            end += 1 + exponent_sign.len() + count;
            float = true;
        }
    }
    let number = &number[..sign.len() + end];
    let Ok(number) = std::str::from_utf8(number) else {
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
