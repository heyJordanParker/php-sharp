//! What a `List` answers over all its values: those that are left when each counts once, and the order of keys.

use std::hash::BuildHasher;

use crate::value::TEXT_HASHER;
use crate::value::Text;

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
    let flip = if descending { u64::MAX } else { 0 };
    let mut keys: Vec<(u64, usize)> = ranks.zip(0..).map(|(rank, place)| (rank ^ flip, place)).collect();
    if keys.is_sorted_by(|left, right| left.0 <= right.0) {
        return None;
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

    Some(keys.into_iter().map(|(_, place)| place).collect())
}
