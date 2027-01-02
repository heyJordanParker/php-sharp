//! The text functions of a UTF-8 `string` that holds characters of more than one byte, which count characters from its
//! start.
//!
//! A long text that is asked a second time gets an index of the byte where every 32nd character starts, as Swift keeps
//! the breadcrumbs of a `String`. So a loop over its characters reads a few bytes for each one, and never the text from
//! its start again. A thread keeps the indexes of the last few texts alone.

use std::cell::RefCell;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use memchr::memmem;

use crate::value::Text;

/// The characters from one place of an index to the next, and the bytes read at once.
const EVERY: usize = 32;

/// The bytes from which a text gets an index.
const LONG: usize = 256;

/// Where the characters of a text start.
struct Index {
    /// Where the object of the text is.
    text: usize,
    /// What [`FREED`] said of the place as the index was made.
    freed: u64,
    /// The characters of the text.
    length: usize,
    /// The byte where each character starts that [`EVERY`] divides the number of.
    starts: Vec<u32>,
}

thread_local! {
    static INDEXES: RefCell<[Option<Index>; 4]> = const { RefCell::new([const { None }; 4]) };
}

/// How many texts that had an index were freed, by the place they were at. A text that is made where one was has the
/// same place and another count, so no thread takes the index of the one for the other's.
static FREED: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];

/// The count of the place of a text. Two objects are at least 16 bytes apart.
fn freed(text: usize) -> &'static AtomicU64 {
    &FREED[(text >> 4) % FREED.len()]
}

/// Says that the text at the place, which had an index, is gone.
pub(crate) fn forget(text: usize) {
    freed(text).fetch_add(1, Ordering::Relaxed);
}

/// Whether a character starts with the byte.
const fn starts(byte: u8) -> bool {
    byte as i8 >= -64
}

/// How many characters start in the bytes.
fn count(bytes: &[u8]) -> usize {
    // Counted in bytes of at most 255, which the compiler adds many at a time.
    bytes
        .chunks(255)
        .map(|chunk| usize::from(chunk.iter().fold(0, |count, &byte| count + u8::from(starts(byte)))))
        .sum()
}

/// Where the character `further` ones after the one at `from` starts, which is the end just past the last one, or none
/// past that.
fn step(bytes: &[u8], from: usize, mut further: usize) -> Option<usize> {
    let mut at = from;
    while further > EVERY
        && let Some(block) = bytes[at..].first_chunk::<EVERY>()
    {
        further -= count(block);
        at += EVERY;
    }
    // The blocks may have ended inside a character, whose rest counts for nothing.
    for (place, _) in bytes[at..].iter().enumerate().filter(|(_, byte)| starts(**byte)) {
        if further == 0 {
            return Some(at + place);
        }
        further -= 1;
    }

    (further == 0).then_some(bytes.len())
}

impl Index {
    fn of(text: &Text) -> Self {
        let mut made = Self {
            text: text.place(),
            freed: freed(text.place()).load(Ordering::Relaxed),
            length: 0,
            starts: Vec::with_capacity(text.len() / EVERY / 2 + 1),
        };
        for (block, bytes) in text.chunks(EVERY).enumerate() {
            let next = made.length.next_multiple_of(EVERY);
            let after = made.length + count(bytes);
            // A block holds at most as many characters as one place stands for, so at most one place is in it.
            if next < after
                && let Some((place, _)) =
                    bytes.iter().enumerate().filter(|(_, byte)| starts(**byte)).nth(next - made.length)
            {
                made.starts.push((block * EVERY + place) as u32);
            }
            made.length = after;
        }

        made
    }

    fn is_of(&self, text: &Text) -> bool {
        self.text == text.place() && self.freed == freed(self.text).load(Ordering::Relaxed)
    }
}

/// What `read` gives of the text's index, or `plain` where the text has none: it is short, or was asked for the first
/// time.
fn walked<R>(text: &Text, read: impl FnOnce(&Index) -> R, plain: impl FnOnce() -> R) -> R {
    if text.len() < LONG || text.len() > u32::MAX as usize || !text.asked() {
        return plain();
    }
    let slot = (text.place() >> 4) % 4;

    INDEXES.with(|indexes| {
        let mut indexes = indexes.borrow_mut();
        let kept = indexes[slot].take_if(|index| index.is_of(text));
        let index = kept.unwrap_or_else(|| {
            text.index();
            Index::of(text)
        });

        read(indexes[slot].insert(index))
    })
}

/// PHP's `mb_strlen` of a UTF-8 text.
#[must_use]
pub fn length(text: &Text) -> usize {
    walked(text, |index| index.length, || count(text))
}

/// The byte where the character starts, which is the text's end for the one just past its last, or none past that.
fn byte_of(text: &Text, character: usize) -> Option<usize> {
    walked(
        text,
        |index| {
            if character >= index.length {
                return (character == index.length).then_some(text.len());
            }

            step(text, index.starts[character / EVERY] as usize, character % EVERY)
        },
        || step(text, 0, character),
    )
}

/// How many characters start before the byte.
fn character_of(text: &Text, byte: usize) -> usize {
    walked(
        text,
        |index| {
            let places = index.starts.partition_point(|&start| (start as usize) < byte);
            let Some(last) = places.checked_sub(1) else {
                return 0;
            };

            last * EVERY + count(&text[index.starts[last] as usize..byte])
        },
        || count(&text[..byte]),
    )
}

/// PHP's `mb_substr` of a UTF-8 text.
#[must_use]
pub fn substr(text: &Text, start: i64, length: i64) -> Text {
    let total = if start < 0 || length < 0 { self::length(text) } else { 0 };
    let from = usize::try_from(start).unwrap_or_else(|_| total.saturating_sub(start.unsigned_abs() as usize));
    let taken = usize::try_from(length)
        .unwrap_or_else(|_| total.saturating_sub(from).saturating_sub(length.unsigned_abs() as usize));
    let Some(first) = byte_of(text, from) else {
        return Text::copied(b"");
    };
    // The end of a short run is a few bytes on.
    let end = if taken <= EVERY { step(text, first, taken) } else { byte_of(text, from.saturating_add(taken)) };
    let part = &text[first..end.unwrap_or(text.len())];

    if part.len() == text.len() { text.clone() } else { Text::of_json(part, part.is_ascii()) }
}

/// PHP's `mb_strpos` of a UTF-8 text, or `mb_strrpos` with `last`, or none where they give `false` or throw.
#[must_use]
pub fn position(text: &Text, needle: &[u8], offset: i64, last: bool) -> Option<usize> {
    let from = match usize::try_from(offset) {
        Ok(from) => from,
        Err(_) => length(text).checked_sub(offset.unsigned_abs() as usize)?,
    };
    let start = byte_of(text, from)?;
    if text.len() < needle.len() {
        return None;
    }
    let found = if !last {
        crate::string::find(&text[start..], needle).map(|at| start + at)
    } else if offset >= 0 {
        memmem::rfind(&text[start..], needle).map(|at| start + at)
    } else {
        // The last one may start at the offset, so as many characters as it has after that are read.
        let end = step(text, start, count(needle)).unwrap_or(text.len());
        memmem::rfind(&text[..end], needle)
    };

    found.map(|at| character_of(text, at))
}
