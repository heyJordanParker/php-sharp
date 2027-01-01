//! Where a text is in another, in less code than `memchr` has for the longest ones, by the names it has for it.

use std::arch::wasm32::i8x16_bitmask;
use std::arch::wasm32::i8x16_eq;
use std::arch::wasm32::i8x16_splat;
use std::arch::wasm32::v128;
use std::arch::wasm32::v128_and;
use std::arch::wasm32::v128_load;

/// How many places one step looks at.
const STEP: usize = size_of::<v128>();

pub(crate) fn find(text: &[u8], searched: &[u8]) -> Option<usize> {
    let last = text.len().checked_sub(searched.len())?;
    match searched {
        [] => Some(0),
        [first, ..] if last + 1 >= STEP => find_far(text, searched, last, [*first, searched[searched.len() - 1]]),
        _ => (0..=last).find(|&at| text[at..].starts_with(searched)),
    }
}

/// The same, where there are at least [`STEP`] places, the last of which is `last`. It looks at a place where the first
/// and the last byte are there.
#[inline(never)]
#[target_feature(enable = "simd128")]
fn find_far(text: &[u8], searched: &[u8], last: usize, [first, end]: [u8; 2]) -> Option<usize> {
    let [first, end] = [first, end].map(|byte| i8x16_splat(byte.cast_signed()));
    let mut at = 0;
    loop {
        at = at.min(last + 1 - STEP);
        // SAFETY: the text has the searched one's length after each of the places from `at` on, and `STEP` of them.
        let [one, other] = [at, at + searched.len() - 1].map(|at| unsafe { v128_load(text.as_ptr().add(at).cast()) });
        let mut places = i8x16_bitmask(v128_and(i8x16_eq(one, first), i8x16_eq(other, end)));
        while places != 0 {
            let place = at + places.trailing_zeros() as usize;
            if searched.len() <= 2 || text[place..].starts_with(searched) {
                return Some(place);
            }
            places &= places - 1;
        }
        at += STEP;
        if at > last {
            return None;
        }
    }
}

pub(crate) fn rfind(text: &[u8], searched: &[u8]) -> Option<usize> {
    let last = text.len().checked_sub(searched.len())?;

    (0..=last).rev().find(|&at| text[at..].starts_with(searched))
}

/// Each place of a text in another, none of which overlap.
#[derive(Clone)]
pub(crate) struct Places<'text> {
    text: &'text [u8],
    searched: &'text [u8],
    from: usize,
}

impl Iterator for Places<'_> {
    type Item = usize;

    fn next(&mut self) -> Option<usize> {
        let at = self.from + find(self.text.get(self.from..)?, self.searched)?;
        self.from = at + self.searched.len().max(1);

        Some(at)
    }
}

pub(crate) fn find_iter<'text>(text: &'text [u8], searched: &'text (impl AsRef<[u8]> + ?Sized)) -> Places<'text> {
    Places { text, searched: searched.as_ref(), from: 0 }
}
