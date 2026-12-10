use std::borrow::Cow;

use crate::common::LetterCase;
use crate::common::is_case_snake_like;
use crate::common::to_case_snake_like;

/// Converts input bytes to canonical ASCII `kebab-case`.
///
/// Non-alphanumeric bytes are treated as separators. The resulting output is
/// lowercase words delimited by `-`.
#[inline]
#[must_use]
pub fn to_kebab_case<T>(input: &T) -> Cow<'_, [u8]>
where
    T: AsRef<[u8]> + ?Sized,
{
    to_case_snake_like(input.as_ref(), b'-', LetterCase::Lower, true)
}

/// Returns `true` when input is canonical ASCII `kebab-case`.
#[inline]
#[must_use]
pub fn is_kebab_case<T>(input: T) -> bool
where
    T: AsRef<[u8]>,
{
    is_case_snake_like(input.as_ref(), b'-', LetterCase::Lower, true)
}
