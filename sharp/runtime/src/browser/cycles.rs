//! Frees objects that only hold each other, as [the server's collector](../cycles.rs) does, in as little code as a
//! page can have. One thread runs a page, and an object's count leaves room for its place in the collector's list, so
//! the collector needs no table of objects.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::Ordering;

use crate::value;
use crate::value::Header;
use crate::value::Reference;
use crate::value::Table;

/// How many objects that lost a holder are kept before the collector looks at them.
const ROOTS_KEPT: usize = 10_000;

/// A count no program releases down to zero.
const HELD_FOR_GOOD: i64 = 1 << 62;

/// What a visit calls on each slot that holds a counted object or null.
pub type Each = unsafe extern "C" fn(slot: *mut *mut Header, context: *mut c_void);

/// Runs the `finally` blocks of the paused body `object` holds, and releases what the body keeps.
pub type Close = unsafe extern "C" fn(object: NonNull<Header>);

/// Calls `each` on each slot of `object` that holds a counted object or null.
pub type Visit = unsafe extern "C" fn(object: NonNull<Header>, each: Each, context: *mut c_void);

/// An object the collector looks at, and whether something outside of the garbage holds it.
type Seen = Vec<(NonNull<Header>, bool)>;

thread_local! {
    static ROOTS: RefCell<Vec<NonNull<Header>>> = const { RefCell::new(Vec::new()) };
    static LIMIT: Cell<usize> = const { Cell::new(ROOTS_KEPT) };
    /// The paused bodies whose release runs a `finally`, and what closes each.
    static PAUSED: RefCell<Vec<(NonNull<Header>, Close)>> = const { RefCell::new(Vec::new()) };
    /// What a `finally` threw as a body was closed, until the program's next statement throws it on.
    static PENDING: Cell<Option<Reference>> = const { Cell::new(None) };
}

/// Keeps `object`, which lost a holder and has others left, to look at later.
///
/// # Safety
///
/// `object` is a live object whose table can visit what it holds.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_cycle_root(object: NonNull<Header>) {
    // SAFETY: the caller's contract above.
    let header = unsafe { object.as_ref() };
    if header.buffered() {
        return;
    }
    let kept = ROOTS.with_borrow_mut(|roots| {
        header.keep_at(roots.len());
        roots.push(object);

        roots.len()
    });
    if let Some(recorded) = value::recorded(header.table.get()) {
        header.table.set(recorded);
    }
    let limit = LIMIT.get();
    if kept >= limit {
        // A page whose objects are all in use is looked at less often.
        LIMIT.set(usize::MAX);
        let freed = collect();
        LIMIT.set(if freed * 10 < kept { limit * 2 } else { ROOTS_KEPT });
    }
}

/// Forgets `object`, which is about to be freed.
///
/// # Safety
///
/// `object` is not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_cycle_forget(object: NonNull<Header>) {
    // SAFETY: the caller's contract above. Every root has its bit set, so one without it is no root.
    let header = unsafe { object.as_ref() };
    if !header.buffered() {
        return;
    }
    let place = header.place();
    ROOTS.with_borrow_mut(|roots| {
        // The last root takes its place.
        if let Some(last) = roots.pop()
            && let Some(held) = roots.get_mut(place)
        {
            *held = last;
            // SAFETY: each root is live, since an object that dies is forgotten.
            unsafe { last.as_ref() }.keep_at(place);
        }
    });
}

/// One thread runs a page, so nothing is shared with another.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_app_publish(_: NonNull<Header>) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_app_written(_: *const Header, _: *mut Header) {}

/// Keeps `object`, a body paused inside a `try` with a `finally`, and what closes it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_paused(object: NonNull<Header>, close: Close) {
    PAUSED.with_borrow_mut(|paused| paused.push((object, close)));
}

/// Forgets `object`, whose body goes on or is being closed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resumed(object: NonNull<Header>) {
    PAUSED.with_borrow_mut(|paused| paused.retain(|(held, _)| *held != object));
}

/// Keeps what a `finally` threw as its body was closed. The first one is thrown on, and the rest are released.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pending_throw(exception: Reference) {
    PENDING.set(PENDING.take().or(Some(exception)));
}

/// What to throw on, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pending_take() -> Option<Reference> {
    PENDING.take()
}

/// A page has no end, so nothing is closed there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_paused_end() {}

/// Looks at `object` once.
fn see(object: NonNull<Header>, seen: &mut Seen) {
    // SAFETY: no object is freed while the collector looks.
    let header = unsafe { object.as_ref() };
    if !header.buffered() {
        header.keep_at(seen.len());
        seen.push((object, false));
    }
}

/// Counts `by` more holders of each object that `object` holds.
fn count_held(object: NonNull<Header>, by: i64, mut each: impl FnMut(NonNull<Header>)) {
    for (_, child) in children(object) {
        // SAFETY: an object is live while another holds it.
        unsafe { child.as_ref() }.holders.fetch_add(by, Ordering::Relaxed);
        each(child);
    }
}

/// Frees what the roots reach and nothing else holds, and gives how many.
fn collect() -> usize {
    let mut seen = Seen::new();
    let roots = ROOTS.take();
    for root in &roots {
        // SAFETY: each root is live, since an object that dies is forgotten.
        let header = unsafe { root.as_ref() };
        header.leave();
        if let Some(table) = value::unrecorded(header.table.get()) {
            header.table.set(table);
        }
    }
    for root in roots {
        see(root, &mut seen);
    }
    let mut at = 0;
    while let Some(&(object, _)) = seen.get(at) {
        count_held(object, -1, |child| see(child, &mut seen));
        at += 1;
    }
    // What has a holder left is held from outside, and with it all that it holds.
    for at in 0..seen.len() {
        // SAFETY: as in `see`.
        if seen[at].1 || unsafe { seen[at].0.as_ref() }.holders() == 0 {
            continue;
        }
        seen[at].1 = true;
        let mut pending = vec![seen[at].0];
        while let Some(object) = pending.pop() {
            count_held(object, 1, |child| {
                // SAFETY: as in `see`.
                let held = &mut seen[unsafe { child.as_ref() }.place()].1;
                if !std::mem::replace(held, true) {
                    pending.push(child);
                }
            });
        }
    }
    let mut garbage = Vec::new();
    for (object, held) in seen {
        // SAFETY: as in `see`.
        unsafe { object.as_ref() }.leave();
        if !held {
            garbage.push(object);
        }
    }

    let mut closing = Vec::new();
    PAUSED.with_borrow_mut(|paused| {
        paused.retain(|&held| {
            let closes = garbage.contains(&held.0);
            if closes {
                closing.push(held);
            }
            !closes
        });
    });
    if !closing.is_empty() {
        // The blocks read the garbage, so each object takes its holders back, and is looked at again after them.
        for &object in &garbage {
            count_held(object, 1, |_| {});
        }
        for &object in &garbage {
            // SAFETY: it is live, and the collector saw it, so its table can visit what it holds.
            unsafe { sharp_cycle_root(object) };
        }
        // SAFETY: each is live, and held here until every block ran.
        let held: Vec<_> = closing.iter().map(|(object, _)| unsafe { Reference::hold(*object) }).collect();
        for (object, close) in closing {
            // SAFETY: `close` is the object's own.
            unsafe { close(object) };
        }
        drop(held);

        return collect();
    }
    // Freeing an object releases what it holds. What takes part in a cycle already lost that holder, so its slot takes
    // an object that stands for nothing.
    for &object in &garbage {
        for (slot, _) in children(object) {
            // SAFETY: the slot is one of the object's, which only the collector reads now.
            unsafe { slot.write(std::ptr::from_ref(&NOTHING.0).cast_mut()) };
        }
    }
    let freed = garbage.len();
    for object in garbage {
        // SAFETY: the object is live until its own table frees it, and no live object holds it.
        let free = unsafe { object.as_ref() }.table.get().free;
        // SAFETY: as above.
        unsafe { free(object) };
    }

    freed
}

/// The object a slot of freed garbage takes.
struct Nothing(Header);

// SAFETY: one thread runs a page.
unsafe impl Sync for Nothing {}

static NOTHING: Nothing = Nothing(Header { holders: AtomicI64::new(HELD_FOR_GOOD), table: Cell::new(&Table::NOTHING) });

/// Each slot of the live `object` that holds an object which takes part, and that object.
fn children(object: NonNull<Header>) -> Vec<(*mut *mut Header, NonNull<Header>)> {
    unsafe extern "C" fn keep(slot: *mut *mut Header, context: *mut c_void) {
        // SAFETY: the visit gives a slot of its object.
        let Some(child) = NonNull::new(unsafe { slot.read() }) else {
            return;
        };
        // SAFETY: a slot's object is live while the slot holds it.
        if unsafe { child.as_ref() }.table.get().visit.is_some() {
            // SAFETY: `context` is the list `children` passes.
            unsafe { &mut *context.cast::<Vec<(*mut *mut Header, NonNull<Header>)>>() }.push((slot, child));
        }
    }

    let mut found = Vec::new();
    // SAFETY: the collector looks at live objects alone.
    if let Some(visit) = unsafe { object.as_ref() }.table.get().visit {
        // SAFETY: the table is the object's own.
        unsafe { visit(object, keep, std::ptr::from_mut(&mut found).cast()) };
    }

    found
}
