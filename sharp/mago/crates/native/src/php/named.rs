//! The class each full name is, and the classes each one is above, found without reading every class, where a package
//! declares thousands.

use std::cell::RefCell;

use mago_hash::HashMap;

use super::Declared;

/// What was read of the list of classes, from its front. A closure's class joins the list while code is written, and
/// none leaves it, changes its name or changes what is above it.
#[derive(Default)]
pub(super) struct Named {
    /// How many classes were read, and where each name's first one is among them.
    places: RefCell<(usize, HashMap<Vec<u8>, usize>)>,
    /// Each class asked about, with itself and each class above it.
    closures: RefCell<HashMap<usize, Vec<usize>>>,
    /// How many classes were read, and those each one is above, itself among them.
    below: RefCell<(usize, HashMap<usize, Vec<usize>>)>,
}

impl Named {
    /// The first of the classes by the full name, written in any case.
    pub(super) fn at(&self, classes: &[Declared<'_>], full: &[u8]) -> Option<usize> {
        let (read, places) = &mut *self.places.borrow_mut();
        for (at, declared) in classes.iter().enumerate().skip(*read) {
            places.entry(declared.full.to_ascii_lowercase()).or_insert(at);
        }
        *read = classes.len();

        places.get(&full.to_ascii_lowercase()).copied()
    }

    /// The class and each one above it, which `walked` finds the first time.
    pub(super) fn closure(&self, declared: usize, walked: impl FnOnce() -> Vec<usize>) -> Vec<usize> {
        if let Some(found) = self.closures.borrow().get(&declared) {
            return found.clone();
        }
        let found = walked();
        self.closures.borrow_mut().insert(declared, found.clone());

        found
    }

    /// The classes of the first `count` that are of the class `wanted`, in their order in the list. `closure` gives a
    /// class and each one above it.
    pub(super) fn below(&self, count: usize, closure: impl Fn(usize) -> Vec<usize>, wanted: usize) -> Vec<usize> {
        let (read, below) = &mut *self.below.borrow_mut();
        for declared in *read..count {
            for above in closure(declared) {
                below.entry(above).or_default().push(declared);
            }
        }
        *read = count;

        below.get(&wanted).cloned().unwrap_or_default()
    }
}
