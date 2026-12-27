//! ext/bcmath, whose numbers are decimal texts.

use std::cmp::Ordering;

use memchr::memchr;

use crate::ValueError;
use crate::math::RoundingMode;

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

/// A number as its digits, `places` of them after the point.
#[derive(Debug, Clone)]
struct Exact {
    negative: bool,
    /// Each digit's value, none that leads with a zero.
    digits: Vec<u8>,
    places: usize,
}

impl Exact {
    fn read(text: &[u8]) -> Option<Self> {
        Number::read(text, usize::MAX).map(|number| Self {
            negative: number.negative,
            digits: digits(&number, 0),
            places: number.fraction.len(),
        })
    }

    fn whole(digits: Vec<u8>) -> Self {
        Self { negative: false, digits, places: 0 }
    }

    fn one() -> Self {
        Self::whole(vec![1])
    }

    fn is_zero(&self) -> bool {
        self.digits.is_empty()
    }

    fn is_one(&self) -> bool {
        self.digits.len() == self.places + 1 && self.digits[0] == 1 && self.digits[1..].iter().all(|&digit| digit == 0)
    }

    /// How many digits stand before the point, the zero of a number below 1 too.
    fn integers(&self) -> usize {
        self.digits.len().saturating_sub(self.places).max(1)
    }

    /// The digits with `places` of them after the point, which is no fewer than it has.
    fn at(&self, places: usize) -> Vec<u8> {
        let mut digits = self.digits.clone();
        if !digits.is_empty() {
            digits.resize(digits.len() + places - self.places, 0);
        }

        digits
    }

    /// The number cut to `places` decimals.
    fn cut(mut self, places: usize) -> Self {
        if self.places > places {
            self.digits.truncate(self.digits.len().saturating_sub(self.places - places));
            self.places = places;
        }
        self.negative &= !self.is_zero();

        self
    }

    fn printed(&self, scale: usize) -> Vec<u8> {
        printed(&self.digits, self.places, scale, self.negative)
    }

    fn sum(&self, other: &Self, taken: bool) -> Self {
        let places = self.places.max(other.places);
        let (first, second) = (self.at(places), other.at(places));
        let other_negative = other.negative != taken;
        if self.negative == other_negative {
            return Self { negative: self.negative, digits: added(&first, &second), places };
        }
        let larger = (first.len(), &first) >= (second.len(), &second);
        let (mut left, less) = if larger { (first, second) } else { (second, first) };
        take_away(&mut left, &less);
        let negative = !left.is_empty() && if larger { self.negative } else { other_negative };

        Self { negative, digits: left, places }
    }

    fn times(&self, other: &Self) -> Self {
        let digits = multiplied(&self.digits, &other.digits);
        let negative = !digits.is_empty() && self.negative != other.negative;

        Self { negative, digits, places: self.places + other.places }
    }

    /// The quotient cut to `scale` decimals, of a divisor that is not zero.
    fn over(&self, divisor: &Self, scale: usize) -> Self {
        let mut numerator = self.at(self.places);
        if !numerator.is_empty() {
            numerator.resize(numerator.len() + divisor.places + scale, 0);
        }
        let mut under = divisor.digits.clone();
        under.resize(under.len() + self.places, 0);
        let (mut quotient, _) = long_division(&numerator, &under);
        let led = quotient.iter().position(|&digit| digit != 0).unwrap_or(quotient.len());
        quotient.drain(..led);
        let negative = !quotient.is_empty() && self.negative != divisor.negative;

        Self { negative, digits: quotient, places: scale }
    }

    /// bc_divmod's remainder, cut to `scale` decimals.
    fn left_of(&self, divisor: &Self, scale: usize) -> Self {
        let taken = self.over(divisor, 0).times(divisor);

        self.sum(&taken, true).cut(scale)
    }

    /// Whether the number cut to `places` is 0 or 1 in its last place.
    fn near_zero(&self, places: usize) -> bool {
        let cut = self.clone().cut(places);

        cut.digits.is_empty() || cut.digits == [1]
    }
}

fn added(first: &[u8], second: &[u8]) -> Vec<u8> {
    let mut sum = Vec::with_capacity(first.len().max(second.len()) + 1);
    let (mut first, mut second) = (first.iter().rev(), second.iter().rev());
    let mut carried = 0;
    loop {
        let (one, two) = (first.next(), second.next());
        if one.is_none() && two.is_none() && carried == 0 {
            break;
        }
        let total = one.copied().unwrap_or(0) + two.copied().unwrap_or(0) + carried;
        carried = u8::from(total > 9);
        sum.push(total - 10 * carried);
    }
    sum.reverse();

    sum
}

/// The digits eight at a time, the lowest first.
fn limbs(digits: &[u8]) -> Vec<u64> {
    digits.rchunks(8).map(|chunk| chunk.iter().fold(0, |limb, &digit| limb * 10 + u64::from(digit))).collect()
}

fn multiplied(first: &[u8], second: &[u8]) -> Vec<u8> {
    const BASE: u64 = 100_000_000;
    let (first, second) = (limbs(first), limbs(second));
    let mut product = vec![0; first.len() + second.len()];
    for (at, &one) in first.iter().enumerate() {
        let mut carried = 0;
        for (place, &two) in product[at..].iter_mut().zip(&second) {
            let total = *place + one * two + carried;
            *place = total % BASE;
            carried = total / BASE;
        }
        if let Some(place) = product.get_mut(at + second.len()) {
            *place += carried;
        }
    }
    let mut digits = Vec::with_capacity(product.len() * 8);
    for &limb in product.iter().rev() {
        let mut unit = BASE / 10;
        while unit > 0 {
            let digit = (limb / unit % 10) as u8;
            if digit != 0 || !digits.is_empty() {
                digits.push(digit);
            }
            unit /= 10;
        }
    }

    digits
}

fn scale_of(function: &str, place: u32, scale: i64) -> Result<usize, Refused> {
    let fits = usize::try_from(scale).ok().filter(|&scale| i32::try_from(scale).is_ok());

    fits.ok_or_else(|| {
        Refused::Value(format!("{function}(): Argument #{place} ($scale) must be between 0 and 2147483647"))
    })
}

fn exact(function: &str, place: u32, name: &str, text: &[u8]) -> Result<Exact, Refused> {
    Exact::read(text)
        .ok_or_else(|| Refused::Value(format!("{function}(): Argument #{place} (${name}) is not well-formed")))
}

fn pair(function: &str, first: &[u8], second: &[u8], scale: i64) -> Result<(Exact, Exact, usize), Refused> {
    let scale = scale_of(function, 3, scale)?;

    Ok((exact(function, 1, "num1", first)?, exact(function, 2, "num2", second)?, scale))
}

/// PHP's `bcadd`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcadd(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = pair("bcadd", first, second, scale)?;

    Ok(first.sum(&second, false).printed(scale))
}

/// PHP's `bcsub`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcsub(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = pair("bcsub", first, second, scale)?;

    Ok(first.sum(&second, true).printed(scale))
}

/// PHP's `bcmul`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcmul(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = pair("bcmul", first, second, scale)?;

    Ok(first.times(&second).printed(scale))
}

/// PHP's `bcdivmod`: the whole quotient, and what is left.
///
/// # Errors
///
/// Returns PHP's `ValueError` or `DivisionByZeroError`.
pub fn bcdivmod(first: &[u8], second: &[u8], scale: i64) -> Result<[Vec<u8>; 2], Refused> {
    let (first, second, scale) = pair("bcdivmod", first, second, scale)?;
    if second.is_zero() {
        return Err(Refused::ByZero("Division by zero"));
    }

    Ok([first.over(&second, 0).printed(0), first.left_of(&second, scale).printed(scale)])
}

/// PHP's `bcpow`.
///
/// # Errors
///
/// Returns PHP's `ValueError` or `DivisionByZeroError`.
pub fn bcpow(base: &[u8], exponent: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let scale = scale_of("bcpow", 3, scale)?;
    let base = exact("bcpow", 1, "num", base)?;
    let exponent = exact("bcpow", 2, "exponent", exponent)?;
    let refused = |why: &str| Refused::Value(format!("bcpow(): Argument #2 ($exponent) {why}"));
    if exponent.places > 0 {
        return Err(refused("cannot have a fractional part"));
    }
    let times = exponent
        .digits
        .iter()
        .try_fold(0i64, |times, &digit| times.checked_mul(10).and_then(|times| times.checked_add(i64::from(digit))));
    let times = times.ok_or_else(|| refused("is too large"))?.unsigned_abs();
    if times == 0 {
        return Ok(Exact::one().printed(scale));
    }
    let inverted = exponent.negative;
    if base.is_zero() {
        return if inverted { Err(Refused::ByZero("Negative power of zero")) } else { Ok(base.printed(scale)) };
    }
    let mut power = Exact::one();
    for bit in (0..u64::BITS - times.leading_zeros()).rev() {
        power = power.times(&power);
        if times & (1 << bit) != 0 {
            power = power.times(&base);
        }
    }
    if inverted {
        return Ok(Exact::one().over(&power, scale).printed(scale));
    }

    Ok(power.printed(scale))
}

/// PHP's `bcpowmod`.
///
/// # Errors
///
/// Returns PHP's `ValueError` or `DivisionByZeroError`.
pub fn bcpowmod(base: &[u8], exponent: &[u8], modulus: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let scale = scale_of("bcpowmod", 4, scale)?;
    let base = exact("bcpowmod", 1, "num", base)?;
    let exponent = exact("bcpowmod", 2, "exponent", exponent)?;
    let modulus = exact("bcpowmod", 3, "modulus", modulus)?;
    let refused = |place: u32, name: &str, why: &str| {
        Err(Refused::Value(format!("bcpowmod(): Argument #{place} (${name}) {why}")))
    };
    let fraction = "cannot have a fractional part";
    if base.places > 0 {
        return refused(1, "num", fraction);
    }
    if exponent.places > 0 {
        return refused(2, "exponent", fraction);
    }
    if exponent.negative {
        return refused(2, "exponent", "must be greater than or equal to 0");
    }
    if modulus.places > 0 {
        return refused(3, "modulus", fraction);
    }
    if modulus.is_zero() {
        return Err(Refused::ByZero("Modulo by zero"));
    }
    if modulus.is_one() {
        return Ok(Exact::whole(Vec::new()).printed(scale));
    }
    let two = Exact::whole(vec![2]);
    let (mut power, mut left, mut kept) = (base, exponent, Exact::one());
    while !left.is_zero() {
        if left.digits.last().is_some_and(|&digit| digit % 2 == 1) {
            kept = kept.times(&power).left_of(&modulus, scale);
        }
        left = left.over(&two, 0);
        power = power.times(&power).left_of(&modulus, scale);
    }

    Ok(kept.printed(scale))
}

/// PHP's `bcsqrt`, by libbcmath's steps of Newton's method, whose cuts give its last digit.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcsqrt(number: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let scale = scale_of("bcsqrt", 2, scale)?;
    let number = exact("bcsqrt", 1, "num", number)?;
    if number.negative {
        return Err(Refused::Value("bcsqrt(): Argument #1 ($num) must be greater than or equal to 0".to_owned()));
    }
    if number.is_zero() || number.is_one() {
        return Ok(number.cut(0).printed(scale));
    }
    let wanted = scale.max(number.places);
    // Below 1 the first guess is 1, and above it ten to half as many digits.
    let (mut guess, mut cut) = if number.digits.len() <= number.places {
        (Exact::one(), number.places)
    } else {
        let mut digits = vec![1];
        digits.resize(number.integers() / 2 + 1, 0);
        (Exact::whole(digits), 3)
    };
    let half = Exact { negative: false, digits: vec![5], places: 1 };
    loop {
        let before = guess.clone();
        let summed = number.over(&before, cut).sum(&before, false);
        let product = summed.times(&half);
        let places = product.places.min(cut.max(summed.places).max(1));
        guess = product.cut(places);
        if guess.sum(&before, true).near_zero(cut) {
            if cut > wanted {
                break;
            }
            cut = cut.saturating_mul(3).min(wanted + 1);
        }
    }

    Ok(guess.cut(wanted).printed(scale))
}

/// PHP's `bcfloor`, or `bcceil` where `up`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcfloor_or_ceil(number: &[u8], up: bool) -> Result<Vec<u8>, Refused> {
    let function = if up { "bcceil" } else { "bcfloor" };
    let number = exact(function, 1, "num", number)?;
    let fraction = number.places > 0;
    let negative = number.negative;
    let mut digits = number.digits;
    digits.truncate(digits.len().saturating_sub(number.places));
    // Past zero in the way the function rounds, a fraction takes the number one further.
    if fraction && negative != up {
        digits = added(&digits, &[1]);
    }

    Ok(printed(&digits, 0, 0, negative))
}

/// PHP's `bcround`, half away from zero.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcround(number: &[u8], precision: i64) -> Result<Vec<u8>, Refused> {
    bcround_by(number, precision, RoundingMode::HalfAwayFromZero)
}

/// PHP's `bcround` of a number to `precision` decimals, by `mode`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcround_by(number: &[u8], precision: i64, mode: RoundingMode) -> Result<Vec<u8>, Refused> {
    if precision > i64::from(i32::MAX) {
        let why = "bcround(): Argument #2 ($precision) must be between -9223372036854775808 and 2147483647";

        return Err(Refused::Value(why.to_owned()));
    }
    let number = exact("bcround", 1, "num", number)?;
    let scale = usize::try_from(precision).unwrap_or(0);
    // How many of the last digits the precision drops.
    let dropped = i64::try_from(number.places).unwrap_or(i64::MAX).saturating_sub(precision);
    let Some(dropped) = usize::try_from(dropped).ok().filter(|&dropped| dropped > 0) else {
        return Ok(number.printed(scale));
    };
    let kept = number.digits.len().saturating_sub(dropped);
    let mut digits = number.digits[..kept].to_vec();
    // The first digit dropped is a zero the number leaves out when the precision drops more digits than it has.
    let (first, rest) = if dropped > number.digits.len() {
        (0, &*number.digits)
    } else {
        (number.digits[kept], &number.digits[kept + 1..])
    };
    let inexact = rest.iter().any(|&digit| digit != 0);
    let odd = digits.last().is_some_and(|digit| digit % 2 == 1);
    let up = match mode {
        RoundingMode::HalfAwayFromZero => first >= 5,
        RoundingMode::HalfTowardsZero => first > 5 || (first == 5 && inexact),
        RoundingMode::HalfEven => first > 5 || (first == 5 && (inexact || odd)),
        RoundingMode::HalfOdd => first > 5 || (first == 5 && (inexact || !odd)),
        RoundingMode::TowardsZero => false,
        RoundingMode::AwayFromZero => first > 0 || inexact,
        RoundingMode::NegativeInfinity => number.negative && (first > 0 || inexact),
        RoundingMode::PositiveInfinity => !number.negative && (first > 0 || inexact),
    };
    if up {
        digits = added(&digits, &[1]);
    }
    if precision < 0 && !digits.is_empty() {
        digits.resize(digits.len() + precision.unsigned_abs() as usize, 0);
    }

    Ok(printed(&digits, scale, scale, number.negative))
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
