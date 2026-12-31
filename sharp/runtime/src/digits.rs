//! The whole numbers of more digits than a word holds: their words, the lowest first, in one object with what says
//! their sign.
//!
//! The arithmetic that a loop runs over and over, a sum, a difference and a product, writes its answer right into the
//! memory it stays in. All else is num-bigint's.

use std::cmp::Ordering;
use std::mem::MaybeUninit;

use num_bigint::BigInt;
use num_bigint::Sign;

use crate::value::List;

/// A number as its object holds it. The first word says how many digits stand after the point, and in its lowest bit
/// whether the number is below zero.
#[derive(Clone, Copy)]
pub(crate) struct Digits<'number> {
    pub(crate) is_negative: bool,
    pub(crate) scale: usize,
    words: &'number [u64],
}

/// The most words the shorter of two factors has for the plain way, past which num-bigint has a faster one.
const PLAIN: usize = 32;

impl<'number> Digits<'number> {
    /// The number that a list of its words holds.
    pub(crate) fn of(words: &'number [i64]) -> Self {
        let (about, words) = words.split_first().map_or((0, words), |(about, words)| (about.cast_unsigned(), words));
        // SAFETY: both are words of the same size.
        let words = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u64>(), words.len()) };

        Self { is_negative: about & 1 == 1, scale: (about >> 1) as usize, words }
    }

    /// The number where it is one word, with the sign in it.
    pub(crate) fn word(self) -> Option<i64> {
        let word = match self.words {
            [] => 0,
            [word] => i64::try_from(*word).ok()?,
            _ => return None,
        };

        Some(if self.is_negative { -word } else { word })
    }

    pub(crate) fn whole(self) -> BigInt {
        let sign = if self.is_negative { Sign::Minus } else { Sign::Plus };
        let halves = self.words.iter().flat_map(|&word| [word as u32, (word >> 32) as u32]);

        BigInt::new(sign, halves.collect())
    }

    /// Which of two numbers of one scale is the greater one.
    pub(crate) fn compare(self, other: Self) -> Ordering {
        match (self.is_negative, other.is_negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => above(self.words, other.words),
            (true, true) => above(other.words, self.words),
        }
    }

    /// The sum of two numbers of one scale.
    pub(crate) fn plus(self, other: Self) -> List<i64> {
        let (long, short) = match above(self.words, other.words) {
            Ordering::Less => (other, self),
            Ordering::Equal | Ordering::Greater => (self, other),
        };
        let adds = long.is_negative == short.is_negative;

        written(long.is_negative, self.scale, long.words.len() + usize::from(adds), |to| {
            if adds { add(long.words, short.words, to) } else { subtract(long.words, short.words, to) }
        })
    }

    pub(crate) fn negated(self) -> Self {
        Self { is_negative: !self.is_negative, ..self }
    }

    pub(crate) fn times(self, by: i64, scale: usize) -> List<i64> {
        written(self.is_negative != (by < 0), scale, self.words.len() + 1, |to| {
            multiply(self.words, by.unsigned_abs(), to);
        })
    }

    /// The product of both, or none where num-bigint has a faster way to it.
    pub(crate) fn times_all(self, other: Self) -> Option<List<i64>> {
        let (long, short) =
            if self.words.len() < other.words.len() { (other.words, self.words) } else { (self.words, other.words) };
        let (&first, rest) = short.split_first().filter(|_| short.len() <= PLAIN)?;
        let is_negative = self.is_negative != other.is_negative;

        Some(written(is_negative, self.scale + other.scale, long.len() + short.len(), |to| {
            let (low, high) = to.split_at_mut(long.len() + 1);
            multiply(long, first, low);
            high.fill(MaybeUninit::new(0));
            for (at, &by) in rest.iter().enumerate() {
                multiply_more(long, by, &mut to[at + 1..]);
            }
        }))
    }
}

/// The object of a whole number num-bigint worked out.
pub(crate) fn kept(whole: &BigInt, scale: usize) -> List<i64> {
    let words = whole.iter_u64_digits();

    written(whole.sign() == Sign::Minus, scale, words.len(), |to| {
        for (to, word) in to.iter_mut().zip(words) {
            to.write(word);
        }
    })
}

/// The object of a number of up to `count` words, each of which `write` writes.
fn written(is_negative: bool, scale: usize, count: usize, write: impl FnOnce(&mut [MaybeUninit<u64>])) -> List<i64> {
    List::written(count + 1, |words| {
        // SAFETY: both are words of the same size.
        let words = unsafe { std::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<MaybeUninit<u64>>(), count + 1) };
        let Some((about, words)) = words.split_first_mut() else {
            return 0;
        };
        about.write(((scale as u64) << 1) | u64::from(is_negative));
        write(words);
        // SAFETY: `write` wrote each of them.
        let zeros = words.iter().rev().take_while(|word| unsafe { word.assume_init() } == 0).count();

        1 + count - zeros
    })
}

/// Whether one number, whose last word is not zero, is above another such.
fn above(one: &[u64], other: &[u64]) -> Ordering {
    one.len().cmp(&other.len()).then_with(|| one.iter().rev().cmp(other.iter().rev()))
}

/// The sum of both words and the carry, and the carry of it. LLVM makes one instruction of it only by its own name.
#[inline(always)]
fn added(one: u64, other: u64, carry: bool) -> (u64, bool) {
    #[cfg(target_arch = "x86_64")]
    {
        let mut sum = 0;
        let carry = std::arch::x86_64::_addcarry_u64(u8::from(carry), one, other, &mut sum);

        (sum, carry != 0)
    }
    #[cfg(not(target_arch = "x86_64"))]
    one.carrying_add(other, carry)
}

/// As [`added`], of a difference.
#[inline(always)]
fn taken(one: u64, other: u64, borrow: bool) -> (u64, bool) {
    #[cfg(target_arch = "x86_64")]
    {
        let mut left = 0;
        let borrow = std::arch::x86_64::_subborrow_u64(u8::from(borrow), one, other, &mut left);

        (left, borrow != 0)
    }
    #[cfg(not(target_arch = "x86_64"))]
    one.borrowing_sub(other, borrow)
}

/// Writes what `each` gives for each word and the carry of the one before it, and gives the last carry. Eight words at
/// a time take one test.
#[inline(always)]
fn carried<C>(
    words: &[u64],
    to: &mut [MaybeUninit<u64>],
    first: C,
    mut each: impl FnMut(usize, u64, C) -> (u64, C),
) -> C
where
    C: Copy,
{
    let mut carry = first;
    let mut at = 0;
    let to = &mut to[..words.len()];
    let (eights, rest) = words.as_chunks::<8>();
    let (to_eights, to_rest) = to.as_chunks_mut::<8>();
    for (eight, to) in eights.iter().zip(to_eights) {
        for place in 0..8 {
            let word;
            (word, carry) = each(at + place, eight[place], carry);
            to[place].write(word);
        }
        at += 8;
    }
    for (word, to) in rest.iter().zip(to_rest) {
        let held;
        (held, carry) = each(at, *word, carry);
        to.write(held);
        at += 1;
    }

    carry
}

/// Writes the sum, in one word more than the longer number has.
fn add(long: &[u64], short: &[u64], to: &mut [MaybeUninit<u64>]) {
    let (low, high) = long.split_at(short.len());
    let (to_low, to_high) = to.split_at_mut(short.len());
    let carry = carried(low, to_low, false, |at, word, carry| {
        // SAFETY: the shorter number has a word for each of these.
        added(word, unsafe { *short.get_unchecked(at) }, carry)
    });
    let last = carried(high, to_high, carry, |_, word, carry| word.overflowing_add(u64::from(carry)));
    to_high[high.len()].write(u64::from(last));
}

/// Writes what is left of the greater number.
fn subtract(long: &[u64], short: &[u64], to: &mut [MaybeUninit<u64>]) {
    let (low, high) = long.split_at(short.len());
    let (to_low, to_high) = to.split_at_mut(short.len());
    let borrow = carried(low, to_low, false, |at, word, borrow| {
        // SAFETY: the shorter number has a word for each of these.
        taken(word, unsafe { *short.get_unchecked(at) }, borrow)
    });
    carried(high, to_high, borrow, |_, word, borrow| word.overflowing_sub(u64::from(borrow)));
}

/// Writes the product, in one word more than the number has.
fn multiply(words: &[u64], by: u64, to: &mut [MaybeUninit<u64>]) {
    let last = carried(words, to, 0, |_, word, carry| word.carrying_mul(by, carry));
    to[words.len()].write(last);
}

/// Adds the product to what is written, which goes on to the word after it.
fn multiply_more(words: &[u64], by: u64, to: &mut [MaybeUninit<u64>]) {
    let mut carry = 0;
    for (word, to) in words.iter().zip(&mut *to) {
        // SAFETY: the words of the product so far were written.
        let held = unsafe { to.assume_init_mut() };
        (*held, carry) = word.carrying_mul_add(by, *held, carry);
    }
    to[words.len()].write(carry);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers of one word up to more than the plain way takes, with words of zeros and of ones among them.
    fn numbers() -> Vec<BigInt> {
        let mut state = 7u64;
        let mut next = || {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            state ^ (state >> 29)
        };
        let mut numbers = Vec::new();
        for count in (1..10).chain([31, 32, 33, 70]) {
            for kind in 0..5 {
                let mut halves: Vec<u32> = (0..count * 2)
                    .map(|_| match kind {
                        0 => u32::MAX,
                        1 if !next().is_multiple_of(3) => 0,
                        2 if next().is_multiple_of(2) => u32::MAX,
                        _ => next() as u32,
                    })
                    .collect();
                if kind == 3 {
                    halves.fill(0);
                }
                if let Some(last) = halves.last_mut() {
                    *last |= 1 << 30;
                }
                numbers.push(BigInt::new(if next() & 64 == 0 { Sign::Minus } else { Sign::Plus }, halves));
            }
        }

        numbers
    }

    #[test]
    fn each_operation_gives_what_num_bigint_gives() {
        let numbers = numbers();
        for one in &numbers {
            let held = kept(one, 3);
            let first = Digits::of(&held);
            assert_eq!((first.whole(), first.scale), (one.clone(), 3));
            for by in [1, -1, 10, i64::MAX, i64::MIN, 0x1234_5678_9ABC] {
                assert_eq!(Digits::of(&first.times(by, 5)).whole(), one * by);
            }
            for other in &numbers {
                let held = kept(other, 3);
                let second = Digits::of(&held);
                assert_eq!(first.compare(second), one.cmp(other));
                assert_eq!(Digits::of(&first.plus(second)).whole(), one + other);
                assert_eq!(Digits::of(&first.plus(second.negated())).whole(), one - other);
                if let Some(product) = first.times_all(second) {
                    assert_eq!((Digits::of(&product).whole(), Digits::of(&product).scale), (one * other, 6));
                }
            }
        }
    }
}
