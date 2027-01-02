//! ext/standard/string.c and crc32.c.

use std::borrow::Cow;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::mem::MaybeUninit;
use std::ops::Range;

use memchr::memchr;
use memchr::memchr_iter;
use memchr::memchr2;
use memchr::memchr2_iter;
use memchr::memchr3;
use memchr::memmem;
use memchr::memrchr;
use memchr::memrchr_iter;

use crate::DEPRECATION;
use crate::ValueError;
use crate::Warn;
use crate::value::Text;

/// PHP's `strlen`.
#[must_use]
#[inline]
pub fn strlen(text: &[u8]) -> i64 {
    text.len() as i64
}

/// PHP's `substr`: a negative `from` or `length` counts from the end, and a range outside the text is cut to it.
#[must_use]
#[inline]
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

    Ok(find(&text[from as usize..], needle).map(|at| from + at as i64))
}

/// PHP's `str_contains`.
#[must_use]
#[inline]
pub fn str_contains(text: &[u8], needle: &[u8]) -> bool {
    if let [byte] = *needle
        && text.len() <= SHORT
    {
        return has_byte(text, byte);
    }

    find(text, needle).is_some()
}

/// Whether the byte stands in a short text, looked for 8 bytes at a time, of which the last overlap those before them.
#[inline]
#[expect(clippy::host_endian_bytes, reason = "it asks whether a byte is there, and not where")]
fn has_byte(text: &[u8], byte: u8) -> bool {
    const LOW: u64 = 0x0101_0101_0101_0101;
    let has = |word: u64| {
        let same = word ^ (LOW * u64::from(byte));

        same.wrapping_sub(LOW) & !same & (LOW << 7) != 0
    };
    if let Some(last) = text.last_chunk::<8>() {
        let whole = &text[..text.len() - 1];

        return whole.as_chunks::<8>().0.iter().any(|word| has(u64::from_ne_bytes(*word)))
            || has(u64::from_ne_bytes(*last));
    }
    if let (Some(first), Some(last)) = (text.first_chunk::<4>(), text.last_chunk::<4>()) {
        let [first, last] = [first, last].map(|bytes| u64::from(u32::from_ne_bytes(*bytes)));

        return has(first | (last << 32));
    }

    text.contains(&byte)
}

/// Whether two texts of one length are the same, with no call for as few bytes as most have.
#[inline(always)]
pub(crate) fn are_same(one: &[u8], other: &[u8]) -> bool {
    /// Whether the first and the last bytes are the same as two `Part`s, which meet or overlap.
    #[inline(always)]
    fn ends<const SIZE: usize>(one: &[u8], other: &[u8]) -> bool {
        one.first_chunk::<SIZE>() == other.first_chunk() && one.last_chunk::<SIZE>() == other.last_chunk()
    }

    match one.len() {
        0 => true,
        1 => one[0] == other[0],
        2..=3 => ends::<2>(one, other),
        4..=7 => ends::<4>(one, other),
        8..=16 => ends::<8>(one, other),
        _ => one == other,
    }
}

/// The order of two texts by their bytes, with no call for two that differ in the first eight.
#[inline(always)]
pub(crate) fn ordered(one: &[u8], other: &[u8]) -> Ordering {
    /// The first eight bytes as a number, in which zeros stand for those a shorter text lacks.
    #[inline(always)]
    #[expect(clippy::big_endian_bytes, reason = "the first byte decides before those after it")]
    fn start(text: &[u8]) -> u64 {
        if let Some(eight) = text.first_chunk::<8>() {
            return u64::from_be_bytes(*eight);
        }
        if let (Some(first), Some(last)) = (text.first_chunk::<4>(), text.last_chunk::<4>()) {
            let after = u32::from_be_bytes(*last).checked_shl(8 * (8 - text.len()) as u32).unwrap_or(0);

            return (u64::from(u32::from_be_bytes(*first)) << 32) | u64::from(after);
        }

        text.iter().zip([56, 48, 40]).map(|(byte, place)| u64::from(*byte) << place).sum()
    }

    start(one).cmp(&start(other)).then_with(|| one.cmp(other))
}

/// How many places that start as `needle` does a search tries before it takes a linear one.
const TRIES: usize = 64;

/// How long a text is at most that is looked through eight bytes at a time, with no call.
const SHORT: usize = 32;

/// Where the first `byte` stands from `from` on, or how many bytes there are.
#[inline(always)]
#[expect(clippy::little_endian_bytes, reason = "the first byte is in the lowest bits")]
pub(crate) fn find_byte(bytes: &[u8], from: usize, byte: u8) -> usize {
    const LOW: u64 = 0x0101_0101_0101_0101;
    let mut at = from;
    while let Some(eight) = bytes.get(at..at + 8) {
        let same = u64::from_le_bytes(eight.try_into().unwrap_or_default()) ^ (LOW * u64::from(byte));
        let found = same.wrapping_sub(LOW) & !same & (LOW << 7);
        if found != 0 {
            return at + found.trailing_zeros() as usize / 8;
        }
        at += 8;
    }
    if let Some(last) = bytes.last_chunk::<8>()
        && at < bytes.len()
    {
        let start = bytes.len() - 8;
        let same = u64::from_le_bytes(*last) ^ (LOW * u64::from(byte));
        // No byte says anything of the one after it here, so those before `at` can be left out.
        let others = ((same & (LOW * 0x7f)) + LOW * 0x7f) | same | (LOW * 0x7f);
        let found = !others >> (8 * (at - start)) << (8 * (at - start));

        return if found == 0 { bytes.len() } else { start + found.trailing_zeros() as usize / 8 };
    }
    while bytes.get(at).is_some_and(|&held| held != byte) {
        at += 1;
    }

    at
}

/// Where `needle` first starts in `text`: at the places its first byte is, which are few in most texts.
pub(crate) fn find(text: &[u8], needle: &[u8]) -> Option<usize> {
    let [first, .., last] = *needle else {
        return match needle.first() {
            Some(&byte) if text.len() <= SHORT => Some(find_byte(text, 0, byte)).filter(|&at| at < text.len()),
            Some(&byte) => memchr(byte, text),
            None => Some(0),
        };
    };
    let starts = text.len().checked_sub(needle.len())? + 1;
    if starts <= SHORT {
        return find_near(text, needle);
    }
    for (tried, at) in memchr_iter(first, &text[..starts]).enumerate() {
        if text[at + needle.len() - 1] == last && &text[at..at + needle.len()] == needle {
            return Some(at);
        }
        if tried == TRIES {
            return memmem::find(&text[at..], needle).map(|found| at + found);
        }
    }

    None
}

/// PHP's `str_starts_with`.
#[must_use]
#[inline]
pub fn str_starts_with(text: &[u8], prefix: &[u8]) -> bool {
    text.get(..prefix.len()).is_some_and(|start| are_same(start, prefix))
}

/// PHP's `rtrim`: `text` without the bytes of `characters` at its end, or without whitespace and NUL when `characters`
/// is `None`. `characters` reads `a..z` as a range.
#[must_use]
pub fn rtrim<'text>(text: &'text [u8], characters: Option<&[u8]>, warn: &mut Warn<'_>) -> &'text [u8] {
    match characters {
        None => cut_end(text, is_space),
        Some(characters) => {
            let mask = mask(characters, warn);
            cut_end(text, |byte| mask[usize::from(byte)])
        }
    }
}

/// PHP's `trim`: `text` without the bytes of `characters` at its two ends, as [`rtrim`] reads them.
#[must_use]
#[inline]
pub fn trim<'text>(text: &'text [u8], characters: Option<&[u8]>, warn: &mut Warn<'_>) -> &'text [u8] {
    match characters {
        None => {
            let text = if text.len() < 32 { text } else { without_space_runs(text) };
            cut_start(cut_end(text, is_space), is_space)
        }
        Some(characters) => {
            let mask = mask(characters, warn);
            let taken = |byte: u8| mask[usize::from(byte)];
            cut_start(cut_end(text, taken), taken)
        }
    }
}

/// What `trim` takes away when it is given no characters.
#[inline]
fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t' | 0x0B | 0)
}

/// `text` without the whole groups of 32 spaces at its two ends, each of which the compiler reads in vectors.
fn without_space_runs(mut text: &[u8]) -> &[u8] {
    let spaces = |group: &[u8; 32]| group.iter().fold(true, |all, &byte| all & is_space(byte));
    while let Some((rest, group)) = text.split_last_chunk()
        && spaces(group)
    {
        text = rest;
    }
    while let Some((group, rest)) = text.split_first_chunk()
        && spaces(group)
    {
        text = rest;
    }

    text
}

fn cut_start(text: &[u8], taken: impl Fn(u8) -> bool) -> &[u8] {
    &text[text.iter().position(|&byte| !taken(byte)).unwrap_or(text.len())..]
}

fn cut_end(text: &[u8], taken: impl Fn(u8) -> bool) -> &[u8] {
    &text[..text.iter().rposition(|&byte| !taken(byte)).map_or(0, |last| last + 1)]
}

/// PHP's `str_ends_with`.
#[must_use]
#[inline]
pub fn str_ends_with(text: &[u8], suffix: &[u8]) -> bool {
    let start = text.len().checked_sub(suffix.len());

    start.is_some_and(|start| are_same(&text[start..], suffix))
}

/// PHP's `ord`: the first byte, or 0 for an empty text.
#[must_use]
#[inline]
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
    let Some((first, rest)) = pieces.split_first() else {
        return Vec::new();
    };
    let length = pieces.iter().map(|piece| piece.len()).sum::<usize>() + separator.len() * rest.len();
    let mut text = vec![0; length];
    let mut rest_of_text = text.as_mut_slice();
    rest_of_text = put(rest_of_text, first);
    for piece in rest {
        rest_of_text = put(rest_of_text, separator);
        rest_of_text = put(rest_of_text, piece);
    }

    text
}

/// Writes `piece` at the start of `text`, which holds it, and gives what follows. One of 16 bytes or fewer
/// is copied in parts whose size is known here, since a call to `memcpy` costs more than the copy.
#[inline]
fn put<'text>(text: &'text mut [u8], piece: &[u8]) -> &'text mut [u8] {
    let (to, after) = text.split_at_mut(piece.len());
    match piece.len() {
        0 => {}
        length @ 1..=3 => {
            for at in [0, length / 2, length - 1] {
                to[at] = piece[at];
            }
        }
        4..=7 => put_ends::<4>(to, piece),
        8..=16 => put_ends::<8>(to, piece),
        _ => to.copy_from_slice(piece),
    }

    after
}

/// Writes a `piece` of `PART` to twice `PART` bytes over `to` of the same length, as its first `PART` and its last.
#[inline]
fn put_ends<const PART: usize>(to: &mut [u8], piece: &[u8]) {
    if let (Some(to), Some(first)) = (to.first_chunk_mut::<PART>(), piece.first_chunk::<PART>()) {
        *to = *first;
    }
    if let (Some(to), Some(last)) = (to.last_chunk_mut::<PART>(), piece.last_chunk::<PART>()) {
        *to = *last;
    }
}

/// Appends `piece`. One of 16 bytes or fewer is copied in parts whose size is known here, since a call to `memcpy`
/// costs more than the copy.
#[inline]
pub(crate) fn append(text: &mut Vec<u8>, piece: &[u8]) {
    match piece.len() {
        0..=3 => piece.iter().for_each(|&byte| text.push(byte)),
        4..=7 => append_ends::<4>(text, piece),
        8..=16 => append_ends::<8>(text, piece),
        _ => text.extend_from_slice(piece),
    }
}

/// Appends a `piece` of `PART` to twice `PART` bytes as its first `PART` and its last.
#[inline]
fn append_ends<const PART: usize>(text: &mut Vec<u8>, piece: &[u8]) {
    if let (Some(first), Some(last)) = (piece.first_chunk::<PART>(), piece.last_chunk::<PART>()) {
        let end = text.len() + piece.len();
        text.extend_from_slice(first);
        text.truncate(end - PART);
        text.extend_from_slice(last);
    }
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
    let mut cut = |at: usize| {
        pieces.push(&text[start..at]);
        start = at + separator.len();
    };
    // One byte needs no substring searcher.
    if let &[byte] = separator {
        memchr::memchr_iter(byte, text).take(most - 1).for_each(&mut cut);
    } else {
        memmem::find_iter(text, separator).take(most - 1).for_each(&mut cut);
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
#[inline]
pub fn chr(value: i64, warn: &mut Warn<'_>) -> u8 {
    if !(0..=255).contains(&value) {
        warn(&format!(
            "{DEPRECATION}chr(): Providing a value not in-between 0 and 255 is deprecated, this is because a byte value must be in \
             the [0, 255] interval. The value used will be constrained using % 256",
        ));
    }

    (value & 0xFF) as u8
}

/// PHP's `strtolower`, which lowers ASCII letters.
#[must_use]
#[inline]
pub fn strtolower(text: &[u8]) -> Vec<u8> {
    // 64 bytes at a time, so the compiler lowers four vectors in each turn of its loop.
    let mut lowered = Vec::with_capacity(text.len());
    let (blocks, rest) = lowered.spare_capacity_mut()[..text.len()].as_chunks_mut::<64>();
    let (read, tail) = text.as_chunks::<64>();
    for (to, from) in blocks.iter_mut().zip(read) {
        for (slot, byte) in to.iter_mut().zip(from) {
            slot.write(byte.to_ascii_lowercase());
        }
    }
    for (slot, byte) in rest.iter_mut().zip(tail) {
        slot.write(byte.to_ascii_lowercase());
    }
    // SAFETY: the two loops wrote each of the first `text.len()` bytes.
    unsafe { lowered.set_len(text.len()) };

    lowered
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

    let at = match *characters {
        [one] => memchr(one, text),
        [one, two] => memchr2(one, two, text),
        [one, two, three] => memchr3(one, two, three, text),
        _ => {
            let mut wanted = [false; 256];
            for &character in characters {
                wanted[usize::from(character)] = true;
            }
            text.iter().position(|&byte| wanted[usize::from(byte)])
        }
    };

    Ok(at.map(|at| &text[at..]))
}

/// Whether a text of 8 to 32 bytes holds one of two bytes.
#[inline(always)]
pub(crate) fn holds_either(text: &[u8], one: u8, two: u8) -> bool {
    if let (Some(first), Some(last)) = (text.first_chunk::<16>(), text.last_chunk::<16>()) {
        return is_among(first, one, two) | is_among(last, one, two);
    }
    let (Some(first), Some(last)) = (text.first_chunk::<8>(), text.last_chunk::<8>()) else { return true };
    let mut both = [0; 16];
    both[..8].copy_from_slice(first);
    both[8..].copy_from_slice(last);

    is_among(&both, one, two)
}

/// Whether one of the two bytes is among the 16.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[expect(clippy::multiple_unsafe_ops_per_block, reason = "every one of them takes SSE2 and no more")]
#[expect(clippy::cast_ptr_alignment, reason = "the read asks for no alignment")]
fn is_among(bytes: &[u8; 16], one: u8, two: u8) -> bool {
    use std::arch::x86_64::__m128i;
    use std::arch::x86_64::_mm_cmpeq_epi8;
    use std::arch::x86_64::_mm_loadu_si128;
    use std::arch::x86_64::_mm_movemask_epi8;
    use std::arch::x86_64::_mm_or_si128;
    use std::arch::x86_64::_mm_set1_epi8;

    // SAFETY: every such processor has SSE2, and there are 16 bytes to read.
    let found = unsafe {
        let bytes = _mm_loadu_si128(bytes.as_ptr().cast::<__m128i>());
        let is = |byte: u8| _mm_cmpeq_epi8(bytes, _mm_set1_epi8(byte.cast_signed()));

        _mm_movemask_epi8(_mm_or_si128(is(one), is(two)))
    };

    found != 0
}

/// Whether one of the two bytes is among the 16.
#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn is_among(bytes: &[u8; 16], one: u8, two: u8) -> bool {
    bytes.iter().fold(false, |found, byte| found | (*byte == one) | (*byte == two))
}

/// PHP's `strrpos`: where `needle` last starts in `text`, at `offset` or after it, or no further than a negative
/// `offset` from the end.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the text.
pub fn strrpos(text: &[u8], needle: &[u8], offset: i64) -> Result<Option<i64>, ValueError> {
    let outside = ValueError("strrpos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)");
    let searched = searched(text.len(), needle.len(), offset).ok_or(outside)?;

    Ok(last(&text[searched.clone()], needle).map(|at| (searched.start + at) as i64))
}

/// The part of a text of `size` bytes that `strrpos` searches from `offset`, or none for an offset outside it.
fn searched(size: usize, needle: usize, offset: i64) -> Option<Range<usize>> {
    let distance = usize::try_from(offset.unsigned_abs()).ok().filter(|&distance| distance <= size)?;
    if offset >= 0 {
        return Some(distance..size);
    }
    // A match may start at the offset, and reach past it by the needle's length.
    Some(0..if distance < needle { size } else { size - distance + needle })
}

/// Where `needle` last starts in `text`.
fn last(text: &[u8], needle: &[u8]) -> Option<usize> {
    match *needle {
        [] => Some(text.len()),
        [byte] => memrchr(byte, text),
        [first, ..] => rfind(text, needle, first),
    }
}

fn rfind(text: &[u8], needle: &[u8], first: u8) -> Option<usize> {
    let starts = text.len().checked_sub(needle.len())? + 1;
    for (tried, at) in memrchr_iter(first, &text[..starts]).enumerate() {
        if &text[at..at + needle.len()] == needle {
            return Some(at);
        }
        if tried == TRIES {
            return memmem::rfind(&text[..at + needle.len() - 1], needle);
        }
    }

    None
}

/// PHP's `str_replace`: each text of `search` in turn gives way to its text in `replace`, or to nothing where
/// `replace` is shorter.
#[must_use]
pub fn str_replace(search: &[&[u8]], replace: &[&[u8]], subject: &[u8]) -> Vec<u8> {
    str_replace_counting(search, replace, subject, &mut 0)
}

/// The longest text `str_ireplace` searches as it is. A longer one is lowered once, which costs less than a search
/// that starts again at each match.
const SEARCHED_IN_PLACE: usize = 256;

/// PHP's `str_ireplace`: [`str_replace_counting`], whose ASCII letters match in either case.
#[must_use]
pub fn str_ireplace_counting(search: &[&[u8]], replace: &[&[u8]], subject: &[u8], count: &mut usize) -> Vec<u8> {
    let mut text = Cow::Borrowed(subject);
    for (at, needle) in search.iter().enumerate().filter(|(_, needle)| !needle.is_empty()) {
        let replacement = replace.get(at).copied().unwrap_or_default();
        let given_way = if text.len() <= SEARCHED_IN_PLACE {
            let after = |from: usize| find_caseless(&text[from..], needle).map(|found| from + found);
            let found = std::iter::successors(after(0), |&last| after(last + needle.len()));
            replaced(&text, found, needle.len(), replacement, count)
        } else {
            let (lowered, needle) = (text.to_ascii_lowercase(), needle.to_ascii_lowercase());
            replaced(&text, memmem::find_iter(&lowered, &needle), needle.len(), replacement, count)
        };
        if let Some(replaced) = given_way {
            text = Cow::Owned(replaced);
        }
    }

    text.into_owned()
}

/// Whether a short text holds the byte nowhere, looked for 8 bytes at a time. Nothing is said of a longer one.
#[inline]
pub(crate) fn lacks(byte: u8, text: &[u8]) -> bool {
    const SHORT: usize = 64;
    // Every byte is compared, so the compiler compares all 8 at once.
    let has = |bytes: &[u8; 8]| bytes.iter().fold(u8::MAX, |least, held| least.min(held ^ byte)) == 0;
    if text.len() > SHORT {
        return false;
    }
    // The last 8 bytes overlap those before them.
    let Some(last) = text.last_chunk::<8>() else {
        return !text.contains(&byte);
    };

    !has(last) && !text.as_chunks::<8>().0.iter().any(has)
}

/// Where the text holds the needle, of which one starts past the end of the one before. An empty one stands nowhere.
pub(crate) fn places<'text>(needle: &'text [u8], text: &'text [u8]) -> impl Iterator<Item = usize> + 'text {
    let mut finder = None;
    let mut from = if needle.is_empty() { text.len() + 1 } else { 0 };

    std::iter::from_fn(move || {
        let rest = text.get(from..)?;
        // Many needles stand close to one another, and a search of what is near takes no call.
        let near = &rest[..rest.len().min(SHORT)];
        let at = match find_near(near, needle) {
            Some(at) => at,
            None if near.len() == rest.len() => return None,
            None => {
                let looked_at = (near.len() + 1).saturating_sub(needle.len());

                looked_at + finder.get_or_insert_with(|| memmem::Finder::new(needle)).find(&rest[looked_at..])?
            }
        };
        let place = from + at;
        from = place + needle.len();

        Some(place)
    })
}

/// Where the needle of one byte or more first starts in a text of few.
#[inline(always)]
fn find_near(text: &[u8], needle: &[u8]) -> Option<usize> {
    let starts = (text.len() + 1).checked_sub(needle.len())?;
    let mut at = find_byte(text, 0, needle[0]);
    while at < starts {
        if are_same(&text[at..at + needle.len()], needle) {
            return Some(at);
        }
        at = find_byte(text, at + 1, needle[0]);
    }

    None
}

/// [`str_replace`], which adds to `count` each text it gave way.
#[must_use]
pub fn str_replace_counting(search: &[&[u8]], replace: &[&[u8]], subject: &[u8], count: &mut usize) -> Vec<u8> {
    let mut text = Cow::Borrowed(subject);
    for (at, needle) in search.iter().enumerate().filter(|(_, needle)| !needle.is_empty()) {
        let replacement = replace.get(at).copied().unwrap_or_default();
        let replaced = match **needle {
            [byte] => replaced(&text, memchr_iter(byte, &text), 1, replacement, count),
            _ => replaced(&text, memmem::find_iter(&text, needle), needle.len(), replacement, count),
        };
        if let Some(replaced) = replaced {
            text = Cow::Owned(replaced);
        }
    }

    text.into_owned()
}

/// `text` with `replacement` for the `length` bytes at each place of `found`, or `None` where there is none.
fn replaced(
    text: &[u8],
    found: impl Iterator<Item = usize> + Clone,
    length: usize,
    replacement: &[u8],
    total: &mut usize,
) -> Option<Vec<u8>> {
    let count = found.clone().count();
    *total += count;
    if count == 0 {
        return None;
    }
    let mut replaced = vec![0; text.len() - count * length + count * replacement.len()];
    let mut rest = replaced.as_mut_slice();
    let mut start = 0;
    for at in found {
        rest = put(rest, &text[start..at]);
        rest = put(rest, replacement);
        start = at + length;
    }
    put(rest, &text[start..]);

    Some(replaced)
}

/// PHP's `strtr` of bytes: each byte of `from` gives way to the byte at its place in `to`, as far as both reach.
#[must_use]
#[inline(always)]
pub fn strtr(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let pairs = from.len().min(to.len());
    let (from, to) = (&from[..pairs], &to[..pairs]);
    match pairs {
        1 => return strtr_compared::<1>(text, from, to),
        2 => return strtr_compared::<2>(text, from, to),
        3 => return strtr_compared::<3>(text, from, to),
        4 => return strtr_compared::<4>(text, from, to),
        5 => return strtr_compared::<5>(text, from, to),
        6 => return strtr_compared::<6>(text, from, to),
        7 => return strtr_compared::<7>(text, from, to),
        8 => return strtr_compared::<8>(text, from, to),
        _ => {}
    }
    let mut table: [u8; 256] = std::array::from_fn(|byte| byte as u8);
    for (&from, &to) in from.iter().zip(to) {
        table[usize::from(from)] = to;
    }

    text.iter().map(|&byte| table[usize::from(byte)]).collect()
}

/// `strtr` of up to 8 pairs, which compares a vector of bytes at a time with each, where a table takes one byte at a
/// time.
#[inline(always)]
fn strtr_compared<const PAIRS: usize>(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let pairs: [(u8, u8); PAIRS] = std::array::from_fn(|pair| (from[pair], to[pair]));
    if text.len() < 64 {
        return text
            .iter()
            .map(|&byte| pairs.iter().fold(byte, |changed, &(from, to)| if byte == from { to } else { changed }))
            .collect();
    }
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2.
        return unsafe { strtr_avx2(text, pairs) };
    }

    strtr_vectors(text, pairs)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn strtr_avx2<const PAIRS: usize>(text: &[u8], pairs: [(u8, u8); PAIRS]) -> Vec<u8> {
    strtr_vectors(text, pairs)
}

/// `text` is 32 bytes long or longer. The last vector ends at its end, over bytes the one before wrote, and reads them
/// from `text` again.
#[inline(always)]
fn strtr_vectors<const PAIRS: usize>(text: &[u8], pairs: [(u8, u8); PAIRS]) -> Vec<u8> {
    let mut changed = Vec::with_capacity(text.len());
    let spare = &mut changed.spare_capacity_mut()[..text.len()];
    let last = text.len() - 32;
    let mut next = 0;
    while next < text.len() {
        let at = next.min(last);
        next += 32;
        let mut block = [0; 32];
        block.copy_from_slice(&text[at..at + 32]);
        let mut bytes = block;
        for (from, to) in pairs {
            for (byte, &read) in bytes.iter_mut().zip(&block) {
                *byte = if read == from { to } else { *byte };
            }
        }
        spare[at..at + 32].copy_from_slice(&bytes.map(MaybeUninit::new));
    }
    // SAFETY: the vectors wrote each of the first `text.len()` bytes.
    unsafe { changed.set_len(text.len()) };

    changed
}

/// PHP's `addcslashes`: a backslash before each byte of `characters`, which [`rtrim`] reads the same way. A byte that
/// does not print is written as C writes it.
#[must_use]
pub fn addcslashes(text: &[u8], characters: &[u8], warn: &mut Warn<'_>) -> Vec<u8> {
    if text.is_empty() {
        return Vec::new();
    }
    let mask = mask(characters, warn);
    // A byte takes 4 at the most, as PHP allocates.
    let mut escaped: Vec<u8> = Vec::with_capacity(text.len() * 4);
    let start = escaped.as_mut_ptr();
    let mut end = start;
    let mut push = |byte: u8, count: usize| {
        // SAFETY: a byte of `text` writes 4 bytes at the most, so `end` stays inside the capacity.
        unsafe { end.write(byte) };
        // SAFETY: as above.
        end = unsafe { end.add(count) };
    };
    for &byte in text {
        let listed = mask[usize::from(byte)];
        if !listed || matches!(byte, b' '..=b'~') {
            // The backslash is written over, and stays only before a listed byte.
            push(b'\\', usize::from(listed));
            push(byte, 1);
            continue;
        }
        push(b'\\', 1);
        match byte {
            b'\n' => push(b'n', 1),
            b'\t' => push(b't', 1),
            b'\r' => push(b'r', 1),
            0x07 => push(b'a', 1),
            0x0B => push(b'v', 1),
            0x08 => push(b'b', 1),
            0x0C => push(b'f', 1),
            _ => {
                push(b'0' + (byte >> 6), 1);
                push(b'0' + ((byte >> 3) & 7), 1);
                push(b'0' + (byte & 7), 1);
            }
        }
    }
    // SAFETY: every byte up to `end` was written.
    let length = unsafe { end.offset_from_unsigned(start) };
    // SAFETY: as above.
    unsafe { escaped.set_len(length) };

    escaped
}

/// PHP's `ltrim`: `text` without the bytes of `characters` at its start, as [`rtrim`] reads them.
#[must_use]
pub fn ltrim<'text>(text: &'text [u8], characters: Option<&[u8]>, warn: &mut Warn<'_>) -> &'text [u8] {
    match characters {
        None => cut_start(text, is_space),
        Some(characters) => {
            let mask = mask(characters, warn);
            cut_start(text, |byte| mask[usize::from(byte)])
        }
    }
}

/// PHP's `str_repeat`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a negative `times`.
///
/// # Panics
///
/// Panics when the answer is longer than memory can be, where PHP ends the program.
#[inline]
pub fn str_repeat(text: &[u8], times: i64) -> Result<Vec<u8>, ValueError> {
    let Ok(times) = usize::try_from(times) else {
        return Err(ValueError("str_repeat(): Argument #2 ($times) must be greater than or equal to 0"));
    };

    Ok(match *text {
        [] => Vec::new(),
        [byte] => vec![byte; times],
        _ => text.repeat(times),
    })
}

/// PHP's `strcasecmp`, with ASCII letters lowered: how far apart the first two bytes that differ are, or else -1, 0 or 1
/// as the lengths compare.
#[must_use]
pub fn strcasecmp(first: &[u8], second: &[u8]) -> i64 {
    // One string is itself, as PHP answers it, with no byte read.
    if std::ptr::eq(first, second) {
        return 0;
    }
    let shared = first.len().min(second.len());
    let (blocks, _) = first[..shared].as_chunks::<32>();
    // Equal blocks go 32 bytes at a time, which the compiler compares in vectors.
    let same = blocks.iter().zip(second.as_chunks::<32>().0).take_while(|(one, two)| {
        // Every byte is looked at, so the compiler compares them in vectors.
        let differ = one
            .iter()
            .zip(*two)
            .fold(0, |differ, (one, two)| differ | (one.to_ascii_lowercase() ^ two.to_ascii_lowercase()));
        differ == 0
    });
    let from = 32 * same.count();
    let differ =
        first[from..shared].iter().zip(&second[from..shared]).find(|(one, two)| !one.eq_ignore_ascii_case(two));

    differ.map_or_else(
        || first.len().cmp(&second.len()) as i64,
        |(one, two)| i64::from(one.to_ascii_lowercase()) - i64::from(two.to_ascii_lowercase()),
    )
}

/// PHP's `strncmp`: what the C library's `memcmp` answers for the first `length` bytes, or else -1, 0 or 1 as the
/// lengths compare.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a negative `length`.
pub fn strncmp(first: &[u8], second: &[u8], length: i64) -> Result<i64, ValueError> {
    let Ok(length) = usize::try_from(length) else {
        return Err(ValueError("strncmp(): Argument #3 ($length) must be greater than or equal to 0"));
    };
    let (first, second) = (&first[..length.min(first.len())], &second[..length.min(second.len())]);
    if std::ptr::eq(first, second) {
        return Ok(0);
    }
    // SAFETY: the call reads no more bytes of either text than the shorter one has.
    let order = unsafe { libc::memcmp(first.as_ptr().cast(), second.as_ptr().cast(), first.len().min(second.len())) };

    Ok(match order {
        0 => first.len().cmp(&second.len()) as i64,
        order => i64::from(order),
    })
}

/// PHP's `strspn`: how many bytes from `offset` on are each one of `characters`.
#[must_use]
pub fn strspn(text: &[u8], characters: &[u8], offset: i64, length: Option<i64>) -> i64 {
    span(&text[window(text.len(), offset, length)], characters, true)
}

/// PHP's `strcspn`: how many bytes from `offset` on are none of `characters`.
#[must_use]
pub fn strcspn(text: &[u8], characters: &[u8], offset: i64, length: Option<i64>) -> i64 {
    span(&text[window(text.len(), offset, length)], characters, false)
}

/// The range `offset` and `length` name in a text of `size` bytes, cut to the text.
fn window(size: usize, offset: i64, length: Option<i64>) -> Range<usize> {
    let size = size as i64;
    let start = if offset < 0 { offset.saturating_add(size).max(0) } else { offset.min(size) };
    let rest = size - start;
    let taken = match length {
        Some(length) if length < 0 => length.saturating_add(rest).max(0),
        Some(length) => length.min(rest),
        None => rest,
    };

    start as usize..(start + taken) as usize
}

fn span(text: &[u8], characters: &[u8], wanted: bool) -> i64 {
    let at = match *characters {
        [one] if !wanted => memchr(one, text),
        [one, two] if !wanted => memchr2(one, two, text),
        [one, two, three] if !wanted => memchr3(one, two, three, text),
        [one] => text.iter().position(|&byte| byte != one),
        _ => {
            let mut listed = [false; 256];
            for &character in characters {
                listed[usize::from(character)] = true;
            }
            text.iter().position(|&byte| listed[usize::from(byte)] != wanted)
        }
    };

    at.unwrap_or(text.len()) as i64
}

/// PHP's `strripos`: [`strrpos`] with ASCII letters lowered.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the text.
pub fn strripos(text: &[u8], needle: &[u8], offset: i64) -> Result<Option<i64>, ValueError> {
    strrpos(&text.to_ascii_lowercase(), &needle.to_ascii_lowercase(), offset)
        .map_err(|_| ValueError("strripos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"))
}

/// PHP's `strrchr`: `text` from where the first byte of `needle` last is, or the part before it.
#[must_use]
pub fn strrchr<'text>(text: &'text [u8], needle: &[u8], before_needle: bool) -> Option<&'text [u8]> {
    // An empty needle looks for the zero byte, which ends a C string.
    let byte = needle.first().copied().unwrap_or(0);

    memrchr(byte, text).map(|at| if before_needle { &text[..at] } else { &text[at..] })
}

/// PHP's `chunk_split`: `text` with `end` after each `length` bytes and after what is left.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1.
pub fn chunk_split(text: &[u8], length: i64, end: &[u8]) -> Result<Vec<u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("chunk_split(): Argument #2 ($length) must be greater than 0"));
    };
    if text.is_empty() {
        return Ok(end.to_vec());
    }
    let mut written = Vec::with_capacity(text.len() + text.len().div_ceil(length) * end.len());
    for chunk in text.chunks(length) {
        written.extend_from_slice(chunk);
        written.extend_from_slice(end);
    }

    Ok(written)
}

/// PHP's `stripos`: where `needle` first starts in `text`, at `offset` or after it, with ASCII letters lowered.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an `offset` outside the text.
pub fn stripos(text: &[u8], needle: &[u8], offset: i64) -> Result<Option<i64>, ValueError> {
    let size = text.len() as i64;
    let from = if offset < 0 { offset.saturating_add(size) } else { offset };
    if from < 0 || from > size {
        return Err(ValueError("stripos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    }

    Ok(find_caseless(&text[from as usize..], needle).map(|at| from + at as i64))
}

fn find_caseless(text: &[u8], needle: &[u8]) -> Option<usize> {
    let Some(&first) = needle.first() else {
        return Some(0);
    };
    let starts = text.len().checked_sub(needle.len())? + 1;
    let found = memchr2_iter(first.to_ascii_lowercase(), first.to_ascii_uppercase(), &text[..starts]);
    for (tried, at) in found.enumerate() {
        if text[at..at + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(at);
        }
        if tried == TRIES {
            let lowered = text[at..].to_ascii_lowercase();
            return memmem::find(&lowered, &needle.to_ascii_lowercase()).map(|found| at + found);
        }
    }

    None
}

/// PHP's `strstr`: `text` from where `needle` first starts, or the part before it.
#[must_use]
pub fn strstr<'text>(text: &'text [u8], needle: &[u8], before_needle: bool) -> Option<&'text [u8]> {
    find(text, needle).map(|at| if before_needle { &text[..at] } else { &text[at..] })
}

/// PHP's `strtoupper`, which raises ASCII letters.
#[must_use]
pub fn strtoupper(text: &[u8]) -> Vec<u8> {
    text.to_ascii_uppercase()
}

/// PHP's `substr_count`: how many times `needle` is in the range, none of them overlapping.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty needle and for a range outside the text.
pub fn substr_count(text: &[u8], needle: &[u8], offset: i64, length: Option<i64>) -> Result<i64, ValueError> {
    if needle.is_empty() {
        return Err(ValueError("substr_count(): Argument #2 ($needle) must not be empty"));
    }
    let size = text.len() as i64;
    let start = if offset < 0 { offset.saturating_add(size) } else { offset };
    if start < 0 || start > size {
        return Err(ValueError("substr_count(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    }
    let rest = size - start;
    let taken = match length {
        Some(length) if length < 0 => length.saturating_add(rest),
        Some(length) => length,
        None => rest,
    };
    if taken < 0 || taken > rest {
        return Err(ValueError("substr_count(): Argument #4 ($length) must be contained in argument #1 ($haystack)"));
    }
    let range = &text[start as usize..(start + taken) as usize];
    let count = match *needle {
        [byte] => memchr_iter(byte, range).count(),
        _ => memmem::find_iter(range, needle).count(),
    };

    Ok(count as i64)
}

/// PHP's `strtr` of pairs: at each place the longest key that stands there gives way to its value, and what a pair
/// wrote is not read again. An empty key is left out, with a warning.
pub fn strtr_pairs(text: &[u8], pairs: &[(Vec<u8>, Vec<u8>)], warn: &mut Warn<'_>) -> Vec<u8> {
    let mut held = std::collections::HashMap::with_capacity(pairs.len());
    let mut lengths = Vec::new();
    for (from, to) in pairs {
        if from.is_empty() {
            warn("strtr(): Ignoring replacement of empty string");
            continue;
        }
        held.insert(from.as_slice(), to.as_slice());
        lengths.push(from.len());
    }
    lengths.sort_unstable_by(|first, second| second.cmp(first));
    lengths.dedup();
    let mut written = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let found = lengths.iter().find_map(|&length| {
            let part = text.get(at..at + length)?;

            held.get(part).map(|to| (length, *to))
        });
        match found {
            Some((length, to)) => {
                written.extend_from_slice(to);
                at += length;
            }
            None => {
                written.push(text[at]);
                at += 1;
            }
        }
    }

    written
}

/// PHP's `substr_replace` of one string: the range [`substr`] would take gives way to `replacement`.
#[must_use]
pub fn substr_replace(text: &[u8], replacement: &[u8], from: i64, length: Option<i64>) -> Vec<u8> {
    let taken = window(text.len(), from, length);
    let mut replaced = Vec::with_capacity(text.len() - taken.len() + replacement.len());
    replaced.extend_from_slice(&text[..taken.start]);
    replaced.extend_from_slice(replacement);
    replaced.extend_from_slice(&text[taken.end..]);

    replaced
}

/// PHP's `ucfirst`.
#[must_use]
pub fn ucfirst(text: &[u8]) -> Vec<u8> {
    let mut raised = text.to_vec();
    if let Some(first) = raised.first_mut() {
        first.make_ascii_uppercase();
    }

    raised
}

/// PHP's `lcfirst`.
#[must_use]
pub fn lcfirst(text: &[u8]) -> Vec<u8> {
    let mut lowered = text.to_vec();
    if let Some(first) = lowered.first_mut() {
        first.make_ascii_lowercase();
    }

    lowered
}

/// PHP's `ucwords`: the first letter, and each that follows one of `separators`, raised.
#[must_use]
pub fn ucwords(text: &[u8], separators: Option<&[u8]>, warn: &mut Warn<'_>) -> Vec<u8> {
    let mut raised = ucfirst(text);
    if raised.is_empty() {
        return raised;
    }
    let separated = mask(separators.unwrap_or(b" \t\r\n\x0C\x0B"), warn);
    for at in 1..raised.len() {
        if separated[usize::from(raised[at - 1])] {
            raised[at].make_ascii_uppercase();
        }
    }

    raised
}

/// PHP's `basename`: the last part of `path`, without `suffix` when more than the suffix is left.
#[must_use]
pub fn basename<'path>(path: &'path [u8], suffix: &[u8]) -> &'path [u8] {
    let trimmed = cut_end(path, |byte| byte == b'/');
    let name = &trimmed[memrchr(b'/', trimmed).map_or(0, |slash| slash + 1)..];
    match name.strip_suffix(suffix) {
        Some(rest) if !rest.is_empty() => rest,
        _ => name,
    }
}

/// PHP's `dirname`: the folder `levels` above `path`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for `levels` below 1.
pub fn dirname(path: &[u8], levels: i64) -> Result<&[u8], ValueError> {
    if levels < 1 {
        return Err(ValueError("dirname(): Argument #2 ($levels) must be greater than or equal to 1"));
    }
    let mut folder = path;
    for _ in 0..levels {
        let above = parent(folder);
        let shorter = above.len() < folder.len();
        folder = above;
        if !shorter {
            break;
        }
    }

    Ok(folder)
}

/// Zend's zend_dirname.
fn parent(path: &[u8]) -> &[u8] {
    if path.is_empty() {
        return path;
    }
    let trimmed = cut_end(path, |byte| byte == b'/');
    if trimmed.is_empty() {
        return b"/";
    }
    let Some(slash) = memrchr(b'/', trimmed) else {
        return b".";
    };
    let folder = cut_end(&trimmed[..slash], |byte| byte == b'/');

    if folder.is_empty() { b"/" } else { folder }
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
    if text.len() < CRC_FOLDED {
        return i64::from(crc32_of_short(text));
    }
    // The answer is in the low 32 bits.
    i64::from(crc_fast::checksum(crc_fast::CrcAlgorithm::Crc32IsoHdlc, text) as u32)
}

/// From this length, folding with carry-less multiplication is faster than tables.
const CRC_FOLDED: usize = 64;

/// What each byte adds to a CRC-32 from each place of a group of 8.
static CRC_TABLES: [[u32; 256]; 8] = {
    let mut tables = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let mut crc = byte as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc >> 1) ^ if crc & 1 == 1 { 0xEDB8_8320 } else { 0 };
            bit += 1;
        }
        tables[0][byte] = crc;
        byte += 1;
    }
    let mut place = 1;
    while place < 8 {
        let mut byte = 0;
        while byte < 256 {
            let before = tables[place - 1][byte];
            tables[place][byte] = (before >> 8) ^ tables[0][(before & 0xFF) as usize];
            byte += 1;
        }
        place += 1;
    }

    tables
};

#[allow(clippy::little_endian_bytes, reason = "the CRC reads its bytes in this order on every machine")]
fn crc32_of_short(text: &[u8]) -> u32 {
    let at = |place: usize, byte: u32| CRC_TABLES[place][(byte & 0xFF) as usize];
    let (groups, rest) = text.as_chunks::<8>();
    let mut crc = u32::MAX;
    for &[a, b, c, d, e, f, g, h] in groups {
        let low = crc ^ u32::from_le_bytes([a, b, c, d]);
        crc = at(7, low) ^ at(6, low >> 8) ^ at(5, low >> 16) ^ at(4, low >> 24);
        crc ^= at(3, e.into()) ^ at(2, f.into()) ^ at(1, g.into()) ^ at(0, h.into());
    }
    for &byte in rest {
        crc = (crc >> 8) ^ at(0, crc ^ u32::from(byte));
    }

    !crc
}

/// PHP's `strip_tags`, `php_strip_tags_ex`. `allow` holds the tags to keep, as `<a><br>`.
#[must_use]
pub fn strip_tags(text: &[u8], allow: Option<&[u8]>) -> Vec<u8> {
    let allow = allow.map(|allow| allow.to_ascii_lowercase());
    // C reads the tags, which end at their first NUL.
    let allow = allow.as_deref().map(|allow| &allow[..memchr(0, allow).unwrap_or(allow.len())]);
    Stripper { text, allow, kept: Vec::with_capacity(text.len()), tag: Vec::new(), depth: 0, quote: 0 }.run()
}

struct Stripper<'text> {
    text: &'text [u8],
    allow: Option<&'text [u8]>,
    kept: Vec<u8>,
    tag: Vec<u8>,
    depth: usize,
    quote: u8,
}

/// Where the reader is: text, an HTML tag, a PHP block, a `<!` declaration or a comment.
enum State {
    Text,
    Tag,
    Code,
    Declaration,
    Comment,
}

impl Stripper<'_> {
    fn run(mut self) -> Vec<u8> {
        let text = self.text;
        let mut state = State::Text;
        // The last of `(`, `)` and a quote a PHP block held, and its open brackets.
        let (mut last, mut brackets, mut xml) = (0u8, 0i64, false);
        let mut at = 0;
        while at < text.len() {
            let byte = text[at];
            let before = |back: usize| if at >= back { text[at - back] } else { 0 };
            let spaced = || text.get(at + 1).is_some_and(|&next| next.is_ascii_whitespace() || next == 0x0B);
            match state {
                State::Text => match byte {
                    0 => {}
                    b'<' if self.quote != 0 => {}
                    b'<' if spaced() => self.kept.push(byte),
                    b'<' => {
                        last = b'<';
                        state = State::Tag;
                        if self.allow.is_some() {
                            self.tag.push(b'<');
                        }
                    }
                    b'>' if self.depth > 0 => self.depth -= 1,
                    b'>' if self.quote != 0 => {}
                    _ => {
                        // A run of plain text is copied whole.
                        let run = memchr3(0, b'<', b'>', &text[at + 1..]).unwrap_or(text.len() - at - 1);
                        self.kept.extend_from_slice(&text[at..=at + run]);
                        at += run;
                    }
                },
                State::Tag => match byte {
                    0 => {}
                    b'<' if self.quote != 0 => {}
                    b'<' if spaced() => self.hold(byte),
                    b'<' => self.depth += 1,
                    b'>' if self.depth > 0 => self.depth -= 1,
                    b'>' if self.quote != 0 => {}
                    b'>' => {
                        last = b'>';
                        if !(xml && before(1) == b'-') {
                            self.quote = 0;
                            state = State::Text;
                            xml = false;
                            self.close_tag();
                        }
                    }
                    b'!' if before(1) == b'<' => {
                        state = State::Declaration;
                        last = byte;
                    }
                    b'?' if before(1) == b'<' => {
                        brackets = 0;
                        state = State::Code;
                    }
                    b'"' | b'\'' => {
                        self.toggle_quote(byte, at);
                        self.hold(byte);
                    }
                    _ if self.allow.is_some() => self.hold(byte),
                    // A run of bytes that change nothing in a tag nobody keeps.
                    _ => {
                        let plain = |&byte: &u8| !matches!(byte, 0 | b'<' | b'>' | b'"' | b'\'');
                        at += text[at + 1..].iter().take_while(|byte| plain(byte)).count();
                    }
                },
                State::Code => match byte {
                    b'(' if last != b'"' && last != b'\'' => {
                        last = b'(';
                        brackets += 1;
                    }
                    b')' if last != b'"' && last != b'\'' => {
                        last = b')';
                        brackets -= 1;
                    }
                    b'>' if self.depth > 0 => self.depth -= 1,
                    b'>' if self.quote == 0 && brackets == 0 && at >= 1 && last != b'"' && before(1) == b'?' => {
                        self.quote = 0;
                        state = State::Text;
                        self.tag.clear();
                    }
                    b'"' | b'\'' if at >= 1 && before(1) != b'\\' => {
                        if last == byte {
                            last = 0;
                        } else if last != b'\\' {
                            last = byte;
                        }
                        self.toggle_quote(byte, at);
                    }
                    // `<?xml` is a tag, not PHP.
                    b'l' | b'L'
                        if at > 4
                            && before(1).eq_ignore_ascii_case(&b'm')
                            && before(2).eq_ignore_ascii_case(&b'x')
                            && before(3) == b'?'
                            && before(4) == b'<' =>
                    {
                        state = State::Tag;
                        xml = true;
                    }
                    _ => {}
                },
                State::Declaration => match byte {
                    b'>' if self.depth > 0 => self.depth -= 1,
                    b'>' if self.quote != 0 => {}
                    b'>' => {
                        state = State::Text;
                        self.tag.clear();
                    }
                    b'"' | b'\'' if at != 0 && before(1) != b'\\' => self.toggle_quote(byte, at),
                    b'-' if at >= 2 && before(1) == b'-' && before(2) == b'!' => state = State::Comment,
                    b'E' | b'e' if at > 6 && text[at - 6..at].eq_ignore_ascii_case(b"doctyp") => state = State::Tag,
                    _ => {}
                },
                State::Comment => {
                    if byte == b'>' && self.quote == 0 && at >= 2 && before(1) == b'-' && before(2) == b'-' {
                        state = State::Text;
                        self.tag.clear();
                    }
                }
            }
            at += 1;
        }

        self.kept
    }

    fn hold(&mut self, byte: u8) {
        if self.allow.is_some() {
            self.tag.push(byte);
        }
    }

    fn toggle_quote(&mut self, byte: u8, at: usize) {
        if at != 0 && (self.quote == 0 || byte == self.quote) {
            self.quote = if self.quote == 0 { byte } else { 0 };
        }
    }

    /// Keeps the tag that just closed when it is one of those allowed.
    fn close_tag(&mut self) {
        let Some(allow) = self.allow else {
            return;
        };
        self.tag.push(b'>');
        if allowed_tag(&self.tag, allow) {
            self.kept.extend_from_slice(&self.tag);
        }
        self.tag.clear();
    }
}

/// `php_tag_find`: whether `<a href="">` or `</a>`, read as `<a>`, is among the allowed.
fn allowed_tag(tag: &[u8], allow: &[u8]) -> bool {
    let mut name = Vec::with_capacity(tag.len() + 1);
    let mut started = false;
    for (at, &byte) in tag.iter().enumerate() {
        let byte = byte.to_ascii_lowercase();
        match byte {
            b'<' => name.push(byte),
            b'>' | 0 => break,
            _ if byte.is_ascii_whitespace() || byte == 0x0B => {
                if started {
                    break;
                }
            }
            _ => {
                started = true;
                let closing = byte == b'/'
                    && (at.checked_sub(1).and_then(|back| tag.get(back)) == Some(&b'<')
                        || tag.get(at + 1) == Some(&b'>'));
                if !closing {
                    name.push(byte);
                }
            }
        }
    }
    name.push(b'>');

    memchr::memmem::find(allow, &name).is_some()
}

/// PHP's `strcmp`: what the C library's `memcmp` answers, or else -1, 0 or 1 as the first is shorter, as long or longer.
#[must_use]
pub fn strcmp(first: &[u8], second: &[u8]) -> i64 {
    // SAFETY: the call reads no more bytes of either text than the shorter one has.
    let order = unsafe { libc::memcmp(first.as_ptr().cast(), second.as_ptr().cast(), first.len().min(second.len())) };
    match order {
        0 => first.len().cmp(&second.len()) as i64,
        order => i64::from(order),
    }
}

/// PHP's `strncasecmp`: [`strcasecmp`] of the first `length` bytes.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 0.
pub fn strncasecmp(first: &[u8], second: &[u8], length: i64) -> Result<i64, ValueError> {
    let Ok(length) = usize::try_from(length) else {
        return Err(ValueError("strncasecmp(): Argument #3 ($length) must be greater than or equal to 0"));
    };

    Ok(strcasecmp(&first[..length.min(first.len())], &second[..length.min(second.len())]))
}

/// The side or sides `str_pad` adds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadType {
    Left = 0,
    Right = 1,
    Both = 2,
}

/// PHP's `str_pad`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty `pad`, or a `side` that is none of the three.
pub fn str_pad(text: &[u8], length: i64, pad: &[u8], side: i64) -> Result<Vec<u8>, ValueError> {
    let added = match usize::try_from(length) {
        Ok(length) if length > text.len() => length - text.len(),
        _ => return Ok(text.to_vec()),
    };
    if pad.is_empty() {
        return Err(ValueError("str_pad(): Argument #3 ($pad_string) must not be empty"));
    }
    let left = match side {
        0 => added,
        1 => 0,
        2 => added / 2,
        _ => {
            return Err(ValueError(
                "str_pad(): Argument #4 ($pad_type) must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH",
            ));
        }
    };
    let mut padded = Vec::new();
    if padded.try_reserve_exact(text.len() + added).is_err() {
        crate::throw::sharp_out_of_memory();
    }
    // Each copy after the first doubles what is written, which stays whole pads until the last.
    let fill = |padded: &mut Vec<u8>, count: usize| {
        let (start, end) = (padded.len(), padded.len() + count);
        padded.extend_from_slice(&pad[..count.min(pad.len())]);
        while padded.len() < end {
            let written = padded.len() - start;
            padded.extend_from_within(start..start + written.min(end - padded.len()));
        }
    };
    fill(&mut padded, left);
    padded.extend_from_slice(text);
    fill(&mut padded, added - left);

    Ok(padded)
}

/// PHP's `wordwrap`: breaks `text` at spaces into lines of `width` bytes, and breaks a longer word only when `cut`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty `line_break`, or a `width` of 0 that cuts.
pub fn wordwrap(text: &[u8], width: i64, line_break: &[u8], cut: bool) -> Result<Vec<u8>, ValueError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if line_break.is_empty() {
        return Err(ValueError("wordwrap(): Argument #3 ($break) must not be empty"));
    }
    if width == 0 && cut {
        return Err(ValueError(
            "wordwrap(): Argument #4 ($cut_long_words) cannot be true when argument #2 ($width) is 0",
        ));
    }
    let size = text.len();
    let (mut start, mut space) = (0, 0);
    // A width below 0 takes every byte past it, as 0 does where no word is cut.
    let width = isize::try_from(width).unwrap_or(isize::MAX);
    let reaches = |start: usize| start.saturating_add_signed(width);
    let first_break = line_break[0];
    // One byte that breaks, and no word cut, keeps the text's length.
    if line_break.len() == 1 && !cut {
        let mut wrapped = text.to_vec();
        // The byte after the last space or break. Of a word's bytes, the last one says whether it passes the line.
        let mut word = 0;
        let passes = |at: usize, start: usize| at as isize - start as isize >= width;
        for (at, &byte) in text.iter().enumerate() {
            if byte != b' ' && byte != first_break {
                continue;
            }
            if at > word && at > start && passes(at - 1, start) && start != space {
                wrapped[space] = first_break;
                start = space + 1;
            }
            if byte == first_break {
                (start, space) = (at + 1, at + 1);
            } else {
                if passes(at, start) {
                    wrapped[at] = first_break;
                    start = at + 1;
                }
                space = at;
            }
            word = at + 1;
        }
        if size > word && size > start && passes(size - 1, start) && start != space {
            wrapped[space] = first_break;
        }

        return Ok(wrapped);
    }
    let lines = usize::try_from(width).map_or(size, |width| size.checked_div(width).map_or(size, |lines| lines + 1));
    let mut wrapped = Vec::with_capacity(size + lines.saturating_mul(line_break.len()));
    let line = |wrapped: &mut Vec<u8>, from: usize, to: usize| {
        wrapped.extend_from_slice(&text[from..to]);
        wrapped.extend_from_slice(line_break);
    };
    let mut current = 0;
    while current < size {
        let special = memchr2(b' ', first_break, &text[current..]).map_or(size, |at| current + at);
        // No byte of a word changes anything before the word passes the line.
        if current < special {
            let at = if width < 0 { current } else { current.max(reaches(start)) };
            if at < special {
                if cut && start >= space {
                    line(&mut wrapped, start, at);
                    (start, space) = (at, at);
                    current = at + 1;
                    continue;
                }
                if start < space {
                    line(&mut wrapped, start, space);
                    start = space + 1;
                    space = start;
                    current = at + 1;
                    continue;
                }
            }
            current = special;
            continue;
        }
        if text[current] == first_break && text[current..].starts_with(line_break) {
            current += line_break.len();
            wrapped.extend_from_slice(&text[start..current]);
            (start, space) = (current, current);
            continue;
        }
        let long = current as isize - start as isize >= width;
        if text[current] == b' ' {
            if long {
                line(&mut wrapped, start, current);
                start = current + 1;
            }
            space = current;
        } else if long && cut && start >= space {
            line(&mut wrapped, start, current);
            (start, space) = (current, current);
        } else if long && start < space {
            line(&mut wrapped, start, space);
            start = space + 1;
            space = start;
        }
        current += 1;
    }
    if start != current {
        wrapped.extend_from_slice(&text[start.min(size)..]);
    }

    Ok(wrapped)
}

/// PHP's `strnatcmp`, or `strnatcasecmp` when `caseless`: -1, 0 or 1, with each run of digits compared as a number.
#[must_use]
pub fn natural_order(first: &[u8], second: &[u8], caseless: bool) -> i64 {
    if first.is_empty() || second.is_empty() {
        return first.len().cmp(&second.len()) as i64;
    }
    // C reads the zero that ends a string, so a byte past the end is 0 here.
    let byte = |text: &[u8], at: usize| text.get(at).copied().unwrap_or(0);
    let digit = |text: &[u8], at: usize| byte(text, at).is_ascii_digit();
    let (mut one, mut two) = (0, 0);
    while first[one] == b'0' && digit(first, one + 1) {
        one += 1;
    }
    while second[two] == b'0' && digit(second, two + 1) {
        two += 1;
    }
    loop {
        while crate::ctype::is_space(byte(first, one)) {
            one += 1;
        }
        while crate::ctype::is_space(byte(second, two)) {
            two += 1;
        }
        if digit(first, one) && digit(second, two) {
            // A run that starts with 0 is a fraction, whose first digit that differs decides. In any other the longer
            // run is larger, and the first digit that differs decides between runs of one length.
            let fraction = byte(first, one) == b'0' || byte(second, two) == b'0';
            let mut leading = std::cmp::Ordering::Equal;
            loop {
                match (digit(first, one), digit(second, two)) {
                    (false, false) => break,
                    (false, true) => return -1,
                    (true, false) => return 1,
                    (true, true) => leading = leading.then(first[one].cmp(&second[two])),
                }
                if fraction && leading.is_ne() {
                    break;
                }
                (one, two) = (one + 1, two + 1);
            }
            if leading.is_ne() {
                return leading as i64;
            }
            match (one == first.len(), two == second.len()) {
                (true, true) => return 0,
                (true, false) => return -1,
                (false, true) => return 1,
                (false, false) => {}
            }
        }
        let (mut left, mut right) = (byte(first, one), byte(second, two));
        if caseless {
            (left, right) = (left.to_ascii_uppercase(), right.to_ascii_uppercase());
        }
        if left != right {
            return left.cmp(&right) as i64;
        }
        (one, two) = (one + 1, two + 1);
        match (one >= first.len(), two >= second.len()) {
            (true, true) => return 0,
            (true, false) => return -1,
            (false, true) => return 1,
            (false, false) => {}
        }
    }
}

/// PHP's `levenshtein`: the least cost of turning `first` into `second`.
#[must_use]
pub fn levenshtein(first: &[u8], second: &[u8], insert: i64, replace: i64, delete: i64) -> i64 {
    // Each row holds the cost of turning `first`'s bytes read so far into each start of `second`.
    let mut row: Vec<i64> = (0..=second.len() as i64).map(|length| length.wrapping_mul(insert)).collect();
    for &from in first {
        let mut diagonal = row[0];
        row[0] = diagonal.wrapping_add(delete);
        for (at, &to) in second.iter().enumerate() {
            let replaced = diagonal.wrapping_add(if from == to { 0 } else { replace });
            diagonal = row[at + 1];
            row[at + 1] = replaced.min(diagonal.wrapping_add(delete)).min(row[at].wrapping_add(insert));
        }
    }

    row[second.len()]
}

/// PHP's `strrev`.
#[must_use]
pub fn strrev(text: &[u8]) -> Vec<u8> {
    text.iter().rev().copied().collect()
}

/// PHP's `str_split`: `text` cut into pieces of `length` bytes, the last holding what is left.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1.
pub fn str_split(text: &[u8], length: i64) -> Result<std::slice::Chunks<'_, u8>, ValueError> {
    let Some(length) = usize::try_from(length).ok().filter(|&length| length > 0) else {
        return Err(ValueError("str_split(): Argument #2 ($length) must be greater than 0"));
    };

    Ok(text.chunks(length))
}

/// The bytes `escaped` looks at before it decides whether one of them takes a backslash.
const BLOCK: usize = 32;

/// `text` with a backslash before each byte that `takes` one, and the byte `named` gives in its place.
#[inline]
fn escaped(text: &[u8], takes: impl Fn(u8) -> bool, named: impl Fn(u8) -> u8) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len() + text.len() / 4);
    let escape = |written: &mut Vec<u8>, text: &[u8]| {
        let mut from = 0;
        for (at, &byte) in text.iter().enumerate() {
            if takes(byte) {
                written.extend_from_slice(&text[from..at]);
                written.extend_from_slice(&[b'\\', named(byte)]);
                from = at + 1;
            }
        }
        written.extend_from_slice(&text[from..]);
    };
    let (blocks, rest) = text.as_chunks::<BLOCK>();
    for block in blocks {
        // With no early return the whole block is compared at once, so a block with nothing to escape is one copy.
        if block.iter().fold(false, |any, &byte| any | takes(byte)) {
            escape(&mut written, block);
        } else {
            written.extend_from_slice(block);
        }
    }
    escape(&mut written, rest);

    written
}

/// PHP's `addslashes`, which writes a NUL byte as `\0`.
#[must_use]
#[allow(clippy::needless_bitwise_bool, reason = "a branch a byte keeps a block from being compared at once")]
pub fn addslashes(text: &[u8]) -> Vec<u8> {
    // The compiler compares these four bytes one byte at a time, and `memchr` many.
    if memchr3(b'\'', b'"', b'\\', text).is_none() && memchr(0, text).is_none() {
        return text.to_vec();
    }

    escaped(
        text,
        |byte| (byte == 0) | (byte == b'\'') | (byte == b'"') | (byte == b'\\'),
        |byte| if byte == 0 { b'0' } else { byte },
    )
}

/// PHP's `quotemeta`.
#[must_use]
#[allow(clippy::needless_bitwise_bool, reason = "a branch a byte keeps a block from being compared at once")]
pub fn quotemeta(text: &[u8]) -> Vec<u8> {
    // `[`, `\`, `]` and `^` are one run of bytes, and `(`, `)`, `*` and `+` another.
    let takes = |byte: u8| {
        (byte == b'.') | (byte == b'?') | (byte == b'$') | (byte.wrapping_sub(b'[') < 4) | (byte.wrapping_sub(b'(') < 4)
    };

    escaped(text, takes, |byte| byte)
}

/// PHP's `stripslashes`: each backslash is dropped and the byte after it kept, `\0` as a NUL byte.
#[must_use]
pub fn stripslashes(text: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = memchr(b'\\', rest) {
        written.extend_from_slice(&rest[..at]);
        let Some(&named) = rest.get(at + 1) else {
            return written;
        };
        written.push(if named == b'0' { 0 } else { named });
        rest = &rest[at + 2..];
    }
    written.extend_from_slice(rest);

    written
}

/// PHP's `str_rot13`.
#[must_use]
pub fn str_rot13(text: &[u8]) -> Vec<u8> {
    text.iter()
        .map(|&byte| match byte {
            b'a'..=b'm' | b'A'..=b'M' => byte + 13,
            b'n'..=b'z' | b'N'..=b'Z' => byte - 13,
            _ => byte,
        })
        .collect()
}

/// PHP's `nl2br`: a break before each line's end, `\r\n` and `\n\r` being one end.
#[must_use]
pub fn nl2br(text: &[u8], xhtml: bool) -> Vec<u8> {
    let broken: &[u8] = if xhtml { b"<br />" } else { b"<br>" };
    let mut written = Vec::with_capacity(text.len() + text.len() / 4);
    let mut rest = text;
    while let Some(at) = memchr2(b'\r', b'\n', rest) {
        let pair = rest.get(at + 1).is_some_and(|&next| matches!(next, b'\r' | b'\n') && next != rest[at]);
        let end = at + 1 + usize::from(pair);
        written.extend_from_slice(&rest[..at]);
        written.extend_from_slice(broken);
        written.extend_from_slice(&rest[at..end]);
        rest = &rest[end..];
    }
    written.extend_from_slice(rest);

    written
}

/// PHP's `substr_compare` of `text` from `offset` on with `other`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 0 and for an `offset` past the text.
pub fn substr_compare(
    text: &[u8],
    other: &[u8],
    offset: i64,
    length: Option<i64>,
    caseless: bool,
) -> Result<i64, ValueError> {
    if let Some(length) = length.filter(|&length| length <= 0) {
        if length == 0 {
            return Ok(0);
        }
        return Err(ValueError("substr_compare(): Argument #4 ($length) must be greater than or equal to 0"));
    }
    let offset = if offset < 0 { offset.saturating_add(text.len() as i64).max(0) } else { offset };
    let Some(rest) = usize::try_from(offset).ok().and_then(|offset| text.get(offset..)) else {
        return Err(ValueError("substr_compare(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"));
    };
    let length = length.unwrap_or_else(|| other.len().max(rest.len()) as i64);
    if caseless { strncasecmp(rest, other, length) } else { strncmp(rest, other, length) }
}

/// Why `hex2bin` answers `false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotHex {
    OddLength,
    Digit,
}

/// PHP's `hex2bin`.
///
/// # Errors
///
/// Returns why PHP warns and answers `false`.
pub fn hex2bin(text: &[u8]) -> Result<Vec<u8>, NotHex> {
    if !text.len().is_multiple_of(2) {
        return Err(NotHex::OddLength);
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(NotHex::Digit),
    };

    text.as_chunks::<2>().0.iter().map(|&[high, low]| Ok((digit(high)? << 4) | digit(low)?)).collect()
}

/// PHP's `stristr`: [`strstr`], with ASCII letters lowered.
#[must_use]
pub fn stristr<'text>(text: &'text [u8], needle: &[u8], before_needle: bool) -> Option<&'text [u8]> {
    find_caseless(text, needle).map(|at| if before_needle { &text[..at] } else { &text[at..] })
}

/// The digit `soundex` gives each letter from A, `0` for a letter with none.
const SOUNDS: [u8; 26] = *b"01230120022455012623010202";

/// PHP's `soundex`.
#[must_use]
pub fn soundex(text: &[u8]) -> [u8; 4] {
    let mut code = *b"0000";
    let (mut written, mut last) = (0, 0);
    for letter in text.iter().filter(|byte| byte.is_ascii_alphabetic()).map(u8::to_ascii_uppercase) {
        let sound = SOUNDS[usize::from(letter - b'A')];
        if written == 0 {
            code[0] = letter;
            written = 1;
        } else if sound != b'0' && sound != last {
            code[written] = sound;
            written += 1;
        }
        last = sound;
        if written == code.len() {
            break;
        }
    }

    code
}

/// The longest line `quoted_printable_encode` writes.
const QUOTED_LINE: usize = 75;

/// PHP's `quoted_printable_encode`.
#[must_use]
pub fn quoted_printable_encode(text: &[u8]) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut written = Vec::with_capacity(text.len() + text.len() / 4);
    let mut line = 0;
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        at += 1;
        let next = text.get(at).copied().unwrap_or(0);
        if byte == b'\r' && next == b'\n' && at < text.len() {
            written.extend_from_slice(b"\r\n");
            at += 1;
            line = 0;
            continue;
        }
        if byte.is_ascii_control() || byte >= 0x80 || byte == b'=' || (byte == b' ' && next == b'\r') {
            line += 3;
            // A character of several bytes is not split between two lines.
            let needed = match byte {
                0..=0xbf | 0xf5.. => 0,
                0xc0..=0xdf => 3,
                0xe0..=0xef => 6,
                _ => 9,
            };
            if (line > QUOTED_LINE && needed == 0) || (needed != 0 && line + needed > QUOTED_LINE) {
                written.extend_from_slice(b"=\r\n");
                line = 3;
            }
            written.extend_from_slice(&[b'=', HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
        } else {
            line += 1;
            if line > QUOTED_LINE {
                written.extend_from_slice(b"=\r\n");
                line = 1;
            }
            written.push(byte);
        }
    }

    written
}

/// PHP's `quoted_printable_decode`, which reads no further than a NUL byte.
#[must_use]
pub fn quoted_printable_decode(text: &[u8]) -> Vec<u8> {
    let text = &text[..memchr(0, text).unwrap_or(text.len())];
    let digit = |at: usize| text.get(at).and_then(|&byte| char::from(byte).to_digit(16));
    let mut written = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = memchr(b'=', &text[at..]) {
        written.extend_from_slice(&text[at..at + found]);
        at += found;
        if let (Some(high), Some(low)) = (digit(at + 1), digit(at + 2)) {
            written.push(((high << 4) | low) as u8);
            at += 3;
            continue;
        }
        // A `=` with only blanks to the line's end joins the next line to it, and any other stays.
        let mut end = at + 1;
        while matches!(text.get(end), Some(b' ' | b'\t')) {
            end += 1;
        }
        match text.get(end) {
            None => at = end,
            Some(b'\r') if text.get(end + 1) == Some(&b'\n') => at = end + 2,
            Some(b'\r' | b'\n') => at = end + 1,
            Some(_) => {
                written.push(b'=');
                at += 1;
            }
        }
    }
    written.extend_from_slice(&text[at..]);

    written
}

/// PHP's `PATHINFO_ALL`.
pub const PATHINFO_ALL: i64 = 15;

/// The parts of `path` that `flags` ask of PHP's `pathinfo`, in PHP's order.
#[must_use]
pub fn pathinfo(path: &[u8], flags: i64) -> Vec<(&'static [u8], &[u8])> {
    let mut parts: Vec<(&[u8], &[u8])> = Vec::with_capacity(4);
    let folder = dirname(path, 1).unwrap_or_default();
    if flags & 1 != 0 && !folder.is_empty() {
        parts.push((b"dirname", folder));
    }
    let name = basename(path, b"");
    if flags & 2 != 0 {
        parts.push((b"basename", name));
    }
    let dot = memrchr(b'.', name);
    if flags & 4 != 0
        && let Some(dot) = dot
    {
        parts.push((b"extension", &name[dot + 1..]));
    }
    if flags & 8 != 0 {
        parts.push((b"filename", &name[..dot.unwrap_or(name.len())]));
    }

    parts
}

thread_local! {
    /// The string `strtok` cuts, and where its next token starts, or past its end once it has none.
    static CUT: RefCell<Option<(Text, usize)>> = const { RefCell::new(None) };
}

/// PHP's `strtok`, which starts on `text` or goes on with the string it started on.
pub fn strtok(text: Option<Text>, delimiters: &[u8], warn: &mut Warn<'_>) -> Option<Vec<u8>> {
    CUT.with_borrow_mut(|cut| {
        if let Some(text) = text {
            *cut = Some((text, 0));
        }
        let Some((held, next)) = cut else {
            warn("strtok(): Both arguments must be provided when starting tokenization");
            return None;
        };
        if *next >= held.len() {
            return None;
        }
        let rest = &held[*next..];
        let (start, length) = match *delimiters {
            [one] => {
                let start = rest.iter().position(|&byte| byte != one);
                (start, start.and_then(|start| memchr(one, &rest[start..])))
            }
            _ => {
                let mut delimits = [false; 256];
                for &byte in delimiters {
                    delimits[usize::from(byte)] = true;
                }
                let start = rest.iter().position(|&byte| !delimits[usize::from(byte)]);
                (start, start.and_then(|start| rest[start..].iter().position(|&byte| delimits[usize::from(byte)])))
            }
        };
        let Some(start) = start else {
            *cut = None;
            return None;
        };
        let end = length.map_or(rest.len(), |length| start + length);
        let token = rest[start..end].to_vec();
        *next += end + 1;

        Some(token)
    })
}

/// PHP's `metaphone`: how `word` sounds in English, up to `most` sounds, or all of them for 0.
#[must_use]
pub fn metaphone(word: &[u8], most: usize) -> Vec<u8> {
    // The word ends at its first NUL.
    let word = memchr(0, word).map_or(word, |end| &word[..end]);
    let raw = |at: usize| word.get(at).copied().unwrap_or(0);
    let upper = |at: usize| raw(at).to_ascii_uppercase();
    let vowel = |letter: u8| matches!(letter, b'A' | b'E' | b'I' | b'O' | b'U');
    let softens = |letter: u8| matches!(letter, b'E' | b'I' | b'Y');
    let mut sounds = Vec::with_capacity(word.len());
    let Some(mut at) = word.iter().position(u8::is_ascii_alphabetic) else {
        return sounds;
    };
    let (first, next) = (upper(at), upper(at + 1));
    let (sound, taken): (Option<u8>, usize) = match first {
        b'A' if next == b'E' => (Some(b'E'), 2),
        b'G' | b'K' | b'P' if next == b'N' => (Some(b'N'), 2),
        b'W' if next == b'R' => (Some(b'R'), 2),
        b'W' if next == b'H' || vowel(next) => (Some(b'W'), 2),
        b'X' => (Some(b'S'), 1),
        b'A' | b'E' | b'I' | b'O' | b'U' => (Some(first), 1),
        _ => (None, 0),
    };
    sounds.extend(sound);
    at += taken;
    while raw(at) != 0 && (most == 0 || sounds.len() < most) {
        let letter = upper(at);
        let back = |by: usize| at.checked_sub(by).map_or(0, upper);
        let previous = back(1);
        if !letter.is_ascii_alphabetic() || letter == previous && letter != b'C' {
            at += 1;
            continue;
        }
        let next = upper(at + 1);
        let after = if raw(at + 1) == 0 { 0 } else { upper(at + 2) };
        let third = upper(at + 3);
        let mut skipped = 0;
        let sound = match letter {
            b'B' => (previous != b'M').then_some(b'B'),
            b'C' if softens(next) => {
                if next == b'I' && after == b'A' {
                    Some(b'X')
                } else {
                    (previous != b'S').then_some(b'S')
                }
            }
            b'C' if next == b'H' => {
                skipped = 1;
                Some(b'X')
            }
            b'C' | b'Q' => Some(b'K'),
            b'D' if next == b'G' && softens(after) => {
                skipped = 1;
                Some(b'J')
            }
            b'D' => Some(b'T'),
            b'G' if next == b'H' => {
                if matches!(back(3), b'B' | b'D' | b'H') || back(4) == b'H' {
                    None
                } else {
                    skipped = 1;
                    Some(b'F')
                }
            }
            b'G' if next == b'N' => {
                let ends = !after.is_ascii_alphabetic() || after == b'E' && third == b'D';
                (!ends).then_some(b'K')
            }
            b'G' if softens(next) && previous != b'G' => Some(b'J'),
            b'G' => Some(b'K'),
            b'H' => (vowel(next) && !matches!(previous, b'C' | b'G' | b'P' | b'S' | b'T')).then_some(b'H'),
            b'K' => (previous != b'C').then_some(b'K'),
            b'P' => Some(if next == b'H' { b'F' } else { b'P' }),
            b'S' if next == b'I' && matches!(after, b'O' | b'A') => Some(b'X'),
            b'S' if next == b'H' => {
                skipped = 1;
                Some(b'X')
            }
            b'S' => Some(b'S'),
            b'T' if next == b'I' && matches!(after, b'O' | b'A') => Some(b'X'),
            b'T' if next == b'H' => {
                skipped = 1;
                Some(b'0')
            }
            b'T' => (!(next == b'C' && after == b'H')).then_some(b'T'),
            b'V' => Some(b'F'),
            b'W' | b'Y' => vowel(next).then_some(letter),
            b'X' => {
                sounds.push(b'K');
                Some(b'S')
            }
            b'Z' => Some(b'S'),
            b'F' | b'J' | b'L' | b'M' | b'N' | b'R' => Some(letter),
            _ => None,
        };
        sounds.extend(sound);
        at += 1 + skipped;
    }

    sounds
}

/// PHP's `stripcslashes`, which reads C's escapes.
#[must_use]
pub fn stripcslashes(text: &[u8]) -> Vec<u8> {
    let mut written = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(&byte) = text.get(at) {
        at += 1;
        let Some(&escaped) = text.get(at).filter(|_| byte == b'\\') else {
            written.push(byte);
            continue;
        };
        let hex = |from: usize| {
            let digits = text.get(from..).unwrap_or_default().iter().take(2);
            digits
                .map_while(|&digit| char::from(digit).to_digit(16))
                .fold((0, 0), |(value, count), digit| (value * 16 + digit, count + 1))
        };
        let simple = match escaped {
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b'a' => Some(0x07),
            b't' => Some(b'\t'),
            b'v' => Some(0x0b),
            b'b' => Some(0x08),
            b'f' => Some(0x0c),
            b'\\' => Some(b'\\'),
            _ => None,
        };
        if let Some(simple) = simple {
            written.push(simple);
            at += 1;
            continue;
        }
        if escaped == b'x' && hex(at + 1).1 > 0 {
            let (value, count) = hex(at + 1);
            written.push(value as u8);
            at += 1 + count;
            continue;
        }
        let digits = text[at..].iter().take(3).map_while(|&digit| char::from(digit).to_digit(8));
        let (value, count) = digits.fold((0, 0), |(value, count), digit| (value * 8 + digit, count + 1));
        if count > 0 {
            written.push(value as u8);
            at += count;
        } else {
            written.push(escaped);
            at += 1;
        }
    }

    written
}

/// PHP's `utf8_encode`: each byte of ISO-8859-1 in UTF-8.
#[must_use]
pub fn utf8_encode(text: &[u8]) -> Vec<u8> {
    text.iter().map(|&byte| char::from(byte)).collect::<String>().into_bytes()
}

/// PHP's `utf8_decode`: UTF-8 in ISO-8859-1, `?` for what it can't hold.
#[must_use]
pub fn utf8_decode(text: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let (character, next) =
            if text[at].is_ascii() { (Some(u32::from(text[at])), at + 1) } else { crate::html::utf8_char(text, at) };
        decoded.push(character.and_then(|character| u8::try_from(character).ok()).unwrap_or(b'?'));
        at = next;
    }

    decoded
}
