//! A number's arithmetic against the same of PHP's `bc…` functions over its text.

use std::mem::ManuallyDrop;

use sharp_runtime::bcmath;
use sharp_runtime::decimal::Decimal;
use sharp_runtime::decimal::sharp_decimal_add;
use sharp_runtime::decimal::sharp_decimal_compare;
use sharp_runtime::decimal::sharp_decimal_div;
use sharp_runtime::decimal::sharp_decimal_mod;
use sharp_runtime::decimal::sharp_decimal_mul;
use sharp_runtime::decimal::sharp_decimal_new;
use sharp_runtime::decimal::sharp_decimal_of;
use sharp_runtime::decimal::sharp_decimal_pow;
use sharp_runtime::decimal::sharp_decimal_round;
use sharp_runtime::decimal::sharp_decimal_scale;
use sharp_runtime::decimal::sharp_decimal_sub;
use sharp_runtime::decimal::sharp_decimal_text;
use sharp_runtime::math::RoundingMode;
use sharp_runtime::value::Text;

const MODES: [RoundingMode; 8] = [
    RoundingMode::HalfAwayFromZero,
    RoundingMode::HalfTowardsZero,
    RoundingMode::HalfEven,
    RoundingMode::HalfOdd,
    RoundingMode::TowardsZero,
    RoundingMode::AwayFromZero,
    RoundingMode::NegativeInfinity,
    RoundingMode::PositiveInfinity,
];

fn number(text: &str) -> Decimal {
    sharp_decimal_new(ManuallyDrop::new(Text::copied(text.as_bytes())))
}

fn text(number: Decimal) -> String {
    String::from_utf8(sharp_decimal_text(&number).to_vec()).expect("a number is ASCII")
}

/// The same numbers at each run, short ones and long ones, many of them around a half or the end of a word.
fn numbers() -> Vec<String> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % below
    };
    let mut found: Vec<String> =
        ["0", "0.00", "1", "-1", "0.5", "-0.5", "1.5", "2.5", "-2.50", "10", "0.001", "99.995"]
            .into_iter()
            .chain(["144115188075855871", "144115188075855872", "-144115188075855872", "-144115188075855873"])
            .chain(["9223372036854775807", "-9223372036854775808", "9223372036854775808", "0.000000000000000000005"])
            .map(str::to_owned)
            .collect();
    for _ in 0..60 {
        let whole = [1, 2, 5, 17, 18, 19, 20, 40][next(8) as usize];
        let decimals = [0, 0, 1, 2, 3, 9, 25, 70][next(8) as usize];
        let mut one = String::new();
        if next(2) == 0 {
            one.push('-');
        }
        one.push(char::from(b'1' + next(9) as u8));
        for _ in 1..whole {
            one.push(char::from(b'0' + next(10) as u8));
        }
        if decimals > 0 {
            one.push('.');
            let halves = next(3) == 0;
            for at in 0..decimals {
                let digit = if halves { if at == 0 { 5 } else { 0 } } else { next(10) as u8 };
                one.push(char::from(b'0' + digit));
            }
        }
        found.push(one);
    }

    found
}

fn scale_of(text: &str) -> i64 {
    text.find('.').map_or(0, |point| (text.len() - point - 1) as i64)
}

fn answer(found: Result<Vec<u8>, bcmath::Refused>) -> String {
    found.map_or_else(|_| "none".to_owned(), |found| String::from_utf8(found).expect("a number is ASCII"))
}

#[test]
fn a_number_gives_what_its_text_does() {
    let numbers = numbers();
    for first in &numbers {
        let (one, scale) = (number(first), scale_of(first));
        assert_eq!((text(one), sharp_decimal_scale(&one)), (first.clone(), scale));
        for precision in [-3, -1, 0, 1, 2, 5, 30, 80] {
            for (index, mode) in MODES.into_iter().enumerate() {
                let rounded = text(sharp_decimal_round(&one, precision, index as i64));
                let expected = answer(bcmath::bcround_by(first.as_bytes(), precision, mode));
                assert_eq!(rounded, expected, "{first} to {precision} by {mode:?}");
            }
        }
        for exponent in [-3i64, 0, 1, 2, 5] {
            for given in [-1, 0, 4, 40] {
                if exponent < 0 && (given < 0 || first.trim_matches(['0', '.']).is_empty()) {
                    continue;
                }
                let kept = if given < 0 { scale * exponent } else { given };
                let expected = answer(bcmath::bcpow(first.as_bytes(), exponent.to_string().as_bytes(), kept));
                let power = text(sharp_decimal_pow(&one, exponent, given));
                assert_eq!(power, expected, "{first} to the power {exponent} with {given}");
            }
        }
        for second in &numbers {
            let two = number(second);
            let widest = scale.max(scale_of(second));
            let (left, right) = (first.as_bytes(), second.as_bytes());
            let pair = format!("{first} and {second}");
            assert_eq!(text(sharp_decimal_add(&one, &two)), answer(bcmath::bcadd(left, right, widest)), "{pair}");
            assert_eq!(text(sharp_decimal_sub(&one, &two)), answer(bcmath::bcsub(left, right, widest)), "{pair}");
            let product = bcmath::bcmul(left, right, scale + scale_of(second));
            assert_eq!(text(sharp_decimal_mul(&one, &two)), answer(product), "{pair}");
            let order = bcmath::bccomp(left, right, widest).unwrap_or_default();
            assert_eq!(sharp_decimal_compare(&one, &two), order, "{pair}");
            if second.trim_matches(['0', '.']).is_empty() {
                continue;
            }
            for given in [0, 3, 30] {
                let quotient = text(sharp_decimal_div(&one, &two, given));
                assert_eq!(quotient, answer(bcmath::bcdiv(left, right, given)), "{pair} with {given}");
                let rest = text(sharp_decimal_mod(&one, &two, given));
                assert_eq!(rest, answer(bcmath::bcmod(left, right, given)), "{pair} with {given}");
            }
            let rest = text(sharp_decimal_mod(&one, &two, -1));
            assert_eq!(rest, answer(bcmath::bcmod(left, right, widest)), "{pair}");
        }
    }
}

#[test]
fn a_number_is_made_of_an_int_and_of_the_texts_php_takes() {
    for value in [0, 7, -7, i64::MAX, i64::MIN, 1 << 57, -(1 << 57) - 1] {
        assert_eq!(text(sharp_decimal_of(value)), value.to_string());
    }
    for (written, held) in [("007.50", "7.50"), ("+3", "3"), ("-0", "0"), ("-0.00", "0.00"), (".5", "0.5"), ("5.", "5")]
    {
        assert_eq!(text(number(written)), held);
    }
}
