//! ext/bcmath's `bccomp`, `bcdiv` and `bcmod`.

use std::cmp::Ordering;

use memchr::memchr;

use crate::ValueError;

/// PHP's `bccomp`: -1, 0 or 1 as `first` is less than, equal to or greater than `second`, in `scale` decimals.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `scale` outside 0 to 2147483647, and for a text that is no decimal number.
#[inline]
pub fn bccomp(first: &[u8], second: &[u8], scale: i64) -> Result<i64, ValueError> {
    let Some(scale) = usize::try_from(scale).ok().filter(|&scale| i32::try_from(scale).is_ok()) else {
        return Err(ValueError("bccomp(): Argument #3 ($scale) must be between 0 and 2147483647"));
    };
    let first = Number::read(first, scale).ok_or(ValueError("bccomp(): Argument #1 ($num1) is not well-formed"))?;
    let second = Number::read(second, scale).ok_or(ValueError("bccomp(): Argument #2 ($num2) is not well-formed"))?;

    Ok(match first.cmp(&second) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    })
}

/// Where `byte` is first. A short text is read here, as the call into `memchr` costs more than reading it.
fn find(byte: u8, text: &[u8]) -> Option<usize> {
    if text.len() < 32 { text.iter().position(|&read| read == byte) } else { memchr(byte, text) }
}

/// Why `bcdiv` or `bcmod` gives no number.
#[derive(Debug)]
pub enum Refused {
    Value(String),
    ByZero(&'static str),
}

/// PHP's `bcdiv`: the quotient, cut to `scale` decimals.
///
/// # Errors
///
/// Returns PHP's `ValueError` or `DivisionByZeroError`.
pub fn bcdiv(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = operands("bcdiv", first, second, scale)?;
    let numerator = digits(&first, second.fraction.len() + scale);
    let divisor = digits(&second, first.fraction.len());
    if divisor.is_empty() {
        return Err(Refused::ByZero("Division by zero"));
    }
    let (quotient, _) = long_division(&numerator, &divisor);

    Ok(printed(&quotient, scale, scale, first.negative != second.negative))
}

/// PHP's `bcmod`: what is left of `first` once `second` is taken from it a whole number of times, cut to `scale`
/// decimals.
///
/// # Errors
///
/// Returns PHP's `ValueError` or `DivisionByZeroError`.
pub fn bcmod(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = operands("bcmod", first, second, scale)?;
    let places = first.fraction.len().max(second.fraction.len());
    let numerator = digits(&first, places - first.fraction.len());
    let divisor = digits(&second, places - second.fraction.len());
    if divisor.is_empty() {
        return Err(Refused::ByZero("Modulo by zero"));
    }
    let (_, left) = long_division(&numerator, &divisor);

    Ok(printed(&left, places, scale, first.negative))
}

/// The two numbers, read whole, and the scale of the answer.
fn operands<'text>(
    function: &str,
    first: &'text [u8],
    second: &'text [u8],
    scale: i64,
) -> Result<(Number<'text>, Number<'text>, usize), Refused> {
    let Some(scale) = usize::try_from(scale).ok().filter(|&scale| i32::try_from(scale).is_ok()) else {
        let why = format!("{function}(): Argument #3 ($scale) must be between 0 and 2147483647");

        return Err(Refused::Value(why));
    };
    let read = |text, place: u32, name: &str| {
        Number::read(text, usize::MAX)
            .ok_or_else(|| Refused::Value(format!("{function}(): Argument #{place} (${name}) is not well-formed")))
    };

    Ok((read(first, 1, "num1")?, read(second, 2, "num2")?, scale))
}

/// The digits of the number with no point, `zeros` places further left, and none that leads with a zero.
fn digits(number: &Number<'_>, zeros: usize) -> Vec<u8> {
    let mut digits: Vec<u8> = number.whole.iter().chain(number.fraction).map(|digit| digit - b'0').collect();
    digits.resize(digits.len() + zeros, 0);
    let led = digits.iter().position(|&digit| digit != 0).unwrap_or(digits.len());
    digits.drain(..led);

    digits
}

/// The quotient and what is left, of whole numbers written as their digits. The divisor leads with no zero.
fn long_division(numerator: &[u8], divisor: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut quotient = Vec::with_capacity(numerator.len());
    let mut left: Vec<u8> = Vec::with_capacity(divisor.len() + 1);
    for &digit in numerator {
        if !left.is_empty() || digit != 0 {
            left.push(digit);
        }
        let mut times = 0;
        while (left.len(), left.as_slice()) >= (divisor.len(), divisor) {
            take_away(&mut left, divisor);
            times += 1;
        }
        quotient.push(times);
    }

    (quotient, left)
}

/// Takes `less` from `from`, which is no smaller.
fn take_away(from: &mut Vec<u8>, less: &[u8]) {
    let mut borrowed = 0;
    let mut less = less.iter().rev();
    for digit in from.iter_mut().rev() {
        let taken = less.next().copied().unwrap_or(0) + borrowed;
        borrowed = u8::from(*digit < taken);
        *digit = *digit + 10 * borrowed - taken;
    }
    let led = from.iter().position(|&digit| digit != 0).unwrap_or(from.len());
    from.drain(..led);
}

/// The text of the digits with `places` of them after the point, cut or filled to `scale` decimals.
fn printed(digits: &[u8], places: usize, scale: usize, negative: bool) -> Vec<u8> {
    let whole = digits.len().saturating_sub(places);
    let mut text = Vec::with_capacity(whole + scale + 3);
    let led = digits[..whole].iter().position(|&digit| digit != 0).unwrap_or(whole);
    text.extend(digits[led..whole].iter().map(|digit| digit + b'0'));
    if text.is_empty() {
        text.push(b'0');
    }
    if scale > 0 {
        text.push(b'.');
        // Where the digits are fewer than the places, zeros stand between the point and the first.
        let zeros = places.saturating_sub(digits.len()).min(scale);
        text.resize(text.len() + zeros, b'0');
        let after = digits.get(whole..).unwrap_or_default();
        let shown = after.len().min(scale - zeros);
        text.extend(after[..shown].iter().map(|digit| digit + b'0'));
        text.resize(text.len() + scale - zeros - shown, b'0');
    }
    // Zero has no sign.
    if negative && text.iter().any(|&byte| matches!(byte, b'1'..=b'9')) {
        text.insert(0, b'-');
    }

    text
}

/// A decimal number cut to a scale: no leading zeros before the point, and no trailing zeros after it.
#[derive(PartialEq, Eq)]
struct Number<'text> {
    negative: bool,
    whole: &'text [u8],
    fraction: &'text [u8],
}

impl<'text> Number<'text> {
    /// bc_str2num, which reads a text up to its first NUL. A NUL is no digit, so only a text that is refused is
    /// searched for one.
    fn read(text: &'text [u8], scale: usize) -> Option<Self> {
        Self::parse(text, scale).or_else(|| Self::parse(&text[..memchr(0, text)?], scale))
    }

    fn parse(text: &'text [u8], scale: usize) -> Option<Self> {
        let unsigned = match text {
            [b'+' | b'-', rest @ ..] => rest,
            rest => rest,
        };
        let (whole, fraction) = match find(b'.', unsigned) {
            Some(point) => (&unsigned[..point], &unsigned[point + 1..]),
            None => (unsigned, &unsigned[unsigned.len()..]),
        };
        // Folded without an early end, so it runs in SIMD.
        let digits = |part: &[u8]| part.iter().fold(true, |all, byte| all & byte.is_ascii_digit());
        if !digits(whole) || !digits(fraction) {
            return None;
        }
        let whole = &whole[whole.iter().position(|&digit| digit != b'0').unwrap_or(whole.len())..];
        let fraction = &fraction[..fraction.len().min(scale)];
        let fraction = &fraction[..fraction.iter().rposition(|&digit| digit != b'0').map_or(0, |last| last + 1)];
        // Zero has no sign.
        let negative = text.first() == Some(&b'-') && !(whole.is_empty() && fraction.is_empty());

        Some(Self { negative, whole, fraction })
    }
}

impl Ord for Number<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        let size = |number: &Self, other: &Self| {
            (number.whole.len(), number.whole, number.fraction).cmp(&(other.whole.len(), other.whole, other.fraction))
        };

        match (self.negative, other.negative) {
            (false, false) => size(self, other),
            (true, true) => size(other, self),
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
        }
    }
}

impl PartialOrd for Number<'_> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
