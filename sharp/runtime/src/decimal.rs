//! Decimal numbers of few digits, which most are, worked out as one integer and where its point stands.
//!
//! [`crate::bcmath`] works with any number of digits, and does so digit by digit. A price or a rate has few, so each
//! function here answers for those that fit in an `i128`, and gives none for the rest.

use std::cmp::Ordering;

use crate::math::RoundingMode;
use crate::value::Text;

/// The most digits a number has here, all of which fit in an `i128`.
const DIGITS: usize = 37;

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
        const MOST: u128 = 10u128.pow(DIGITS as u32);

        (value.unsigned_abs() < MOST && scale as usize <= DIGITS).then_some(Self { value, scale })
    }

    pub(crate) fn plus(self, other: Self) -> Option<Self> {
        let (one, other, scale) = self.aligned(other)?;

        Self::within(one.checked_add(other)?, scale)
    }

    pub(crate) fn minus(self, other: Self) -> Option<Self> {
        self.plus(Self { value: -other.value, ..other })
    }

    pub(crate) fn times(self, other: Self) -> Option<Self> {
        Self::within(self.value.checked_mul(other.value)?, self.scale + other.scale)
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

    /// The number with `scale` decimals, of which it has more.
    pub(crate) fn round(self, scale: u32, mode: RoundingMode) -> Option<Self> {
        let unit = power(self.scale.checked_sub(scale).filter(|cut| *cut > 0)?)?;
        let whole = self.value / unit;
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
    fn a_text_bcmath_would_write_otherwise_is_not_canonical() {
        for text in ["", "-", "+1", "01", "00.5", "1.", ".5", "-0", "-0.00", "1e3", "1.2.3", " 1", "1 "] {
            assert!(!is_canonical(text.as_bytes()), "{text}");
        }
    }
}
