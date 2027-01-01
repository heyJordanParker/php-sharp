//! The objects that lost a holder and have others left, which the cycle collector looks at later.
//!
//! An object says itself whether it is here, so nothing is looked for before it is put in. Most leave again soon, as
//! their last holder goes. A place that one left is free for the next, and a search goes on past it.

use std::ptr::NonNull;

use crate::value::Header;

const EMPTY: usize = 0;
const LEFT: usize = 1;
const LEAST: usize = 64;

#[derive(Default)]
pub(crate) struct Roots {
    /// The address of an object, [`EMPTY`] or [`LEFT`], a power of two of them.
    places: Vec<usize>,
    length: usize,
    /// How many places are not empty.
    taken: usize,
}

impl Roots {
    pub(crate) const fn new() -> Self {
        Self { places: Vec::new(), length: 0, taken: 0 }
    }

    pub(crate) const fn len(&self) -> usize {
        self.length
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = NonNull<Header>> {
        let objects = self.places.iter().filter(|&&place| place > LEFT);

        objects.filter_map(|&place| NonNull::new(std::ptr::with_exposed_provenance_mut(place)))
    }

    /// Where a search for the object starts.
    #[inline(always)]
    fn first(&self, object: usize) -> usize {
        let mixed = (object as u64 >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15);

        (mixed >> (self.places.len().leading_zeros() + 1)) as usize
    }

    /// Puts the object in, which is not here yet.
    #[inline]
    pub(crate) fn insert(&mut self, object: NonNull<Header>) {
        if self.taken * 4 >= self.places.len() * 3 {
            self.make_room();
        }
        let (object, last) = (object.as_ptr().expose_provenance(), self.places.len() - 1);
        let mut at = self.first(object);
        while self.places[at] > LEFT {
            at = (at + 1) & last;
        }
        self.taken += usize::from(self.places[at] == EMPTY);
        self.places[at] = object;
        self.length += 1;
    }

    /// Takes the object out, where it is here.
    #[inline]
    pub(crate) fn remove(&mut self, object: NonNull<Header>) {
        if self.places.is_empty() {
            return;
        }
        let (object, last) = (object.as_ptr().addr(), self.places.len() - 1);
        let mut at = self.first(object);
        while self.places[at] != object {
            if self.places[at] == EMPTY {
                return;
            }
            at = (at + 1) & last;
        }
        // No search goes on past a place before an empty one.
        let is_last = self.places[(at + 1) & last] == EMPTY;
        self.places[at] = if is_last { EMPTY } else { LEFT };
        self.taken -= usize::from(is_last);
        self.length -= 1;
    }

    /// Leaves the places out that objects left, and makes more of them where the objects take more than half.
    #[cold]
    #[inline(never)]
    fn make_room(&mut self) {
        let count = if self.length * 2 >= self.places.len() { self.places.len() * 2 } else { self.places.len() };
        let held = std::mem::replace(&mut self.places, vec![EMPTY; count.max(LEAST)]);
        (self.length, self.taken) = (0, 0);
        for object in held.into_iter().filter(|&place| place > LEFT) {
            if let Some(object) = NonNull::new(std::ptr::with_exposed_provenance_mut(object)) {
                self.insert(object);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::ptr::NonNull;

    use super::Roots;

    #[test]
    fn holds_each_object_until_it_is_taken_out() {
        let object = |number: usize| NonNull::new(std::ptr::without_provenance_mut(number * 16 + 4096)).unwrap();
        let (mut roots, mut held) = (Roots::new(), HashSet::new());
        let mut turn = 1u64;
        roots.remove(object(1));
        for step in 0..60_000 {
            turn = turn.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
            let one = object((turn >> 40) as usize % if step < 30_000 { 2000 } else { 90 });
            if held.remove(&one) {
                roots.remove(one);
            } else {
                held.insert(one);
                roots.insert(one);
            }
            assert_eq!(roots.len(), held.len());
            if step % 1000 == 0 {
                assert_eq!(roots.iter().collect::<HashSet<_>>(), held);
            }
        }
        roots.remove(object(100_000));
        assert_eq!(roots.iter().collect::<HashSet<_>>(), held);
        assert!(roots.places.len() <= 8192);
    }
}
