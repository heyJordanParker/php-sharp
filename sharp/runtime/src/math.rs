//! ext/standard/math.c, and `max` and `min` of array.c.

use crate::Scalar;
use crate::ValueError;
use crate::Warn;
use crate::ctype::is_space;

/// PHP's functions of one float that its C library answers.
macro_rules! of_the_c_library {
    ($($php:literal $name:ident $call:ident,)*) => { $(
        #[doc = concat!("PHP's `", $php, "`.")]
        #[must_use]
        #[inline]
        pub fn $name(value: f64) -> f64 {
            value.$call()
        }
    )* };
}

of_the_c_library! {
    "acos" acos acos,
    "asin" asin asin,
    "atan" atan atan,
    "ceil" ceil ceil,
    "cos" cos cos,
    "cosh" cosh cosh,
    "exp" exp exp,
    "expm1" expm1 exp_m1,
    "log10" log10 log10,
    "log1p" log1p ln_1p,
    "sin" sin sin,
    "sinh" sinh sinh,
    "sqrt" sqrt sqrt,
    "tan" tan tan,
    "tanh" tanh tanh,
}

/// The three of PHP's C library's functions that Rust's std works out on its own, to another last bit.
mod c_library {
    unsafe extern "C" {
        pub(super) safe fn acosh(value: f64) -> f64;
        pub(super) safe fn asinh(value: f64) -> f64;
        pub(super) safe fn atanh(value: f64) -> f64;
    }
}

/// PHP's `acosh`.
#[must_use]
pub fn acosh(value: f64) -> f64 {
    c_library::acosh(value)
}

/// PHP's `asinh`.
#[must_use]
pub fn asinh(value: f64) -> f64 {
    c_library::asinh(value)
}

/// PHP's `atanh`.
#[must_use]
pub fn atanh(value: f64) -> f64 {
    c_library::atanh(value)
}

/// PHP's `deg2rad`, which divides before it multiplies.
#[must_use]
#[allow(clippy::float_arithmetic, reason = "PHP's own arithmetic")]
pub fn deg2rad(degrees: f64) -> f64 {
    degrees / 180.0 * std::f64::consts::PI
}

/// PHP's `rad2deg`.
#[must_use]
#[allow(clippy::float_arithmetic, reason = "PHP's own arithmetic")]
pub fn rad2deg(radians: f64) -> f64 {
    radians / std::f64::consts::PI * 180.0
}

/// PHP's `fmod`, C's: the remainder with the sign of the dividend.
#[must_use]
#[allow(clippy::float_arithmetic, clippy::modulo_arithmetic, reason = "PHP's own arithmetic")]
pub fn fmod(dividend: f64, divisor: f64) -> f64 {
    dividend % divisor
}

/// PHP's `atan2`.
#[must_use]
#[inline]
pub fn atan2(y: f64, x: f64) -> f64 {
    y.atan2(x)
}

/// PHP's `is_nan`.
#[must_use]
#[inline]
pub fn is_nan(value: f64) -> bool {
    value.is_nan()
}

/// PHP's `log`, to base e when `base` is `None`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a base of 0 or less.
#[expect(clippy::float_arithmetic, clippy::suboptimal_flops, reason = "PHP divides the two logarithms")]
pub fn log(value: f64, base: Option<f64>) -> Result<f64, ValueError> {
    let Some(base) = base else {
        return Ok(value.ln());
    };
    if base.to_bits() == 2.0f64.to_bits() {
        return Ok(value.log2());
    }
    if base.to_bits() == 10.0f64.to_bits() {
        return Ok(value.log10());
    }
    if base.to_bits() == 1.0f64.to_bits() {
        return Ok(f64::NAN);
    }
    if base <= 0.0 {
        return Err(ValueError("log(): Argument #2 ($base) must be greater than 0"));
    }

    Ok(value.ln() / base.ln())
}

/// What PHP's `intdiv` throws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DivisionError {
    /// A `DivisionByZeroError`.
    ByZero,
    /// An `ArithmeticError`.
    Overflow,
}

impl DivisionError {
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::ByZero => "Division by zero",
            Self::Overflow => "Division of Int.MIN by -1 overflows an int",
        }
    }
}

/// PHP's `intdiv`.
///
/// # Errors
///
/// Returns what PHP throws for a divisor of 0, and for the smallest int by -1.
#[inline]
pub fn intdiv(dividend: i64, divisor: i64) -> Result<i64, DivisionError> {
    if divisor == 0 {
        return Err(DivisionError::ByZero);
    }

    dividend.checked_div(divisor).ok_or(DivisionError::Overflow)
}

/// PHP's `RoundingMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundingMode {
    HalfAwayFromZero,
    HalfTowardsZero,
    HalfEven,
    HalfOdd,
    TowardsZero,
    AwayFromZero,
    NegativeInfinity,
    PositiveInfinity,
}

/// PHP's `round` of a float.
#[must_use]
#[inline]
pub fn round(value: f64, places: i64, mode: RoundingMode) -> f64 {
    let half = matches!(
        mode,
        RoundingMode::HalfAwayFromZero | RoundingMode::HalfTowardsZero | RoundingMode::HalfEven | RoundingMode::HalfOdd
    );

    half.then(|| round_clear(value, places)).flatten().unwrap_or_else(|| round_checked(value, places, mode))
}

/// PHP's answer for a value clearly on one side of the half its rounding checks, which is the whole number next to the
/// scaled value, whatever its checks find near a whole one: none for a value too near a half to say so.
#[inline]
#[expect(clippy::float_arithmetic, reason = "PHP's rounding is float arithmetic")]
fn round_clear(value: f64, places: i64) -> Option<f64> {
    // Past it, a float holds no part of a whole number, so adding and taking it away rounds to the nearest one.
    const SHIFT: f64 = 4_503_599_627_370_496.0;
    let exponent = *POWERS_OF_TEN.get(usize::try_from(places).ok()?)?;
    let size = (value * exponent).abs();
    let whole = (size + SHIFT) - SHIFT;
    // Several times what one rounding of the scaled value can be off by.
    let margin = size * 1e-15;
    let clear = size < 1e14 && (size - whole).abs() < 0.5 - margin;

    clear.then(|| whole.copysign(value) / exponent)
}

#[expect(clippy::float_arithmetic, reason = "PHP's rounding is float arithmetic")]
fn round_checked(value: f64, places: i64, mode: RoundingMode) -> f64 {
    if !value.is_finite() || value == 0.0 || (places == 0 && value.to_bits() == value.trunc().to_bits()) {
        return value;
    }
    let lowest = i64::from(i32::MIN) + 1;
    let places = i32::try_from(places.max(lowest)).unwrap_or(i32::MAX);
    let exponent = power_of_ten(places.unsigned_abs());
    // The value with the digits to keep before its point, and the same value back from it.
    let scaled = |value: f64| if places > 0 { value * exponent } else { value / exponent };
    let restored = |value: f64| if places > 0 { value / exponent } else { value * exponent };
    let (mut integral, next) = if value >= 0.0 {
        let integral = scaled(value).floor();
        (integral, integral + 1.0)
    } else {
        let integral = scaled(value).ceil();
        (integral, integral - 1.0)
    };
    // Scaling can leave the integral part 1 short, as 0.285 * 1e10 does.
    if restored(next).to_bits() == value.to_bits() {
        integral = next;
    }
    // Past PHP's precision, rounding changes nothing.
    if integral.abs() >= 1e16 {
        return value;
    }
    let rounded = step(integral, value, restored, mode);
    if places.unsigned_abs() < 23 {
        return restored(rounded);
    }
    let text = format!("{rounded:.6}e{}", places.saturating_neg());

    text.parse::<f64>().ok().filter(|parsed| parsed.is_finite()).unwrap_or(value)
}

/// The powers of ten a float holds exactly.
const POWERS_OF_TEN: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20,
    1e21, 1e22,
];

fn power_of_ten(power: u32) -> f64 {
    let exact = usize::try_from(power).ok().and_then(|power| POWERS_OF_TEN.get(power));

    exact.copied().unwrap_or_else(|| 10f64.powi(i32::try_from(power).unwrap_or(i32::MAX)))
}

/// `integral`, or the integer one further from it, as `mode` picks.
#[expect(clippy::float_arithmetic, reason = "PHP's rounding is float arithmetic")]
fn step(integral: f64, value: f64, restored: impl Fn(f64) -> f64, mode: RoundingMode) -> f64 {
    let size = value.abs();
    let away = integral + 1.0f64.copysign(integral);
    let half = || restored(integral + 0.5f64.copysign(integral)).abs();
    let zero = || restored(integral).abs();
    let even = || integral.rem_euclid(2.0) == 0.0;
    let further = match mode {
        RoundingMode::HalfAwayFromZero => size >= half(),
        RoundingMode::HalfTowardsZero => size > half(),
        RoundingMode::HalfEven => size > half() || (size.to_bits() == half().to_bits() && !even()),
        RoundingMode::HalfOdd => size > half() || (size.to_bits() == half().to_bits() && even()),
        RoundingMode::TowardsZero => false,
        RoundingMode::AwayFromZero => size > zero(),
        RoundingMode::NegativeInfinity => return if value < 0.0 && size > zero() { integral - 1.0 } else { integral },
        RoundingMode::PositiveInfinity => return if value > 0.0 && size > zero() { integral + 1.0 } else { integral },
    };

    if further { away } else { integral }
}

/// What PHP's `base_convert` throws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseError {
    From,
    To,
    /// A number too large for a float, written to this base.
    Infinite(u32),
}

impl BaseError {
    #[must_use]
    pub fn message(self) -> String {
        match self {
            Self::From => "base_convert(): Argument #2 ($from_base) must be between 2 and 36 (inclusive)".to_owned(),
            Self::To => "base_convert(): Argument #3 ($to_base) must be between 2 and 36 (inclusive)".to_owned(),
            Self::Infinite(base) => format!("An infinite value cannot be converted to base {base}"),
        }
    }
}

/// The int `text` writes in `base`, or the float it writes past the largest int, skipping every other character.
#[inline]
fn read_base(text: &[u8], base: u32, warn: &mut Warn<'_>) -> Scalar<'static> {
    // Up to 15 digits of a base up to 16 fit an int, so a text of digits alone needs no check but its bytes'.
    if base <= 16 && text.len() <= 15 {
        let read = text.iter().try_fold(0i64, |int, &byte| {
            let digit = u32::from(HEX_DIGITS[usize::from(byte)]);

            (digit < base).then(|| int.wrapping_mul(i64::from(base)).wrapping_add(i64::from(digit)))
        });
        if let Some(int) = read {
            return Scalar::Int(int);
        }
    }

    read_base_checked(text, base, warn)
}

/// Each byte's value as a digit of a base up to 16, and 16 for a byte that is none.
const HEX_DIGITS: [u8; 256] = {
    let mut digits = [16; 256];
    let mut value = 0;
    while value < 16 {
        let digit = b"0123456789abcdef"[value as usize];
        digits[digit as usize] = value;
        digits[digit.to_ascii_uppercase() as usize] = value;
        value += 1;
    }
    digits
};

/// Any text, read as PHP reads it: with spaces around it, a prefix, bytes that are no digit, and a number past an int.
fn read_base_checked(text: &[u8], base: u32, warn: &mut Warn<'_>) -> Scalar<'static> {
    let start = text.iter().position(|&byte| !is_space(byte)).unwrap_or(text.len());
    let end = text.iter().rposition(|&byte| !is_space(byte)).map_or(start, |last| last + 1);
    let mut digits = &text[start..end];
    if let [b'0', letter, rest @ ..] = digits
        && matches!((base, letter), (16, b'x' | b'X') | (8, b'o' | b'O') | (2, b'b' | b'B'))
    {
        digits = rest;
    }
    let (wide, cutoff) = (i64::from(base), i64::MAX / i64::from(base));
    let last = i64::MAX.wrapping_rem(wide);
    let mut int: i64 = 0;
    let mut skipped = false;
    let mut digits = digits.iter().map(|&byte| char::from(byte).to_digit(36).filter(|&digit| digit < base));
    let past = loop {
        let Some(digit) = digits.next() else {
            break None;
        };
        let Some(digit) = digit else {
            skipped = true;
            continue;
        };
        if int > cutoff || (int == cutoff && i64::from(digit) > last) {
            break Some(digit);
        }
        int = int.wrapping_mul(wide).wrapping_add(i64::from(digit));
    };
    let value =
        past.map_or(Scalar::Int(int), |digit| Scalar::Float(read_float(int, digit, base, digits, &mut skipped)));
    if skipped {
        warn("Invalid characters passed for attempted conversion, these have been ignored");
    }

    value
}

#[expect(
    clippy::float_arithmetic,
    clippy::cast_precision_loss,
    clippy::suboptimal_flops,
    reason = "PHP goes on in a float"
)]
fn read_float(int: i64, digit: u32, base: u32, digits: impl Iterator<Item = Option<u32>>, skipped: &mut bool) -> f64 {
    let next = |value: f64, digit: u32| value * f64::from(base) + f64::from(digit);
    digits.fold(next(int as f64, digit), |value, digit| {
        *skipped |= digit.is_none();
        digit.map_or(value, |digit| next(value, digit))
    })
}

/// PHP's `hexdec`.
#[must_use]
#[inline]
pub fn hexdec(text: &[u8], warn: &mut Warn<'_>) -> Scalar<'static> {
    read_base(text, 16, warn)
}

const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// PHP's `decbin`: a negative int as its two's complement.
#[must_use]
pub fn decbin(value: i64) -> Vec<u8> {
    shifted(value, 1)
}

/// PHP's `decoct`: a negative int as its two's complement.
#[must_use]
pub fn decoct(value: i64) -> Vec<u8> {
    shifted(value, 3)
}

/// The bits of `value` in digits of `bits` bits each, with no leading zero.
#[inline]
fn shifted(value: i64, bits: u32) -> Vec<u8> {
    let mut left = value.cast_unsigned();
    let digits = 64u32.saturating_sub(left.leading_zeros()).div_ceil(bits).max(1);
    let mut written = vec![0; usize::try_from(digits).unwrap_or(1)];
    for byte in written.iter_mut().rev() {
        *byte = DIGITS[usize::try_from(left & ((1 << bits) - 1)).unwrap_or_default()];
        left >>= bits;
    }

    written
}

/// PHP's `dechex`: a negative int as its two's complement.
#[must_use]
pub fn dechex(value: i64) -> Vec<u8> {
    shifted(value, 4)
}

/// PHP's `base_convert`.
///
/// # Errors
///
/// Returns what PHP throws for a base outside 2 to 36, and for a number too large for a float.
pub fn base_convert(number: &[u8], from: i64, to: i64, warn: &mut Warn<'_>) -> Result<Vec<u8>, BaseError> {
    let base = |base: i64| u32::try_from(base).ok().filter(|base| (2..=36).contains(base));
    let from = base(from).ok_or(BaseError::From)?;
    let to = base(to).ok_or(BaseError::To)?;
    match read_base(number, from, warn) {
        Scalar::Float(value) if value.is_infinite() => Err(BaseError::Infinite(to)),
        Scalar::Float(value) => Ok(write_float(value, to)),
        Scalar::Int(value) => Ok(write_int(value.unsigned_abs(), to)),
        _ => Ok(write_int(0, to)),
    }
}

fn write_int(mut value: u64, base: u32) -> Vec<u8> {
    let base = u64::from(base);
    let mut written = [0; 64];
    let mut at = written.len();
    loop {
        at -= 1;
        written[at] = DIGITS[usize::try_from(value % base).unwrap_or_default()];
        value /= base;
        if value == 0 || at == 0 {
            return written[at..].to_vec();
        }
    }
}

#[expect(
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "PHP divides the float and truncates each remainder to a digit"
)]
fn write_float(mut value: f64, base: u32) -> Vec<u8> {
    let base = f64::from(base);
    let mut written = Vec::new();
    loop {
        written.push(DIGITS[value.rem_euclid(base) as usize]);
        value /= base;
        if value.abs() < 1.0 {
            written.reverse();
            return written;
        }
    }
}

/// PHP's `abs` of an int. The smallest int's is a float.
#[must_use]
#[inline]
pub fn abs_int(value: i64) -> Scalar<'static> {
    value.checked_abs().map_or(Scalar::Float(i64::MIN.unsigned_abs() as f64), Scalar::Int)
}

/// PHP's `abs` of a float.
#[must_use]
#[inline]
pub fn abs_float(value: f64) -> f64 {
    value.abs()
}

/// PHP's `floor`.
#[must_use]
pub fn floor(value: f64) -> f64 {
    value.floor()
}

/// PHP's `is_finite`.
#[must_use]
pub fn is_finite(value: f64) -> bool {
    value.is_finite()
}

/// PHP's `is_infinite`.
#[must_use]
pub fn is_infinite(value: f64) -> bool {
    value.is_infinite()
}

/// PHP's `max` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
#[inline]
pub fn max(values: &[i64]) -> Result<i64, ValueError> {
    let empty = ValueError("max(): Argument #1 ($value) must contain at least one element");

    furthest(values, i64::max).ok_or(empty)
}

/// PHP's `min` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
#[inline]
pub fn min(values: &[i64]) -> Result<i64, ValueError> {
    let empty = ValueError("min(): Argument #1 ($value) must contain at least one element");

    furthest(values, i64::min).ok_or(empty)
}

/// The one of `values` that `pick` keeps over every other.
#[inline]
fn furthest(values: &[i64], pick: impl Fn(i64, i64) -> i64 + Copy) -> Option<i64> {
    // A few go one by one, which groups of them only delay.
    if values.len() < 16 {
        return values.iter().reduce(|kept, value| if pick(*kept, *value) == *kept { kept } else { value }).copied();
    }

    furthest_of_many(values, pick)
}

/// As [`furthest`], of sixteen values or more.
#[inline(never)]
fn furthest_of_many(values: &[i64], pick: impl Fn(i64, i64) -> i64 + Copy) -> Option<i64> {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has what the function is written for.
        return unsafe { furthest_wide(values, pick) };
    }

    furthest_side_by_side(values, pick)
}

/// As [`furthest_side_by_side`], on a processor that compares four numbers at once.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline(never)]
fn furthest_wide(values: &[i64], pick: impl Fn(i64, i64) -> i64 + Copy) -> Option<i64> {
    furthest_side_by_side(values, pick)
}

/// Keeps sixteen answers side by side, so no comparison waits on the one before it.
#[inline(always)]
fn furthest_side_by_side(values: &[i64], pick: impl Fn(i64, i64) -> i64 + Copy) -> Option<i64> {
    let (rows, rest) = values.as_chunks::<16>();
    let (first, rows) = rows.split_first()?;
    let mut kept = *first;
    for row in rows {
        for (kept, &value) in kept.iter_mut().zip(row) {
            *kept = pick(*kept, value);
        }
    }

    kept.into_iter().chain(rest.iter().copied()).reduce(pick)
}

/// PHP's `octdec`: a `float` once the number passes an int.
pub fn octdec(text: &[u8], warn: &mut Warn<'_>) -> Scalar<'static> {
    read_base(text, 8, warn)
}

/// PHP's `bindec`: a `float` once the number passes an int.
pub fn bindec(text: &[u8], warn: &mut Warn<'_>) -> Scalar<'static> {
    read_base(text, 2, warn)
}

/// PHP's `number_format` of a `float`, with `places` digits after `point` and `separator` between each three before it.
#[must_use]
pub fn number_format(value: f64, places: i64, point: &[u8], separator: &[u8]) -> Vec<u8> {
    // A float of 2^52 or more has no fraction, and PHP writes one that an int holds as that int.
    const WHOLE: f64 = 4_503_599_627_370_496.0;
    let least = i64::MIN as f64;
    if value.abs() >= WHOLE && (value == least || value.abs() < least.abs()) {
        return number_format_int(value as i64, places, point, separator);
    }
    let rounded = round(value.abs(), places, RoundingMode::HalfAwayFromZero);
    if !rounded.is_finite() {
        return if rounded.is_nan() { b"nan".to_vec() } else { b"inf".to_vec() };
    }
    // PHP's printf writes no more than 500 digits after the point, and number_format pads the rest.
    let places = usize::try_from(places).unwrap_or(0);
    let written = format!("{rounded:.*}", places.min(500));
    let (whole, fraction) = written.split_once('.').unwrap_or((&written, ""));
    let mut formatted = grouped(value < 0.0 && rounded != 0.0, whole.as_bytes(), separator);
    if places > 0 {
        formatted.extend_from_slice(point);
        formatted.extend_from_slice(fraction.as_bytes());
        formatted.resize(formatted.len() + places - fraction.len(), b'0');
    }

    formatted
}

/// What [`number_format`] and [`number_format_int`] give for a number of few digits, which `give` takes.
///
/// `digits` are all of the number's, with the last `places` of them after the point. None where the text needs more
/// room than this has.
pub(crate) fn written_number<R>(
    negative: bool,
    mut digits: u64,
    places: usize,
    point: &[u8],
    separator: &[u8],
    give: impl FnOnce(&[u8]) -> R,
) -> Option<R> {
    // At most 20 digits, six separators and a point of at most four bytes, and a sign.
    let mut held = [b'0'; 64];
    if places > 18 || point.len() > 4 || separator.len() > 4 {
        return None;
    }
    let mut at = held.len();
    let mut put = |bytes: &[u8]| {
        at -= bytes.len();
        held[at..at + bytes.len()].copy_from_slice(bytes);
    };
    for _ in 0..places {
        put(&[b'0' + (digits % 10) as u8]);
        digits /= 10;
    }
    if places > 0 {
        put(point);
    }
    let mut count = 0;
    while count == 0 || digits > 0 {
        if count > 0 && count % 3 == 0 {
            put(separator);
        }
        put(&[b'0' + (digits % 10) as u8]);
        digits /= 10;
        count += 1;
    }
    if negative {
        put(b"-");
    }

    Some(give(&held[at..]))
}

/// The digits of a `float` rounded to `places` after the point, with whether it is below zero. None where a `float`
/// may not hold each of them.
#[expect(clippy::float_arithmetic, reason = "the digits before the point are the number's own times ten")]
pub(crate) fn digits_of(value: f64, places: i64) -> Option<(bool, u64)> {
    const EXACT: f64 = 9_007_199_254_740_992.0;
    let ten = 10f64.powi(i32::try_from(places).ok().filter(|places| (0..=15).contains(places))?);
    let rounded = round(value.abs(), places, RoundingMode::HalfAwayFromZero);
    let digits = (rounded * ten).round();

    (digits < EXACT && digits / ten == rounded).then_some((value < 0.0 && digits > 0.0, digits as u64))
}

/// PHP's `number_format` of an int, which `places` below 0 rounds to tens, hundreds and so on.
#[must_use]
pub fn number_format_int(value: i64, places: i64, point: &[u8], separator: &[u8]) -> Vec<u8> {
    let mut size = value.unsigned_abs();
    if places < 0 {
        size = match u32::try_from(places.unsigned_abs()).ok().and_then(|places| 10u64.checked_pow(places)) {
            Some(power) => (size / power + u64::from(size % power >= power / 2)).wrapping_mul(power),
            None => 0,
        };
    }
    let mut formatted = grouped(value < 0 && size != 0, size.to_string().as_bytes(), separator);
    if let Ok(places @ 1..) = usize::try_from(places) {
        formatted.extend_from_slice(point);
        formatted.resize(formatted.len() + places, b'0');
    }

    formatted
}

fn grouped(negative: bool, digits: &[u8], separator: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(digits.len() + digits.len() / 3 * separator.len() + 1);
    if negative {
        written.push(b'-');
    }
    for (at, &digit) in digits.iter().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            written.extend_from_slice(separator);
        }
        written.push(digit);
    }

    written
}

#[cfg(test)]
mod tests {
    use super::max;
    use super::min;

    #[test]
    fn furthest_of_any_length() {
        let mut number = 7i64;
        for length in 1..120 {
            for last in [i64::MIN, 0, i64::MAX] {
                let mut values: Vec<i64> = std::iter::repeat_with(|| {
                    number = number.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    number >> (length % 60)
                })
                .take(length)
                .collect();
                if last != 0 {
                    values[length * 5 / 7] = last;
                }
                assert_eq!(max(&values).ok(), values.iter().copied().max());
                assert_eq!(min(&values).ok(), values.iter().copied().min());
            }
        }
        assert!(max(&[]).is_err());
        assert!(min(&[]).is_err());
    }
}
