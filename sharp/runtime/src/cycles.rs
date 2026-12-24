//! Frees objects that only hold each other, which their counts never do, by PHP's own algorithm: Bacon and Rajan's
//! synchronous cycle collection.
//!
//! Only an object whose table can visit what it holds takes part. One that lost a holder and has others left becomes a
//! root. Once there are as many roots as PHP collects at, the collector takes one holder away for each reference inside
//! what the roots reach. An object left with no holder is held by those references alone, so it is freed.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

use hashbrown::HashMap;
use hashbrown::HashSet;

use crate::value::Header;
use crate::value::Table;

/// How many roots PHP collects at.
const ROOTS_COLLECTED_AT: usize = 10_000;

/// A count no program releases down to zero.
const HELD_FOR_GOOD: i64 = 1 << 62;

/// What a visit calls on each slot that holds a counted object or null.
pub type Each = unsafe extern "C" fn(slot: *mut *mut Header, context: *mut c_void);

/// Calls `each` on each slot of `object` that holds a counted object or null.
pub type Visit = unsafe extern "C" fn(object: NonNull<Header>, each: Each, context: *mut c_void);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Color {
    Black,
    Gray,
    White,
}

thread_local! {
    static ROOTS: RefCell<HashSet<NonNull<Header>>> = RefCell::new(HashSet::new());
    static COLLECTING: Cell<bool> = const { Cell::new(false) };
}

/// Keeps `object`, which lost a holder and has others left, to look at later.
///
/// # Safety
///
/// `object` is a live object whose table can visit what it holds.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_cycle_root(object: NonNull<Header>) {
    let roots = ROOTS.with_borrow_mut(|roots| {
        roots.insert(object);
        roots.len()
    });
    if roots >= ROOTS_COLLECTED_AT && !COLLECTING.get() {
        COLLECTING.set(true);
        // SAFETY: each root is live, since an object that dies is forgotten.
        unsafe { collect(&ROOTS.take()) };
        COLLECTING.set(false);
    }
}

/// Forgets `object`, which is about to be freed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_cycle_forget(object: NonNull<Header>) {
    ROOTS.with_borrow_mut(|roots| roots.remove(&object));
}

/// Frees what the roots reach and nothing else holds.
///
/// # Safety
///
/// Each of `roots` is a live object whose table can visit what it holds.
unsafe fn collect(roots: &HashSet<NonNull<Header>>) {
    let mut colors: HashMap<NonNull<Header>, Color> = HashMap::new();
    let mut pending: Vec<NonNull<Header>> = Vec::new();
    for &root in roots {
        if colors.insert(root, Color::Gray).is_none() {
            pending.push(root);
        }
    }
    while let Some(object) = pending.pop() {
        // SAFETY: a root, or an object a live one holds.
        for (_, child) in unsafe { children(object) } {
            // SAFETY: as above.
            unsafe { add_holders(child, -1) };
            if colors.insert(child, Color::Gray).is_none() {
                pending.push(child);
            }
        }
    }

    pending.extend(roots);
    while let Some(object) = pending.pop() {
        if colors.get(&object) != Some(&Color::Gray) {
            continue;
        }
        // SAFETY: no object is freed yet.
        if unsafe { object.as_ref() }.holders.get() > 0 {
            // SAFETY: as above.
            unsafe { hold_again(object, &mut colors) };
        } else {
            colors.insert(object, Color::White);
            // SAFETY: as above.
            pending.extend(unsafe { children(object) }.into_iter().map(|(_, child)| child));
        }
    }

    let garbage: Vec<_> =
        colors.iter().filter(|(_, color)| **color == Color::White).map(|(object, _)| *object).collect();
    // Freeing an object releases what it holds. What takes part in a cycle already lost that holder, so its slot takes
    // an object that stands for nothing.
    let nothing = Header { holders: Cell::new(HELD_FOR_GOOD), table: &Table::NOTHING };
    for &object in &garbage {
        // SAFETY: no object is freed yet.
        for (slot, _) in unsafe { children(object) } {
            // SAFETY: the slot is one of the object's, which only the collector reads now.
            unsafe { slot.write(std::ptr::from_ref(&nothing).cast_mut()) };
        }
    }
    for object in garbage {
        // SAFETY: the object is live until its own table frees it, and no live object holds it.
        let free = unsafe { object.as_ref() }.table.free;
        // SAFETY: as above.
        unsafe { free(object) };
    }
}

/// Gives `object` and what it reaches their holders back, since something outside holds it.
///
/// # Safety
///
/// `object` and each object it reaches is live.
unsafe fn hold_again(object: NonNull<Header>, colors: &mut HashMap<NonNull<Header>, Color>) {
    colors.insert(object, Color::Black);
    let mut pending = vec![object];
    while let Some(object) = pending.pop() {
        // SAFETY: the caller's contract above.
        for (_, child) in unsafe { children(object) } {
            // SAFETY: as above.
            unsafe { add_holders(child, 1) };
            if colors.insert(child, Color::Black) != Some(Color::Black) {
                pending.push(child);
            }
        }
    }
}

/// # Safety
///
/// `object` is live.
unsafe fn add_holders(object: NonNull<Header>, holders: i64) {
    // SAFETY: the caller's contract above.
    let held = unsafe { &object.as_ref().holders };
    held.set(held.get() + holders);
}

/// Each slot of `object` that holds an object which takes part, and that object.
///
/// # Safety
///
/// `object` is live, and its table can visit what it holds.
unsafe fn children(object: NonNull<Header>) -> Vec<(*mut *mut Header, NonNull<Header>)> {
    unsafe extern "C" fn keep(slot: *mut *mut Header, context: *mut c_void) {
        // SAFETY: the visit gives a slot of its object.
        let Some(child) = NonNull::new(unsafe { slot.read() }) else {
            return;
        };
        // SAFETY: a slot's object is live while the slot holds it.
        if unsafe { child.as_ref() }.table.visit.is_some() {
            // SAFETY: `context` is the list `children` passes.
            unsafe { &mut *context.cast::<Vec<(*mut *mut Header, NonNull<Header>)>>() }.push((slot, child));
        }
    }

    let mut found = Vec::new();
    // SAFETY: the caller's contract above.
    if let Some(visit) = unsafe { object.as_ref() }.table.visit {
        // SAFETY: the table is the object's own.
        unsafe { visit(object, keep, std::ptr::from_mut(&mut found).cast()) };
    }

    found
}
