//! Decimal numbers worked out as one integer and where its point stands.
//!
//! A price or a rate has few digits, so most fit in an `i128`. A [`Number`] of more is an integer of any size.
//! [`crate::bcmath`] works with any number of digits too, digit by digit, and answers what neither does here.

use std::cmp::Ordering;

use crate::math::RoundingMode;
use crate::value::Text;
use crate::whole::Lent;
use crate::whole::Small;
use crate::whole::Whole;

/// The most digits a number has here, all of which fit in an `i128`.
const DIGITS: usize = 37;

/// The greatest number of as many digits.
const MOST: u128 = 10u128.pow(DIGITS as u32) - 1;

/// What the last digits of a number are worth, by how many they are.
const fn power(digits: u32) -> Option<i128> {
    if digits as usize > DIGITS { None } else { 10i128.checked_pow(digits) }
}

/// The powers of ten that fit in a `u64`.
static UNITS: [u64; 20] = {
    let mut units = [1; 20];
    let mut at = 1;
    while at < units.len() {
        units[at] = units[at - 1] * 10;
        at += 1;
    }

    units
};

/// The number `value / 10^scale`.
#[derive(Clone, Copy)]
pub(crate) struct Decimal {
    value: i128,
    scale: u32,
}

/// A number of any size.
pub(crate) enum Number {
    Few(Decimal),
    /// The number `value / 10^scale` of more digits.
    Many(Whole, u32),
}

/// The integer of a [`Number`], which reads that of one with more digits where it is.
enum Value<'number> {
    Few(Small),
    Lent(&'number Whole),
    Made(Whole),
}

impl Value<'_> {
    fn lent(&self) -> Lent<'_> {
        match self {
            Self::Few(few) => few.lent(),
            Self::Lent(many) => many.lent(),
            Self::Made(many) => many.lent(),
        }
    }
}

impl Number {
    pub(crate) fn of(value: i64) -> Self {
        Self::Few(Decimal { value: value.into(), scale: 0 })
    }

    /// The number of a canonical text.
    pub(crate) fn read(text: &[u8]) -> Option<Self> {
        if let Some(few) = Decimal::read(text) {
            return Some(Self::Few(few));
        }
        let point = memchr::memchr(b'.', text);
        let scale = point.map_or(0, |point| text.len() - point - 1);
        let digits: Vec<u8> = text.iter().copied().filter(|byte| *byte != b'.').collect();

        Some(Self::many(Whole::read(&digits)?, u32::try_from(scale).ok()?))
    }

    /// The number, as one of few digits where it is.
    fn many(value: Whole, scale: u32) -> Self {
        let few = value.within(MOST).and_then(|value| Decimal::within(value, scale));

        few.map_or(Self::Many(value, scale), Self::Few)
    }

    pub(crate) fn scale(&self) -> u32 {
        match self {
            Self::Few(few) => few.scale,
            Self::Many(_, scale) => *scale,
        }
    }

    fn value(&self) -> Value<'_> {
        match self {
            Self::Few(few) => Value::Few(Small::of(few.value)),
            Self::Many(value, _) => Value::Lent(value),
        }
    }

    /// The integer of the number with `scale` decimals, which are no less than its own.
    #[inline(always)]
    fn raised(&self, scale: u32) -> Value<'_> {
        match scale - self.scale() {
            0 => self.value(),
            missing => Value::Made(self.value().lent().times(Whole::power_of_ten(missing).lent())),
        }
    }

    /// Both as integers with as many decimals.
    #[inline(always)]
    fn aligned<'number>(&'number self, other: &'number Self) -> (Value<'number>, Value<'number>, u32) {
        let scale = self.scale().max(other.scale());

        (self.raised(scale), other.raised(scale), scale)
    }

    pub(crate) fn plus(&self, other: &Self) -> Self {
        let (one, other, scale) = self.aligned(other);

        Self::many(one.lent().plus(other.lent()), scale)
    }

    pub(crate) fn minus(&self, other: &Self) -> Self {
        let (one, other, scale) = self.aligned(other);

        Self::many(one.lent().plus(other.lent().negated()), scale)
    }

    pub(crate) fn times(&self, other: &Self) -> Option<Self> {
        let scale = self.scale().checked_add(other.scale())?;

        Some(Self::many(self.value().lent().times(other.value().lent()), scale))
    }

    /// The quotient with `scale` decimals, and none of those after them, or none for a divisor of zero.
    pub(crate) fn over(&self, divisor: &Self, scale: u32) -> Option<Self> {
        let (one, other, _) = self.aligned(divisor);
        let raised = if scale == 0 { one } else { Value::Made(one.lent().times(Whole::power_of_ten(scale).lent())) };

        Some(Self::many(raised.lent().over(other.lent())?, scale))
    }

    /// What is left of the number after as many whole divisors as it holds, or none for a divisor of zero.
    pub(crate) fn rest(&self, divisor: &Self) -> Option<Self> {
        let (one, other, scale) = self.aligned(divisor);

        Some(Self::many(one.lent().rest(other.lent())?, scale))
    }

    pub(crate) fn order(&self, other: &Self) -> Ordering {
        let (one, other, _) = self.aligned(other);

        one.lent().cmp(&other.lent())
    }

    pub(crate) fn text(&self) -> Text {
        let (value, scale) = match self {
            Self::Few(few) => return few.text(),
            Self::Many(value, scale) => (value, *scale as usize),
        };
        let digits = value.digits();
        let mut written = Vec::with_capacity(digits.len() + 2);
        if value.is_below() {
            written.push(b'-');
        }
        written.resize(written.len() + (scale + 1).saturating_sub(digits.len()), b'0');
        written.extend_from_slice(&digits);
        if scale > 0 {
            written.insert(written.len() - scale, b'.');
        }

        Text::new(written)
    }
}

/// Whether the text is as bcmath writes a number: no sign but a `-`, and no zero before the digits.
pub(crate) fn is_canonical(text: &[u8]) -> bool {
    let digits = text.strip_prefix(b"-").unwrap_or(text);
    let whole = digits.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let decimals = match &digits[whole..] {
        [] => &b"0"[..],
        [b'.', decimals @ ..] => decimals,
        _ => return false,
    };

    whole > 0
        && (whole == 1 || digits[0] != b'0')
        && !decimals.is_empty()
        && decimals.iter().all(u8::is_ascii_digit)
        && (digits.len() == text.len() || digits.iter().any(|byte| !matches!(byte, b'0' | b'.')))
}

impl Decimal {
    #[inline]
    pub(crate) fn of_a_word(value: i64, scale: u32) -> Self {
        Self { value: value.into(), scale }
    }

    /// The integer and how many of its digits are decimals, where it fits in a word.
    #[inline]
    pub(crate) fn in_a_word(self) -> Option<(i64, u32)> {
        i64::try_from(self.value).ok().map(|value| (value, self.scale))
    }

    pub(crate) const fn scale(self) -> u32 {
        self.scale
    }

    /// The number of a text of a few digits, where [`is_canonical`] holds of it.
    pub(crate) fn read_canonical(text: &[u8]) -> Option<Self> {
        /// The most digits that fit in an `i64`.
        const WORD: usize = 18;

        let digits = text.strip_prefix(b"-").unwrap_or(text);
        let is_led_by_a_zero = matches!(digits, [b'0', b'0'..=b'9', ..]);
        if digits.len() > WORD || is_led_by_a_zero || !digits.first()?.is_ascii_digit() {
            return None;
        }
        let (mut value, mut point) = (0, None);
        for (at, &byte) in digits.iter().enumerate() {
            match byte {
                b'0'..=b'9' => value = value * 10 + i64::from(byte - b'0'),
                b'.' if point.is_none() => point = Some(at),
                _ => return None,
            }
        }
        let is_below = digits.len() < text.len();
        let scale = point.map_or(0, |at| digits.len() - at - 1);
        if scale == 0 && point.is_some() || is_below && value == 0 {
            return None;
        }

        Some(Self::of_a_word(if is_below { -value } else { value }, scale as u32))
    }

    /// The number of a canonical text.
    pub(crate) fn read(text: &[u8]) -> Option<Self> {
        /// The most digits that fit in a `u64`.
        const WORD: usize = 19;

        let digits = text.strip_prefix(b"-").unwrap_or(text);
        let ends_in_digits = [digits.first()?, digits.last()?].iter().all(|byte| byte.is_ascii_digit());
        if digits.len() > DIGITS || !ends_in_digits {
            return None;
        }
        let (mut words, mut scale, mut pointed) = ([0u64; 2], 0, false);
        let (first, second) = digits.split_at(digits.len().min(WORD));
        let mut counts = 0;
        for (word, digits) in words.iter_mut().zip([first, second]) {
            counts = 0;
            for &byte in digits {
                let digit = byte.wrapping_sub(b'0');
                if digit <= 9 {
                    *word = *word * 10 + u64::from(digit);
                    scale += u32::from(pointed);
                    counts += 1;
                } else if byte == b'.' && !pointed {
                    pointed = true;
                } else {
                    return None;
                }
            }
        }
        let value = i128::from(words[0]) * power(counts)? + i128::from(words[1]);
        let value = if second.is_empty() { i128::from(words[0]) } else { value };

        Some(Self { value: if digits.len() == text.len() { value } else { -value }, scale })
    }

    pub(crate) fn text(self) -> Text {
        if let (Ok(value), Some(&unit)) = (u64::try_from(self.value.unsigned_abs()), UNITS.get(self.scale as usize)) {
            let (whole, rest) = if self.scale == 0 { (value, 0) } else { (value / unit, value % unit) };

            return Text::of_decimal(self.value < 0, whole, rest, self.scale as usize);
        }

        self.long_text()
    }

    #[inline(never)]
    fn long_text(self) -> Text {
        let mut written = [b'0'; DIGITS + 4];
        let mut at = written.len();
        let mut left = self.value.unsigned_abs();
        let scale = self.scale as usize;
        let mut put = |digit: u8, count: usize| {
            if count == scale && scale > 0 {
                at -= 1;
                written[at] = b'.';
            }
            at -= 1;
            written[at] = b'0' + digit;
        };
        let mut count = 0;
        while left > u128::from(u64::MAX) {
            put((left % 10) as u8, count);
            left /= 10;
            count += 1;
        }
        let mut left = left as u64;
        while left > 0 || count <= scale {
            put((left % 10) as u8, count);
            left /= 10;
            count += 1;
        }
        if self.value < 0 {
            at -= 1;
            written[at] = b'-';
        }

        Text::of(&written[at..])
    }

    /// Both numbers with as many decimals.
    fn aligned(self, other: Self) -> Option<(i128, i128, u32)> {
        let scale = self.scale.max(other.scale);
        let raised = |number: Self| {
            if number.scale == scale {
                Some(number.value)
            } else {
                number.value.checked_mul(power(scale - number.scale)?)
            }
        };

        Some((raised(self)?, raised(other)?, scale))
    }

    fn within(value: i128, scale: u32) -> Option<Self> {
        (value.unsigned_abs() <= MOST && scale as usize <= DIGITS).then_some(Self { value, scale })
    }

    pub(crate) fn plus(self, other: Self) -> Option<Self> {
        let (one, other, scale) = self.aligned(other)?;

        Self::within(one.checked_add(other)?, scale)
    }

    pub(crate) fn minus(self, other: Self) -> Option<Self> {
        self.plus(Self { value: -other.value, ..other })
    }

    pub(crate) fn times(self, other: Self) -> Option<Self> {
        let product = match (i64::try_from(self.value), i64::try_from(other.value)) {
            (Ok(one), Ok(other)) => i128::from(one) * i128::from(other),
            _ => self.value.checked_mul(other.value)?,
        };

        Self::within(product, self.scale + other.scale)
    }

    /// The quotient with `scale` decimals, and none of those after them.
    pub(crate) fn over(self, divisor: Self, scale: u32) -> Option<Self> {
        let raise = (scale + divisor.scale).checked_sub(self.scale)?;
        let quotient = self.value.checked_mul(power(raise)?)?.checked_div(divisor.value)?;

        Self::within(quotient, scale)
    }

    pub(crate) fn order(self, other: Self) -> Option<Ordering> {
        self.aligned(other).map(|(one, other, _)| one.cmp(&other))
    }

    /// What is left of the number after as many whole divisors as it holds.
    pub(crate) fn rest(self, divisor: Self) -> Option<Self> {
        let (one, other, scale) = self.aligned(divisor)?;

        Self::within(one.checked_rem(other)?, scale)
    }

    /// The number with `scale` decimals.
    pub(crate) fn round(self, scale: u32, mode: RoundingMode) -> Option<Self> {
        if self.scale <= scale {
            return Self::within(self.value.checked_mul(power(scale - self.scale)?)?, scale);
        }
        let unit = power(self.scale - scale)?;
        // A division of two words is many times faster.
        let whole = match (i64::try_from(self.value), i64::try_from(unit)) {
            (Ok(value), Ok(unit)) => i128::from(value / unit),
            _ => self.value / unit,
        };
        let rest = self.value - whole * unit;
        let half = (rest.abs() * 2).cmp(&unit);
        let is_even = whole % 2 == 0;
        let away = match mode {
            RoundingMode::HalfAwayFromZero => half.is_ge(),
            RoundingMode::HalfTowardsZero => half.is_gt(),
            RoundingMode::HalfEven => half.is_gt() || half.is_eq() && !is_even,
            RoundingMode::HalfOdd => half.is_gt() || half.is_eq() && is_even,
            RoundingMode::TowardsZero => false,
            RoundingMode::AwayFromZero => rest != 0,
            RoundingMode::NegativeInfinity => rest < 0,
            RoundingMode::PositiveInfinity => rest > 0,
        };
        let value = whole + if away { rest.signum() } else { 0 };

        Some(Self { value, scale })
    }
}

#[cfg(test)]
mod tests {
    use super::Decimal;
    use super::Number;
    use super::is_canonical;
    use crate::bcmath;
    use crate::math::RoundingMode;

    const NUMBERS: [&str; 16] = [
        "0",
        "0.00",
        "1",
        "-1",
        "12.50",
        "-12.55",
        "0.005",
        "-0.005",
        "2.5",
        "3.5",
        "99999999999999999999.99",
        "0.1",
        "123456789012345678",
        "-7.0001",
        "1000000",
        "18446744073709551616.5",
    ];

    fn read(text: &str) -> Decimal {
        Decimal::read(text.as_bytes()).unwrap()
    }

    fn scale(text: &str) -> i64 {
        text.find('.').map_or(0, |at| text.len() - at - 1) as i64
    }

    #[test]
    fn each_answer_is_the_one_bcmath_gives() {
        for one in NUMBERS {
            assert_eq!(&*read(one).text(), one.as_bytes());
            assert_eq!(bcmath::number(one.as_bytes()).unwrap(), one.as_bytes());
            assert!(is_canonical(one.as_bytes()));
            if let Some(few) = Decimal::read_canonical(one.as_bytes()) {
                assert_eq!(&*few.text(), one.as_bytes());
            }
            for other in NUMBERS {
                let (first, second) = (one.as_bytes(), other.as_bytes());
                let most = scale(one).max(scale(other));
                let same = |found: Option<Decimal>, told: Result<Vec<u8>, bcmath::Refused>| {
                    if let Some(found) = found {
                        assert_eq!(&*found.text(), &*told.unwrap(), "{one} {other}");
                    }
                };
                same(read(one).plus(read(other)), bcmath::bcadd(first, second, most));
                same(read(one).minus(read(other)), bcmath::bcsub(first, second, most));
                same(read(one).times(read(other)), bcmath::bcmul(first, second, scale(one) + scale(other)));
                for digits in [0, 2, 7] {
                    let found = read(one).over(read(other), digits);
                    if found.is_some_and(|found| found.value != 0) {
                        same(found, bcmath::bcdiv(first, second, i64::from(digits)));
                    }
                }
                let rest = read(one).rest(read(other));
                if rest.is_some_and(|rest| rest.value != 0) {
                    same(rest, bcmath::bcmod(first, second, most));
                }
                let order = read(one).order(read(other)).unwrap() as i64;
                assert_eq!(order, bcmath::bccomp(first, second, most).unwrap(), "{one} {other}");
            }
            for digits in [0, 1, 2] {
                for mode in 0..8 {
                    let mode = RoundingMode::of(mode);
                    if let Some(found) = read(one).round(digits, mode).filter(|found| found.value != 0) {
                        let told = bcmath::bcround_by(one.as_bytes(), i64::from(digits), mode).unwrap();
                        assert_eq!(&*found.text(), &*told, "{one} to {digits}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_long_number_divides_as_bcmath_divides_it() {
        const LONG: [&str; 6] = [
            "170141183460469231731687303715884105727170141183460469231731687303715884105727",
            "-99999999999999999999999999999999999999999999.125",
            "170141183460469231731687303715884105727",
            "-3.7",
            "12",
            "1000000000000000000000000000000000000000000000000000000000001",
        ];
        for one in LONG {
            for other in LONG {
                let (first, second) = (one.as_bytes(), other.as_bytes());
                let [left, right] = [first, second].map(|text| Number::read(text).unwrap());
                for digits in [0, 3] {
                    let told = bcmath::bcdiv(first, second, i64::from(digits)).unwrap();
                    if told.iter().any(|byte| matches!(byte, b'1'..=b'9')) {
                        assert_eq!(&*left.over(&right, digits).unwrap().text(), &*told, "{one} {other}");
                    }
                }
                let told = bcmath::bcmod(first, second, scale(one).max(scale(other))).unwrap();
                if told.iter().any(|byte| matches!(byte, b'1'..=b'9')) {
                    assert_eq!(&*left.rest(&right).unwrap().text(), &*told, "{one} {other}");
                }
            }
            assert!(Number::read(one.as_bytes()).unwrap().over(&Number::of(0), 0).is_none());
            assert!(Number::read(one.as_bytes()).unwrap().rest(&Number::of(0)).is_none());
        }
    }

    #[test]
    fn a_text_bcmath_would_write_otherwise_is_not_canonical() {
        for text in ["", "-", "+1", "01", "00.5", "1.", ".5", "-0", "-0.00", "1e3", "1.2.3", " 1", "1 "] {
            assert!(!is_canonical(text.as_bytes()), "{text}");
            assert!(Decimal::read_canonical(text.as_bytes()).is_none(), "{text}");
        }
    }
}
