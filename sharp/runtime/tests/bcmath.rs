use sharp_runtime::ValueError;
use sharp_runtime::bcmath::bccomp;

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
fn bccomp_refuses_what_is_no_number() {
    assert_eq!(bccomp(b"1e3", b"1", 0), Err(ValueError("bccomp(): Argument #1 ($num1) is not well-formed")));
    assert_eq!(bccomp(b"1", b" 1", 0), Err(ValueError("bccomp(): Argument #2 ($num2) is not well-formed")));
    assert_eq!(
        bccomp(b"1", b"1", -1),
        Err(ValueError("bccomp(): Argument #3 ($scale) must be between 0 and 2147483647"))
    );
}
