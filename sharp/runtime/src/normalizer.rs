//! ext/intl's `normalizer_normalize`, over the `unicode-normalization` crate in place of ICU.
//!
//! Unicode never changes the normal form of a character once it is assigned, so the two answer alike for every text
//! ICU's Unicode knows.

use std::borrow::Cow;

use unicode_normalization::IsNormalized;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::is_nfc_quick;
use unicode_normalization::is_nfd_quick;
use unicode_normalization::is_nfkc_quick;
use unicode_normalization::is_nfkd_quick;

use crate::ValueError;

/// PHP's `Normalizer::FORM_D`.
pub const FORM_D: i64 = 4;
/// PHP's `Normalizer::FORM_KD`.
pub const FORM_KD: i64 = 8;
/// PHP's `Normalizer::FORM_C`.
pub const FORM_C: i64 = 16;
/// PHP's `Normalizer::FORM_KC`.
pub const FORM_KC: i64 = 32;

/// PHP's `normalizer_normalize`: `text` in the normalization form `form`, or `None` where it returns false, for text
/// that is not UTF-8.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a form that is none of the four above.
pub fn normalizer_normalize(text: &[u8], form: i64) -> Result<Option<Cow<'_, [u8]>>, ValueError> {
    if !matches!(form, FORM_D | FORM_KD | FORM_C | FORM_KC) {
        return Err(ValueError("normalizer_normalize(): Argument #2 ($form) must be a a valid normalization form"));
    }
    // ASCII is in every form.
    if text.is_ascii() {
        return Ok(Some(Cow::Borrowed(text)));
    }
    let Ok(text) = std::str::from_utf8(text) else {
        return Ok(None);
    };
    let held = match form {
        FORM_D => is_nfd_quick(text.chars()),
        FORM_KD => is_nfkd_quick(text.chars()),
        FORM_C => is_nfc_quick(text.chars()),
        _ => is_nfkc_quick(text.chars()),
    };
    if held == IsNormalized::Yes {
        return Ok(Some(Cow::Borrowed(text.as_bytes())));
    }
    let normalized: String = match form {
        FORM_D => text.nfd().collect(),
        FORM_KD => text.nfkd().collect(),
        FORM_C => text.nfc().collect(),
        _ => text.nfkc().collect(),
    };

    Ok(Some(Cow::Owned(normalized.into_bytes())))
}
