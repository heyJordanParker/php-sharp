//! ext/standard/string.c and crc32.c.

use memchr::memmem;

use crate::ValueError;
use crate::Warn;

/// PHP's `strlen`.
#[must_use]
pub fn strlen(text: &[u8]) -> i64 {
    text.len() as i64
}

/// PHP's `substr`: a negative `from` or `length` counts from the end, and a range outside the text is cut to it.
#[must_use]
pub fn substr(text: &[u8], from: i64, length: Option<i64>) -> &[u8] {
    let size = text.len() as u64;
    let start = if from < 0 {
        size.saturating_sub(from.unsigned_abs())
    } else if from.unsigned_abs() > size {
        return &[];
    } else {
        from.unsigned_abs()
    };
    let rest = size - start;
    let taken = match length {
        Some(length) if length < 0 => rest.saturating_sub(length.unsigned_abs()),
        Some(length) => length.unsigned_abs().min(rest),
        None => rest,
    };

    &text[start as usize..(start + taken) as usize]
}

/// PHP's `strpos`: where `needle` first starts in `text`, at `offset` or after it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the text.
pub fn strpos(text: &[u8], needle: &[u8], offset: i64) -> Result<Option<i64>, ValueError> {
    let size = text.len() as i64;
    let from = if offset < 0 { offset.saturating_add(size) } else { offset };
    if from < 0 || from > size {
        return Err(ValueError("strpos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    }

    Ok(memmem::find(&text[from as usize..], needle).map(|at| from + at as i64))
}

/// PHP's `str_contains`.
#[must_use]
pub fn str_contains(text: &[u8], needle: &[u8]) -> bool {
    memmem::find(text, needle).is_some()
}

/// PHP's `str_starts_with`.
#[must_use]
pub fn str_starts_with(text: &[u8], prefix: &[u8]) -> bool {
    text.starts_with(prefix)
}

/// PHP's `rtrim`: `text` without the bytes of `characters` at its end, or without whitespace and NUL when `characters`
/// is `None`. `characters` reads `a..z` as a range.
#[must_use]
pub fn rtrim<'text>(text: &'text [u8], characters: Option<&[u8]>, warn: &mut Warn<'_>) -> &'text [u8] {
    let mask = match characters {
        Some(characters) => mask(characters, warn),
        None => mask(b" \n\r\t\x0B\0", warn),
    };
    let end = text.iter().rposition(|&byte| !mask[byte as usize]).map_or(0, |last| last + 1);

    &text[..end]
}

/// The bytes a `trim` takes away, as php_charmask reads them.
fn mask(characters: &[u8], warn: &mut Warn<'_>) -> [bool; 256] {
    let mut mask = [false; 256];
    let mut at = 0;
    while at < characters.len() {
        let rest = &characters[at..];
        match *rest {
            [first, b'.', b'.', last, ..] if last >= first => {
                mask[first as usize..=last as usize].fill(true);
                at += 4;
                continue;
            }
            [b'.', b'.', ..] => warn(match () {
                () if at == 0 => "Invalid '..'-range, no character to the left of '..'",
                () if rest.len() <= 2 => "Invalid '..'-range, no character to the right of '..'",
                () if characters[at - 1] > rest[2] => "Invalid '..'-range, '..'-range needs to be incrementing",
                () => "Invalid '..'-range",
            }),
            _ => mask[rest[0] as usize] = true,
        }
        at += 1;
    }

    mask
}

/// PHP's `crc32`.
#[must_use]
pub fn crc32(text: &[u8]) -> i64 {
    i64::from(crc32fast::hash(text))
}
