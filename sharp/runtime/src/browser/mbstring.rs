//! ext/mbstring of the browser's texts, which are UTF-8 alone. The page's engine changes the case of letters, so a
//! download holds no table of them.

use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::value::Chars;
use crate::value::Text;

/// As natively.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError(pub String);

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Writes the text with its letters in upper case, or in lower case, to `out`, which has room for three times its
    /// bytes, and gives how many it wrote.
    safe fn change_case(upper: bool, text: *const u8, length: usize, out: *mut u8) -> usize;
}

const UPPER: i64 = 0;
const TITLE: i64 = 2;

fn read<T>(text: &T) -> std::borrow::Cow<'_, str>
where
    T: Chars + ?Sized,
{
    String::from_utf8_lossy(text.chars_bytes())
}

fn cased(upper: bool, text: &[u8]) -> Vec<u8> {
    if text.is_ascii() {
        return if upper { text.to_ascii_uppercase() } else { text.to_ascii_lowercase() };
    }
    let mut out = vec![0; text.len() * 3];
    let written = change_case(upper, text.as_ptr(), text.len(), out.as_mut_ptr());
    out.truncate(written);

    out
}

/// # Errors
///
/// None.
pub fn mb_strlen<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<i64, ValueError>
where
    T: Chars + ?Sized,
{
    let bytes = text.chars_bytes();
    let heads = bytes.iter().filter(|&&byte| byte & 0xC0 != 0x80).count();

    Ok(heads as i64)
}

/// The byte the character `at` starts at, or the end of the text.
fn byte_at(text: &str, at: usize) -> usize {
    text.char_indices().nth(at).map_or(text.len(), |(byte, _)| byte)
}

/// # Errors
///
/// None.
pub fn mb_substr<T>(
    text: &T,
    start: i64,
    count: Option<i64>,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = read(text);
    let all = if start < 0 || count.is_some_and(|count| count < 0) { text.chars().count() as i64 } else { 0 };
    let from = if start < 0 { (all + start).max(0) } else { start };
    let count = match count {
        Some(count) if count < 0 => (all - from + count).max(0),
        Some(count) => count,
        None => i64::MAX,
    };
    let rest = &text[byte_at(&text, usize::try_from(from).unwrap_or(usize::MAX))..];

    Ok(rest[..byte_at(rest, usize::try_from(count).unwrap_or(usize::MAX))].as_bytes().to_vec())
}

fn refused(function: &str) -> ValueError {
    ValueError([function, "(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"].concat())
}

/// # Errors
///
/// Returns PHP's `ValueError` for an offset past the text.
pub fn mb_strpos<T>(
    text: &T,
    needle: &[u8],
    offset: i64,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    let (text, needle) = (read(text), read(needle));
    let all = text.chars().count() as i64;
    let from = if offset < 0 { all + offset } else { offset };
    if from < 0 || from > all {
        return Err(refused("mb_strpos"));
    }
    let start = byte_at(&text, usize::try_from(from).unwrap_or(usize::MAX));

    Ok(text[start..].find(&*needle).map(|at| from + text[start..start + at].chars().count() as i64))
}

/// # Errors
///
/// Returns PHP's `ValueError` for an offset past the text.
pub fn mb_strrpos<T>(
    text: &T,
    needle: &[u8],
    offset: i64,
    _: Option<&[u8]>,
    _: &mut Warn<'_>,
) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    let (text, needle) = (read(text), read(needle));
    let all = text.chars().count() as i64;
    if offset > all || -offset > all {
        return Err(refused("mb_strrpos"));
    }
    let size = needle.chars().count() as i64;
    let least = offset.max(0);
    let most = if offset < 0 { (all + offset).min(all - size) } else { all - size };
    let found = text.match_indices(&*needle).map(|(byte, _)| text[..byte].chars().count() as i64);

    Ok(found.filter(|at| (least..=most).contains(at)).last())
}

/// # Errors
///
/// None.
pub fn mb_strtoupper<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(true, text.chars_bytes()))
}

/// # Errors
///
/// None.
pub fn mb_strtolower<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(false, text.chars_bytes()))
}

fn first_cased(upper: bool, text: &[u8]) -> Vec<u8> {
    let text = String::from_utf8_lossy(text);
    let first = byte_at(&text, 1);
    let mut all = cased(upper, text[..first].as_bytes());
    all.extend_from_slice(text[first..].as_bytes());

    all
}

/// # Errors
///
/// None.
pub fn mb_ucfirst<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(true, text.chars_bytes()))
}

/// # Errors
///
/// None.
pub fn mb_lcfirst<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(false, text.chars_bytes()))
}

/// # Errors
///
/// None.
pub fn mb_convert_case<T>(text: &T, mode: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = text.chars_bytes();
    if mode != TITLE {
        return Ok(cased(mode == UPPER, text));
    }
    let text = String::from_utf8_lossy(text);
    let words = text.split_inclusive(|letter: char| !letter.is_alphanumeric() && letter != '\'');

    Ok(words.flat_map(|word| first_cased(true, &cased(false, word.as_bytes()))).collect())
}

/// What PHP's `mb_trim` takes off where it is given no characters.
fn is_blank(letter: char) -> bool {
    letter.is_whitespace() || matches!(letter, '\0' | '\u{180E}')
}

fn trimmed<T>(text: &T, characters: Option<&[u8]>, start: bool, end: bool) -> Vec<u8>
where
    T: Chars + ?Sized,
{
    let text = read(text);
    let taken = characters.map(String::from_utf8_lossy);
    let takes = |letter: char| taken.as_ref().map_or_else(|| is_blank(letter), |taken| taken.contains(letter));
    let mut kept = &*text;
    if start {
        kept = kept.trim_start_matches(takes);
    }
    if end {
        kept = kept.trim_end_matches(takes);
    }

    kept.as_bytes().to_vec()
}

macro_rules! trims {
    ($($name:ident $start:literal $end:literal,)*) => { $(
        /// # Errors
        ///
        /// None.
        pub fn $name<T>(
            text: &T,
            characters: Option<&[u8]>,
            _: Option<&[u8]>,
            _: &mut Warn<'_>,
        ) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
            Ok(trimmed(text, characters, $start, $end))
        }
    )* };
}

trims! {
    mb_trim true true,
    mb_ltrim true false,
    mb_rtrim false true,
}

/// # Errors
///
/// None.
pub fn mb_str_pad<T>(
    text: &T,
    width: i64,
    pad: &[u8],
    side: i64,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let missing = usize::try_from(width - mb_strlen(text, encoding, warn)?).unwrap_or_default();
    let (pad, text) = (read(pad), text.chars_bytes());
    let left = match side {
        0 => missing,
        1 => 0,
        _ => missing / 2,
    };
    let filled = |count: usize| pad.chars().cycle().take(count).collect::<String>().into_bytes();

    Ok([filled(left), text.to_vec(), filled(missing - left)].concat())
}

/// # Errors
///
/// None.
pub fn mb_str_split(text: &[u8], length: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Array, ValueError> {
    let text = String::from_utf8_lossy(text);
    let letters: Vec<char> = text.chars().collect();
    let size = usize::try_from(length).unwrap_or(1).max(1);
    let parts = letters.chunks(size).map(|part| Mixed::String(Text::new(part.iter().collect::<String>().into_bytes())));

    Ok(Array::of_plain(parts.collect()))
}

/// # Errors
///
/// None.
pub fn mb_ord<T>(text: &T, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(read(text).chars().next().map(|letter| i64::from(u32::from(letter))))
}

/// # Errors
///
/// None.
pub fn mb_chr(code: i64, _: Option<&[u8]>, _: &mut Warn<'_>) -> Result<Option<Vec<u8>>, ValueError> {
    let letter = u32::try_from(code).ok().and_then(char::from_u32);

    Ok(letter.map(|letter| letter.to_string().into_bytes()))
}
