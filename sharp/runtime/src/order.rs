//! Puts the values of a `List` in order by numbers that stand for what the values are compared by.
//!
//! A sort that looks at two values at a time reads both from wherever they are, again and again. Compiled code reads what
//! the values are compared by once instead, one key after another, and each goes into one word for each value: how often
//! each value of a key can occur says how much of the word it takes. The words in order are then the values in order, but
//! for those whose keys had no room, which the program's own comparison orders.

use std::mem::ManuallyDrop;

use crate::value::List;
use crate::value::Text;
use crate::value::word_of;

/// What `how` says of a key, as compiled code passes it.
const DESCENDING: i64 = 1;
const TEXT: i64 = 2;
/// The key is compared by its difference, which throws where that is no `int`.
const DIFFERENCE: i64 = 4;

/// What follows the words: how many numbers of the next key each still has room for, whether the words hold all of each
/// key so far, and whether the texts of the last key go on after its bytes.
const ROOM: usize = 0;
const EXACT: usize = 1;
const GOES_ON: usize = 2;
const NOTES: usize = 3;

const BYTES: usize = size_of::<u64>();

/// The words of `count` values, with room for the place of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_order_start(count: usize) -> List<i64> {
    let mut words = vec![0; count + NOTES];
    words[count + ROOM] = (1u64 << 63 >> places(count)) as i64;
    words[count + EXACT] = 1;

    List::new(words)
}

/// The bits of a place among `count` values.
const fn places(count: usize) -> u32 {
    usize::BITS - count.leading_zeros()
}

/// The eight bytes of the text from `at` on, as a number that says how they are ordered.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_order(text: ManuallyDrop<Text>, at: usize) -> i64 {
    word_of(&text, at).swap_bytes() as i64
}

/// Puts a key of each value into its word.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_order_key(
    mut words: ManuallyDrop<List<i64>>,
    keys: ManuallyDrop<List<i64>>,
    how: i64,
) -> List<i64> {
    words.change(|words| {
        let (words, notes) = words.split_at_mut(keys.len());
        let mut key =
            Key { words, room: notes[ROOM] as u64, exact: notes[EXACT] != 0, descending: how & DESCENDING != 0 };
        if how & TEXT == 0 {
            key.int(&keys, how & DIFFERENCE != 0);
        } else {
            key.text(&keys);
        }
        (notes[ROOM], notes[EXACT]) = (key.room as i64, i64::from(key.exact));
        notes[GOES_ON] = i64::from(key.room > 1 && keys.iter().any(|key| key & 0xFF != 0));
    });

    List::clone(&words)
}

/// Whether the next bytes of the texts that are the last key can tell more of the values apart.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_order_goes_on(words: ManuallyDrop<List<i64>>) -> bool {
    words[words.len() - NOTES + GOES_ON] != 0
}

/// The places of the values in order. Where the words of a value and of the one before it are the same, and don't say
/// all there is to compare, its place is below zero, as `!place`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_order_places(mut words: ManuallyDrop<List<i64>>, whole: bool) -> List<i64> {
    words.change(|words| {
        let count = words.len() - NOTES;
        let tells_all = whole && words[count + EXACT] != 0;
        words.truncate(count);
        let bits = places(count);
        for (place, word) in words.iter_mut().enumerate() {
            *word = (*word << bits) | place as i64;
        }
        words.sort_unstable();
        let mut before = -1;
        for word in words {
            let (key, place) = (*word >> bits, *word & ((1 << bits) - 1));
            *word = if key == before && !tells_all { !place } else { place };
            before = key;
        }
    });

    List::clone(&words)
}

/// One key of each value, on its way into the words.
struct Key<'all> {
    words: &'all mut [i64],
    room: u64,
    exact: bool,
    descending: bool,
}

impl Key<'_> {
    fn int(&mut self, keys: &[i64], is_difference: bool) {
        let ends = keys.iter().fold((i64::MAX, i64::MIN), |(least, most), key| (least.min(*key), most.max(*key)));
        let (least, most) = ends;
        let range = most.abs_diff(least);
        if is_difference && i64::try_from(range).is_err() {
            (self.room, self.exact) = (1, false);
            return;
        }
        let descending = self.descending;
        self.add(range, |at| if descending { most.abs_diff(keys[at]) } else { keys[at].abs_diff(least) });
    }

    /// Puts the bytes of the texts in one by one, where each takes the room that the different ones there need.
    fn text(&mut self, keys: &[i64]) {
        self.exact = false;
        let first = keys.first().copied().unwrap_or(0);
        let differing = keys.iter().fold(0, |differing, key| differing | (key ^ first));
        for at in (0..BYTES).rev() {
            let byte = |key: i64| (key >> (at * BYTES)) as usize & 0xFF;
            if byte(differing) == 0 || self.room <= 1 {
                continue;
            }
            let mut ranks = [0u8; 256];
            for key in keys {
                ranks[byte(*key)] = 1;
            }
            let mut most = 0u8;
            let mut next = 0u8;
            for rank in &mut ranks {
                if std::mem::replace(rank, next) != 0 {
                    most = next;
                    next = next.wrapping_add(1);
                }
            }
            let descending = self.descending;
            self.add(u64::from(most), |at| {
                let rank = ranks[byte(keys[at])];

                u64::from(if descending { most - rank } else { rank })
            });
        }
    }

    /// Adds a digit from 0 to `most` to each word, or what there is room for of it.
    fn add(&mut self, most: u64, digit: impl Fn(usize) -> u64) {
        if most == 0 || self.room <= 1 {
            self.exact &= most == 0;
            return;
        }
        // One digit holds as many as are held together where there is no room for each.
        let together = most / self.room + 1;
        let count = most / together + 1;
        let words = self.words.iter_mut().enumerate();
        if together == 1 {
            words.for_each(|(at, word)| *word = *word * count as i64 + digit(at) as i64);
            self.room /= count;
        } else {
            words.for_each(|(at, word)| *word = *word * count as i64 + (digit(at) / together) as i64);
            (self.room, self.exact) = (1, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places_of(keys: &[(&[i64], i64)], whole: bool) -> Vec<i64> {
        let mut words = sharp_order_start(keys[0].0.len());
        for (keys, how) in keys {
            words = sharp_order_key(ManuallyDrop::new(words), ManuallyDrop::new(List::new(keys.to_vec())), *how);
        }

        sharp_order_places(ManuallyDrop::new(words), whole).to_vec()
    }

    #[test]
    fn orders_by_one_key_after_another() {
        assert_eq!(places_of(&[(&[2, 1, 2, 1], 0), (&[5, 6, 4, 6], 0)], true), [1, 3, 2, 0]);
        assert_eq!(places_of(&[(&[2, 1, 2, 1], DESCENDING), (&[5, 6, 4, 6], 0)], false), [2, 0, 1, !3]);
    }

    #[test]
    fn leaves_what_has_no_room_to_the_comparison() {
        assert_eq!(places_of(&[(&[i64::MAX, i64::MIN, i64::MAX - 1], 0)], true), [1, 0, !2]);
        assert_eq!(places_of(&[(&[i64::MAX, i64::MIN, 3], DIFFERENCE)], true), [0, !1, !2]);
    }

    #[test]
    fn orders_texts_by_their_bytes() {
        let texts = ["b", "a", "ab", "\u{e9}", "", "aa"];
        let keys: Vec<i64> = texts
            .iter()
            .map(|text| sharp_text_order(ManuallyDrop::new(Text::new(text.as_bytes().to_vec())), 0))
            .collect();

        assert_eq!(places_of(&[(&keys, TEXT)], true), [4, 1, 5, 2, 0, 3]);
        assert_eq!(places_of(&[(&keys, TEXT | DESCENDING)], true), [3, 0, 2, 5, 1, 4]);
    }
}
