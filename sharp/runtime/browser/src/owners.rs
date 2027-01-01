//! What the page's calls hold while they run: a class's statics, a `lazy` property, a `synchronized` object.
//!
//! A page has one thread, so a call only ever waits for one that is paused, and only a `synchronized` object is held
//! across a pause. The server's `owners.rs` does the same for many threads.

use std::cell::Cell;
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::mem::offset_of;

use crate::value::Text;

struct Held {
    key: usize,
    chain: i64,
    depth: usize,
}

/// A class's statics as compiled code lays them out, up to the flag that says their first values have run.
#[repr(C)]
struct Statics {
    count: i64,
    table: *const u8,
    ready: bool,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    /// What computes its first value now.
    static BEGUN: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static DEADLOCK: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The chain of calls that runs, and the last number a chain took.
    static CHAIN: Cell<i64> = const { Cell::new(0) };
    static LAST: Cell<i64> = const { Cell::new(0) };
}

fn begins(key: usize) -> bool {
    BEGUN.with_borrow_mut(|begun| {
        let new = !begun.contains(&key);
        if new {
            begun.push(key);
        }

        new
    })
}

fn ends(key: usize) {
    BEGUN.with_borrow_mut(|begun| begun.retain(|held| *held != key));
}

/// A chain for a call that goes on by itself, such as one an event starts.
pub fn new_chain() -> i64 {
    sharp_chains_fork(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_fork(count: i64) -> i64 {
    let first = LAST.get() + 1;
    LAST.set(LAST.get() + count);

    first
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_join(first: i64, count: i64) -> bool {
    HELD.with_borrow_mut(|held| held.retain(|held| !(first..first + count).contains(&held.chain)));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_run(next: i64) -> i64 {
    CHAIN.replace(next)
}

/// How much the running chain holds, before a call it may stop.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_mark() -> i64 {
    let chain = CHAIN.get();

    HELD.with_borrow(|held| held.iter().filter(|held| held.chain == chain).count() as i64)
}

/// Lets go of what the running chain entered since the mark, where the call was stopped.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_unwind(mark: i64, stopped: bool) -> bool {
    let chain = CHAIN.get();
    let mut before = 0;
    if stopped {
        HELD.with_borrow_mut(|held| {
            held.retain(|held| {
                before += i64::from(held.chain == chain);

                held.chain != chain || before <= mark
            });
        });
    }

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_deadlock() -> Text {
    Text::new(DEADLOCK.take())
}

/// Enters the object: 0 where it did, and 1 while another chain holds it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_lock(object: *const u8, _: ManuallyDrop<Text>) -> i64 {
    let (key, chain) = (object.addr(), CHAIN.get());

    HELD.with_borrow_mut(|all| match all.iter_mut().find(|held| held.key == key) {
        Some(held) if held.chain == chain => {
            held.depth += 1;

            0
        }
        Some(_) => 1,
        None => {
            all.push(Held { key, chain, depth: 0 });

            0
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_try(object: *const u8, name: ManuallyDrop<Text>) -> i64 {
    let waits = sharp_synchronized_lock(object, name);
    if waits == 1 {
        crate::page::sharp_wait_over(crate::page::sharp_wait_until(1_000_000));
    }

    waits
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_leave(object: *const u8) -> bool {
    let (key, chain) = (object.addr(), CHAIN.get());
    HELD.with_borrow_mut(|all| {
        let Some(place) = all.iter().position(|held| held.key == key && held.chain == chain) else { return };
        if all[place].depth == 0 {
            all.swap_remove(place);
        } else {
            all[place].depth -= 1;
        }
    });

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_publish() -> bool {
    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_acquire() -> bool {
    true
}

/// What the read of a `lazy` property with no value yet does: 1, compute it, and 2, throw, since it computes already.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_enter(object: *const u8, slot: i64, name: ManuallyDrop<Text>) -> i64 {
    if begins(object.addr() + 1 + slot as usize) {
        return 1;
    }
    DEADLOCK.set([b"Deadlock: `", &name[..], b"` reads itself while it is computed."].concat());

    2
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_leave(object: *const u8, slot: i64) -> bool {
    ends(object.addr() + 1 + slot as usize);

    true
}

/// What the code that uses a class's statics does: 0, read them, and 1, run their first values.
///
/// # Safety
///
/// `statics` is the object of a class's statics, which lives as long as the page.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_enter(statics: *const u8, _: ManuallyDrop<Text>) -> i64 {
    // SAFETY: the caller's contract above.
    let ready = unsafe { statics.add(offset_of!(Statics, ready)).cast::<bool>().read() };

    i64::from(!ready && begins(statics.addr()))
}

/// Says that the first values of a class's statics have run.
///
/// # Safety
///
/// As [`sharp_statics_enter`], which gave 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_ready(statics: *mut u8) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { statics.add(offset_of!(Statics, ready)).cast::<bool>().write(true) };
    ends(statics.addr());

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_read(_: *const u8) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_read_end(_: *const u8) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_write(_: *const u8) {}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_write_end(_: *const u8) {}
