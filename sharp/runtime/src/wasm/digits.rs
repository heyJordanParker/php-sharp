//! A float as its decimal digits, and digits as the float nearest to them, in the least code that is exact: digits.rs
//! has Rust's own library do the same, whose tables and code for each case are larger than most modules.

#![expect(clippy::float_arithmetic, reason = "two exact floats give the nearest one to their product")]

use std::io::Result;
use std::io::Write;

/// What one part of a [`Number`] stays below.
const PART: u64 = 1_000_000_000;

/// How many digits a part has.
const DIGITS: i32 = 9;

/// A number that is not below 0, to its last digit: parts of nine digits, the greatest first, none of them 0 at the start.
struct Number {
    parts: Vec<u32>,
    /// How many of the parts stand before the decimal point. It is past the last one where zeros follow, and below 0
    /// where they come between the point and the first.
    whole: i32,
}

impl Number {
    /// Takes the zeros at both ends away.
    fn trim(&mut self) {
        let zeros = self.parts.iter().take_while(|&&part| part == 0).count();
        self.parts.drain(..zeros);
        self.whole -= zeros as i32;
        while self.parts.last() == Some(&0) {
            self.parts.pop();
        }
    }

    /// Multiplies it by two so many times.
    fn double(&mut self, mut times: u32) {
        while times > 0 {
            // The product of a part and the carry fit in 64 bits.
            let step = times.min(29);
            times -= step;
            let mut carry = 0;
            for part in self.parts.iter_mut().rev() {
                let held = (u64::from(*part) << step) + carry;
                *part = (held % PART) as u32;
                carry = held / PART;
            }
            if carry > 0 {
                self.parts.insert(0, carry as u32);
                self.whole += 1;
            }
            self.trim();
        }
    }

    /// Divides it by two so many times.
    fn halve(&mut self, mut times: u32) {
        while times > 0 {
            // A part is nine twos and nine fives, so what is left of it goes whole into the next one.
            let step = times.min(9);
            times -= step;
            let mut rest = 0;
            for part in &mut self.parts {
                let held = *part;
                *part = (held >> step) + rest;
                rest = (held & ((1 << step) - 1)) * (PART as u32 >> step);
            }
            self.parts.push(rest);
            self.trim();
        }
    }

    /// The finite float, which is not below 0.
    fn of(value: f64) -> Self {
        let bits = value.to_bits();
        let (held, biased) = (bits & ((1 << 52) - 1), (bits >> 52) as i32 & 0x7FF);
        let (mantissa, exponent) = if biased == 0 { (held, -1074) } else { (held | (1 << 52), biased - 1075) };
        let mut number = Self { parts: vec![(mantissa / PART) as u32, (mantissa % PART) as u32], whole: 2 };
        number.trim();
        if exponent < 0 {
            number.halve(exponent.unsigned_abs());
        } else {
            number.double(exponent.unsigned_abs());
        }

        number
    }

    /// Its digits from the first that is not 0, and how many of them stand before the point.
    fn digits(&self) -> (Vec<u8>, i32) {
        let mut digits = Vec::with_capacity(self.parts.len() * DIGITS as usize);
        for part in &self.parts {
            let mut by = PART as u32 / 10;
            while by > 0 {
                digits.push(b'0' + (part / by % 10) as u8);
                by /= 10;
            }
        }
        let zeros = digits.iter().take_while(|&&digit| digit == b'0').count();
        digits.drain(..zeros);

        (digits, self.whole * DIGITS - zeros as i32)
    }
}

/// The digits of the float, which is not below 0, rounded half to even to so many after its point, or to so many of them
/// where `places` is none, and how many stand before the point.
fn rounded(value: f64, count: i32, places: bool) -> (Vec<u8>, i32) {
    let (mut digits, mut point) = Number::of(value).digits();
    if digits.is_empty() {
        point = 1;
    }
    let wanted = if places { point + count } else { count };
    let kept = usize::try_from(wanted).unwrap_or_default();
    let next = if wanted < 0 { b'0' } else { digits.get(kept).copied().unwrap_or(b'0') };
    let past = digits.get(kept + 1..).is_some_and(|rest| rest.iter().any(|&digit| digit != b'0'));
    let odd = kept > 0 && digits.get(kept - 1).is_some_and(|digit| digit % 2 == 1);
    let up = next > b'5' || (next == b'5' && (past || odd));
    digits.resize(kept, b'0');
    if up {
        let nines = digits.iter().rev().take_while(|&&digit| digit == b'9').count();
        let end = digits.len();
        digits[end - nines..].fill(b'0');
        if nines == end {
            digits.insert(0, b'1');
            point += 1;
            if !places {
                digits.pop();
            }
        } else {
            digits[end - nines - 1] += 1;
        }
    }

    (digits, point)
}

/// Writes the digits as `d.ddde-7`.
fn with_exponent(out: &mut dyn Write, negative: bool, digits: &[u8], exponent: i32) -> Result<()> {
    let (first, rest) = digits.split_at(1);
    for part in [
        if negative { b"-".as_slice() } else { b"" },
        first,
        if rest.is_empty() { b"" } else { b"." },
        rest,
        b"e",
        itoa::Buffer::new().format(exponent).as_bytes(),
    ] {
        out.write_all(part)?;
    }

    Ok(())
}

/// Writes the float, which is finite, with so many digits after the first, as `d.ddde-7`, rounded half to even.
pub(crate) fn scientific(out: &mut dyn Write, value: f64, precision: usize) -> Result<()> {
    let (digits, point) = rounded(value.abs(), precision as i32 + 1, false);

    with_exponent(out, value.is_sign_negative(), &digits, point - 1)
}

/// Writes the float, which is finite, with so many digits after its point, rounded half to even.
pub(crate) fn fixed(out: &mut dyn Write, value: f64, precision: usize) -> Result<()> {
    let (mut digits, mut point) = rounded(value.abs(), precision as i32, true);
    // The digits start at the one before the point at the latest.
    if point < 1 {
        let zeros = (1 - point) as usize;
        digits.splice(0..0, std::iter::repeat_n(b'0', zeros.min(precision + 1)));
        point = 1;
    }
    let (whole, fraction) = digits.split_at(point as usize);
    let sign: &[u8] = if value.is_sign_negative() { b"-" } else { b"" };
    for part in [sign, whole, if fraction.is_empty() { b"" } else { b"." }, fraction] {
        out.write_all(part)?;
    }

    Ok(())
}

/// The powers of ten a float holds as they are.
const EXACT: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20,
    1e21, 1e22,
];

/// The float nearest to the decimal number, or none where the text is not one.
pub(crate) fn read(number: &str) -> Option<f64> {
    let (negative, number) = match number.as_bytes() {
        [sign @ (b'-' | b'+'), rest @ ..] => (*sign == b'-', rest),
        number => (false, number),
    };
    let end = number.iter().position(|byte| byte | 32 == b'e').unwrap_or(number.len());
    let mut exponent = 0;
    if let Some([_, written @ ..]) = number.get(end..) {
        let (below, written) = match written {
            [sign @ (b'-' | b'+'), rest @ ..] => (*sign == b'-', rest),
            written => (false, written),
        };
        if written.is_empty() {
            return None;
        }
        for byte in written {
            let digit = i32::from(byte.checked_sub(b'0').filter(|digit| *digit <= 9)?);
            // No number has so many digits that a greater one changes what comes out.
            exponent = (exponent * 10 + digit).min(100_000_000);
        }
        if below {
            exponent = -exponent;
        }
    }
    let (mut digits, mut point, mut seen) = (Vec::new(), None, false);
    for &byte in &number[..end] {
        if byte == b'.' && point.is_none() {
            point = Some(digits.len());
            continue;
        }
        digits.push(byte.checked_sub(b'0').filter(|digit| *digit <= 9)?);
        seen = true;
    }
    if !seen {
        return None;
    }
    let value = nearest(&digits, point.unwrap_or(digits.len()) as i32 + exponent);

    Some(if negative { -value } else { value })
}

/// The float nearest to the digits, with the decimal point after the `point`th.
fn nearest(digits: &[u8], mut point: i32) -> f64 {
    let zeros = digits.iter().take_while(|&&digit| digit == 0).count();
    let digits = &digits[zeros..];
    point -= zeros as i32;
    let last = digits.iter().rposition(|&digit| digit != 0).map_or(0, |last| last + 1);
    let digits = &digits[..last];
    if digits.is_empty() || point < -330 {
        return 0.0;
    }
    if point > 310 {
        return f64::INFINITY;
    }
    if digits.len() <= 15 {
        let held = digits.iter().fold(0, |held, &digit| held * 10 + u64::from(digit)) as f64;
        let by = point - digits.len() as i32;
        if let Some(power) = EXACT.get(by.unsigned_abs() as usize) {
            return if by < 0 { held / power } else { held * power };
        }
    }
    // Nine digits a part, counted from the point.
    let ahead = (-point).rem_euclid(DIGITS) as usize;
    let mut number = Number { parts: Vec::new(), whole: (point + ahead as i32) / DIGITS };
    for (place, &digit) in std::iter::repeat_n(&0, ahead).chain(digits).enumerate() {
        if place % DIGITS as usize == 0 {
            number.parts.push(0);
        }
        if let Some(part) = number.parts.last_mut() {
            *part = *part * 10 + u32::from(digit);
        }
    }
    for _ in 0..(DIGITS as usize - (ahead + digits.len()) % DIGITS as usize) % DIGITS as usize {
        if let Some(part) = number.parts.last_mut() {
            *part *= 10;
        }
    }
    // With three parts before the point, it has the 53 bits of a float there, and fewer than 128.
    let mut twos = 0;
    while number.whole > 3 {
        number.halve(9);
        twos += 9;
    }
    while number.whole < 3 {
        number.double(29);
        twos -= 29;
    }
    let part = |place: usize| u128::from(number.parts.get(place).copied().unwrap_or_default());
    let held = (part(0) * u128::from(PART) + part(1)) * u128::from(PART) + part(2);
    let more = number.parts.len() > 3;
    let bits = 128 - held.leading_zeros() as i32;
    // The least float is 2 ** -1074, so one near it has fewer bits.
    let drop = (bits - 53).max(-1074 - twos);
    if drop >= 127 {
        return 0.0;
    }
    let (mut mantissa, rest) = ((held >> drop) as u64, held & ((1 << drop) - 1));
    let half = 1 << (drop - 1);
    if rest > half || (rest == half && (more || mantissa % 2 == 1)) {
        mantissa += 1;
    }
    if mantissa < 1 << 52 {
        return f64::from_bits(mantissa);
    }
    let biased = (twos + drop + 1075) as u64;

    // A mantissa that rounded up to 2 ** 53 adds one to the exponent, and past the greatest float that is infinity.
    if biased >= 0x7FF { f64::INFINITY } else { f64::from_bits((biased << 52) + (mantissa - (1 << 52))) }
}

#[cfg(test)]
mod tests {
    use super::fixed;
    use super::read;
    use super::scientific;

    /// Floats of every exponent, and of the kinds programs write.
    fn floats() -> impl Iterator<Item = f64> {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let edges = [0.0, -0.0, 0.5, 1.5, 2.5, 0.125, 1e22, 1e23, 5e-324, f64::MIN_POSITIVE, f64::MAX, 9.5, 99.5, 0.05];
        let any = (0..60_000u32).map(move |round| {
            let bits = next();
            match round % 4 {
                0 => f64::from_bits(bits),
                1 => (bits % 100_000_000) as f64 / 100.0,
                2 => (bits >> 40) as f64 / 8.0,
                _ => bits as f64 / u64::MAX as f64,
            }
        });

        edges.into_iter().chain(any).filter(|value| value.is_finite())
    }

    #[test]
    fn digits_are_those_rust_writes() {
        let written = |write: &dyn Fn(&mut Vec<u8>) -> std::io::Result<()>| {
            let mut out = Vec::new();
            assert!(write(&mut out).is_ok(), "a `Vec` takes every byte");

            String::from_utf8_lossy(&out).into_owned()
        };
        for value in floats() {
            for precision in [0, 1, 2, 6, 16, 17, 40] {
                let told = format!("{value:e} to {precision}");
                assert_eq!(
                    written(&|out| scientific(out, value, precision)),
                    format!("{value:.precision$e}"),
                    "{told}"
                );
                assert_eq!(written(&|out| fixed(out, value, precision)), format!("{value:.precision$}"), "{told}");
            }
        }
    }

    #[test]
    fn a_number_reads_as_the_float_rust_reads() {
        let same = |text: &str| {
            let expected = text.parse::<f64>().ok();
            assert_eq!(read(text).map(f64::to_bits), expected.map(f64::to_bits), "{text}");
        };
        for value in floats() {
            same(&format!("{value:e}"));
            same(&format!("{value}"));
            same(&format!("{value:.3e}"));
            same(&format!("{value:.20e}"));
            // Halfway to the next float, and one digit past it.
            let next = f64::from_bits(value.to_bits() + 1);
            if value > 1e-3 && value < 1e15 && next.is_finite() {
                let ten = |value: f64| format!("{value:.80}");
                let (one, other) = (ten(value), ten(next));
                let middle: Vec<u8> = halfway(one.as_bytes(), other.as_bytes());
                let middle = String::from_utf8_lossy(&middle).into_owned();
                same(&middle);
                same(&format!("{middle}1"));
            }
        }
        for text in [
            "",
            "-",
            "+",
            ".",
            "e5",
            "1e",
            "1e+",
            "1.",
            ".5",
            "-.5",
            "+1.5E3",
            "1e400",
            "-1e400",
            "1e-400",
            "1_0",
            " 1",
            "1 ",
            "0x1",
            "00001.50",
            "1.5.2",
            "2.4703282292062327e-324",
            "2.4703282292062328e-324",
            "1.7976931348623158e308",
            "1.7976931348623159e308",
            "2.2250738585072011e-308",
            "9007199254740993",
            "9007199254740993.0000000000000000000000000000000001",
            "0e999999999999",
            "1e-999999999999",
        ] {
            same(text);
        }
    }

    /// Half the sum of two numbers of as many digits after the point.
    fn halfway(one: &[u8], other: &[u8]) -> Vec<u8> {
        let length = one.len().max(other.len());
        let digit = |text: &[u8], from_end: usize| {
            text.len().checked_sub(from_end + 1).map_or(0, |at| if text[at] == b'.' { 0 } else { text[at] - b'0' })
        };
        let (mut sum, mut carry) = (Vec::new(), 0);
        for at in 0..length {
            if one.len() > at && one[one.len() - 1 - at] == b'.' {
                sum.push(b'.');
                continue;
            }
            let held = digit(one, at) + digit(other, at) + carry;
            sum.push(held % 10);
            carry = held / 10;
        }
        sum.push(carry);
        sum.reverse();
        let mut rest = 0;
        let mut half: Vec<u8> = sum
            .into_iter()
            .map(|digit| {
                if digit == b'.' {
                    return digit;
                }
                let held = rest * 10 + digit;
                rest = held % 2;

                b'0' + held / 2
            })
            .collect();
        half.push(b'0' + rest * 5);

        half
    }
}
