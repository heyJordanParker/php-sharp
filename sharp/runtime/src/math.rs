//! ext/standard/math.c, and `max` and `min` of array.c.

use crate::Scalar;
use crate::ValueError;

/// PHP's `abs` of an int. The smallest int's is a float.
#[must_use]
#[inline]
pub fn abs_int(value: i64) -> Scalar<'static> {
    value.checked_abs().map_or(Scalar::Float(i64::MIN.unsigned_abs() as f64), Scalar::Int)
}

/// PHP's `abs` of a float.
#[must_use]
#[inline]
pub fn abs_float(value: f64) -> f64 {
    value.abs()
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

/// PHP's `is_infinite`.
#[must_use]
pub fn is_infinite(value: f64) -> bool {
    value.is_infinite()
}

/// PHP's `max` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
#[inline]
pub fn max(values: &[i64]) -> Result<i64, ValueError> {
    let empty = ValueError("max(): Argument #1 ($value) must contain at least one element");
    // A few values go one by one, which the groups of eight only delay.
    if values.len() < 16 {
        return values.iter().copied().max().ok_or(empty);
    }

    furthest(values, i64::max).ok_or(empty)
}

/// PHP's `min` of an array of ints.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array.
#[inline]
pub fn min(values: &[i64]) -> Result<i64, ValueError> {
    let empty = ValueError("min(): Argument #1 ($value) must contain at least one element");
    // A few values go one by one, which the groups of eight only delay.
    if values.len() < 16 {
        return values.iter().copied().min().ok_or(empty);
    }

    furthest(values, i64::min).ok_or(empty)
}

/// The one of `values` that `pick` keeps over every other. It keeps eight answers side by side, so no comparison waits
/// on the one before it.
#[inline(never)]
fn furthest(values: &[i64], pick: impl Fn(i64, i64) -> i64 + Copy) -> Option<i64> {
    let (rows, rest) = values.as_chunks::<8>();
    let (first, rows) = rows.split_first()?;
    let mut kept = *first;
    for row in rows {
        for (kept, &value) in kept.iter_mut().zip(row) {
            *kept = pick(*kept, value);
        }
    }

    kept.into_iter().chain(rest.iter().copied()).reduce(pick)
}
