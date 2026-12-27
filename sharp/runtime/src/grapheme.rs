//! ext/intl's grapheme functions, on the linked ICU.

use std::ffi::CString;
use std::ffi::c_void;

use memchr::memmem;

use crate::icu::Icu;
use crate::icu::Opened;
use crate::icu::Status;
use crate::icu::ZERO_ERROR;

/// `UBRK_CHARACTER`, `UCOL_STRENGTH`, `UCOL_SECONDARY` and `USEARCH_DONE`.
const CHARACTER: i32 = 0;
const STRENGTH: i32 = 5;
const SECONDARY: i32 = 1;
const DONE: i32 = -1;

/// Why a function gives no answer.
#[derive(Debug)]
pub enum Failed {
    /// ICU refused, with what PHP says of it.
    Icu(Status, &'static str),
    /// The offset stands outside the haystack.
    Outside,
}

/// Whether the first `length` bytes are ASCII with no `\r\n`, which is one grapheme of two bytes.
#[must_use]
pub fn ascii(text: &[u8], length: usize) -> bool {
    (0..length.min(text.len()))
        .all(|at| text[at].is_ascii() && !(text[at] == b'\r' && text.get(at + 1) == Some(&b'\n')))
}

/// Where each grapheme of UTF-16 units ends.
fn ends(icu: &Icu, units: &[u16]) -> Result<Vec<usize>, Status> {
    let breaks = breaks_of(icu, units)?;

    Ok(walked(icu, &breaks))
}

fn breaks_of(icu: &Icu, units: &[u16]) -> Result<Opened, Status> {
    let length = i32::try_from(units.len()).unwrap_or(i32::MAX);
    let mut status = ZERO_ERROR;
    // SAFETY: the units hold their length, and outlive the iterator each caller opens them in.
    let pointer = unsafe { (icu.open_breaks)(CHARACTER, std::ptr::null(), units.as_ptr(), length, &raw mut status) };

    Opened::new(pointer, status, icu.close_breaks)
}

fn walked(icu: &Icu, breaks: &Opened) -> Vec<usize> {
    let mut found = Vec::new();
    loop {
        // SAFETY: the iterator is open over a text that lasts.
        let end = unsafe { (icu.next_break)(breaks.pointer) };
        let Ok(end) = usize::try_from(end) else {
            return found;
        };
        found.push(end);
    }
}

/// Where each grapheme of the bytes ends, a byte that is no UTF-8 read as U+FFFD.
fn ends_of_bytes(icu: &Icu, text: &[u8]) -> Result<Vec<usize>, Status> {
    let mut status = ZERO_ERROR;
    let length = i64::try_from(text.len()).unwrap_or(i64::MAX);
    // SAFETY: the text holds its length and outlives the object, which ICU makes.
    let utext = unsafe { (icu.open_utext)(std::ptr::null_mut(), text.as_ptr(), length, &raw mut status) };
    if status > ZERO_ERROR {
        return Err(status);
    }
    let breaks = breaks_of(icu, &[])?;
    // SAFETY: both are open.
    unsafe { (icu.set_utext)(breaks.pointer, utext, &raw mut status) };
    let found = walked(icu, &breaks);
    drop(breaks);
    // SAFETY: nothing reads the text's object after.
    unsafe { (icu.close_utext)(utext) };

    Ok(found)
}

fn converted(icu: &Icu, text: &[u8], message: &'static str) -> Result<Vec<u16>, Failed> {
    icu.utf16(text).map_err(|status| Failed::Icu(status, message))
}

fn back(icu: &Icu, units: &[u16]) -> Result<Vec<u8>, Failed> {
    icu.utf8(units).map_err(|status| Failed::Icu(status, "Error converting output string to UTF-8"))
}

/// PHP's `grapheme_strlen`.
///
/// # Errors
///
/// Fails for a text that is not UTF-8.
pub fn strlen(icu: &Icu, text: &[u8]) -> Result<usize, Failed> {
    if ascii(text, text.len()) {
        return Ok(text.len());
    }
    let units = converted(icu, text, "Error converting input string to UTF-16")?;

    ends(icu, &units).map(|ends| ends.len()).map_err(|status| Failed::Icu(status, "Failed to get iterator"))
}

/// Which way and how a search goes.
#[derive(Debug, Clone, Copy)]
pub struct Search<'locale> {
    pub ignore_case: bool,
    pub last: bool,
    pub locale: &'locale [u8],
}

/// Where the offset of graphemes is in the units.
fn offset_in(ends: &[usize], offset: i64) -> Option<usize> {
    let at =
        if offset < 0 { usize::try_from(ends.len() as i64 + offset).ok()? } else { usize::try_from(offset).ok()? };

    if at == 0 { Some(0) } else { ends.get(at - 1).copied() }
}

/// grapheme_strpos_utf16: the graphemes before the match, and the code points before it.
fn found(
    icu: &Icu,
    haystack: &[u8],
    needle: &[u8],
    offset: i64,
    how: Search<'_>,
) -> Result<Option<(usize, usize)>, Failed> {
    if haystack.is_empty() && !needle.is_empty() {
        return Ok(None);
    }
    let text = converted(icu, haystack, "Error converting input string to UTF-16")?;
    let pattern = converted(icu, needle, "Error converting needle string to UTF-16")?;
    let failed = |message| move |status| Failed::Icu(status, message);
    let ends = ends(icu, &text).map_err(failed("Failed to get iterator"))?;
    let before = |at: usize| ends.partition_point(|&end| end <= at);
    if pattern.is_empty() {
        let at = offset_in(&ends, offset).ok_or(Failed::Outside)?;

        return Ok(Some((if how.last && offset >= 0 { ends.len() } else { before(at) }, 0)));
    }
    let breaks = breaks_of(icu, &text).map_err(failed("Failed to set up iterator"))?;
    let locale = CString::new(how.locale).unwrap_or_default();
    let creating = "Error creating search object";
    let mut status = ZERO_ERROR;
    let length = |units: &[u16]| i32::try_from(units.len()).unwrap_or(i32::MAX);
    // SAFETY: the pattern, the text and the iterator outlive the search, and the locale ends in a NUL.
    let search = unsafe {
        (icu.open_search)(
            pattern.as_ptr(),
            length(&pattern),
            text.as_ptr(),
            length(&text),
            locale.as_ptr(),
            breaks.pointer,
            &raw mut status,
        )
    };
    let search = Opened::new(search, status, icu.close_search).map_err(failed(creating))?;
    if how.ignore_case {
        // SAFETY: the search is open.
        let collator = unsafe { (icu.search_collator)(search.pointer) };
        // SAFETY: the collator is the search's.
        unsafe { (icu.set_attribute)(collator, STRENGTH, SECONDARY, &raw mut status) };
        if status > ZERO_ERROR {
            return Err(Failed::Icu(status, "Error setting collation strength"));
        }
        // SAFETY: the search is open.
        unsafe { (icu.reset_search)(search.pointer) };
    }
    let start = if offset == 0 { 0 } else { offset_in(&ends, offset).ok_or(Failed::Outside)? };
    if offset != 0 {
        set_offset(icu, search.pointer, if how.last { 0 } else { start })?;
    }
    let at = if !how.last {
        // SAFETY: the search is open.
        unsafe { (icu.search_next)(search.pointer, &raw mut status) }
    } else if offset >= 0 {
        // SAFETY: the search is open.
        let at = unsafe { (icu.search_last)(search.pointer, &raw mut status) };
        if usize::try_from(at).is_ok_and(|at| at >= start) { at } else { DONE }
    } else {
        // ICU's search backwards is broken, so PHP searches forwards.
        let mut kept = DONE;
        loop {
            // SAFETY: the search is open.
            let at = unsafe { (icu.search_next)(search.pointer, &raw mut status) };
            let Some(place) = usize::try_from(at).ok().filter(|&place| place <= start) else {
                break kept;
            };
            kept = at;
            let Some(&next) = ends.get(before(place)) else {
                break at;
            };
            set_offset(icu, search.pointer, next)?;
        }
    };
    if status > ZERO_ERROR {
        return Err(Failed::Icu(status, "Error looking up string"));
    }
    let Ok(at) = usize::try_from(at) else {
        return Ok(None);
    };
    if at != 0 && ends.binary_search(&at).is_err() {
        return Ok(None);
    }
    let low = |unit: &&u16| !(0xDC00..=0xDFFF).contains(*unit);

    Ok(Some((before(at), text.iter().take(at).filter(low).count())))
}

fn set_offset(icu: &Icu, search: *mut c_void, offset: usize) -> Result<(), Failed> {
    let mut status = ZERO_ERROR;
    // SAFETY: the search is open.
    unsafe { (icu.set_offset)(search, i32::try_from(offset).unwrap_or(i32::MAX), &raw mut status) };
    if status > ZERO_ERROR {
        return Err(Failed::Icu(status, "Invalid search offset"));
    }

    Ok(())
}

/// OUTSIDE_STRING, which counts the bytes of the haystack.
fn outside(offset: i64, length: usize) -> bool {
    offset <= i64::from(i32::MIN) || offset > i64::from(i32::MAX) || offset.unsigned_abs() > length as u64
}

/// PHP's `grapheme_strpos`, `grapheme_stripos`, `grapheme_strrpos` and `grapheme_strripos`: the graphemes before the
/// match, or none.
///
/// # Errors
///
/// Fails for an offset outside the haystack, and where ICU refuses a text.
pub fn position(
    icu: &Icu,
    haystack: &[u8],
    needle: &[u8],
    offset: i64,
    how: Search<'_>,
) -> Result<Option<usize>, Failed> {
    if outside(offset, haystack.len()) {
        return Err(Failed::Outside);
    }
    // A backward or caseless search of ASCII is of its bytes, and so is one from the start or after it.
    if ascii(haystack, haystack.len()) && (how.last || how.ignore_case || offset >= 0) {
        let lowered = |text: &[u8]| if how.ignore_case { text.to_ascii_lowercase() } else { text.to_vec() };
        let (text, pattern) = (lowered(haystack), lowered(needle));
        let at = if how.last {
            last_in(&text, &pattern, offset)
        } else {
            let from = if offset < 0 { haystack.len() as i64 + offset } else { offset };
            let from = usize::try_from(from).unwrap_or_default().min(text.len());
            memmem::find(&text[from..], &pattern).map(|at| from + at)
        };
        if at.is_some() || ascii(needle, needle.len()) {
            return Ok(at);
        }
    }

    Ok(found(icu, haystack, needle, offset, how)?.map(|(graphemes, _)| graphemes))
}

/// grapheme_strrpos_ascii: the last place the needle starts at, at or after the offset, or as far before the end as a
/// negative one says.
fn last_in(haystack: &[u8], needle: &[u8], offset: i64) -> Option<usize> {
    let (length, size) = (haystack.len() as i64, needle.len() as i64);
    let first = offset.max(0);
    let end = if offset >= 0 || size > -offset { length - size } else { length + offset };

    (first..=end)
        .rev()
        .filter_map(|at| usize::try_from(at).ok())
        .find(|&at| haystack.get(at..at + needle.len()) == Some(needle))
}

/// PHP's `grapheme_substr`, or none where PHP returns false for an input too long.
///
/// # Errors
///
/// Fails for a text that is not UTF-8.
pub fn substr(icu: &Icu, text: &[u8], start: i64, length: Option<i64>) -> Result<Option<Vec<u8>>, Failed> {
    let bytes = text.len() as i64;
    let length = length.unwrap_or(bytes);
    if ascii(text, text.len()) {
        if bytes > i64::from(i32::MAX) {
            return Ok(None);
        }
        let from = if start < 0 { (bytes + start).max(0) } else { start.min(bytes) };
        let taken = if length < 0 { (bytes - from + length).max(0) } else { length.min(bytes - from) };
        let from = usize::try_from(from).unwrap_or_default();

        return Ok(Some(text[from..from + usize::try_from(taken).unwrap_or_default()].to_vec()));
    }
    let units = converted(icu, text, "Error converting input string to UTF-16")?;
    let ends = ends(icu, &units).map_err(|status| Failed::Icu(status, "Failed to get iterator"))?;
    let count = ends.len() as i64;
    if start > count {
        return Ok(Some(Vec::new()));
    }
    let first = if start < 0 { (count + start).max(0) } else { start };
    let place = |grapheme: i64| {
        if grapheme == 0 { 0 } else { ends[usize::try_from(grapheme - 1).unwrap_or_default()] }
    };
    let from = place(first);
    if length >= bytes {
        return back(icu, &units[from..]).map(Some);
    }
    if length == 0 || length < -count {
        return Ok(Some(Vec::new()));
    }
    let past = if length < 0 { count + length } else { (first + length).min(count) };
    let to = place(past);
    if from > to {
        return Ok(Some(Vec::new()));
    }

    back(icu, &units[from..to]).map(Some)
}

/// PHP's `grapheme_strstr` and `grapheme_stristr`: the haystack from the match, or before it.
///
/// # Errors
///
/// Fails where ICU refuses a text.
pub fn strstr<'text>(
    icu: &Icu,
    haystack: &'text [u8],
    needle: &[u8],
    before: bool,
    how: Search<'_>,
) -> Result<Option<&'text [u8]>, Failed> {
    let at = if !how.ignore_case && ascii(haystack, haystack.len()) && ascii(needle, needle.len()) {
        memmem::find(haystack, needle)
    } else {
        found(icu, haystack, needle, 0, how)?.map(|(_, characters)| {
            let starts = haystack.iter().enumerate().filter(|&(_, &byte)| byte & 0xC0 != 0x80);

            starts.map(|(at, _)| at).nth(characters).unwrap_or(haystack.len())
        })
    };

    Ok(at.map(|at| if before { &haystack[..at] } else { &haystack[at..] }))
}

/// What `grapheme_extract` counts its size in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counted {
    Graphemes,
    Bytes,
    Characters,
}

/// PHP's `grapheme_extract` of a text that starts at a character: how many bytes of whole graphemes `size` allows.
///
/// # Errors
///
/// Fails where ICU can't open the text.
pub fn extract(icu: &Icu, text: &[u8], size: usize, counted: Counted) -> Result<usize, Failed> {
    // One byte past the size tells whether the last one starts a longer grapheme.
    if ascii(text, size.saturating_add(1)) {
        return Ok(size.min(text.len()));
    }
    let ends = ends_of_bytes(icu, text).map_err(|status| Failed::Icu(status, "Error opening UTF-8 text"))?;

    Ok(match counted {
        Counted::Graphemes => ends.iter().take(size).next_back().copied().unwrap_or_default(),
        Counted::Bytes => ends.iter().take_while(|&&end| end <= size).last().copied().unwrap_or_default(),
        Counted::Characters => {
            let (mut taken, mut characters) = (0, 0);
            for &end in &ends {
                characters += String::from_utf8_lossy(&text[taken..end]).chars().count();
                if characters > size {
                    break;
                }
                taken = end;
            }
            taken
        }
    })
}

/// PHP's `grapheme_str_split`: the text cut every `length` graphemes.
///
/// # Errors
///
/// Fails where ICU can't open the text.
pub fn str_split<'text>(icu: &Icu, text: &'text [u8], length: usize) -> Result<Vec<&'text [u8]>, Failed> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let ends = ends_of_bytes(icu, text).map_err(|status| Failed::Icu(status, "Error opening UTF-8 text"))?;
    let mut from = 0;

    Ok(ends
        .chunks(length)
        .map(|chunk| {
            let to = chunk.last().copied().unwrap_or(from);
            let piece = &text[from..to];
            from = to;

            piece
        })
        .collect())
}

/// PHP's `grapheme_levenshtein`: the least cost of turning the first text's graphemes into the second's, two of them
/// the same where the locale's collation says so.
///
/// # Errors
///
/// Fails for a text that is not UTF-8, and for a locale ICU refuses.
pub fn levenshtein(icu: &Icu, first: &[u8], second: &[u8], costs: [i64; 3], locale: &[u8]) -> Result<i64, Failed> {
    let [insertion, replacement, deletion] = costs;
    // With one cost the distance is the same both ways, and a shorter second text takes less memory.
    let swapped = first.len() < second.len() && insertion == replacement && replacement == deletion;
    let (first, second) = if swapped { (second, first) } else { (first, second) };
    let converting = "Error converting input string to UTF-16";
    let one = converted(icu, first, converting)?;
    let two = converted(icu, second, converting)?;
    let failed = |status| Failed::Icu(status, "Failed to get iterator");
    let (first_ends, second_ends) = (ends(icu, &one).map_err(failed)?, ends(icu, &two).map_err(failed)?);
    if first_ends.is_empty() {
        return Ok(second_ends.len() as i64 * insertion);
    }
    if second_ends.is_empty() {
        return Ok(first_ends.len() as i64 * deletion);
    }
    let locale = CString::new(locale).unwrap_or_default();
    let mut status = ZERO_ERROR;
    // SAFETY: the locale ends in a NUL.
    let collator = unsafe { (icu.open_collator)(locale.as_ptr(), &raw mut status) };
    let collator = Opened::new(collator, status, icu.close_collator)
        .map_err(|status| Failed::Icu(status, "Error on ucol_open"))?;
    let mut row: Vec<i64> = (0..=second_ends.len()).map(|at| at as i64 * insertion).collect();
    let mut next = row.clone();
    let mut from = 0;
    for &to in &first_ends {
        next[0] = row[0] + deletion;
        let mut start = 0;
        for (at, &end) in second_ends.iter().enumerate() {
            let (left, right) = (&one[from..to], &two[start..end]);
            let length = |units: &[u16]| i32::try_from(units.len()).unwrap_or(i32::MAX);
            // SAFETY: the collator is open, and each text holds its length.
            let compared =
                unsafe { (icu.collate)(collator.pointer, left.as_ptr(), length(left), right.as_ptr(), length(right)) };
            let kept = if compared == 0 { row[at] } else { row[at] + replacement };
            next[at + 1] = kept.min(row[at + 1] + deletion).min(next[at] + insertion);
            start = end;
        }
        std::mem::swap(&mut row, &mut next);
        from = to;
    }

    Ok(row[second_ends.len()])
}
