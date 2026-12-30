//! ext/bcmath, whose numbers are decimal texts.

#![allow(
    clippy::big_endian_bytes,
    clippy::little_endian_bytes,
    reason = "eight digits stand in a word with the first in its highest byte, on every processor"
)]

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
    if second.whole.is_empty() && second.fraction.is_empty() {
        return Err(Refused::ByZero("Division by zero"));
    }
    let negative = first.negative != second.negative;
    // Both as whole numbers: the numerator with the zeros that give `scale` decimals, in one machine number
    // where they fit.
    let whole = |number: &Number<'_>, zeros: usize| {
        u128::from(number.machine()?).checked_mul(10u128.checked_pow(u32::try_from(zeros).ok()?)?)
    };
    if let (Some(numerator), Some(divisor)) =
        (whole(&first, second.fraction.len().saturating_add(scale)), whole(&second, first.fraction.len()))
    {
        let mut held = [0; 39];
        let digits = written(numerator / divisor, &mut held);

        return Ok(printed(digits, scale, scale, negative));
    }
    let above = first.whole.len() + first.fraction.len() + second.fraction.len() + scale;
    let under = second.whole.len() + second.fraction.len() + first.fraction.len();
    // What is left, a zero above the numerator, then the divisor, then the quotient.
    let mut held = vec![0; 1 + above + under + above];
    let (left, rest) = held.split_at_mut(1 + above);
    let (divisor, quotient) = rest.split_at_mut(under);
    for (number, into) in [(&first, &mut left[1..]), (&second, &mut *divisor)] {
        // Each part in a copy and a pass of its own, so both run in SIMD.
        let (whole, fraction) = into.split_at_mut(number.whole.len());
        for (part, text) in [(whole, number.whole), (&mut fraction[..number.fraction.len()], number.fraction)] {
            part.copy_from_slice(text);
            for digit in part {
                *digit -= b'0';
            }
        }
    }
    let led = divisor.iter().position(|&digit| digit != 0).unwrap_or(under);
    let divisor = &divisor[led..];
    if divisor.len() <= 11 {
        short_division(&left[1..], divisor, quotient);
    } else {
        divided(left, divisor, quotient);
    }

    Ok(printed(quotient, scale, scale, negative))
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

    /// The number to the power of `times`, which is above zero. It works in limbs from the first product to the
    /// last, or in one machine number where the answer fits one.
    fn raised(&self, times: u64) -> Self {
        let negative = self.negative && times % 2 == 1;
        let places = self.places.saturating_mul(usize::try_from(times).unwrap_or(usize::MAX));
        let small = (self.digits.len() <= 38)
            .then(|| self.digits.iter().fold(0u128, |value, &digit| value * 10 + u128::from(digit)))
            .and_then(|value| value.checked_pow(u32::try_from(times).ok()?));
        if let Some(left) = small {
            let mut held = [0; 39];
            let digits = written(left, &mut held).to_vec();

            return Self { negative, digits, places };
        }
        let base = limbs(&self.digits);
        let mut power = base.clone();
        for bit in (0..u64::BITS - 1 - times.leading_zeros()).rev() {
            power = limb_product(&power, &power);
            if times & (1 << bit) != 0 {
                power = limb_product(&power, &base);
            }
        }

        Self { negative, digits: unlimbed(&power), places }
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

/// The eight digits of `text` at `at`, each as its value, the first in the highest byte.
fn eight(text: &[u8], at: usize) -> u64 {
    let mut digits = [0; 8];
    digits.copy_from_slice(&text[at..at + 8]);

    u64::from_be_bytes(digits) - u64::from_be_bytes([b'0'; 8])
}

/// The text of `first` plus `second`, or less it where `taken`, cut or filled to `scale` decimals.
///
/// It reads the digits where the numbers hold them and works eight at a time: a byte that carries or borrows runs
/// past the digits, so the carry is the one the machine's own addition and subtraction take to the next byte.
fn summed(first: &Number<'_>, second: &Number<'_>, taken: bool, scale: usize) -> Vec<u8> {
    let places = first.fraction.len().max(second.fraction.len());
    // Room for a carry, in whole runs of eight.
    let width = (first.whole.len().max(second.whole.len()) + 1 + places).next_multiple_of(8);
    let point = width - places;
    let second_negative = second.negative != taken;
    let adds = first.negative == second_negative;
    // A difference takes the smaller number from the larger one, whose sign it has.
    let swapped = !adds && first.size(second) == Ordering::Less;
    let (top, under) = if swapped { (second, first) } else { (first, second) };
    let negative = if swapped { second_negative } else { first.negative };
    // The two numbers, their points one above the other, and then room for the point and the sign.
    let mut digits = Vec::with_capacity(2 * width + 2);
    digits.resize(2 * width, b'0');
    for (number, row) in [(top, 0), (under, width)] {
        digits[row + point - number.whole.len()..row + point].copy_from_slice(number.whole);
        digits[row + point..row + point + number.fraction.len()].copy_from_slice(number.fraction);
    }
    // What takes a byte past 255 when its two digits and the carry reach ten.
    let past = u64::from_be_bytes([246; 8]);
    let mut carried = 0;
    for at in (0..width).step_by(8).rev() {
        let (one, two) = (eight(&digits, at), eight(&digits, width + at));
        let (total, over) = if adds {
            let (total, over) = (one + past).overflowing_add(two);
            let (total, more) = total.overflowing_add(carried);
            (total, over | more)
        } else {
            let (total, under) = one.overflowing_sub(two);
            let (total, more) = total.overflowing_sub(carried);
            (total, under | more)
        };
        carried = u64::from(over);
        // A byte with its high bit set carried nothing, or borrowed, so it is ten past its digit.
        let beyond = ((total >> 7) & u64::from_be_bytes([1; 8])) * 246;
        let total = total - beyond + u64::from_be_bytes([b'0'; 8]);
        digits[at..at + 8].copy_from_slice(&total.to_be_bytes());
    }
    digits.truncate(point + places.min(scale));
    let led = digits[..point - 1].iter().position(|&digit| digit != b'0').unwrap_or(point - 1);
    // Zero has no sign.
    let signed = negative && digits.iter().any(|&digit| digit != b'0');
    if scale > 0 {
        digits.insert(point, b'.');
        digits.resize(point + 1 + scale, b'0');
    }
    if signed {
        // Below the lead there is a zero, since the width holds a carry.
        if led == 0 {
            digits.insert(0, b'-');
        } else {
            digits[led - 1] = b'-';
            digits.drain(..led - 1);
        }
    } else {
        digits.drain(..led);
    }

    digits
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
    unlimbed(&limb_product(&limbs(first), &limbs(second)))
}

/// What a limb counts to: eight digits.
const LIMB: u64 = 100_000_000;

/// The product of two numbers in limbs, the lowest first, with no zero above the highest.
fn limb_product(first: &[u64], second: &[u64]) -> Vec<u64> {
    // Each product is below 10^16, so a place holds this many before it must carry.
    const ROWS: usize = 1000;
    let carry = |product: &mut [u64]| {
        let mut carried = 0;
        for place in product {
            let total = *place + carried;
            *place = total % LIMB;
            carried = total / LIMB;
        }
    };
    let mut product = vec![0; first.len() + second.len()];
    for (at, &one) in first.iter().enumerate() {
        for (place, &two) in product[at..].iter_mut().zip(second) {
            *place += one * two;
        }
        if at % ROWS == ROWS - 1 {
            carry(&mut product);
        }
    }
    carry(&mut product);
    while product.last() == Some(&0) {
        product.pop();
    }

    product
}

/// The eight digits of a limb, which halves it three times with each half in its own lane of one register.
fn spread(limb: u64) -> [u8; 8] {
    let fours = (limb / 10_000) | ((limb % 10_000) << 32);
    // In each lane, `* 10486 >> 20` divides by 100 and `* 103 >> 10` by 10.
    let high = ((fours * 10_486) >> 20) & 0x0000_007f_0000_007f;
    let twos = high | ((fours - high * 100) << 16);
    let high = ((twos * 103) >> 10) & 0x000f_000f_000f_000f;

    (high | ((twos - high * 10) << 8)).to_le_bytes()
}

/// The digits of the limbs, none that leads with a zero.
fn unlimbed(limbs: &[u64]) -> Vec<u8> {
    let mut digits = vec![0; limbs.len() * 8];
    for (run, &limb) in digits.rchunks_exact_mut(8).zip(limbs) {
        run.copy_from_slice(&spread(limb));
    }
    let led = digits.iter().position(|&digit| digit != 0).unwrap_or(digits.len());
    digits.drain(..led);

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
    let (first, second, scale) = operands("bcadd", first, second, scale)?;

    Ok(summed(&first, &second, false, scale))
}

/// The text a `BcMath\Number` of `text` holds, which keeps as many decimals as `text` writes.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn number(text: &[u8]) -> Result<Vec<u8>, Refused> {
    let read = Number::read(text, usize::MAX).ok_or_else(|| {
        Refused::Value("BcMath\\Number::__construct(): Argument #1 ($num) is not well-formed".to_owned())
    })?;
    let scale = find(b'.', text).map_or(0, |point| text.len() - point - 1);
    let mut held = Vec::with_capacity(read.whole.len() + scale + 3);
    if read.negative {
        held.push(b'-');
    }
    held.extend_from_slice(if read.whole.is_empty() { b"0" } else { read.whole });
    if scale > 0 {
        held.push(b'.');
        let after = held.len() + scale;
        held.extend_from_slice(read.fraction);
        held.resize(after, b'0');
    }

    Ok(held)
}

/// Whether [`number`] gives `text` as it is.
pub(crate) fn is_canonical(text: &[u8]) -> bool {
    if Few::read(text).is_some() {
        return true;
    }
    let Some(read) = Number::parse(text, usize::MAX) else {
        return false;
    };
    let decimals = find(b'.', text).map_or(0, |point| text.len() - point);

    // A point with no decimals after it is left out.
    decimals != 1
        && text.first() != Some(&b'+')
        && read.negative == (text.first() == Some(&b'-'))
        && text.len() == usize::from(read.negative) + read.whole.len().max(1) + decimals
}

/// A number whose digits fit one machine number: `value`, with its last `scale` digits after the point. Most prices
/// and amounts are one, so their arithmetic writes no digits but the answer's.
#[derive(Clone, Copy)]
pub(crate) struct Few {
    value: i64,
    scale: u32,
}

impl Few {
    /// Of a canonical text of at most 18 digits. None is no answer: the arithmetic over texts then gives it.
    pub(crate) fn read(text: &[u8]) -> Option<Self> {
        let (negative, digits) = match text {
            [b'-', rest @ ..] => (true, rest),
            rest => (false, rest),
        };
        if digits.is_empty()
            || digits.len() > 19
            || (digits[0] == b'0' && digits.get(1).is_some_and(|&next| next != b'.'))
        {
            return None;
        }
        let (mut value, mut point) = (0u64, None);
        for (at, &byte) in digits.iter().enumerate() {
            if byte.is_ascii_digit() {
                value = value * 10 + u64::from(byte - b'0');
            } else if byte == b'.' && at > 0 && point.is_none() {
                point = Some(at);
            } else {
                return None;
            }
        }
        let scale = match point {
            Some(point) if point + 1 == digits.len() => return None,
            Some(point) => (digits.len() - point - 1) as u32,
            None if digits.len() > 18 => return None,
            None => 0,
        };
        if negative && value == 0 {
            return None;
        }
        let value = value.cast_signed();

        Some(Self { value: if negative { -value } else { value }, scale })
    }

    /// The number with `scale` decimals, which is no fewer than it has.
    fn at(self, scale: u32) -> Option<i64> {
        self.value.checked_mul(10i64.checked_pow(scale - self.scale)?)
    }

    pub(crate) fn plus(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);

        Some(Self { value: self.at(scale)?.checked_add(other.at(scale)?)?, scale })
    }

    pub(crate) fn less(self, other: Self) -> Option<Self> {
        self.plus(Self { value: -other.value, scale: other.scale })
    }

    pub(crate) fn times(self, other: Self) -> Option<Self> {
        Some(Self { value: self.value.checked_mul(other.value)?, scale: self.scale + other.scale })
    }

    pub(crate) fn compare(self, other: Self) -> Option<Ordering> {
        let scale = self.scale.max(other.scale);

        Some(self.at(scale)?.cmp(&other.at(scale)?))
    }

    /// Whether the number has no more than `scale` decimals.
    pub(crate) fn fits(self, scale: i64) -> bool {
        i64::from(self.scale) <= scale
    }

    /// The number with `precision` decimals, by `mode`.
    pub(crate) fn rounded(self, precision: i64, mode: RoundingMode) -> Option<Self> {
        let scale = u32::try_from(precision).ok()?;
        if scale >= self.scale {
            return Some(Self { value: self.at(scale)?, scale });
        }
        let unit = 10i64.checked_pow(self.scale - scale)?;
        let kept = self.value / unit;
        let dropped = (self.value - kept * unit).abs();
        let half = dropped.cmp(&(unit / 2));
        let away = match mode {
            RoundingMode::HalfAwayFromZero => half.is_ge(),
            RoundingMode::HalfTowardsZero => half.is_gt(),
            RoundingMode::HalfEven => half.is_gt() || (half.is_eq() && kept & 1 == 1),
            RoundingMode::HalfOdd => half.is_gt() || (half.is_eq() && kept & 1 == 0),
            RoundingMode::TowardsZero => false,
            RoundingMode::AwayFromZero => dropped > 0,
            RoundingMode::NegativeInfinity => self.value < 0 && dropped > 0,
            RoundingMode::PositiveInfinity => self.value > 0 && dropped > 0,
        };

        Some(Self { value: if away { kept + self.value.signum() } else { kept }, scale })
    }

    /// The canonical text, which `give` takes.
    pub(crate) fn written<R>(self, give: impl FnOnce(&[u8]) -> R) -> R {
        // Room for a sign, a point, and the zeros of a product below one.
        let mut held = [b'0'; 64];
        let mut at = held.len();
        let mut left = self.value.unsigned_abs();
        let mut decimals = self.scale;
        while left > 0 || decimals > 0 {
            at -= 1;
            held[at] = b'0' + (left % 10) as u8;
            left /= 10;
            if decimals > 0 {
                decimals -= 1;
                if decimals == 0 {
                    at -= 1;
                    held[at] = b'.';
                }
            }
        }
        // A number below one has a zero before its point, and zero is one digit.
        if held.get(at).is_none_or(|&byte| byte == b'.') {
            at -= 1;
        }
        if self.value < 0 {
            at -= 1;
            held[at] = b'-';
        }

        give(&held[at..])
    }
}

/// PHP's `bcsub`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcsub(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (first, second, scale) = operands("bcsub", first, second, scale)?;

    Ok(summed(&first, &second, true, scale))
}

/// PHP's `bcmul`.
///
/// # Errors
///
/// Returns PHP's `ValueError`.
pub fn bcmul(first: &[u8], second: &[u8], scale: i64) -> Result<Vec<u8>, Refused> {
    let (one, two, decimals) = operands("bcmul", first, second, scale)?;
    if let (Some(left), Some(right)) = (one.machine(), two.machine()) {
        let places = one.fraction.len() + two.fraction.len();
        let product = u128::from(left) * u128::from(right);
        let mut held = [0; 39];
        let digits = written(product, &mut held);

        return Ok(printed(digits, places, decimals, one.negative != two.negative));
    }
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
    let power = base.raised(times);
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
    let mut digits = Vec::with_capacity(number.whole.len() + number.fraction.len() + zeros);
    digits.extend(number.whole.iter().chain(number.fraction).map(|digit| digit - b'0'));
    digits.resize(digits.len() + zeros, 0);
    let led = digits.iter().position(|&digit| digit != 0).unwrap_or(digits.len());
    digits.drain(..led);

    digits
}

/// The quotient and what is left, of whole numbers written as their digits. The divisor leads with no zero.
fn long_division(numerator: &[u8], divisor: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut quotient = vec![0; numerator.len()];
    if divisor.len() <= 11 {
        let mut held = [0; 39];
        let left = written(u128::from(short_division(numerator, divisor, &mut quotient)), &mut held).to_vec();

        return (quotient, left);
    }
    // What is left stands where the numerator's digits were, a zero above the first.
    let mut left = Vec::with_capacity(numerator.len() + 1);
    left.push(0);
    left.extend_from_slice(numerator);
    divided(&mut left, divisor, &mut quotient);
    // What is left holds no more digits than the divisor.
    left.drain(..(left.len() - 1).saturating_sub(divisor.len()));
    strip(&mut left);

    (quotient, left)
}

/// Long division in place. `left` holds a zero and then the numerator, and keeps what is left at its end. The
/// divisor leads with no zero, and `quotient` has a zero for each of the numerator's digits.
fn divided(left: &mut [u8], divisor: &[u8], quotient: &mut [u8]) {
    let width = divisor.len();
    for at in width - 1..quotient.len() {
        let window = &mut left[at + 1 - width..at + 2];
        while window[0] > 0 || window[1..] >= *divisor {
            take_away_in_place(window, divisor);
            quotient[at] += 1;
        }
    }
}

/// [`long_division`] by a divisor below 10^11, so what is left and eight digits more fit a `u64`. It gives what
/// is left.
fn short_division(numerator: &[u8], divisor: &[u8], quotient: &mut [u8]) -> u64 {
    let value = |digits: &[u8]| digits.iter().fold(0u64, |value, &digit| value * 10 + u64::from(digit));
    let divisor = value(divisor);
    let mut left = 0;
    // The first run is the one that leaves whole runs after it.
    let first = numerator.len() % 8;
    let mut at = 0;
    while at < numerator.len() {
        let size = if at == 0 && first > 0 { first } else { 8 };
        let run = left * 10u64.pow(size as u32) + value(&numerator[at..at + size]);
        let mut times = run / divisor;
        left = run % divisor;
        for digit in quotient[at..at + size].iter_mut().rev() {
            *digit = (times % 10) as u8;
            times /= 10;
        }
        at += size;
    }

    left
}

/// Takes `less` from `from`, which is no smaller.
fn take_away(from: &mut Vec<u8>, less: &[u8]) {
    take_away_in_place(from, less);
    strip(from);
}

/// Drops the digits' leading zeros.
fn strip(digits: &mut Vec<u8>) {
    let led = digits.iter().position(|&digit| digit != 0).unwrap_or(digits.len());
    digits.drain(..led);
}

/// [`take_away`], which keeps every place of `from`. It takes eight digits at a time, as [`summed`] does, and
/// then one at a time.
fn take_away_in_place(from: &mut [u8], less: &[u8]) {
    let (high, low) = from.split_at_mut(from.len() - less.len() / 8 * 8);
    let (top, runs) = less.split_at(less.len() % 8);
    let mut borrowed = 0;
    for (place, run) in low.rchunks_exact_mut(8).zip(runs.rchunks_exact(8)) {
        let (mut one, mut two) = ([0; 8], [0; 8]);
        one.copy_from_slice(place);
        two.copy_from_slice(run);
        let (total, first) = u64::from_be_bytes(one).overflowing_sub(u64::from_be_bytes(two));
        let (total, second) = total.overflowing_sub(borrowed);
        borrowed = u64::from(first | second);
        // A byte with its high bit set borrowed, so it is ten past its digit.
        let beyond = ((total >> 7) & u64::from_be_bytes([1; 8])) * 246;
        place.copy_from_slice(&(total - beyond).to_be_bytes());
    }
    let mut borrowed = u8::from(borrowed > 0);
    let mut under = top.iter().rev();
    for digit in high.iter_mut().rev() {
        let taken = under.next().copied().unwrap_or(0) + borrowed;
        borrowed = u8::from(*digit < taken);
        *digit = *digit + 10 * borrowed - taken;
    }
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

/// The digits of `value`, none that leads with a zero, at the end of `held`.
fn written(mut value: u128, held: &mut [u8; 39]) -> &[u8] {
    let mut at = held.len();
    while value > 0 {
        at -= 1;
        held[at] = (value % 10) as u8;
        value /= 10;
    }

    &held[at..]
}

impl Number<'_> {
    /// The digits as one machine number, where they fit one.
    fn machine(&self) -> Option<u64> {
        (self.whole.len() + self.fraction.len() <= 19).then(|| {
            let digits = self.whole.iter().chain(self.fraction);

            digits.fold(0, |value, &digit| value * 10 + u64::from(digit - b'0'))
        })
    }

    /// The order of the two numbers without their signs.
    fn size(&self, other: &Self) -> Ordering {
        (self.whole.len(), self.whole, self.fraction).cmp(&(other.whole.len(), other.whole, other.fraction))
    }
}

impl Ord for Number<'_> {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.negative, other.negative) {
            (false, false) => self.size(other),
            (true, true) => other.size(self),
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
