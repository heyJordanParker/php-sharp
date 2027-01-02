//! What a `List` answers over all its values: those that are left when each counts once, and the order of keys.

use std::hash::BuildHasher;

use crate::value::TEXT_HASHER;
use crate::value::Text;
use crate::value::bytes_rank;

/// The least room [`Seen`] has, a power of two.
const LEAST: usize = 16;

/// The bits of a [`Seen`] slot that hold a place.
const PLACE: u64 = (1 << 48) - 1;

/// The places of the values a walk kept, found by their hashes: each slot holds the top bits of a hash, then the place
/// plus one, and 0 is an empty slot.
struct Seen {
    slots: Vec<u64>,
    mask: usize,
}

impl Seen {
    fn new(values: usize) -> Self {
        let room = (values * 2).next_power_of_two().max(LEAST);

        Self { slots: vec![0; room], mask: room - 1 }
    }

    /// Whether `place`, which the value with the hash would take, is new: no place `equals` says holds that value.
    #[inline]
    fn adds(&mut self, hash: u64, place: usize, equals: impl Fn(usize) -> bool) -> bool {
        let top = hash & !PLACE;
        let mut at = hash as usize & self.mask;
        while self.slots[at] != 0 {
            let held = self.slots[at];
            if held & !PLACE == top && equals((held & PLACE) as usize - 1) {
                return false;
            }
            at = (at + 1) & self.mask;
        }
        self.slots[at] = top | (place as u64 + 1);

        true
    }
}

/// How many times more numbers than values a range may span for [`distinct_ints`] to keep a bit for each number.
const SPREAD: u64 = 64;

/// Each of the `values` once, where it comes first.
#[must_use]
pub fn distinct_ints(values: &[i64]) -> Vec<i64> {
    let Some(&first) = values.first() else {
        return Vec::new();
    };
    let (least, most) = values.iter().fold((first, first), |(least, most), &value| (least.min(value), most.max(value)));
    let mut kept = Vec::with_capacity(values.len());
    let span = most.wrapping_sub(least).cast_unsigned();
    if span / SPREAD <= values.len() as u64 {
        let mut seen = vec![0u64; (span / SPREAD) as usize + 1];
        for &value in values {
            let place = value.wrapping_sub(least).cast_unsigned();
            let bits = &mut seen[(place / SPREAD) as usize];
            let bit = 1 << (place % SPREAD);
            if *bits & bit == 0 {
                *bits |= bit;
                kept.push(value);
            }
        }

        return kept;
    }
    let hasher = &*TEXT_HASHER;
    let mut seen = Seen::new(values.len());
    for &value in values {
        if seen.adds(hasher.hash_one(value), kept.len(), |place| kept[place] == value) {
            kept.push(value);
        }
    }

    kept
}

/// Each of the `values` once, where it comes first.
#[must_use]
pub fn distinct_texts(values: &[Text]) -> Vec<Text> {
    let mut kept: Vec<Text> = Vec::with_capacity(values.len());
    let mut seen = Seen::new(values.len());
    for value in values {
        if seen.adds(value.key_hash(), kept.len(), |place| *kept[place] == **value) {
            kept.push(value.clone());
        }
    }

    kept
}

/// The bits of a digit a pass of [`order_of`] sorts by.
const DIGIT: u32 = 11;
const DIGITS: usize = 1 << DIGIT;

/// How few keys a comparison sort orders faster than [`order_of`]'s passes, each of which reads a count of each digit.
const FEW: usize = 256;

/// The number whose unsigned order is the order of the `int`s.
#[must_use]
pub fn int_rank(key: i64) -> u64 {
    key.cast_unsigned() ^ (1 << 63)
}

/// The number whose unsigned order is the order of the `float`s, where -0.0 is 0.0 and each `NAN` is after the rest.
#[must_use]
pub fn float_rank(key: f64) -> u64 {
    if key.is_nan() {
        return u64::MAX;
    }
    let bits = if key == 0.0 { 0 } else { key.to_bits() };

    if bits >> 63 == 0 { bits | (1 << 63) } else { !bits }
}

/// The places of the keys in their order, the places of equal ones in theirs. None where they are in order as they are.
#[must_use]
pub fn order_of(ranks: impl ExactSizeIterator<Item = u64>, descending: bool) -> Option<Vec<usize>> {
    let (ranked, moved) = ranked(ranks, descending);

    moved.then(|| ranked.into_iter().map(|(_, place)| place).collect())
}

/// As [`order_of`], of `string`s by their bytes.
///
/// Most texts differ in the eight bytes after what all of them start with, which are a rank. Those of one rank are then
/// put in order by what follows.
#[must_use]
pub fn order_of_texts(keys: &[Text], descending: bool) -> Option<Vec<usize>> {
    let (first, rest) = keys.split_first()?;
    let alike = |left: &[u8], right: &[u8]| left.iter().zip(right).take_while(|(one, two)| one == two).count();
    let start = rest.iter().fold(first.len(), |start, key| alike(&first[..start], key));
    let (mut ranked, mut moved) = ranked(keys.iter().map(|key| start_rank(&key[start..])), descending);
    for alike in ranked.chunk_by_mut(|left, right| left.0 == right.0).filter(|alike| alike.len() > 1) {
        let rest = |place: usize| &keys[place][start..];
        alike.sort_by(|left, right| {
            let order = rest(left.1).cmp(rest(right.1));

            if descending { order.reverse() } else { order }
        });
        moved |= !alike.is_sorted_by_key(|(_, place)| *place);
    }

    moved.then(|| ranked.into_iter().map(|(_, place)| place).collect())
}

/// The first eight bytes as a number, whose order is theirs, with a 0 for each that is missing.
fn start_rank(text: &[u8]) -> u64 {
    if let Some(first) = text.first_chunk() {
        return bytes_rank(*first);
    }

    let mut first = [0; 8];
    for (to, byte) in first.iter_mut().zip(text) {
        *to = *byte;
    }

    bytes_rank(first)
}

/// The ranks in their order, each with its place, the places of equal ones in theirs, and whether one moved.
fn ranked(ranks: impl ExactSizeIterator<Item = u64>, descending: bool) -> (Vec<(u64, usize)>, bool) {
    let flip = if descending { u64::MAX } else { 0 };
    let mut keys: Vec<(u64, usize)> = ranks.zip(0..).map(|(rank, place)| (rank ^ flip, place)).collect();
    if keys.is_sorted_by(|left, right| left.0 <= right.0) {
        return (keys, false);
    }
    if keys.len() < FEW {
        keys.sort_unstable();
    } else {
        let first = keys[0].0;
        let varies = keys.iter().fold(0, |varies, key| varies | (key.0 ^ first));
        let mut moved = vec![(0, 0); keys.len()];
        let mut shift = varies.trailing_zeros();
        while shift < u64::BITS {
            let digit = |key: &(u64, usize)| (key.0 >> shift) as usize & (DIGITS - 1);
            let mut starts = [0usize; DIGITS];
            for key in &keys {
                starts[digit(key)] += 1;
            }
            let mut start = 0;
            for count in &mut starts {
                start += std::mem::replace(count, start);
            }
            for key in &keys {
                let place = &mut starts[digit(key)];
                moved[*place] = *key;
                *place += 1;
            }
            std::mem::swap(&mut keys, &mut moved);
            // The digits above that no two keys differ in take no pass.
            let left = varies.checked_shr(shift + DIGIT).unwrap_or(0);
            shift = if left == 0 { u64::BITS } else { shift + DIGIT + left.trailing_zeros() };
        }
    }

    (keys, true)
}

/// Whether one of the texts has the bytes `wanted`.
#[must_use]
pub fn has_text(texts: &[Text], wanted: &[u8]) -> bool {
    match wanted.len() {
        0..4 => texts.iter().any(|text| **text == *wanted),
        4..8 => has_ends::<4>(texts, wanted),
        _ => has_ends::<8>(texts, wanted),
    }
}

/// [`has_text`] of `SIZE` bytes or more. The last ones are compared first, as texts that are numbered differ there.
fn has_ends<const SIZE: usize>(texts: &[Text], wanted: &[u8]) -> bool {
    let (Some(first), Some(last)) = (wanted.first_chunk::<SIZE>(), wanted.last_chunk::<SIZE>()) else {
        return false;
    };
    let between = wanted.len() > 2 * SIZE;

    texts.iter().any(|text| {
        text.len() == wanted.len()
            && text.last_chunk() == Some(last)
            && text.first_chunk() == Some(first)
            && (!between || **text == *wanted)
    })
}
