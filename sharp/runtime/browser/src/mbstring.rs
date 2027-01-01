//! PHP's `mb_` functions of UTF-8 text, the one encoding of a page. Each answers as the server's for valid text.

use std::borrow::Cow;

use memchr::memmem;

use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::value::Chars;

pub use crate::outside::encodings::mb_convert_encoding;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError(pub &'static str);

const UPPER: i64 = 0;
const TITLE: i64 = 2;

fn text<T>(chars: &T) -> Cow<'_, str>
where
    T: Chars + ?Sized,
{
    chars.utf8().map_or_else(|| String::from_utf8_lossy(chars.chars_bytes()), Cow::Borrowed)
}

/// The byte the character `place` starts at, or the end of the text.
fn byte_of(text: &str, place: usize) -> usize {
    text.char_indices().nth(place).map_or(text.len(), |(at, _)| at)
}

pub fn mb_strlen<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<i64, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(text(chars).chars().count() as i64)
}

pub fn mb_substr<T>(
    chars: &T,
    start: i64,
    count: Option<i64>,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = text(chars);
    let total = if start < 0 || count.is_some_and(|count| count < 0) { text.chars().count() as i64 } else { i64::MAX };
    let from = if start < 0 { total.saturating_add(start).max(0) } else { start };
    let to = match count {
        None => i64::MAX,
        Some(count) if count < 0 => total.saturating_add(count),
        Some(count) => from.saturating_add(count),
    };
    let place = |at: i64| usize::try_from(at.max(0)).unwrap_or(usize::MAX);
    let cut = &text[byte_of(&text, place(from))..];

    Ok(cut[..byte_of(cut, place(to.saturating_sub(from)))].as_bytes().to_vec())
}

/// Where a search of the characters from `offset` on starts and ends, in bytes.
fn searched(text: &str, offset: i64) -> Result<usize, ValueError> {
    let outside = ValueError("the offset must be contained in the text");
    let count = text.chars().count() as i64;
    let from = if offset < 0 { count + offset } else { offset };
    if !(0..=count).contains(&from) {
        return Err(outside);
    }

    Ok(byte_of(text, from as usize))
}

pub fn mb_strpos<T>(
    haystack: &T,
    needle: &[u8],
    offset: i64,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = text(haystack);
    let from = searched(&text, offset)?;
    let found = memmem::find(&text.as_bytes()[from..], needle);

    Ok(found.map(|at| text[..from + at].chars().count() as i64))
}

pub fn mb_strrpos<T>(
    haystack: &T,
    needle: &[u8],
    offset: i64,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = text(haystack);
    let at = searched(&text, offset)?;
    let bytes = text.as_bytes();
    let found = if offset >= 0 {
        memmem::rfind(&bytes[at..], needle).map(|found| at + found)
    } else {
        memmem::rfind(&bytes[..(at + needle.len()).min(bytes.len())], needle)
    };

    Ok(found.map(|at| text[..at].chars().count() as i64))
}

fn cased(text: &str, mode: i64) -> Vec<u8> {
    match mode {
        UPPER | 4 if text.is_ascii() => text.as_bytes().to_ascii_uppercase(),
        UPPER | 4 => text.to_uppercase().into_bytes(),
        TITLE | 6 => {
            let mut written = String::with_capacity(text.len());
            let mut inside = false;
            for letter in text.chars() {
                if inside {
                    written.extend(letter.to_lowercase());
                } else {
                    written.extend(letter.to_uppercase());
                }
                inside = letter.is_alphabetic() || inside && matches!(letter, '\'' | '\u{2019}');
            }
            written.into_bytes()
        }
        _ if text.is_ascii() => text.as_bytes().to_ascii_lowercase(),
        _ => text.to_lowercase().into_bytes(),
    }
}

pub fn mb_convert_case<T>(chars: &T, mode: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(&text(chars), mode))
}

pub fn mb_strtoupper<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(&text(chars), UPPER))
}

pub fn mb_strtolower<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(&text(chars), 1))
}

fn first_cased(text: &str, upper: bool) -> Vec<u8> {
    let mut letters = text.chars();
    let mut written = String::with_capacity(text.len());
    if let Some(first) = letters.next() {
        if upper {
            written.extend(first.to_uppercase());
        } else {
            written.extend(first.to_lowercase());
        }
    }
    written.push_str(letters.as_str());

    written.into_bytes()
}

pub fn mb_ucfirst<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(&text(chars), true))
}

pub fn mb_lcfirst<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(&text(chars), false))
}

fn is_space(letter: char) -> bool {
    matches!(
        letter,
        '\0' | '\t'..='\r' | ' ' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{180E}' | '\u{2000}'..='\u{200A}'
            | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}'
    )
}

fn trim(text: &str, characters: Option<&[u8]>, start: bool, end: bool) -> Vec<u8> {
    let wanted = characters.map(String::from_utf8_lossy);
    let cut = |letter: char| wanted.as_ref().map_or_else(|| is_space(letter), |wanted| wanted.contains(letter));
    let text = if start { text.trim_start_matches(cut) } else { text };
    let text = if end { text.trim_end_matches(cut) } else { text };

    text.as_bytes().to_vec()
}

macro_rules! trims {
    ($($name:ident $start:literal $end:literal;)*) => { $(
        pub fn $name<T>(
            chars: &T,
            characters: Option<&[u8]>,
            _: Option<&[u8]>,
            _: &mut Warn<'_>,
        ) -> Result<Vec<u8>, ValueError>
        where
            T: Chars + ?Sized,
        {
            Ok(trim(&text(chars), characters, $start, $end))
        }
    )* };
}

trims! {
    mb_trim true true;
    mb_ltrim true false;
    mb_rtrim false true;
}

pub fn mb_str_pad<T>(
    chars: &T,
    width: i64,
    pad: &[u8],
    side: i64,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = text(chars);
    let missing = width - text.chars().count() as i64;
    if missing <= 0 {
        return Ok(text.as_bytes().to_vec());
    }
    if pad.is_empty() {
        return Err(ValueError("the padding must not be empty"));
    }
    let missing = missing as usize;
    let (left, right) = match side {
        0 => (missing, 0),
        1 => (0, missing),
        _ => (missing / 2, missing - missing / 2),
    };
    let pad = String::from_utf8_lossy(pad);
    let mut written: String = pad.chars().cycle().take(left).collect();
    written.push_str(&text);
    written.extend(pad.chars().cycle().take(right));

    Ok(written.into_bytes())
}

pub fn mb_str_split(text: &[u8], length: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Array, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|length| *length > 0) else {
        return Err(ValueError("the length must be greater than 0"));
    };
    let text = String::from_utf8_lossy(text);
    let mut parts = Array::new();
    let mut rest = &*text;
    while !rest.is_empty() {
        let (part, after) = rest.split_at(byte_of(rest, length));
        parts.push(Mixed::text(part.as_bytes()));
        rest = after;
    }

    Ok(parts)
}

pub fn mb_ord<T>(chars: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(text(chars).chars().next().map(|letter| i64::from(u32::from(letter))))
}

pub fn mb_chr(code: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Option<Vec<u8>>, ValueError> {
    Ok(u32::try_from(code).ok().and_then(char::from_u32).map(|letter| letter.to_string().into_bytes()))
}
