//! PHP's reference: one value that every holder of the object reads and writes.

use std::cell::Cell;
use std::mem::ManuallyDrop;

use crate::compiled;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names::Words;
use crate::value::Body;
use crate::value::Reference;
use crate::value::Slot;

/// One holder of a shared value. Compiled code holds it as it holds any counted object.
#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Shared(Reference);

/// What follows the header: the value's word, then what the word is.
struct Held(Cell<Slot>);

impl Body for Held {}

impl Drop for Held {
    fn drop(&mut self) {
        drop(ManuallyDrop::into_inner(borrowed(self.0.get_mut())));
    }
}

impl Shared {
    #[must_use]
    pub fn new(value: Mixed) -> Self {
        Self(Reference::new(Held(Cell::new(value.into_slot()))))
    }

    /// The value, as another holder of it.
    #[must_use]
    pub fn get(&self) -> Mixed {
        Mixed::of_slot(&self.held().get())
    }

    pub fn set(&self, value: Mixed) {
        let old = self.held().replace(value.into_slot());
        // The new value stands in its place before the old one goes, whose destructor may read this one.
        drop(ManuallyDrop::into_inner(borrowed(&old)));
    }

    /// The holder as the value a register of the interpreter keeps.
    #[must_use]
    pub fn into_value(self) -> Mixed {
        Mixed::Object(self.0)
    }

    /// The shared value a register keeps.
    ///
    /// # Safety
    ///
    /// `into_value` made the value.
    #[must_use]
    pub unsafe fn of_value(value: &Mixed) -> Option<Self> {
        match value {
            Mixed::Object(held) => Some(Self(held.clone())),
            _ => None,
        }
    }

    /// The words of the value, with no holder of their own.
    pub(crate) fn words(&self) -> Slot {
        self.held().get()
    }

    fn held(&self) -> &Cell<Slot> {
        // SAFETY: only `new` makes a `Shared`, whose body is a `Held`.
        &unsafe { self.0.body::<Held>() }.0
    }
}

/// A new shared value, which holds the value once more.
///
/// # Safety
///
/// `value` points at the words of a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_new(value: *const Words) -> Shared {
    // SAFETY: the caller's contract above.
    Shared::new(unsafe { read(value) })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_shared_get(shared: ManuallyDrop<Shared>) -> Words {
    Words::new(shared.get())
}

/// Writes the shared value, which holds the new value once more.
///
/// # Safety
///
/// `value` points at the words of a value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_set(shared: ManuallyDrop<Shared>, value: *const Words) -> bool {
    // SAFETY: the caller's contract above.
    shared.set(unsafe { read(value) });

    true
}

/// `&$array[$key]` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_share(array: &mut Array, word: u64, tag: u64) -> Shared {
    array.share(&compiled::key(&borrowed(&[word, tag])))
}

/// `&$array[$key]` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_share(slot: &mut Slot, word: u64, tag: u64) -> Shared {
    within(slot, |array| sharp_array_share(array, word, tag))
}

/// `$array[$key] = &$value` on a local or property that holds an array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_bind(array: &mut Array, word: u64, tag: u64, shared: ManuallyDrop<Shared>) {
    array.bind(compiled::key(&borrowed(&[word, tag])), Shared::clone(&shared));
}

/// `$array[$key] = &$value` on a variable of a value of any type.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_bind(slot: &mut Slot, word: u64, tag: u64, shared: ManuallyDrop<Shared>) {
    within(slot, |array| sharp_array_bind(array, word, tag, shared));
}

/// Runs `write` on the array the slot holds, which null becomes first, as PHP's write does.
///
/// # Panics
///
/// Panics for any other value, as PHP's `Error` does.
fn within<T>(slot: &mut Slot, write: impl FnOnce(&mut Array) -> T) -> T {
    let mut array = match ManuallyDrop::into_inner(borrowed(slot)) {
        Mixed::Null => Array::new(),
        Mixed::Array(array) => array,
        _ => panic!("Cannot use a scalar value as an array"),
    };
    let written = write(&mut array);
    *slot = Mixed::Array(array).into_slot();

    written
}

/// The value the words hold, as another holder of it.
///
/// # Safety
///
/// `value` points at the words of a value.
unsafe fn read(value: *const Words) -> Mixed {
    // SAFETY: the caller's contract above, and a slot is laid out as the words are.
    Mixed::of_slot(unsafe { &*value.cast::<Slot>() })
}
