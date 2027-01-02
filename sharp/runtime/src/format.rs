//! ext/standard/formatted_print.c's `sprintf`.

use std::borrow::Cow;

use memchr::memchr;

use crate::Scalar;
use crate::Warn;
use crate::digits;
use crate::number::float_text;

/// A value a conversion takes, read as the conversion asks.
pub trait Argument {
    /// zval_get_long.
    fn int(&self, warn: &mut Warn<'_>) -> i64;
    /// zval_get_double.
    fn float(&self, warn: &mut Warn<'_>) -> f64;
    /// zval_get_string.
    fn text(&self, warn: &mut Warn<'_>) -> Cow<'_, [u8]>;
    /// The int a `*` takes its width or precision from, which only an int holds.
    fn count(&self) -> Option<i64>;
}

impl Argument for Scalar<'_> {
    fn int(&self, warn: &mut Warn<'_>) -> i64 {
        self.to_int(warn)
    }

    fn float(&self, _: &mut Warn<'_>) -> f64 {
        self.to_float()
    }

    fn text(&self, warn: &mut Warn<'_>) -> Cow<'_, [u8]> {
        match *self {
            Scalar::String(text) => Cow::Borrowed(text),
            other => Cow::Owned(other.to_text(warn)),
        }
    }

    fn count(&self) -> Option<i64> {
        match *self {
            Scalar::Int(value) => Some(value),
            _ => None,
        }
    }
}

/// Why PHP refuses a format or its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The format takes this many arguments, itself not among them, and fewer are given.
    TooFew(usize),
    /// PHP's `ValueError` with this message.
    Refused(Cow<'static, str>),
}

const fn refused(why: &'static str) -> FormatError {
    FormatError::Refused(Cow::Borrowed(why))
}

/// The most digits PHP writes after a float's point.
const MOST_PRECISION: usize = 53;

/// PHP's `sprintf` of `format` with `arguments`.
///
/// # Errors
///
/// Returns why PHP refuses the call.
pub fn sprintf<A>(format: &[u8], arguments: &[A], warn: &mut Warn<'_>) -> Result<Vec<u8>, FormatError>
where
    A: Argument,
{
    let mut out = Vec::with_capacity(format.len() + 16 * arguments.len());
    let mut taken = Taken { next: 0, required: 0 };
    let mut rest = format;
    while let Some(at) = memchr(b'%', rest) {
        out.extend_from_slice(&rest[..at]);
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix(b"%") {
            out.push(b'%');
            rest = after;
            continue;
        }
        let named = taken.named(&mut rest)?;
        let mut field = Field { width: 0, padding: b' ', left: false };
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
                [b'\''] => return Err(refused("Missing padding character")),
                _ => break,
            }
            rest = &rest[1..];
        }
        if let Some(after) = rest.strip_prefix(b"*") {
            rest = after;
            let place = taken.named(&mut rest)?;
            if let Some(argument) = taken.take(place, arguments) {
                let width = argument.count().ok_or_else(|| refused("Width must be an integer"))?;
                field.width = usize::try_from(width)
                    .ok()
                    .filter(|&width| width < i32::MAX as usize)
                    .ok_or_else(|| refused("Width must be between 0 and 2147483647"))?;
            }
        } else {
            field.width = number(&mut rest, "Width must be between 0 and 2147483647")?.unwrap_or(0);
        }
        // -1 asks a `%g` for the fewest digits.
        let mut precision: Option<i64> = None;
        if let Some(after) = rest.strip_prefix(b".") {
            rest = after;
            if let Some(after) = rest.strip_prefix(b"*") {
                rest = after;
                let place = taken.named(&mut rest)?;
                precision = Some(0);
                if let Some(argument) = taken.take(place, arguments) {
                    let wanted = argument.count().ok_or_else(|| refused("Precision must be an integer"))?;
                    if wanted < -1 || wanted >= i64::from(i32::MAX) {
                        return Err(refused("Precision must be between -1 and 2147483647"));
                    }
                    precision = Some(wanted);
                }
            } else {
                let wanted = number(&mut rest, "Precision must be between 0 and 2147483647")?;
                precision = Some(wanted.map_or(0, |wanted| wanted as i64));
            }
        }
        rest = rest.strip_prefix(b"l").unwrap_or(rest);
        let Some((&conversion, after)) = rest.split_first() else {
            return Err(refused("Missing format specifier at end of string"));
        };
        rest = after;
        if precision == Some(-1) && !matches!(conversion, b'g' | b'G' | b'h' | b'H') {
            return Err(refused("Precision -1 is only supported for %g, %G, %h and %H"));
        }
        let argument = taken.take(named, arguments);
        if !b"bcdeEfFgGhHosuxX%".contains(&conversion) {
            let why = format!("Unknown format specifier \"{}\"", char::from(conversion));

            return Err(FormatError::Refused(why.into()));
        }
        let Some(argument) = argument else {
            continue;
        };
        match conversion {
            b's' => {
                let text = argument.text(warn);
                let kept =
                    precision.map_or(text.len(), |precision| usize::try_from(precision).unwrap_or(0).min(text.len()));
                field.pad(&mut out, &text[..kept], false);
            }
            b'd' => {
                let value = argument.int(warn);
                let mut digits = itoa::Buffer::new();
                let digits = digits.format(value).as_bytes();
                let text = if value >= 0 && sign { Cow::Owned([b"+", digits].concat()) } else { Cow::Borrowed(digits) };
                field.not_zeros_on_the_right().pad(&mut out, &text, value < 0 || sign);
            }
            b'u' => {
                let value = argument.int(warn).cast_unsigned();
                field.not_zeros_on_the_right().pad(&mut out, itoa::Buffer::new().format(value).as_bytes(), false);
            }
            b'b' | b'o' | b'x' | b'X' => {
                let value = argument.int(warn).cast_unsigned();
                let text = match conversion {
                    b'b' => format!("{value:b}"),
                    b'o' => format!("{value:o}"),
                    b'x' => format!("{value:x}"),
                    _ => format!("{value:X}"),
                };
                field.pad(&mut out, text.as_bytes(), false);
            }
            b'c' => out.push(argument.int(warn) as u8),
            b'%' => out.push(b'%'),
            _ => {
                let value = argument.float(warn);
                float(&mut out, &field, conversion, value, precision, sign, warn);
            }
        }
    }
    out.extend_from_slice(rest);
    if taken.required > arguments.len() {
        return Err(FormatError::TooFew(taken.required));
    }

    Ok(out)
}

/// php_sprintf_appenddouble.
fn float(
    out: &mut Vec<u8>,
    field: &Field,
    conversion: u8,
    value: f64,
    precision: Option<i64>,
    sign: bool,
    warn: &mut Warn<'_>,
) {
    // `None` is -1, for the fewest digits.
    let precision = usize::try_from(precision.unwrap_or(6)).ok().map(|precision| {
        if precision > MOST_PRECISION {
            warn(&format!(
                "Requested precision of {precision} digits was truncated to PHP maximum of {MOST_PRECISION} digits"
            ));
        }
        precision.min(MOST_PRECISION)
    });
    let negative = value < 0.0;
    // PHP pads neither.
    if value.is_nan() {
        return out.extend_from_slice(b"NaN");
    }
    if value.is_infinite() {
        return out.extend_from_slice(if negative { b"-INF" } else { b"INF" });
    }
    let mut text = match conversion {
        b'e' | b'E' | b'f' | b'F' => {
            let precision = precision.unwrap_or(6);
            if matches!(conversion, b'f' | b'F') {
                let mut written = Vec::new();
                let _ = digits::fixed(&mut written, value.abs(), precision);

                written
            } else {
                // Rust writes `1.5e3`, and PHP `1.5e+3`.
                let mut written = Vec::new();
                let _ = digits::scientific(&mut written, value.abs(), precision);
                let written = String::from_utf8_lossy(&written);
                let (digits, exponent) = written.split_once('e').unwrap_or((&written, "0"));
                let sign = if exponent.starts_with('-') { "" } else { "+" };

                format!("{digits}{}{sign}{exponent}", char::from(conversion)).into_bytes()
            }
        }
        _ => {
            let mut text = float_text(value.abs(), precision.map(|precision| precision.max(1)));
            if matches!(conversion, b'g' | b'h')
                && let Some(e) = text.iter().position(|&byte| byte == b'E')
            {
                text[e] = b'e';
            }
            text
        }
    };
    // `%g` writes the sign of -0.0, which is not below 0.
    let negative = negative || (matches!(conversion, b'g' | b'G' | b'h' | b'H') && value.is_sign_negative());
    if negative {
        text.insert(0, b'-');
    } else if sign {
        text.insert(0, b'+');
    }
    field.pad(out, &text, negative || sign);
}

/// Which arguments the conversions took.
struct Taken {
    /// The one the next conversion that names none takes.
    next: usize,
    /// How many the format takes.
    required: usize,
}

impl Taken {
    /// The place a `2$` names, which `rest` moves past.
    fn named(&self, rest: &mut &[u8]) -> Result<Option<usize>, FormatError> {
        const WHY: &str = "Argument number specifier must be greater than zero and less than 2147483647";
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if rest.get(digits) != Some(&b'$') {
            return Ok(None);
        }
        let place = number(rest, WHY)?.filter(|&place| place > 0).ok_or_else(|| refused(WHY))?;
        *rest = &rest[1..];

        Ok(Some(place - 1))
    }

    /// The argument at the place named, or the next one, and none past the last.
    fn take<'given, A>(&mut self, named: Option<usize>, arguments: &'given [A]) -> Option<&'given A> {
        let place = named.unwrap_or_else(|| {
            self.next += 1;

            self.next - 1
        });
        self.required = self.required.max(place + 1);

        arguments.get(place)
    }
}

/// The decimal number `rest` starts with, which it moves past.
fn number(rest: &mut &[u8], too_large: &'static str) -> Result<Option<usize>, FormatError> {
    let count = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if count == 0 {
        return Ok(None);
    }
    let value = rest[..count]
        .iter()
        .try_fold(0i32, |value, digit| value.checked_mul(10)?.checked_add(i32::from(digit - b'0')))
        .filter(|&value| value < i32::MAX)
        .ok_or_else(|| refused(too_large))?;
    *rest = &rest[count..];

    Ok(Some(value as usize))
}

/// How one conversion fills its width.
#[derive(Clone, Copy)]
struct Field {
    width: usize,
    padding: u8,
    left: bool,
}

impl Field {
    /// An int is never padded with zeros on its right.
    fn not_zeros_on_the_right(mut self) -> Self {
        if self.left && self.padding == b'0' {
            self.padding = b' ';
        }

        self
    }

    /// php_sprintf_appendstring: `text` padded to the width. Zeros go between a number's sign and its digits.
    fn pad(&self, out: &mut Vec<u8>, mut text: &[u8], signed: bool) {
        let mut missing = self.width.saturating_sub(text.len());
        if out.try_reserve(missing.saturating_add(text.len())).is_err() {
            crate::throw::sharp_out_of_memory();
        }
        if !self.left {
            if signed && self.padding == b'0' && !text.is_empty() {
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
