//! ext/standard/string.c and crc32.c.

use std::borrow::Cow;
use std::mem::MaybeUninit;

use memchr::memchr;
use memchr::memchr_iter;
use memchr::memchr2;
use memchr::memchr3;
use memchr::memmem;
use memchr::memrchr;
use memchr::memrchr_iter;

use crate::ValueError;
use crate::Warn;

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
pub fn str_contains(text: &[u8], needle: &[u8]) -> bool {
    find(text, needle).is_some()
}

/// How many places that start as `needle` does a search tries before it takes a linear one.
const TRIES: usize = 64;

/// Where `needle` first starts in `text`: at the places its first byte is, which are few in most texts.
fn find(text: &[u8], needle: &[u8]) -> Option<usize> {
    let [first, .., last] = *needle else {
        return needle.first().map_or(Some(0), |&byte| memchr(byte, text));
    };
    let starts = text.len().checked_sub(needle.len())? + 1;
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
    text.starts_with(prefix)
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
        None => cut_start(cut_end(text, is_space), is_space),
        Some(characters) => {
            let mask = mask(characters, warn);
            let taken = |byte: u8| mask[usize::from(byte)];
            cut_start(cut_end(text, taken), taken)
        }
    }
}

/// What `trim` takes away when it is given no characters.
const SPACES: [bool; 256] = {
    let mut spaces = [false; 256];
    spaces[b' ' as usize] = true;
    spaces[b'\n' as usize] = true;
    spaces[b'\r' as usize] = true;
    spaces[b'\t' as usize] = true;
    spaces[0x0B] = true;
    spaces[0] = true;

    spaces
};

fn is_space(byte: u8) -> bool {
    SPACES[usize::from(byte)]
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
    text.ends_with(suffix)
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
    let separators = pieces.len().saturating_sub(1) * separator.len();
    let mut joined = Vec::with_capacity(pieces.iter().map(|piece| piece.len()).sum::<usize>() + separators);
    for (at, piece) in pieces.iter().enumerate() {
        if at > 0 {
            match *separator {
                [byte] => joined.push(byte),
                _ => joined.extend_from_slice(separator),
            }
        }
        joined.extend_from_slice(piece);
    }

    joined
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

/// PHP's `strrpos` with no offset: where `needle` last starts in `text`.
#[must_use]
pub fn strrpos(text: &[u8], needle: &[u8]) -> Option<i64> {
    let found = match *needle {
        [] => Some(text.len()),
        [byte] => memrchr(byte, text),
        [first, ..] => rfind(text, needle, first),
    };

    found.map(|at| at as i64)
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
    let mut text = Cow::Borrowed(subject);
    for (at, needle) in search.iter().enumerate().filter(|(_, needle)| !needle.is_empty()) {
        let replacement = replace.get(at).copied().unwrap_or_default();
        let replaced = match **needle {
            [byte] => replaced(&text, memchr_iter(byte, &text), 1, replacement),
            _ => replaced(&text, memmem::find_iter(&text, needle), needle.len(), replacement),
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
) -> Option<Vec<u8>> {
    let count = found.clone().count();
    if count == 0 {
        return None;
    }
    let mut replaced = Vec::with_capacity(text.len() - count * length + count * replacement.len());
    let mut start = 0;
    for at in found {
        replaced.extend_from_slice(&text[start..at]);
        replaced.extend_from_slice(replacement);
        start = at + length;
    }
    replaced.extend_from_slice(&text[start..]);

    Some(replaced)
}

/// PHP's `strtr` of bytes: each byte of `from` gives way to the byte at its place in `to`, as far as both reach.
#[must_use]
pub fn strtr(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let pairs = from.len().min(to.len());
    let (from, to) = (&from[..pairs], &to[..pairs]);
    if pairs <= COMPARED_PAIRS && text.len() >= 64 {
        return strtr_compared(text, from, to);
    }
    let mut table: [u8; 256] = std::array::from_fn(|byte| byte as u8);
    for (&from, &to) in from.iter().zip(to) {
        table[usize::from(from)] = to;
    }

    text.iter().map(|&byte| table[usize::from(byte)]).collect()
}

/// The most pairs `strtr` compares with each byte, past which its table is faster.
const COMPARED_PAIRS: usize = 8;

/// `strtr` of a few pairs, which compares 32 bytes at a time with each. The compiler does that in vectors on every
/// processor, where a table takes one byte at a time.
#[inline(never)]
fn strtr_compared(text: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let changed_byte =
        |byte: u8| from.iter().zip(to).fold(byte, |changed, (&from, &to)| if byte == from { to } else { changed });
    let mut changed = Vec::with_capacity(text.len());
    let (written, tail) = changed.spare_capacity_mut()[..text.len()].as_chunks_mut::<32>();
    let (blocks, rest) = text.as_chunks::<32>();
    for (written, block) in written.iter_mut().zip(blocks) {
        let mut bytes = *block;
        for (&from, &to) in from.iter().zip(to) {
            for (byte, &read) in bytes.iter_mut().zip(block) {
                *byte = if read == from { to } else { *byte };
            }
        }
        *written = bytes.map(MaybeUninit::new);
    }
    for (written, &byte) in tail.iter_mut().zip(rest) {
        written.write(changed_byte(byte));
    }
    // SAFETY: the two loops wrote each of the first `text.len()` bytes.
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
    // A byte takes 4 at the most, as PHP allocates, and each write is 2 wide.
    let mut escaped: Vec<u8> = Vec::with_capacity(text.len() * 4 + 1);
    let start = escaped.as_mut_ptr();
    let mut end = start;
    let mut push = |pair: [u8; 2], count: usize| {
        // SAFETY: a byte of `text` moves `end` 4 at the most, and the capacity holds 1 more.
        unsafe { end.cast::<[u8; 2]>().write(pair) };
        // SAFETY: as above.
        end = unsafe { end.add(count) };
    };
    for &byte in text {
        let listed = mask[usize::from(byte)];
        if !listed || matches!(byte, b' '..=b'~') {
            // One write for both, where an unlisted byte keeps the first alone.
            push([if listed { b'\\' } else { byte }, byte], 1 + usize::from(listed));
            continue;
        }
        match byte {
            b'\n' => push(*b"\\n", 2),
            b'\t' => push(*b"\\t", 2),
            b'\r' => push(*b"\\r", 2),
            0x07 => push(*b"\\a", 2),
            0x0B => push(*b"\\v", 2),
            0x08 => push(*b"\\b", 2),
            0x0C => push(*b"\\f", 2),
            _ => {
                push([b'\\', b'0' + (byte >> 6)], 2);
                push([b'0' + ((byte >> 3) & 7), b'0' + (byte & 7)], 2);
            }
        }
    }
    // SAFETY: every byte up to `end` was written.
    let length = unsafe { end.offset_from_unsigned(start) };
    // SAFETY: as above.
    unsafe { escaped.set_len(length) };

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
    // The answer is in the low 32 bits.
    i64::from(crc_fast::checksum(crc_fast::CrcAlgorithm::Crc32IsoHdlc, text) as u32)
}
