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

/// PHP's `trim`: `text` without the bytes of `characters` at its two ends, as [`rtrim`] reads them.
#[must_use]
pub fn trim<'text>(text: &'text [u8], characters: Option<&[u8]>, warn: &mut Warn<'_>) -> &'text [u8] {
    let mask = mask(characters.unwrap_or(b" \n\r\t\x0B\0"), warn);
    let start = text.iter().position(|&byte| !mask[byte as usize]).unwrap_or(text.len());
    let end = text.iter().rposition(|&byte| !mask[byte as usize]).map_or(start, |last| last + 1);

    &text[start..end]
}

/// PHP's `str_ends_with`.
#[must_use]
pub fn str_ends_with(text: &[u8], suffix: &[u8]) -> bool {
    text.ends_with(suffix)
}

/// PHP's `ord`: the first byte, or 0 for an empty text.
#[must_use]
pub fn ord(text: &[u8]) -> i64 {
    i64::from(text.first().copied().unwrap_or(0))
}

/// PHP's `bin2hex`.
#[must_use]
pub fn bin2hex(data: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";

    data.iter().flat_map(|&byte| [DIGITS[usize::from(byte >> 4)], DIGITS[usize::from(byte & 15)]]).collect()
}

/// PHP's `implode` of strings.
#[must_use]
pub fn implode(separator: &[u8], pieces: &[&[u8]]) -> Vec<u8> {
    pieces.join(separator)
}

/// PHP's `explode`: `text` cut at each `separator`. A positive `limit` is the most pieces there are, the last holding
/// the rest, and a negative one leaves out that many pieces at the end.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty separator.
pub fn explode<'text>(separator: &[u8], text: &'text [u8], limit: i64) -> Result<Vec<&'text [u8]>, ValueError> {
    if separator.is_empty() {
        return Err(ValueError("explode(): Argument #1 ($separator) must not be empty"));
    }
    if text.is_empty() {
        return Ok(if limit >= 0 { vec![text] } else { Vec::new() });
    }
    let most = match limit {
        0 => 1,
        limit if limit > 0 => usize::try_from(limit).unwrap_or(usize::MAX),
        _ => usize::MAX,
    };
    let mut pieces = Vec::new();
    let mut start = 0;
    for at in memmem::find_iter(text, separator).take(most - 1) {
        pieces.push(&text[start..at]);
        start = at + separator.len();
    }
    pieces.push(&text[start..]);
    if limit < 0 {
        let dropped = usize::try_from(limit.unsigned_abs()).unwrap_or(usize::MAX);
        pieces.truncate(pieces.len().saturating_sub(dropped));
    }

    Ok(pieces)
}

/// PHP's `chr`: the byte of `value`, which wraps around outside 0 to 255, with a warning.
#[must_use]
pub fn chr(value: i64, warn: &mut Warn<'_>) -> u8 {
    if !(0..=255).contains(&value) {
        warn(
            "chr(): Providing a value not in-between 0 and 255 is deprecated, this is because a byte value must be in \
             the [0, 255] interval. The value used will be constrained using % 256",
        );
    }

    (value & 0xFF) as u8
}

/// PHP's `strtolower`, which lowers ASCII letters.
#[must_use]
pub fn strtolower(text: &[u8]) -> Vec<u8> {
    text.to_ascii_lowercase()
}

/// PHP's `strpbrk`: `text` from the first byte that is one of `characters`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for no characters.
pub fn strpbrk<'text>(text: &'text [u8], characters: &[u8]) -> Result<Option<&'text [u8]>, ValueError> {
    if characters.is_empty() {
        return Err(ValueError("strpbrk(): Argument #2 ($characters) must be a non-empty string"));
    }

    Ok(text.iter().position(|byte| characters.contains(byte)).map(|at| &text[at..]))
}

/// PHP's `strrpos` with no offset: where `needle` last starts in `text`.
#[must_use]
pub fn strrpos(text: &[u8], needle: &[u8]) -> Option<i64> {
    memmem::rfind(text, needle).map(|at| at as i64)
}

/// PHP's `str_replace`: each text of `search` in turn gives way to its text in `replace`, or to nothing where
/// `replace` is shorter.
#[must_use]
pub fn str_replace(search: &[&[u8]], replace: &[&[u8]], subject: &[u8]) -> Vec<u8> {
    let mut text = subject.to_vec();
    for (at, needle) in search.iter().enumerate().filter(|(_, needle)| !needle.is_empty()) {
        let replacement = replace.get(at).copied().unwrap_or_default();
        let mut replaced = Vec::with_capacity(text.len());
        let mut start = 0;
        for found in memmem::find_iter(&text, needle) {
            replaced.extend_from_slice(&text[start..found]);
            replaced.extend_from_slice(replacement);
            start = found + needle.len();
        }
        replaced.extend_from_slice(&text[start..]);
        text = replaced;
    }

    text
}

/// PHP's `strtr` of bytes: each byte of `from` gives way to the byte at its place in `to`, as far as both reach.
#[must_use]
pub fn strtr(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut table: [u8; 256] = std::array::from_fn(|byte| byte as u8);
    for (&from, &to) in from.iter().zip(to) {
        table[usize::from(from)] = to;
    }

    text.iter().map(|&byte| table[usize::from(byte)]).collect()
}

/// PHP's `addcslashes`: a backslash before each byte of `characters`, which [`rtrim`] reads the same way. A byte that
/// does not print is written as C writes it.
#[must_use]
pub fn addcslashes(text: &[u8], characters: &[u8], warn: &mut Warn<'_>) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let mask = mask(characters, warn);
    let mut escaped = Vec::with_capacity(text.len());
    for &byte in text {
        if !mask[usize::from(byte)] {
            escaped.push(byte);
            continue;
        }
        escaped.push(b'\\');
        match byte {
            b'\n' => escaped.push(b'n'),
            b'\t' => escaped.push(b't'),
            b'\r' => escaped.push(b'r'),
            0x07 => escaped.push(b'a'),
            0x0B => escaped.push(b'v'),
            0x08 => escaped.push(b'b'),
            0x0C => escaped.push(b'f'),
            32..=126 => escaped.push(byte),
            _ => escaped.extend([b'0' + (byte >> 6), b'0' + ((byte >> 3) & 7), b'0' + (byte & 7)]),
        }
    }

    escaped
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
