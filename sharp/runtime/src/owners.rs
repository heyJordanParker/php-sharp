//! Who holds what the threads of an app share, and which chain of calls waits for whom: a class's statics while their
//! first values run, and their slots while a thread reads or writes one.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicIsize;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use crate::value::HEADER;
use crate::waits;

/// How long a chain that waits pauses before it looks again.
const LOOKS: Duration = Duration::from_micros(100);

thread_local! {
    /// The chain of calls this thread runs, or 0 for one that has held nothing.
    static CHAIN: Cell<u64> = const { Cell::new(0) };
}

/// Each held thing's chain, and the thing each waiting chain waits for. No chain waits where that would close a cycle.
#[derive(Default)]
struct Graph {
    held: HashMap<usize, u64>,
    waiting: HashMap<u64, usize>,
}

impl Graph {
    /// Whether `from` waits, through any number of chains, for what `chain` holds.
    fn waits_for(&self, mut from: u64, chain: u64) -> bool {
        while let Some(holder) = self.waiting.get(&from).and_then(|wanted| self.held.get(wanted)) {
            if *holder == chain {
                return true;
            }
            from = *holder;
        }

        false
    }
}

fn graph() -> MutexGuard<'static, Graph> {
    static GRAPH: LazyLock<Mutex<Graph>> = LazyLock::new(Mutex::default);

    GRAPH.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes the running chain off the thread, as its request pauses.
#[must_use]
pub fn take_chain() -> u64 {
    CHAIN.replace(0)
}

/// Gives the thread the chain that runs again.
pub fn put_chain(chain: u64) {
    CHAIN.set(chain);
}

fn chain() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    if CHAIN.get() == 0 {
        CHAIN.set(NEXT.fetch_add(1, Ordering::Relaxed));
    }

    CHAIN.get()
}

enum Entry {
    /// The chain holds it from now on.
    Taken,
    /// The chain held it already.
    Held,
    /// Waiting for it would never end.
    Cycle,
}

/// Takes `key` for the running chain, once no other chain holds it.
fn enter(key: usize) -> Entry {
    let chain = chain();
    loop {
        {
            let mut graph = graph();
            graph.waiting.remove(&chain);
            match graph.held.get(&key).copied() {
                None => {
                    graph.held.insert(key, chain);
                    return Entry::Taken;
                }
                Some(holder) if holder == chain => return Entry::Held,
                Some(holder) if graph.waits_for(holder, chain) => return Entry::Cycle,
                Some(_) => graph.waiting.insert(chain, key),
            };
        }
        waits::pause(LOOKS);
    }
}

/// The flag of a class's statics that says their first values have run, which is the object's first field.
///
/// # Safety
///
/// `statics` is such an object, which lives as long as the app.
unsafe fn ready(statics: *const u8) -> &'static AtomicBool {
    // SAFETY: the caller's contract above.
    unsafe { AtomicBool::from_ptr(statics.add(HEADER.size.unwrap_or_default()).cast_mut().cast()) }
}

/// What the code that uses a class's statics does: 0, read them, since their first values have run, or the running
/// chain runs them now; 1, run their first values, and then call [`sharp_statics_ready`]; 2, throw, since another
/// chain runs them and waits for what this one holds.
///
/// # Safety
///
/// As [`ready`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_enter(statics: *const u8) -> i64 {
    // SAFETY: the caller's contract above.
    let ready = unsafe { ready(statics) };
    if ready.load(Ordering::Acquire) {
        return 0;
    }
    match enter(statics.addr()) {
        Entry::Taken if ready.load(Ordering::Acquire) => {
            graph().held.remove(&statics.addr());

            0
        }
        Entry::Taken => 1,
        Entry::Held => 0,
        Entry::Cycle => 2,
    }
}

/// Says that the first values of a class's statics have run, which every thread reads from now on.
///
/// # Safety
///
/// As [`ready`], after [`sharp_statics_enter`] gave 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_ready(statics: *const u8) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { ready(statics) }.store(true, Ordering::Release);
    graph().held.remove(&statics.addr());

    true
}

/// A lock of the slots of the classes whose statics fall on it: any number of threads read, or one writes, which may
/// lock again. It is held for the read or the change of a slot alone, so a thread spins for it, and never queues.
struct Slots {
    /// How many threads read, or -1 while one writes.
    state: AtomicIsize,
    /// The thread that writes.
    writer: AtomicUsize,
    /// How many times the writer has locked again.
    depth: AtomicUsize,
}

fn slots(statics: *const u8) -> &'static Slots {
    static SLOTS: [Slots; 64] =
        [const { Slots { state: AtomicIsize::new(0), writer: AtomicUsize::new(0), depth: AtomicUsize::new(0) } }; 64];

    &SLOTS[(statics.addr() / 16) % SLOTS.len()]
}

fn thread() -> usize {
    thread_local! {
        static HERE: u8 = const { 0 };
    }

    HERE.with(|here| std::ptr::from_ref(here).addr())
}

/// Locks the slots of a class's statics to read one, and take a holder of what it holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_read(statics: *const u8) {
    let slots = slots(statics);
    if slots.writer.load(Ordering::Relaxed) == thread() {
        return;
    }
    let mut readers = slots.state.load(Ordering::Relaxed);
    loop {
        if readers < 0 {
            std::thread::yield_now();
            readers = slots.state.load(Ordering::Relaxed);
            continue;
        }
        match slots.state.compare_exchange_weak(readers, readers + 1, Ordering::Acquire, Ordering::Relaxed) {
            Ok(_) => return,
            Err(now) => readers = now,
        }
    }
}

/// Ends what [`sharp_statics_read`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_read_end(statics: *const u8) {
    let slots = slots(statics);
    if slots.writer.load(Ordering::Relaxed) != thread() {
        slots.state.fetch_sub(1, Ordering::Release);
    }
}

/// Locks the slots of a class's statics to change one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_write(statics: *const u8) {
    let slots = slots(statics);
    if slots.writer.load(Ordering::Relaxed) == thread() {
        slots.depth.fetch_add(1, Ordering::Relaxed);
        return;
    }
    while slots.state.compare_exchange_weak(0, -1, Ordering::Acquire, Ordering::Relaxed).is_err() {
        std::thread::yield_now();
    }
    slots.writer.store(thread(), Ordering::Relaxed);
}

/// Ends what [`sharp_statics_write`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_write_end(statics: *const u8) {
    let slots = slots(statics);
    if slots.depth.load(Ordering::Relaxed) > 0 {
        slots.depth.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    slots.writer.store(0, Ordering::Relaxed);
    slots.state.store(0, Ordering::Release);
}
