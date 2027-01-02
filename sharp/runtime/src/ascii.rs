//! The text functions of a `string` each byte of which is a character, and what they share with any UTF-8 `string`. A
//! text that stays as it is comes back as another holder of itself.

use crate::value::Chars;
use crate::value::Text;

/// What PHP's `mb_trim` takes off an ASCII text by default.
const BLANK: u128 = 1 | (1 << 0x20) | (0b11111 << 9);

/// The text in upper case or in lower case. Each byte of it is ASCII.
#[must_use]
pub fn cased(text: &Text, upper: bool) -> Text {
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
    let mut inside = false;

    Text::written(text.len(), |place| {
        for (place, &byte) in place.iter_mut().zip(text.iter()) {
            *place = if inside { byte.to_ascii_lowercase() } else { byte.to_ascii_uppercase() };
            // Unicode's `Case_Ignorable`, as the `'` of `it's`, leaves a word open.
            inside = match byte {
                b'\'' | b'.' | b':' | b'^' | b'`' => inside,
                _ => byte.is_ascii_alphabetic(),
            };
        }
    })
    .known_ascii()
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
