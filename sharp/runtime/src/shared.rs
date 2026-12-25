//! PHP's reference: one value that every holder of the object reads and writes.

use std::cell::Cell;
use std::mem::ManuallyDrop;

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

    fn held(&self) -> &Cell<Slot> {
        // SAFETY: only `new` makes a `Shared`, whose body is a `Held`.
        &unsafe { self.0.body::<Held>() }.0
    }
}

/// A new shared value, which takes the value's holder.
///
/// # Safety
///
/// The words hold one holder of their value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_new(value: Words) -> Shared {
    // SAFETY: the caller's contract above.
    Shared::new(unsafe { value.take() })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_shared_get(shared: ManuallyDrop<Shared>) -> Words {
    Words::new(shared.get())
}

/// Writes the shared value, which takes the new value's holder.
///
/// # Safety
///
/// The words hold one holder of their value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_shared_set(shared: ManuallyDrop<Shared>, value: Words) {
    // SAFETY: the caller's contract above.
    shared.set(unsafe { value.take() });
}
