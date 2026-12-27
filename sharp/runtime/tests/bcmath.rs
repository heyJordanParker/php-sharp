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
