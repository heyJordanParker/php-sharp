use std::borrow::Cow;

use crate::common::LetterCase;
use crate::common::is_case_snake_like;
use crate::common::to_case_snake_like;

/// Converts input bytes to canonical ASCII `snake_case`.
///
/// This crate's snake variant keeps numeric runs attached to their adjacent
/// words when possible (`fooBar3` -> `foo_bar3`, `lower2upper` ->
/// `lower2upper`).
#[inline]
#[must_use]
pub fn to_snake_case<T>(input: &T) -> Cow<'_, [u8]>
where
    T: AsRef<[u8]> + ?Sized,
{
    to_case_snake_like(input.as_ref(), b'_', LetterCase::Lower, false)
}

/// Returns `true` when input is canonical ASCII `snake_case` for this crate's
/// numeric-friendly variant.
#[inline]
#[must_use]
pub fn is_snake_case<T>(input: T) -> bool
where
    T: AsRef<[u8]>,
{
    is_case_snake_like(input.as_ref(), b'_', LetterCase::Lower, false)
}
