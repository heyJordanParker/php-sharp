use std::mem::ManuallyDrop;

use sharp_runtime::Scalar;
use sharp_runtime::builtin::sharp_date_digits;
use sharp_runtime::builtin::sharp_date_joined;
use sharp_runtime::builtin::sharp_float_read;
use sharp_runtime::builtin::sharp_int_padded;
use sharp_runtime::builtin::sharp_int_read;
use sharp_runtime::number::intval;
use sharp_runtime::number::is_numeric;
use sharp_runtime::number::strval;
use sharp_runtime::value::Text;

#[test]
fn intval_reads_the_leading_number_in_base_10() {
    let cases: [(&str, i64); 18] = [
        ("42", 42),
        (" \n\t-42 ", -42),
        ("+7", 7),
        ("12abc", 12),
        ("abc", 0),
        ("", 0),
        ("-", 0),
        ("007", 7),
        ("0x1A", 0),
        ("1.9", 1),
        ("-1.9", -1),
        (".5e1", 5),
        ("1e3", 1000),
        ("1e", 1),
        ("9223372036854775807", i64::MAX),
        ("-9223372036854775808", i64::MIN),
        ("9223372036854775808", i64::MAX),
        ("1e999", 0),
    ];
    for (text, expected) in cases {
        assert_eq!(intval(text.as_bytes(), 10), expected, "intval({text:?})");
    }
}

#[test]
fn intval_reads_another_base_as_strtoll_does() {
    let cases: [(&str, i64, i64); 14] = [
        ("z", 36, 35),
        ("A", 36, 10),
        ("_", 36, 0),
        ("-ff", 16, -255),
        ("0x1A", 16, 26),
        ("0x1A", 0, 26),
        ("012", 0, 10),
        ("0b11", 0, 3),
        (" -0b11", 2, -3),
        ("19", 8, 1),
        ("10", 1, 0),
        ("10", 37, 0),
        ("ffffffffffffffffff", 16, i64::MAX),
        ("-ffffffffffffffffff", 16, i64::MIN),
    ];
    for (text, base, expected) in cases {
        assert_eq!(intval(text.as_bytes(), base), expected, "intval({text:?}, {base})");
    }
}

#[test]
fn strval_writes_a_float_with_14_digits() {
    let cases: [(Scalar<'_>, &str); 14] = [
        (Scalar::Null, ""),
        (Scalar::Bool(true), "1"),
        (Scalar::Int(i64::MIN), "-9223372036854775808"),
        (Scalar::Float(0.1 + 0.2), "0.3"),
        (Scalar::Float(-0.0), "-0"),
        (Scalar::Float(100.0), "100"),
        (Scalar::Float(1e15), "1.0E+15"),
        (Scalar::Float(1e14), "1.0E+14"),
        (Scalar::Float(100_000_000_000_005.0), "1.0000000000000E+14"),
        (Scalar::Float(439_060_193_935_505.0), "4.3906019393550E+14"),
        (Scalar::Float(0.000_012_5), "1.25E-5"),
        (Scalar::Float(0.000_5), "0.0005"),
        (Scalar::Float(-1_234.567_890_123_456), "-1234.5678901235"),
        (Scalar::Float(f64::NEG_INFINITY), "-INF"),
    ];
    for (value, expected) in cases {
        let mut warnings = Vec::new();
        let written = strval(value, &mut |warning| warnings.push(warning.to_owned()));
        assert_eq!((written, warnings), (expected.as_bytes().to_vec(), Vec::new()), "strval({value:?})");
    }
}

#[test]
fn strval_warns_about_nan() {
    let mut warnings = Vec::new();
    let written = strval(Scalar::Float(f64::NAN), &mut |warning| warnings.push(warning.to_owned()));

    assert_eq!(written, b"NAN");
    assert_eq!(warnings, ["unexpected NAN value was coerced to string"]);
}

#[test]
fn is_numeric_takes_a_decimal_number_with_whitespace_around_it() {
    for text in ["1", " +1.5e3 ", ".5", "5.", "\n-0\t"] {
        assert!(is_numeric(text.as_bytes()), "{text}");
    }
    for text in ["", " ", ".", "0x1A", "1a", "1e", "INF", "1 1"] {
        assert!(!is_numeric(text.as_bytes()), "{text}");
    }
}

#[test]
fn an_int_is_read_from_its_digits_alone_and_padded_with_zeros() {
    let read = |text: &str, radix| {
        let found = sharp_int_read(ManuallyDrop::new(Text::copied(text.as_bytes())), radix);
        found.there.then_some(found.value)
    };
    for (text, radix, expected) in [
        ("0", 10, Some(0)),
        ("-0", 10, Some(0)),
        ("007", 10, Some(7)),
        ("+5", 10, Some(5)),
        ("9223372036854775807", 10, Some(i64::MAX)),
        ("-9223372036854775808", 10, Some(i64::MIN)),
        ("9223372036854775808", 10, None),
        ("-9223372036854775809", 10, None),
        ("fF", 16, Some(255)),
        ("-zz", 36, Some(-1295)),
        ("12", 2, None),
        ("", 10, None),
        ("-", 10, None),
        ("+-1", 10, None),
        (" 1", 10, None),
        ("1\n", 10, None),
        ("1.0", 10, None),
        ("٣", 10, None),
    ] {
        assert_eq!(read(text, radix), expected, "{text:?} in base {radix}");
    }
    for (value, width, expected) in
        [(5, 2, "05"), (12, 2, "12"), (123, 2, "123"), (-5, 3, "00-5"), (0, 4, "0000"), (7, 0, "7"), (1, -1, "1")]
    {
        assert_eq!(*sharp_int_padded(value, width), *expected.as_bytes());
    }
    assert_eq!(sharp_int_padded(1, 100).len(), 100);
}

#[test]
fn a_float_is_read_from_digits_alone() {
    let read = |text: &str| {
        let found = sharp_float_read(ManuallyDrop::new(Text::copied(text.as_bytes())));

        found.there.then_some(found.value)
    };

    for (text, value) in [("0", 0.0), ("1.5", 1.5), ("-.5", -0.5), ("+12e3", 12000.0), ("1.25E-2", 0.0125)] {
        assert_eq!(read(text), Some(value), "{text}");
    }
    for text in ["", "-", ".", "1.", "1e", "1e+", " 1", "1 ", "1.5x", "inf", "NaN", "1e400", "0x1", "1_000"] {
        assert_eq!(read(text), None, "{text}");
    }
}

#[test]
fn a_day_is_read_and_written_at_once() {
    let text = |text: &str| ManuallyDrop::new(Text::copied(text.as_bytes()));
    let read = |day: &str| {
        let found = sharp_date_digits(text(day));

        found.there.then_some(found.value)
    };

    assert_eq!(read("2026-10-22"), Some(2026_10_22));
    assert_eq!(read("0000-00-00"), Some(0));
    for other in ["", "2026-10-2", "2026-10-222", "2026/10/22", "2026-1a-22", "+026-10-22", " 2026-10-2"] {
        assert_eq!(read(other), None, "{other}");
    }
    assert_eq!(&*sharp_date_joined(text("0026"), 3, 9), b"0026-03-09");
    assert_eq!(&*sharp_date_joined(text("+12026"), 12, 31), b"+12026-12-31");
}
