//! ext/standard/math.c, and `max` and `min` of array.c.

use crate::Scalar;
use crate::ValueError;

/// PHP's `abs` of an int or a float. The smallest int's is a float.
///
/// # Errors
///
/// Returns a `ValueError` for a value that is neither.
#[inline]
pub fn abs(value: Scalar<'_>) -> Result<Scalar<'static>, ValueError> {
    match value {
        Scalar::Int(value) => {
            Ok(value.checked_abs().map_or(Scalar::Float(i64::MIN.unsigned_abs() as f64), Scalar::Int))
        }
        Scalar::Float(value) => Ok(Scalar::Float(value.abs())),
        _ => Err(ValueError("abs(): only an int and a float are built")),
    }
}

/// PHP's `floor`.
#[must_use]
pub fn floor(value: f64) -> f64 {
    value.floor()
}

/// PHP's `is_finite`.
#[must_use]
pub fn is_finite(value: f64) -> bool {
    value.is_finite()
}

/// PHP's `max` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
pub fn max(values: &[i64]) -> Result<i64, ValueError> {
    values.iter().copied().max().ok_or(ValueError("max(): Argument #1 ($value) must contain at least one element"))
}

/// PHP's `min` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
pub fn min(values: &[i64]) -> Result<i64, ValueError> {
    values.iter().copied().min().ok_or(ValueError("min(): Argument #1 ($value) must contain at least one element"))
}
