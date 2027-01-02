//! The text functions of a `string` each byte of which is a character, and what they share with any UTF-8 `string`. A
//! text that stays as it is comes back as another holder of itself.

use crate::value::Chars;
use crate::value::Text;
use crate::value::bytes_rank;
use crate::value::rank_bytes;

/// What PHP's `mb_trim` takes off an ASCII text by default.
const BLANK: u128 = 1 | (1 << 0x20) | (0b11111 << 9);

/// 1 in each of eight bytes.
const EACH: u64 = u64::MAX / 0xFF;

/// A byte's high bit, in each of eight bytes.
const HIGH: u64 = EACH * 0x80;

/// The high bit of each of eight ASCII bytes that is at least `from`. No sum reaches the next byte.
#[inline]
fn at_least(bytes: u64, from: u8) -> u64 {
    (bytes + EACH * u64::from(0x80 - from)) & HIGH
}

/// [`bytes_rank`] of eight ASCII bytes, their letters in upper case or in lower case.
#[inline]
fn cased_rank(bytes: u64, upper: bool) -> u64 {
    let from = if upper { b'a' } else { b'A' };
    let letters = at_least(bytes, from) & !at_least(bytes, from + 26);

    // The bit that a letter's two cases differ by.
    bytes ^ (letters >> 2)
}

/// [`cased`] of 16 bytes or fewer, or none where nothing changes. They are read as the first and the last ones, which may
/// overlap and then change the same.
#[inline]
fn cased_short(text: &[u8], upper: bool) -> Option<Text> {
    let length = text.len();
    let mut changed = [0; 16];
    if let (Some(first), Some(last)) = (text.first_chunk::<8>(), text.last_chunk::<8>()) {
        let (first, last) = (bytes_rank(*first), bytes_rank(*last));
        let (begins, ends) = (cased_rank(first, upper), cased_rank(last, upper));
        if begins == first && ends == last {
            return None;
        }
        changed[..8].copy_from_slice(&rank_bytes(begins));
        changed[length - 8..length].copy_from_slice(&rank_bytes(ends));
    } else {
        let bytes = match (text.first_chunk::<4>(), text.last_chunk::<4>()) {
            (Some(&[a, b, c, d]), Some(&[e, f, g, h])) => [a, b, c, d, e, f, g, h],
            _ => [0, 1, 2, 0, 0, 0, 0, 0].map(|at: usize| text.get(at).copied().unwrap_or_default()),
        };
        let bytes = bytes_rank(bytes);
        let cased = cased_rank(bytes, upper);
        if cased == bytes {
            return None;
        }
        let [begins @ .., _, _, _, _] = rank_bytes(cased);
        changed[..4].copy_from_slice(&begins);
        if length > 4 {
            changed[length - 4..length].copy_from_slice(&rank_bytes(cased)[4..]);
        }
    }

    Some(Text::copied(&changed[..length]).known_ascii())
}

/// The text in upper case or in lower case. Each byte of it is ASCII.
#[must_use]
pub fn cased(text: &Text, upper: bool) -> Text {
    if text.len() <= 16 {
        return cased_short(text, upper).unwrap_or_else(|| text.clone());
    }
    let changes = |byte: &u8| if upper { byte.is_ascii_lowercase() } else { byte.is_ascii_uppercase() };
    // Read without an early end, so the compiler reads many bytes at a time.
    if !text.iter().fold(false, |found, byte| found | changes(byte)) {
        return text.clone();
    }

    Text::written(text.len(), |place| {
        let other = |&byte: &u8| byte ^ (u8::from(changes(&byte)) << 5);
        place.iter_mut().zip(text.iter()).for_each(|(place, byte)| *place = other(byte));
    })
    .known_ascii()
}

/// The text with each word's first letter in upper case and its others in lower case. Each byte of it is ASCII.
#[must_use]
pub fn titled(text: &Text) -> Text {
    let is = |bytes: u64, one: u8| !((bytes ^ (EACH * u64::from(one))) + EACH * 0x7F) & HIGH;
    let (words, _) = text.as_chunks::<8>();
    let mut inside = false;

    Text::written(text.len(), |place| {
        let mut at = 0;
        for word in words {
            let bytes = bytes_rank(*word);
            // Unicode's `Case_Ignorable`, as the `'` of `it's`, leaves a word open.
            let open = b"'.:^`".iter().fold(0, |found, &one| found | is(bytes, one));
            if open == 0 {
                let small = bytes | (EACH * 0x20);
                let letters = at_least(small, b'a') & !at_least(small, b'{');
                // A letter starts a word where the byte before it, which stands above it, is none.
                let starts = letters & !((letters >> 8) | (u64::from(inside) << 63));
                let titled = (bytes | (letters >> 2)) ^ (starts >> 2);
                place[at..at + 8].copy_from_slice(&rank_bytes(titled));
                inside = letters & 0x80 != 0;
            } else {
                titled_slowly(word, &mut place[at..at + 8], &mut inside);
            }
            at += 8;
        }
        titled_slowly(&text[at..], &mut place[at..], &mut inside);
    })
    .known_ascii()
}

/// [`titled`] of bytes that `inside` says go on with a word.
fn titled_slowly(bytes: &[u8], place: &mut [u8], inside: &mut bool) {
    for (place, &byte) in place.iter_mut().zip(bytes) {
        *place = if *inside { byte.to_ascii_lowercase() } else { byte.to_ascii_uppercase() };
        *inside = match byte {
            b'\'' | b'.' | b':' | b'^' | b'`' => *inside,
            _ => byte.is_ascii_alphabetic(),
        };
    }
}

/// The text with its first character in upper case or in lower case, or none where that character is not ASCII.
#[must_use]
pub fn first_cased(text: &Text, upper: bool) -> Option<Text> {
    let &first = text.first().filter(|first| first.is_ascii())?;
    let changed = if upper { first.to_ascii_uppercase() } else { first.to_ascii_lowercase() };
    if changed == first {
        return Some(text.clone());
    }

    let changed = Text::written(text.len(), |place| {
        place.copy_from_slice(text);
        place[0] = changed;
    });

    Some(if text.ascii() { changed.known_ascii() } else { changed })
}

/// The text without the `characters` at its start, its end or both, or none where a character of either that matters
/// here is not ASCII. Without `characters` it takes off what PHP's `mb_trim` does.
#[must_use]
pub fn trimmed(text: &Text, characters: Option<&[u8]>, start: bool, end: bool) -> Option<Text> {
    let taken = match characters {
        // Past ASCII there are more blanks, so the whole text has to be.
        None => text.ascii().then_some(BLANK)?,
        // No byte of a longer character is one of these.
        Some(characters) if characters.is_ascii() => {
            text.utf8()?;
            characters.iter().fold(0, |taken, &character| taken | (1 << character))
        }
        Some(_) => return None,
    };
    let goes = |byte: u8| byte < 0x80 && (taken >> byte) & 1 != 0;
    let from = if start { text.iter().position(|&byte| !goes(byte)).unwrap_or(text.len()) } else { 0 };
    let to = if end {
        text[from..].iter().rposition(|&byte| !goes(byte)).map_or(from, |last| from + last + 1)
    } else {
        text.len()
    };

    Some(part(text, from, to))
}

/// The bytes of the text from `from` to `to`.
#[must_use]
pub fn part(text: &Text, from: usize, to: usize) -> Text {
    if to - from == text.len() { text.clone() } else { text.part(&text[from..to]) }
}

/// The text made `width` characters long with `pad` at its start or its end, or none where either is not ASCII.
#[must_use]
pub fn padded(text: &Text, width: i64, pad: &Text, at_start: bool) -> Option<Text> {
    if pad.is_empty() || !text.ascii() || !pad.ascii() {
        return None;
    }
    let Some(missing) =
        usize::try_from(width).ok().and_then(|width| width.checked_sub(text.len())).filter(|&more| more > 0)
    else {
        return Some(text.clone());
    };

    Some(
        Text::written(text.len() + missing, |place| {
            let (padding, kept) = if at_start {
                place.split_at_mut(missing)
            } else {
                let (kept, padding) = place.split_at_mut(text.len());

                (padding, kept)
            };
            kept.copy_from_slice(text);
            match **pad {
                [byte] => padding.fill(byte),
                _ => padding.iter_mut().zip(pad.iter().cycle()).for_each(|(place, &byte)| *place = byte),
            }
        })
        .known_ascii(),
    )
}
