use std::mem::ManuallyDrop;

use sharp_runtime::Scalar;
use sharp_runtime::ValueError;
use sharp_runtime::builtin::sharp_int_format;
use sharp_runtime::builtin::sharp_number_format;
use sharp_runtime::math;
use sharp_runtime::math::BaseError;
use sharp_runtime::math::DivisionError;
use sharp_runtime::math::RoundingMode;
use sharp_runtime::math::abs_float;
use sharp_runtime::math::abs_int;
use sharp_runtime::math::base_convert;
use sharp_runtime::math::dechex;
use sharp_runtime::math::floor;
use sharp_runtime::math::hexdec;
use sharp_runtime::math::intdiv;
use sharp_runtime::math::is_finite;
use sharp_runtime::math::log;
use sharp_runtime::math::max;
use sharp_runtime::math::min;
use sharp_runtime::math::round;
use sharp_runtime::random::random_int;
use sharp_runtime::value::Text;

#[test]
fn abs_of_the_smallest_int_is_a_float() {
    assert_eq!(abs_int(-3), Scalar::Int(3));
    assert_eq!(abs_float(-0.5).to_bits(), 0.5f64.to_bits());
    assert_eq!(abs_int(i64::MIN), Scalar::Float(9_223_372_036_854_776_000.0));
}

#[test]
fn floor_and_is_finite_read_a_float() {
    assert_eq!(floor(-1.5).to_bits(), (-2.0f64).to_bits());
    assert!(is_finite(1.5));
    assert!(!is_finite(f64::NAN) && !is_finite(f64::INFINITY));
}

#[test]
fn max_and_min_need_a_value() {
    assert_eq!(max(&[2, 7, -1]), Ok(7));
    assert_eq!(min(&[2, 7, -1]), Ok(-1));
    assert_eq!(max(&[]), Err(ValueError("max(): Argument #1 ($value) must contain at least one element")));
    assert_eq!(min(&[]), Err(ValueError("min(): Argument #1 ($value) must contain at least one element")));
}

#[test]
fn round_keeps_the_places_it_is_asked_for_as_php_does() {
    let cases: [(f64, i64, f64); 8] = [
        (0.285, 2, 0.29),
        (1.005, 2, 1.01),
        (-2.5, 0, -3.0),
        (5.055, 2, 5.06),
        (1234.5678, -2, 1200.0),
        (3.0, 0, 3.0),
        (1e20, 2, 1e20),
        (1.5e-25, 25, 2e-25),
    ];
    for (value, places, expected) in cases {
        assert_eq!(round(value, places, RoundingMode::HalfAwayFromZero).to_bits(), expected.to_bits(), "{value}");
    }
}

#[test]
fn round_near_a_half_or_a_whole_number_checks_as_php_does() {
    // PHP 8.5's own answers.
    let cases: [(f64, i64, f64); 6] = [
        (0.015, 2, 0.02),
        (0.014_999_999_999_98, 2, 0.01),
        (-0.001, 2, -0.0),
        (1.999_999_999_999_999, 0, 2.0),
        (-1.4, 0, -1.0),
        (7.236_4, 2, 7.24),
    ];
    for (value, places, expected) in cases {
        assert_eq!(round(value, places, RoundingMode::HalfAwayFromZero).to_bits(), expected.to_bits(), "{value}");
    }
}

#[test]
fn round_follows_each_mode() {
    let modes = [
        (RoundingMode::HalfAwayFromZero, 3.0, -3.0),
        (RoundingMode::HalfTowardsZero, 2.0, -2.0),
        (RoundingMode::HalfEven, 2.0, -2.0),
        (RoundingMode::HalfOdd, 3.0, -3.0),
        (RoundingMode::TowardsZero, 2.0, -2.0),
        (RoundingMode::AwayFromZero, 3.0, -3.0),
        (RoundingMode::NegativeInfinity, 2.0, -3.0),
        (RoundingMode::PositiveInfinity, 3.0, -2.0),
    ];
    for (mode, above, below) in modes {
        assert_eq!((round(2.5, 0, mode), round(-2.5, 0, mode)), (above, below), "{mode:?}");
    }
}

#[test]
fn intdiv_and_log_throw_what_php_throws() {
    assert_eq!(intdiv(-7, 2), Ok(-3));
    assert_eq!(intdiv(1, 0), Err(DivisionError::ByZero));
    assert_eq!(intdiv(i64::MIN, -1), Err(DivisionError::Overflow));
    assert_eq!(log(8.0, Some(2.0)), Ok(3.0));
    assert!(log(8.0, Some(1.0)).is_ok_and(f64::is_nan));
    assert_eq!(log(8.0, Some(0.0)), Err(ValueError("log(): Argument #2 ($base) must be greater than 0")));
}

#[test]
fn base_convert_reads_and_writes_any_base_as_php_does() {
    let mut warnings = 0;
    let mut warn = |_: &str| warnings += 1;
    let mut converted = |number: &str, from, to| base_convert(number.as_bytes(), from, to, &mut warn);
    assert_eq!(converted(" 0xFF ", 16, 2), Ok(b"11111111".to_vec()));
    assert_eq!(converted("0", 10, 36), Ok(b"0".to_vec()));
    assert_eq!(converted("ffffffffffffffffffff", 16, 16), Ok(b"100000000000000000000".to_vec()));
    assert_eq!(converted("-1z", 10, 10), Ok(b"1".to_vec()));
    assert_eq!(converted("1", 1, 10), Err(BaseError::From));
    assert_eq!(converted("1", 10, 37), Err(BaseError::To));
    assert_eq!(warnings, 1);
    assert_eq!(hexdec(b"1f", &mut |_| {}), Scalar::Int(31));
    assert_eq!(dechex(255), b"ff");
    assert_eq!(dechex(-1), b"ffffffffffffffff");
}

#[test]
fn random_int_answers_within_its_bounds() {
    assert!((0..100).all(|_| random_int(-2, 2).is_ok_and(|value| (-2..=2).contains(&value))));
    assert_eq!(random_int(7, 7), Ok(7));
    assert_ne!(random_int(i64::MIN, i64::MAX), random_int(i64::MIN, i64::MAX));
    let refused = ValueError("random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)");
    assert_eq!(random_int(2, 1), Err(refused));
}

#[test]
fn writes_and_reads_numbers_as_php_does() {
    use sharp_runtime::math::number_format;
    use sharp_runtime::math::number_format_int;

    let formatted = |value, places| String::from_utf8(number_format(value, places, b".", b",")).ok();
    assert_eq!(formatted(1234.5678, 0).as_deref(), Some("1,235"));
    assert_eq!(formatted(-1234.567, 2).as_deref(), Some("-1,234.57"));
    assert_eq!(formatted(-0.4, 0).as_deref(), Some("0"));
    assert_eq!(formatted(1.005, 2).as_deref(), Some("1.01"));
    assert_eq!(formatted(1e18, 2).as_deref(), Some("1,000,000,000,000,000,000.00"));
    assert_eq!(formatted(f64::INFINITY, 2).as_deref(), Some("inf"));
    assert_eq!(number_format(1_234_567.891, 1, b",", b"."), b"1.234.567,9");
    assert_eq!(number_format_int(12345, -2, b".", b","), b"12,300");
    assert_eq!(number_format_int(12, -1, b".", b","), b"10");
}

#[test]
fn decbin_and_decoct_write_a_negative_int_as_its_bits() {
    assert_eq!(sharp_runtime::math::decbin(5), b"101");
    assert_eq!(sharp_runtime::math::decbin(-1), [b'1'; 64]);
    assert_eq!(sharp_runtime::math::decoct(64), b"100");
    assert_eq!(sharp_runtime::math::decoct(-1), b"1777777777777777777777");
}

/// The digits written at once are those the slow path writes, near each half and at the ends of what it takes.
#[test]
fn a_number_of_few_digits_is_formatted_as_any_other() {
    let text = |bytes: &[u8]| ManuallyDrop::new(Text::copied(bytes));
    let mut state = 0x2545_f491_4f6c_dd1du64;
    for round in 0..200_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let whole = (state >> (state % 64)).cast_signed();
        let value = match round % 4 {
            0 => whole as f64 / 100.0,
            1 => whole as f64 / 1000.0 + 0.005,
            2 => f64::from_bits(state),
            _ => -(whole as f64) * 0.1,
        };
        let places = (state % 9).cast_signed() - 1;
        for (point, separator) in
            [(b".".as_slice(), b",".as_slice()), (b",", b""), ("·".as_bytes(), " and ".as_bytes())]
        {
            let expected = math::number_format(value, places, point, separator);
            let written = sharp_number_format(value, places, text(point), text(separator));
            assert_eq!(*written, *expected, "{value} with {places}");
            let expected = math::number_format_int(whole, 0, b"", separator);
            assert_eq!(*sharp_int_format(whole, text(separator)), *expected, "{whole}");
        }
    }
    for value in [0, -1, 999, -1000, i64::MAX, i64::MIN] {
        assert_eq!(*sharp_int_format(value, text(b",")), *math::number_format_int(value, 0, b"", b","));
    }
}
