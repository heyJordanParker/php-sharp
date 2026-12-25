use sharp_runtime::Scalar;
use sharp_runtime::format::FormatError;
use sharp_runtime::format::sprintf;

#[test]
fn sprintf_pads_strings_and_ints() {
    let cases: [(&str, &[Scalar<'_>], &str); 8] = [
        ("%02d:%02d", &[Scalar::Int(7), Scalar::Int(45)], "07:45"),
        ("%06d", &[Scalar::Int(-42)], "-00042"),
        ("%+d|%+05d", &[Scalar::Int(3), Scalar::Int(3)], "+3|+0003"),
        ("%-05d|", &[Scalar::Int(3)], "3    |"),
        ("%s, %04d%%", &[Scalar::String(b"Sun"), Scalar::Int(5)], "Sun, 0005%"),
        ("%-4s|%4s|%'*4s", &[Scalar::String(b"ab"), Scalar::String(b"ab"), Scalar::String(b"ab")], "ab  |  ab|**ab"),
        ("%.2s", &[Scalar::Float(0.1 + 0.2)], "0."),
        ("%d %s %s", &[Scalar::String(b" 12x"), Scalar::Float(1e100), Scalar::Null], "12 1.0E+100 "),
    ];
    for (format, arguments, expected) in cases {
        let mut ignore = |_: &str| {};
        let written =
            sprintf(format.as_bytes(), arguments, &mut ignore).map(|out| String::from_utf8_lossy(&out).into_owned());
        assert_eq!(written, Ok(expected.to_owned()), "{format}");
    }
}

#[test]
fn sprintf_refuses_a_format_it_can_not_answer() {
    let mut ignore = |_: &str| {};

    let none: &[Scalar<'_>] = &[];
    assert_eq!(sprintf(b"%d %d", none, &mut ignore), Err(FormatError::TooFew(2)));
    assert_eq!(
        sprintf(b"%", none, &mut ignore),
        Err(FormatError::Refused("Missing format specifier at end of string".into()))
    );
    assert_eq!(
        sprintf(b"%y", &[Scalar::Int(1)], &mut ignore),
        Err(FormatError::Refused("Unknown format specifier \"y\"".into()))
    );
}

#[test]
fn sprintf_wraps_a_float_outside_an_int_and_warns() {
    let mut warnings = Vec::new();
    let values = [Scalar::Float(1e19), Scalar::Float(f64::INFINITY), Scalar::Float(i64::MIN as f64)];
    let written = sprintf(b"%d %d %d", &values, &mut |warning| warnings.push(warning.to_owned()));

    assert_eq!(written, Ok(b"-8446744073709551616 0 -9223372036854775808".to_vec()));
    assert_eq!(
        warnings,
        [
            "The float 1.0E+19 is not representable as an int, cast occurred",
            "The float INF is not representable as an int, cast occurred"
        ]
    );
}
