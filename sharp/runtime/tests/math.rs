use sharp_runtime::Scalar;
use sharp_runtime::ValueError;
use sharp_runtime::math::abs;
use sharp_runtime::math::floor;
use sharp_runtime::math::is_finite;
use sharp_runtime::math::max;
use sharp_runtime::math::min;

#[test]
fn abs_of_the_smallest_int_is_a_float() {
    assert_eq!(abs(Scalar::Int(-3)), Ok(Scalar::Int(3)));
    assert_eq!(abs(Scalar::Float(-0.5)), Ok(Scalar::Float(0.5)));
    assert_eq!(abs(Scalar::Int(i64::MIN)), Ok(Scalar::Float(9_223_372_036_854_776_000.0)));
    assert_eq!(abs(Scalar::Null), Err(ValueError("abs(): only an int and a float are built")));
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
