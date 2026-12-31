//! Where the characters stand in a text of which some take more than one byte.
//!
//! Code reads such a text by the numbers of its characters, as `text.substring(at, at + 1)` in a loop does. Counting them
//! from the start each time takes longer the further the loop is. So each thread holds the texts it looked into last, with
//! how many characters each has, and marks where some of them stand once the walks to them add up to the whole text.

use std::cell::RefCell;

use super::Text;
use crate::string::find;

/// A text of fewer bytes is counted anew each time.
const LEAST: usize = 128;

/// How many texts a thread holds.
const HELD: usize = 4;

/// How many characters stand between two marks.
const EVERY: usize = 64;

struct Known {
    text: Text,
    characters: usize,
    /// How many characters were passed on the way to others.
    walked: usize,
    /// Where each character stands whose number is a multiple of [`EVERY`].
    marks: Vec<usize>,
}

thread_local! {
    /// The text that was looked into last comes last.
    static KNOWN: RefCell<Vec<Known>> = const { RefCell::new(Vec::new()) };
}

/// Whether a character starts with the byte.
const fn starts(byte: u8) -> bool {
    byte & 0xC0 != 0x80
}

fn count(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| starts(**byte)).count()
}

/// Where the character stands that comes `characters` after the one at the start of the bytes, or their end.
fn after(bytes: &[u8], characters: usize) -> usize {
    let (mut at, mut left) = (0, characters);
    while let Some(next) = bytes.get(at..at + 32) {
        let found = count(next);
        if found > left {
            break;
        }
        left -= found;
        at += 32;
    }

    bytes[at..]
        .iter()
        .enumerate()
        .filter(|(_, byte)| starts(**byte))
        .nth(left)
        .map_or(bytes.len(), |(place, _)| at + place)
}

/// Where the character stands that comes `characters` before the end of the bytes, one of them at least.
fn before(bytes: &[u8], characters: usize) -> usize {
    bytes.iter().enumerate().rev().filter(|(_, byte)| starts(**byte)).nth(characters - 1).map_or(0, |(place, _)| place)
}

impl Known {
    fn new(text: Text, characters: usize) -> Self {
        Self { text, characters, walked: 0, marks: Vec::new() }
    }

    /// Whether to walk past so many characters, and not to a mark near the one that is looked for.
    fn walks(&mut self, characters: usize) -> bool {
        if !self.marks.is_empty() {
            return false;
        }
        self.walked += characters;
        if characters <= EVERY || self.walked <= self.characters {
            return true;
        }
        let starts = self.text.iter().enumerate().filter(|(_, byte)| starts(**byte));
        self.marks = starts.step_by(EVERY).map(|(place, _)| place).collect();

        false
    }

    /// Where the character of the number stands, or the end of the text.
    fn place(&mut self, character: usize) -> usize {
        let Some(left) = self.characters.checked_sub(character).filter(|left| *left > 0) else {
            return self.text.len();
        };
        if self.walks(character.min(left)) {
            return if character <= left { after(&self.text, character) } else { before(&self.text, left) };
        }
        let mark = self.marks[character / EVERY];

        mark + after(&self.text[mark..], character % EVERY)
    }

    /// The number of the character at the place.
    fn character(&mut self, place: usize) -> usize {
        if self.walks(place) {
            return count(&self.text[..place]);
        }
        let marks = self.marks.partition_point(|mark| *mark <= place) - 1;

        marks * EVERY + count(&self.text[self.marks[marks]..place])
    }
}

/// Gives `look` what is known of the text, which is UTF-8. `characters` counts them where nothing is known yet.
fn known<R>(text: &Text, characters: impl FnOnce() -> usize, look: impl FnOnce(&mut Known) -> R) -> R {
    if text.len() < LEAST {
        return look(&mut Known::new(text.clone(), characters()));
    }

    KNOWN.with_borrow_mut(|held| {
        match held.iter().rposition(|known| known.text.same_object(text)) {
            Some(at) if at + 1 == held.len() => {}
            Some(at) => held[at..].rotate_left(1),
            None => {
                if held.len() == HELD {
                    drop(held.remove(0));
                }
                held.push(Known::new(text.clone(), characters()));
            }
        }
        let last = held.len() - 1;

        look(&mut held[last])
    })
}

/// How many characters the text has, which is UTF-8.
pub(crate) fn characters(text: &Text) -> usize {
    if text.len() < LEAST {
        return count(text);
    }

    known(text, || count(text), |known| known.characters)
}

/// The `count` characters from the one of the number `start` on, or as many as there are, of a text that is UTF-8.
pub(crate) fn part(text: &Text, start: usize, length: usize) -> Text {
    let (bytes, characters) = known(
        text,
        || count(text),
        |known| {
            let end = start.saturating_add(length).min(known.characters);
            let first = known.place(start.min(end));
            let last = if end - start.min(end) <= EVERY {
                first + after(&known.text[first..], end - start.min(end))
            } else {
                known.place(end)
            };

            (first..last, end - start.min(end))
        },
    );
    let part = text.part(&text[bytes]);
    part.keep_utf8(characters);
    if part.len() >= LEAST && part.len() > characters {
        known(&part, || characters, |_| ());
    }

    part
}

/// The number of the character from which on `other` first stands in the text, from the one of the number `start` on.
/// Both are UTF-8, and the text has as many characters.
pub(crate) fn first(text: &Text, other: &[u8], start: usize) -> Option<usize> {
    known(
        text,
        || count(text),
        |known| {
            let from = known.place(start);
            let found = find(&known.text[from..], other)?;
            if found <= LEAST {
                return Some(start + count(&known.text[from..from + found]));
            }

            Some(known.character(from + found))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::Text;
    use super::characters;
    use super::first;
    use super::part;

    #[test]
    fn a_wide_text_is_read_by_the_numbers_of_its_characters() {
        for (words, word) in [(3, "né "), (40, "é"), (90, "漢字 word "), (300, "a😀b")] {
            let whole: Vec<char> =
                (0..words).flat_map(|at| format!("{word}{at}").chars().collect::<Vec<_>>()).collect();
            let text = Text::new(whole.iter().collect::<String>().into_bytes());
            assert_eq!(characters(&text), whole.len());
            let mut seed = 7usize;
            for _ in 0..4_000 {
                seed = seed * 16_807 % 2_147_483_647;
                let (start, length) = (seed % (whole.len() + 1), seed / 1024 % (whole.len() + 9));
                let end = (start + length).min(whole.len());
                let cut = part(&text, start, length);
                assert_eq!(*cut, *whole[start..end].iter().collect::<String>().into_bytes());
                assert_eq!(characters(&cut), end - start);
                let wanted = whole[start..].iter().position(|one| *one == '7').map(|at| start + at);
                assert_eq!(first(&text, b"7", start), wanted);
            }
        }
    }
}
