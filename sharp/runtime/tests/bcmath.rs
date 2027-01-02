use sharp_runtime::ValueError;
use sharp_runtime::bcmath;
use sharp_runtime::bcmath::bccomp;
use sharp_runtime::math::RoundingMode;

#[test]
fn bccomp_compares_decimals_to_a_scale() {
    for (first, second, scale, expected) in [
        ("1", "2", 0, -1),
        ("10", "9", 0, 1),
        ("-10", "-9", 0, -1),
        ("1.001", "1.002", 2, 0),
        ("1.001", "1.002", 3, -1),
        ("-0.001", "0", 2, 0),
        ("+007.50", "7.5", 4, 0),
        ("", ".", 0, 0),
        ("12\0x", "12", 0, 0),
    ] {
        assert_eq!(bccomp(first.as_bytes(), second.as_bytes(), scale), Ok(expected), "{first} {second} {scale}");
    }
}

#[test]
fn a_canonical_number_is_the_one_a_number_of_it_holds() {
    let parts = ["", "0", "00", "1", "01", "10", "9000000000000000000000", "a", " 1", "-1", "+1", "1e3"];
    for sign in ["", "-", "+"] {
        for whole in parts {
            for end in ["", ".", ".0", ".5", ".50", ".05", ".5.", ".-5", "\0"] {
                let text = format!("{sign}{whole}{end}");
                let held = bcmath::number(text.as_bytes()).ok();
                let same = held.as_deref() == Some(text.as_bytes());
                assert_eq!(bcmath::is_canonical(text.as_bytes()), same, "{text:?}");
            }
        }
    }
}

#[test]
fn bccomp_refuses_what_is_no_number() {
    assert_eq!(bccomp(b"1e3", b"1", 0), Err(ValueError("bccomp(): Argument #1 ($num1) is not well-formed")));
    assert_eq!(bccomp(b"1", b" 1", 0), Err(ValueError("bccomp(): Argument #2 ($num2) is not well-formed")));
    assert_eq!(
        bccomp(b"1", b"1", -1),
        Err(ValueError("bccomp(): Argument #3 ($scale) must be between 0 and 2147483647"))
    );
}

#[test]
fn the_arithmetic_cuts_its_answers_to_the_scale() {
    let of =
        |answer: Result<Vec<u8>, bcmath::Refused>| String::from_utf8_lossy(&answer.unwrap_or_default()).into_owned();

    assert_eq!(of(bcmath::bcadd(b"-1.5", b"0.25", 3)), "-1.250");
    assert_eq!(of(bcmath::bcsub(b"1", b"1.004", 2)), "0.00");
    assert_eq!(of(bcmath::bcmul(b"123456789012345", b"-987654321.5", 1)), "-121932631186556256098917.5");
    assert_eq!(of(bcmath::bcpow(b"1.5", b"-2", 4)), "0.4444");
    assert_eq!(of(bcmath::bcpowmod(b"-7", b"5", b"13", 0)), "-11");
    assert_eq!(of(bcmath::bcsqrt(b"2", 20)), "1.41421356237309504880");
    assert_eq!(of(bcmath::bcfloor_or_ceil(b"-0.5", true)), "0");
    assert_eq!(of(bcmath::bcround(b"-1234.555", 2)), "-1234.56");
    assert_eq!(of(bcmath::bcround(b"5555", -2)), "5600");
}

#[test]
fn bcround_takes_every_rounding_mode() {
    use RoundingMode::{AwayFromZero, HalfAwayFromZero, HalfEven, HalfTowardsZero};
    use RoundingMode::{NegativeInfinity, PositiveInfinity, TowardsZero};

    let modes =
        [HalfEven, HalfAwayFromZero, HalfTowardsZero, AwayFromZero, TowardsZero, PositiveInfinity, NegativeInfinity];
    for (number, precision, expected) in [
        ("2.5", 0, "2 3 2 3 2 3 2"),
        ("-2.5", 0, "-2 -3 -2 -3 -2 -2 -3"),
        ("1.35", 1, "1.4 1.4 1.3 1.4 1.3 1.4 1.3"),
        ("-0.001", 2, "0.00 0.00 0.00 -0.01 0.00 0.00 -0.01"),
        ("0.001", 2, "0.00 0.00 0.00 0.01 0.00 0.01 0.00"),
        ("9.995", 2, "10.00 10.00 9.99 10.00 9.99 10.00 9.99"),
    ] {
        let rounded = modes.map(|mode| {
            String::from_utf8_lossy(&bcmath::bcround_by(number.as_bytes(), precision, mode).unwrap_or_default())
                .into_owned()
        });

        assert_eq!(rounded.join(" "), expected, "{number} {precision}");
    }
}

/// The digits of `value`, which holds `places` of them after the point.
fn written(value: i128, places: u32) -> String {
    let size = value.unsigned_abs();
    let unit = 10u128.pow(places);
    let sign = if value < 0 { "-" } else { "" };
    match places {
        0 => format!("{sign}{size}"),
        _ => format!("{sign}{}.{:0width$}", size / unit, size % unit, width = places as usize),
    }
}

/// Every answer of the arithmetic of `i128`, which the digits' own code must give too.
#[test]
fn the_arithmetic_gives_what_whole_numbers_give() {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let text =
        |answer: Result<Vec<u8>, bcmath::Refused>| String::from_utf8_lossy(&answer.unwrap_or_default()).into_owned();
    for _ in 0..100_000 {
        let mut number = || {
            let digits = u32::try_from(next() % 18).unwrap_or_default() + 1;
            let size = i128::from(next() % 10u64.pow(digits));
            let value = if next() % 2 == 0 { size } else { -size };
            (value, u32::try_from(next() % 7).unwrap_or_default())
        };
        let (one, two) = (number(), number());
        let places = one.1.max(two.1);
        let (first, second) = (written(one.0, one.1), written(two.0, two.1));
        let (first, second) = (first.as_bytes(), second.as_bytes());
        let (left, right) = (one.0 * 10i128.pow(places - one.1), two.0 * 10i128.pow(places - two.1));
        let scale = i64::from(places);
        assert_eq!(text(bcmath::bcadd(first, second, scale)), written(left + right, places), "{one:?} + {two:?}");
        assert_eq!(text(bcmath::bcsub(first, second, scale)), written(left - right, places), "{one:?} - {two:?}");
        assert_eq!(
            text(bcmath::bcmul(first, second, i64::from(one.1 + two.1))),
            written(one.0 * two.0, one.1 + two.1),
            "{one:?} * {two:?}"
        );
        // A power that fits, and one that works in limbs.
        let times = u32::try_from(next() % 3).unwrap_or_default() + 2;
        let small = (one.0.rem_euclid(1_000_000_000), one.1);
        let raised = small.0.pow(times);
        let power = bcmath::bcpow(
            written(small.0, small.1).as_bytes(),
            times.to_string().as_bytes(),
            i64::from(small.1 * times),
        );
        assert_eq!(text(power), written(raised, small.1 * times), "{small:?} ^ {times}");
        if right != 0 {
            let quotient = left * 10i128.pow(6) / right;
            assert_eq!(text(bcmath::bcdiv(first, second, 6)), written(quotient, 6), "{one:?} / {two:?}");
        }
    }
}

/// A power too large for a machine number is the product of its base with itself.
#[test]
fn a_large_power_is_its_products() {
    let base = "-123456789012345678901234567890123456789012345678901234567890.5";
    let mut product = base.as_bytes().to_vec();
    for times in 2..=7 {
        product = bcmath::bcmul(&product, base.as_bytes(), times).unwrap_or_default();
        let power = bcmath::bcpow(base.as_bytes(), times.to_string().as_bytes(), times);
        assert_eq!(power.unwrap_or_default(), product, "to the power of {times}");
    }
}

#[test]
fn a_number_keeps_the_decimals_its_text_writes() {
    for (text, held) in [("007.50", "7.50"), ("-0.00", "0.00"), ("+.5", "0.5"), ("-012", "-12"), ("1.", "1")] {
        assert_eq!(bcmath::number(text.as_bytes()).unwrap_or_default(), held.as_bytes(), "{text}");
    }
    assert_eq!(bcmath::number(b"1e5").ok(), None);
}

/// The quotient of long divisors, checked by what it leaves: below the divisor, in the last place.
#[test]
fn a_long_division_leaves_less_than_its_divisor() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let of = |answer: Result<Vec<u8>, bcmath::Refused>| answer.unwrap_or_default();
    for _ in 0..2_000 {
        let mut digits = |most: u64| {
            let mut text = vec![b'1'];
            let count = usize::try_from(next() % most).unwrap_or_default();
            text.extend(std::iter::repeat_with(|| b'0' + u8::try_from(next() % 10).unwrap_or_default()).take(count));
            text
        };
        let (numerator, divisor) = (digits(60), digits(40));
        let quotient = of(bcmath::bcdiv(&numerator, &divisor, 0));
        let left = of(bcmath::bcsub(&numerator, &of(bcmath::bcmul(&quotient, &divisor, 0)), 0));
        assert_eq!(left, of(bcmath::bcmod(&numerator, &divisor, 0)));
        assert_eq!(bccomp(&left, &divisor, 0), Ok(-1), "{left:?} of {numerator:?} by {divisor:?}");
        assert_ne!(left.first(), Some(&b'-'), "{numerator:?} by {divisor:?}");
    }
}

/// The same quotient through one machine number and through the digits, at the border between them.
#[test]
fn a_quotient_is_the_same_past_a_machine_number() {
    for (first, second) in [("1.5", "2.25"), ("-9999999999999999999", "7"), ("10", "-0.000000000000000003")] {
        for scale in [0, 10, 18, 19, 40] {
            let short = bcmath::bcdiv(first.as_bytes(), second.as_bytes(), scale).unwrap_or_default();
            let long = bcmath::bcdiv(first.as_bytes(), second.as_bytes(), 60).unwrap_or_default();
            let cut = long.len() - usize::try_from(60 - scale).unwrap_or_default() - usize::from(scale == 0);
            assert_eq!(short, long[..cut], "{first} / {second} to {scale}");
        }
    }
}

/// Long numbers of digits of every kind, and ones of only the lowest and the highest, which carry the most.
fn long_numbers() -> Vec<Vec<u8>> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;

        (state % below) as u8
    };
    let mut numbers = Vec::new();
    for length in [12, 15, 16, 17, 24, 25, 33, 200, 4_095, 4_096, 9_001, 30_000] {
        for kind in 0..5 {
            let digit = |_| match kind {
                0 => b'0' + next(10),
                1 => b'9',
                2 => b'0' + next(2) * 9,
                3 => b'0' + u8::from(next(40) == 0),
                _ => b'0',
            };
            numbers.push([b"1".to_vec(), (1..length).map(digit).collect()].concat());
        }
    }

    numbers
}

/// What the number leaves, divided by one of few digits.
fn rest(number: &[u8], divisor: u64) -> u64 {
    number.iter().fold(0, |rest, digit| (rest * 10 + u64::from(digit - b'0')) % divisor)
}

#[test]
fn a_product_of_long_numbers_leaves_what_its_factors_leave() {
    let numbers = long_numbers();
    for (at, first) in numbers.iter().enumerate() {
        for second in numbers.iter().skip(at % 7).step_by(7).chain([first]) {
            let product = bcmath::bcmul(first, second, 0).unwrap_or_default();
            let lengths = first.len() + second.len();
            assert!((lengths - 1..=lengths).contains(&product.len()), "{} by {} digits", first.len(), second.len());
            for divisor in [1_000_000_007, 998_244_353, 999_999_937, 10_000_000_000] {
                let expected = u128::from(rest(first, divisor)) * u128::from(rest(second, divisor));
                assert_eq!(u128::from(rest(&product, divisor)), expected % u128::from(divisor));
            }
        }
    }
}

#[test]
fn a_division_of_long_numbers_is_undone_by_a_product() {
    let of = |answer: Result<Vec<u8>, bcmath::Refused>| answer.unwrap_or_default();
    let numbers = long_numbers();
    let short = |number: &&Vec<u8>| number.len() < 10_000;
    for (at, numerator) in numbers.iter().filter(short).enumerate() {
        for divisor in numbers.iter().filter(short).skip(at % 3).step_by(3) {
            let quotient = of(bcmath::bcdiv(numerator, divisor, 0));
            let left = of(bcmath::bcmod(numerator, divisor, 0));
            assert_eq!(bccomp(&left, divisor, 0), Ok(-1), "{} by {} digits", numerator.len(), divisor.len());
            assert_ne!(left.first(), Some(&b'-'));
            assert_eq!(of(bcmath::bcadd(&of(bcmath::bcmul(&quotient, divisor, 0)), &left, 0)), *numerator);
            // A multiple, and the numbers beside it.
            let multiple = of(bcmath::bcmul(numerator, divisor, 0));
            assert_eq!(of(bcmath::bcdiv(&multiple, divisor, 0)), *numerator);
            assert_eq!(
                of(bcmath::bcdiv(&of(bcmath::bcsub(&multiple, b"1", 0)), divisor, 0)),
                of(bcmath::bcsub(numerator, b"1", 0))
            );
            assert_eq!(of(bcmath::bcmod(&of(bcmath::bcadd(&multiple, b"1", 0)), divisor, 0)), b"1");
        }
    }
}
