//! Which chain of calls holds what, as natively, for the one thread of a page: a class's statics while their first
//! values run, a `lazy` property while its value is computed, and a `synchronized` object.

use std::cell::Cell;
use std::cell::RefCell;
use std::mem::ManuallyDrop;

use crate::value::HEADER;
use crate::value::Text;

/// A thing a chain holds, and how many times the chain has entered it again.
#[derive(Clone, Copy)]
struct Held {
    key: usize,
    chain: i64,
    depth: u32,
}

thread_local! {
    static HELD: RefCell<Vec<Held>> = const { RefCell::new(Vec::new()) };
    /// What each chain that waits waits for.
    static WAITING: RefCell<Vec<(i64, usize)>> = const { RefCell::new(Vec::new()) };
    /// What the chains that [`sharp_chain_mark`] noted held then.
    static MARKS: RefCell<Vec<(i64, Vec<Held>)>> = const { RefCell::new(Vec::new()) };
    static CHAIN: Cell<i64> = const { Cell::new(0) };
    static NEXT: Cell<i64> = const { Cell::new(1) };
    static DEADLOCK: Cell<Option<Text>> = const { Cell::new(None) };
}

enum Entry {
    Taken,
    Held,
    Waits,
    Cycle,
}

fn held_by(key: usize) -> Option<i64> {
    HELD.with_borrow(|held| held.iter().find(|held| held.key == key).map(|held| held.chain))
}

fn enter(key: usize, name: &Text) -> Entry {
    let chain = CHAIN.get();
    WAITING.with_borrow_mut(|waiting| waiting.retain(|(waits, _)| *waits != chain));
    let Some(mut holder) = held_by(key) else {
        HELD.with_borrow_mut(|held| held.push(Held { key, chain, depth: 0 }));

        return Entry::Taken;
    };
    if holder == chain {
        return Entry::Held;
    }
    // Each chain waits for one thing, so the chains that wait for each other are a line.
    WAITING.with_borrow_mut(|waiting| {
        while let Some(wanted) = waiting.iter().find(|(waits, _)| *waits == holder).map(|(_, wanted)| *wanted) {
            match held_by(wanted) {
                Some(next) if next == chain => {
                    say(&["Deadlock: `", &named(name), "` is held by a call that waits for the call that enters it."]);

                    return Entry::Cycle;
                }
                Some(next) => holder = next,
                None => break,
            }
        }
        waiting.push((chain, key));

        Entry::Waits
    })
}

fn leave(key: usize) {
    let chain = CHAIN.get();
    HELD.with_borrow_mut(|held| {
        if let Some(at) = held.iter().position(|held| held.key == key && held.chain == chain) {
            match held[at].depth {
                0 => drop(held.swap_remove(at)),
                _ => held[at].depth -= 1,
            }
        }
    });
}

fn named(name: &Text) -> String {
    String::from_utf8_lossy(name).into_owned()
}

fn say(parts: &[&str]) {
    DEADLOCK.set(Some(Text::new(parts.concat().into_bytes())));
}

/// Begins `count` chains, one for each call an `Async.parallel` starts, and gives the first.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_fork(count: i64) -> i64 {
    let first = NEXT.get();
    NEXT.set(first + count);

    first
}

/// Ends the chains [`sharp_chains_fork`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_join(first: i64, count: i64) -> bool {
    let ended = first..first + count;
    HELD.with_borrow_mut(|held| held.retain(|held| !ended.contains(&held.chain)));
    WAITING.with_borrow_mut(|waiting| waiting.retain(|(chain, _)| !ended.contains(chain)));

    true
}

/// Notes what the running chain holds, before a call it may stop.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_mark() -> i64 {
    let (mark, chain) = (sharp_chains_fork(1), CHAIN.get());
    let held = HELD.with_borrow(|held| held.iter().copied().filter(|held| held.chain == chain).collect());
    MARKS.with_borrow_mut(|marks| marks.push((mark, held)));

    mark
}

/// Ends the call that began after the mark: where it was stopped, the running chain lets go of all it entered since.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_unwind(mark: i64, stopped: bool) -> bool {
    let before = MARKS.with_borrow_mut(|marks| {
        let at = marks.iter().position(|(held, _)| *held == mark)?;

        Some(marks.swap_remove(at).1)
    });
    if let Some(before) = before.filter(|_| stopped) {
        let chain = CHAIN.get();
        HELD.with_borrow_mut(|held| {
            held.retain(|held| held.chain != chain);
            held.extend(before);
        });
    }

    true
}

/// Makes `next` the running chain, and gives the one it takes the place of.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_run(next: i64) -> i64 {
    CHAIN.replace(next)
}

/// What the last wait that would never end says.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_deadlock() -> Text {
    DEADLOCK.take().unwrap_or_else(|| Text::new(Vec::new()))
}

/// An `async` synchronized method asks to enter its object: 0 where it did, 1 where it pauses and asks again, and 2
/// where it would wait without end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_try(object: *const u8, name: ManuallyDrop<Text>) -> i64 {
    match enter(object.addr(), &name) {
        Entry::Taken => 0,
        Entry::Held => {
            HELD.with_borrow_mut(|held| {
                if let Some(held) = held.iter_mut().find(|held| held.key == object.addr()) {
                    held.depth += 1;
                }
            });

            0
        }
        Entry::Waits => 1,
        Entry::Cycle => 2,
    }
}

/// As [`sharp_synchronized_try`], for a method that waits for nothing. A call that holds the object is paused while
/// this one runs, so this one never waits for it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_lock(object: *const u8, name: ManuallyDrop<Text>) -> i64 {
    sharp_synchronized_try(object, name)
}

/// Leaves a synchronized object once.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_leave(object: *const u8) -> bool {
    leave(object.addr());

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

/// What the read of a `lazy` property with no value yet does, as natively.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_enter(object: *const u8, slot: i64, name: ManuallyDrop<Text>) -> i64 {
    match enter(object.addr() + 1 + slot as usize, &name) {
        Entry::Taken => 1,
        _ => {
            say(&["Deadlock: `", &named(&name), "` reads itself while it is computed."]);

            2
        }
    }
}

/// Ends what [`sharp_lazy_enter`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_leave(object: *const u8, slot: i64) -> bool {
    leave(object.addr() + 1 + slot as usize);

    true
}

/// The flag of a class's statics that says their first values have run, which is the object's first field.
fn ready(statics: *const u8) -> *mut bool {
    // Compiled code puts a `bool` right after the two words of the header, which Rust pads.
    statics.wrapping_add(HEADER.offsets[1] + size_of::<usize>()).cast_mut().cast()
}

/// What the code that uses a class's statics does, as natively.
///
/// # Safety
///
/// `statics` is the object of a class's statics.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_enter(statics: *const u8, name: ManuallyDrop<Text>) -> i64 {
    // SAFETY: the caller's contract above.
    if unsafe { ready(statics).read() } {
        return 0;
    }
    match enter(statics.addr(), &name) {
        Entry::Taken => 1,
        Entry::Held => 0,
        Entry::Cycle | Entry::Waits => 2,
    }
}

/// Says that the first values of a class's statics have run.
///
/// # Safety
///
/// As [`sharp_statics_enter`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_ready(statics: *const u8) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { ready(statics).write(true) };
    leave(statics.addr());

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
