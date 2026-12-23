//! ext/standard/formatted_print.c's `sprintf`, with the conversions the standard library passes: `%s`, `%d` and `%%`.

use std::borrow::Cow;

use memchr::memchr;

use crate::Scalar;
use crate::ValueError;
use crate::Warn;

/// PHP's `sprintf` of `format` with `arguments`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a format PHP refuses, and one of its own for a conversion that isn't built.
pub fn sprintf(format: &[u8], arguments: &[Scalar<'_>], warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError> {
    let mut out = Vec::with_capacity(format.len() + 16 * arguments.len());
    let mut arguments = arguments.iter();
    let mut rest = format;
    while let Some(at) = memchr(b'%', rest) {
        out.extend_from_slice(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix(b"%") {
            out.push(b'%');
            rest = after;
            continue;
        }
        let mut field = Field { width: 0, precision: None, padding: b' ', left: false };
        let mut sign = false;
        loop {
            match *rest {
                [padding @ (b' ' | b'0'), ..] => field.padding = padding,
                [b'-', ..] => field.left = true,
                [b'+', ..] => sign = true,
                [b'\'', padding, ..] => {
                    field.padding = padding;
                    rest = &rest[1..];
                }
                [b'\''] => return Err(ValueError("Missing padding character")),
                _ => break,
            }
            rest = &rest[1..];
        }
        field.width = number(&mut rest, "Width must be between 0 and 2147483647")?.unwrap_or(0);
        if let Some(after) = rest.strip_prefix(b".") {
            rest = after;
            field.precision = Some(number(&mut rest, "Precision must be between 0 and 2147483647")?.unwrap_or(0));
        }
        rest = rest.strip_prefix(b"l").unwrap_or(rest);
        let Some((&conversion, after)) = rest.split_first() else {
            return Err(ValueError("Missing format specifier at end of string"));
        };
        rest = after;
        let argument = *arguments.next().ok_or(ValueError("sprintf(): too few arguments"))?;
        match conversion {
            b's' => {
                let text = match argument {
                    Scalar::String(text) => Cow::Borrowed(text),
                    other => Cow::Owned(other.to_text(warn)),
                };
                let kept = field.precision.map_or(text.len(), |precision| precision.min(text.len()));
                field.pad(&mut out, &text[..kept], false);
            }
            b'd' => {
                let value = argument.to_int(warn);
                // A number is never padded with zeros on its right.
                if field.left && field.padding == b'0' {
                    field.padding = b' ';
                }
                let mut digits = itoa::Buffer::new();
                let digits = digits.format(value).as_bytes();
                let text = if value >= 0 && sign { Cow::Owned([b"+", digits].concat()) } else { Cow::Borrowed(digits) };
                field.pad(&mut out, &text, value < 0 || sign);
            }
            _ => return Err(ValueError("sprintf(): only the %s, %d and %% conversions are built")),
        }
    }
    out.extend_from_slice(rest);

    Ok(out)
}

/// The decimal number `rest` starts with, which it moves past.
fn number(rest: &mut &[u8], too_large: &'static str) -> Result<Option<usize>, ValueError> {
    let count = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if count == 0 {
        return Ok(None);
    }
    let value = rest[..count]
        .iter()
        .try_fold(0i32, |value, digit| value.checked_mul(10)?.checked_add(i32::from(digit - b'0')))
        .filter(|&value| value < i32::MAX)
        .ok_or(ValueError(too_large))?;
    *rest = &rest[count..];

    Ok(Some(value as usize))
}

/// How one conversion fills its width.
struct Field {
    width: usize,
    precision: Option<usize>,
    padding: u8,
    left: bool,
}

impl Field {
    /// php_sprintf_appendstring: `text` padded to the width. Zeros go between a number's sign and its digits.
    fn pad(&self, out: &mut Vec<u8>, mut text: &[u8], signed: bool) {
        let mut missing = self.width.saturating_sub(text.len());
        if !self.left {
            if signed && self.padding == b'0' {
                out.push(text[0]);
                text = &text[1..];
            }
            out.extend(std::iter::repeat_n(self.padding, missing));
            missing = 0;
        }
        out.extend_from_slice(text);
        out.extend(std::iter::repeat_n(self.padding, missing));
    }
}
