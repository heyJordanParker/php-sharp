//! The numbers of PHP's `BcMath\Number`, which PHP#'s `Decimal` and `BigInteger` hold.
//!
//! One is a whole number, and how many of its last digits stand after the point. Compiled code holds it in the two
//! words of a value of any type. A number of few digits lies in the first word itself, so most arithmetic makes no
//! object.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;

use num_bigint::BigInt;
use num_bigint::Sign;

use crate::bcmath;
use crate::bcmath::Few;
use crate::digits;
use crate::digits::Digits;
use crate::math::RoundingMode;
use crate::value::Elements;
use crate::value::Header;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;
use crate::value::body_of;

/// The tag of a number whose first word is its digits, which compiled code counts no holder of.
const FEW: u64 = 2;

/// The tag of a number whose first word is an object.
const LARGE: u64 = 4;

/// How many of the first word's bits say how many digits stand after the point.
const SCALE_BITS: u32 = 6;

const TENS: [i64; 19] = {
    let mut tens = [1; 19];
    let mut at = 1;
    while at < tens.len() {
        tens[at] = tens[at - 1] * 10;
        at += 1;
    }

    tens
};

/// A number as compiled code holds it. It lends its object, as nothing here takes a holder of one.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Decimal {
    word: u64,
    tag: u64,
}

/// The digits of a number, and how many of them stand after the point.
enum Read<'number> {
    Few(i64, u32),
    Large(Digits<'number>),
}

impl Decimal {
    /// What an operation gives that has no answer, which compiled code throws for.
    const NONE: Self = Self { word: 0, tag: 0 };

    #[must_use]
    pub fn is_none(&self) -> bool {
        self.tag == 0
    }

    #[inline]
    fn few(digits: i64, scale: u32) -> Option<Self> {
        let word = (digits << SCALE_BITS) | i64::from(scale);
        let fits = scale < 1 << SCALE_BITS && word >> SCALE_BITS == digits;

        fits.then_some(Self { word: word.cast_unsigned(), tag: FEW })
    }

    fn of(digits: BigInt, scale: usize) -> Self {
        if let (Ok(digits), Ok(scale)) = (i64::try_from(&digits), u32::try_from(scale))
            && let Some(few) = Self::few(digits, scale)
        {
            return few;
        }

        Self::large(digits::kept(&digits, scale))
    }

    /// The number of an object that is just made, which a word holds in place of it where it can.
    fn made(object: List<i64>) -> Self {
        let made = Digits::of(&object);
        if let Some(digits) = made.word()
            && let Ok(scale) = u32::try_from(made.scale)
            && let Some(few) = Self::few(digits, scale)
        {
            return few;
        }

        Self::large(object)
    }

    fn large(object: List<i64>) -> Self {
        let object = ManuallyDrop::new(object.into_reference());

        Self { word: object.object_pointer().expose_provenance().get() as u64, tag: LARGE }
    }

    #[inline]
    fn read(&self) -> Read<'_> {
        if self.tag == FEW {
            let word = self.word.cast_signed();

            return Read::Few(word >> SCALE_BITS, (self.word & ((1 << SCALE_BITS) - 1)) as u32);
        }
        // SAFETY: the word of any other number is the address of a list of its words, which its holder keeps and nothing
        // changes.
        Read::Large(Digits::of(unsafe { body_of::<Elements<i64>>(self.object()) }))
    }

    fn parts(&self) -> (Cow<'_, BigInt>, usize) {
        match self.read() {
            Read::Few(digits, scale) => (Cow::Owned(BigInt::from(digits)), scale as usize),
            Read::Large(large) => (Cow::Owned(large.whole()), large.scale),
        }
    }

    /// The digits of both numbers with as many after the point as the one of them that has more, and how many.
    fn aligned<'number>(&'number self, other: &'number Self) -> (Cow<'number, BigInt>, Cow<'number, BigInt>, usize) {
        let ((first, first_scale), (second, second_scale)) = (self.parts(), other.parts());
        let scale = first_scale.max(second_scale);

        (raised(first, scale - first_scale), raised(second, scale - second_scale), scale)
    }

    fn summed(&self, other: &Self, negated: bool) -> Self {
        if let (Read::Few(first, first_scale), Read::Few(second, second_scale)) = (self.read(), other.read()) {
            let scale = first_scale.max(second_scale);
            let second = if negated { -second } else { second };
            let sum = at(first, scale - first_scale)
                .zip(at(second, scale - second_scale))
                .and_then(|(first, second)| first.checked_add(second))
                .and_then(|sum| Self::few(sum, scale));
            if let Some(sum) = sum {
                return sum;
            }
        }
        if let (Read::Large(first), Read::Large(second)) = (self.read(), other.read())
            && first.scale == second.scale
        {
            return Self::made(first.plus(if negated { second.negated() } else { second }));
        }
        let (first, second, scale) = self.aligned(other);
        let sum = if negated { &*first - &*second } else { &*first + &*second };

        Self::of(sum, scale)
    }

    fn times(&self, other: &Self) -> Self {
        match (self.read(), other.read()) {
            (Read::Few(first, first_scale), Read::Few(second, second_scale)) => {
                let scale = first_scale + second_scale;

                first
                    .checked_mul(second)
                    .and_then(|product| Self::few(product, scale))
                    .unwrap_or_else(|| Self::of(BigInt::from(i128::from(first) * i128::from(second)), scale as usize))
            }
            (Read::Large(large), Read::Few(few, scale)) | (Read::Few(few, scale), Read::Large(large)) => {
                Self::made(large.times(few, large.scale + scale as usize))
            }
            (Read::Large(first), Read::Large(second)) => {
                let scale = first.scale + second.scale;

                first.times_all(second).map_or_else(|| Self::of(first.whole() * second.whole(), scale), Self::made)
            }
        }
    }

    /// The quotient with `scale` digits after the point, the rest of them left out. None of a divisor of zero.
    fn over(&self, divisor: &Self, scale: usize) -> Option<Self> {
        let ((digits, digits_scale), (divisor, divisor_scale)) = (self.parts(), divisor.parts());
        if divisor.sign() == Sign::NoSign {
            return None;
        }
        let (up, down) = (scale + divisor_scale, digits_scale);
        let quotient = raised(digits, up.saturating_sub(down)).into_owned()
            / raised(divisor, down.saturating_sub(up)).into_owned();

        Some(Self::of(quotient, scale))
    }

    /// What is left of the number after whole times the divisor, with `scale` digits after the point, or else with as
    /// many as the operand that has more. None of a divisor of zero.
    fn left_of(&self, divisor: &Self, scale: Option<usize>) -> Option<Self> {
        if let (Read::Few(first, 0), Read::Few(second, 0), None | Some(0)) = (self.read(), divisor.read(), scale) {
            return first.checked_rem(second).and_then(|left| Self::few(left, 0));
        }
        let (first, second, aligned) = self.aligned(divisor);
        if second.sign() == Sign::NoSign {
            return None;
        }
        let left = match i64::try_from(&*second) {
            Ok(second) => &*first % second,
            Err(_) => &*first % &*second,
        };

        Some(Self::of(left, aligned).cut(scale.unwrap_or(aligned)))
    }

    /// The number with `scale` digits after the point, which leaves out each digit after those.
    fn cut(self, scale: usize) -> Self {
        let (digits, had) = self.parts();
        match scale.cmp(&had) {
            Ordering::Equal => self,
            Ordering::Greater => Self::of(raised(digits, scale - had).into_owned(), scale),
            Ordering::Less => Self::of(&*digits / ten_to(had - scale), scale),
        }
    }

    fn raised(&self, exponent: i64, scale: Option<usize>) -> Option<Self> {
        let (digits, had) = self.parts();
        let times = exponent.unsigned_abs();
        if digits.sign() == Sign::NoSign && exponent < 0 {
            return None;
        }
        let power = match u32::try_from(times) {
            Ok(times) => digits.pow(times),
            // Each other number to such a power has more digits than any memory holds.
            Err(_) if digits.magnitude().bits() <= 1 => {
                if times.is_multiple_of(2) {
                    digits.pow(2)
                } else {
                    digits.into_owned()
                }
            }
            Err(_) => std::process::abort(),
        };
        let power = Self::of(power, had * times as usize);
        if exponent < 0 {
            let answer = Self::few(1, 0)?.over(&power, scale.unwrap_or(0));
            power.give_up();
            return answer;
        }
        let Some(scale) = scale else {
            return Some(power);
        };

        Some(power.cut_from(scale))
    }

    fn rounded(&self, precision: i64, mode: RoundingMode) -> Self {
        let (digits, had) = self.parts();
        let scale = usize::try_from(precision).unwrap_or(0);
        let dropped = i64::try_from(had).unwrap_or(i64::MAX).saturating_sub(precision);
        let Some(dropped) = usize::try_from(dropped).ok().filter(|&dropped| dropped > 0) else {
            return Self::of(raised(digits, scale - had).into_owned(), scale);
        };
        let unit = ten_to(dropped);
        let kept = &*digits / &unit;
        let left = &*digits - &kept * &unit;
        let half = (left.magnitude() * 2u32).cmp(unit.magnitude());
        let odd = kept.bit(0);
        let inexact = left.sign() != Sign::NoSign;
        let away = match mode {
            RoundingMode::HalfAwayFromZero => half.is_ge(),
            RoundingMode::HalfTowardsZero => half.is_gt(),
            RoundingMode::HalfEven => half.is_gt() || (half.is_eq() && odd),
            RoundingMode::HalfOdd => half.is_gt() || (half.is_eq() && !odd),
            RoundingMode::TowardsZero => false,
            RoundingMode::AwayFromZero => inexact,
            RoundingMode::NegativeInfinity => inexact && digits.sign() == Sign::Minus,
            RoundingMode::PositiveInfinity => inexact && digits.sign() == Sign::Plus,
        };
        let step = if digits.sign() == Sign::Minus { -1 } else { 1 };
        let rounded = if away { kept + step } else { kept };
        let zeros = precision.min(0).unsigned_abs() as usize;

        Self::of(raised(Cow::Owned(rounded), zeros).into_owned(), scale)
    }

    fn compare(&self, other: &Self) -> Ordering {
        if let (Read::Few(first, first_scale), Read::Few(second, second_scale)) = (self.read(), other.read()) {
            let scale = first_scale.max(second_scale);
            if let Some((first, second)) = at(first, scale - first_scale).zip(at(second, scale - second_scale)) {
                return first.cmp(&second);
            }
        }
        if let (Read::Large(first), Read::Large(second)) = (self.read(), other.read())
            && first.scale == second.scale
        {
            return first.compare(second);
        }
        let (first, second, _) = self.aligned(other);

        first.cmp(&second)
    }

    fn text(&self) -> Text {
        match self.read() {
            Read::Few(digits, scale) => Few::of(digits, scale).written(Text::copied),
            Read::Large(large) => {
                let (digits, scale) = (large.whole(), large.scale);
                let mut text = digits.magnitude().to_string();
                if scale > 0 {
                    let missing = (scale + 1).saturating_sub(text.len());
                    text.insert_str(0, &"0".repeat(missing));
                    text.insert(text.len() - scale, '.');
                }
                if digits.sign() == Sign::Minus {
                    text.insert(0, '-');
                }

                Text::new(text.into_bytes())
            }
        }
    }

    /// The number a text writes, or none for one PHP refuses.
    fn of_text(text: &[u8]) -> Option<Self> {
        if let Some((digits, scale)) = Few::read(text).map(Few::parts)
            && let Some(few) = Self::few(digits, scale)
        {
            return Some(few);
        }
        let canonical = bcmath::number(text).ok()?;
        let scale = memchr::memchr(b'.', &canonical).map_or(0, |point| canonical.len() - point - 1);
        let digits: Vec<u8> = canonical.into_iter().filter(|byte| *byte != b'.').collect();

        Some(Self::of(BigInt::parse_bytes(&digits, 10)?, scale))
    }

    /// The number with `scale` digits after the point, in the place of one that nothing else holds.
    fn cut_from(self, scale: usize) -> Self {
        if self.parts().1 == scale {
            return self;
        }
        let cut = self.cut(scale);
        self.give_up();

        cut
    }

    /// Lets go of the only holder of a number that no code reads again.
    fn give_up(self) {
        if self.tag == LARGE {
            // SAFETY: the number is one this code made, and it goes nowhere.
            drop(unsafe { Reference::given(self.object()) });
        }
    }

    /// The object of a number that is no word.
    fn object(&self) -> NonNull<Header> {
        let address = std::ptr::with_exposed_provenance_mut(self.word as usize);

        // SAFETY: such a number holds the address of an object.
        unsafe { NonNull::new_unchecked(address) }
    }
}

/// `10` to the power.
fn ten_to(power: usize) -> BigInt {
    match TENS.get(power) {
        Some(ten) => BigInt::from(*ten),
        None => BigInt::from(10).pow(power as u32),
    }
}

/// The digits with `zeros` more after them.
fn raised(digits: Cow<'_, BigInt>, zeros: usize) -> Cow<'_, BigInt> {
    if zeros == 0 { digits } else { Cow::Owned(&*digits * ten_to(zeros)) }
}

/// As [`raised`], or none where the word has no room.
#[inline]
fn at(digits: i64, zeros: u32) -> Option<i64> {
    if zeros == 0 { Some(digits) } else { digits.checked_mul(*TENS.get(zeros as usize)?) }
}

/// The scale a call gives, or none where it is below zero, which says that the call gives none.
fn given(scale: i64) -> Option<usize> {
    usize::try_from(scale).ok()
}

/// Null where PHP refuses the text.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_new(text: ManuallyDrop<Text>) -> Decimal {
    Decimal::of_text(&text).unwrap_or(Decimal::NONE)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_of(value: i64) -> Decimal {
    Decimal::few(value, 0).unwrap_or_else(|| Decimal::of(BigInt::from(value), 0))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_text(number: &Decimal) -> Text {
    number.text()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_scale(number: &Decimal) -> i64 {
    match number.read() {
        Read::Few(_, scale) => i64::from(scale),
        Read::Large(large) => large.scale as i64,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_add(first: &Decimal, second: &Decimal) -> Decimal {
    first.summed(second, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_sub(first: &Decimal, second: &Decimal) -> Decimal {
    first.summed(second, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_mul(first: &Decimal, second: &Decimal) -> Decimal {
    first.times(second)
}

/// Null on a divisor of zero.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_div(first: &Decimal, second: &Decimal, scale: i64) -> Decimal {
    first.over(second, given(scale).unwrap_or(0)).unwrap_or(Decimal::NONE)
}

/// Null on a divisor of zero. A `scale` below zero is one the call leaves out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_mod(first: &Decimal, second: &Decimal, scale: i64) -> Decimal {
    first.left_of(second, given(scale)).unwrap_or(Decimal::NONE)
}

/// Null on a base of zero with an `exponent` below zero. A `scale` below zero is one the call leaves out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_pow(base: &Decimal, exponent: i64, scale: i64) -> Decimal {
    base.raised(exponent, given(scale)).unwrap_or(Decimal::NONE)
}

/// `mode` is the case of PHP's `RoundingMode` in the order [`RoundingMode`] lists them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_round(number: &Decimal, precision: i64, mode: i64) -> Decimal {
    let mode = match mode {
        0 => RoundingMode::HalfAwayFromZero,
        1 => RoundingMode::HalfTowardsZero,
        2 => RoundingMode::HalfEven,
        3 => RoundingMode::HalfOdd,
        4 => RoundingMode::TowardsZero,
        5 => RoundingMode::AwayFromZero,
        6 => RoundingMode::NegativeInfinity,
        _ => RoundingMode::PositiveInfinity,
    };
    if let Read::Few(digits, scale) = number.read()
        && let Some((digits, scale)) = Few::of(digits, scale).rounded(precision, mode).map(Few::parts)
        && let Some(few) = Decimal::few(digits, scale)
    {
        return few;
    }

    number.rounded(precision, mode)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_decimal_compare(first: &Decimal, second: &Decimal) -> i64 {
    first.compare(second) as i64
}
