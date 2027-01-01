//! Frees what nothing holds any more, at any depth: an object frees what it held, so a linked list would free its links
//! each inside the one before. A module runs on the small stack its host gives it, so past a depth an object waits until
//! the objects around it are freed.

use std::cell::Cell;
use std::cell::RefCell;
use std::ptr::NonNull;

use crate::cycles;
use crate::value::Header;

/// How many objects are freed one inside the other. Each takes three calls of a few words.
const DEEPEST: u32 = 400;

struct Drops {
    depth: Cell<u32>,
    waiting: RefCell<Vec<NonNull<Header>>>,
}

// SAFETY: a module runs one thread.
unsafe impl Sync for Drops {}

static DROPS: Drops = Drops { depth: Cell::new(0), waiting: RefCell::new(Vec::new()) };

/// Frees the object, or keeps it until the one freed first is gone.
///
/// # Safety
///
/// Nothing holds the object, which is not freed yet.
#[unsafe(export_name = "sharp_drop")]
pub(crate) unsafe extern "C" fn free(object: NonNull<Header>) {
    let depth = DROPS.depth.get();
    if depth == DEEPEST {
        // SAFETY: the caller's contract above. The collector walks no object that waits here.
        unsafe { cycles::sharp_cycle_forget(object) };
        // SAFETY: as above.
        unsafe { object.as_ref() }.buffer(None);
        DROPS.waiting.borrow_mut().push(object);

        return;
    }
    DROPS.depth.set(depth + 1);
    // SAFETY: the caller's contract above.
    unsafe { own(object) };
    if depth == 0 {
        loop {
            let next = DROPS.waiting.borrow_mut().pop();
            let Some(next) = next else {
                break;
            };
            // SAFETY: nothing holds what waits, and it is not freed yet.
            unsafe { own(next) };
        }
    }
    DROPS.depth.set(depth);
}

/// # Safety
///
/// As [`free`].
unsafe fn own(object: NonNull<Header>) {
    // SAFETY: the caller's contract above.
    let table = unsafe { object.as_ref() }.table.get();
    // SAFETY: the object's own table frees it.
    unsafe { (table.free)(object) };
}
