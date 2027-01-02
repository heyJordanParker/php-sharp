//! Who holds what the threads of an app share, and which chain of calls waits for whom.
//!
//! A chain holds a class's statics while their first values run, a `lazy` property while its value is computed, and a
//! `synchronized` object. What is held stands in parts by its key, so chains that hold different things never wait on
//! one lock, and one graph of who waits for whom lets no chain wait where that would close a cycle. Also the lock of a
//! static's slot, held while a thread reads or writes it.

use std::cell::Cell;
use std::cell::RefCell;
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

use crate::seeded::HashMap;
use crate::value::HEADER;
use crate::value::Text;
use crate::waits;

/// How long a chain that waits pauses before it looks again.
const LOOKS: Duration = Duration::from_micros(100);

thread_local! {
    /// The chain of calls this thread runs, or 0 for one that has held nothing.
    static CHAIN: Cell<u64> = const { Cell::new(0) };
    /// What the last wait that would never end says, for the `DeadlockError` of the code that asked.
    static DEADLOCK: RefCell<String> = const { RefCell::new(String::new()) };
    /// How many things each chain of this thread holds, so one that holds nothing ends without a look at any part.
    static HOLDS: RefCell<HashMap<u64, usize>> = RefCell::default();
    /// What each waiting chain of this thread waits for, as the graph has it. A chain runs and ends on one thread, so
    /// one that doesn't wait, or still waits for the same thing, takes no lock of the graph.
    static WAITING: RefCell<HashMap<u64, usize>> = RefCell::default();
}

/// A thing a chain holds.
struct Held {
    chain: u64,
    /// How many times the chain has entered it again.
    depth: usize,
    name: String,
}

type Part = HashMap<usize, Held>;

/// What chains hold, each in the part its key falls on. A part is locked after the graph, never before it.
static HELD: [LazyLock<Mutex<Part>>; 64] = [const { LazyLock::new(|| Mutex::new(HashMap::default())) }; 64];

/// How many branches of an `Async.parallel` run, whose chains hold for the chain that began them.
static BRANCHES: AtomicUsize = AtomicUsize::new(0);

/// Whether `chain` or a branch of it may hold something.
fn may_hold(chain: u64) -> bool {
    BRANCHES.load(Ordering::Relaxed) > 0 || HOLDS.with_borrow(|holds| holds.contains_key(&chain))
}

/// Notes that `chain` holds `gone` fewer things.
fn let_go(chain: u64, gone: usize) {
    HOLDS.with_borrow_mut(|holds| {
        if let Some(held) = holds.get_mut(&chain) {
            *held = held.saturating_sub(gone);
            if *held == 0 {
                holds.remove(&chain);
            }
        }
    });
}

fn part(key: usize) -> MutexGuard<'static, Part> {
    HELD[(key / 16) % HELD.len()].lock().unwrap_or_else(PoisonError::into_inner)
}

fn parts() -> impl Iterator<Item = MutexGuard<'static, Part>> {
    HELD.iter().map(|part| part.lock().unwrap_or_else(PoisonError::into_inner))
}

/// What chains wait for.
#[derive(Default)]
struct Graph {
    /// The thing each waiting chain waits for.
    waiting: HashMap<u64, usize>,
    /// The chain whose `Async.parallel` began each branch, and which waits for it.
    parents: HashMap<u64, u64>,
    /// What a chain held when a call it may stop began, by the mark that names it.
    marks: HashMap<u64, HashMap<usize, usize>>,
}

impl Graph {
    /// Notes that `chain` waits for `key`, or for nothing.
    fn wait(&mut self, chain: u64, key: Option<usize>) {
        WAITING.with_borrow_mut(|waiting| match key {
            Some(key) => {
                self.waiting.insert(chain, key);
                waiting.insert(chain, key);
            }
            None => {
                self.waiting.remove(&chain);
                waiting.remove(&chain);
            }
        });
    }

    /// The names of what stands between `from` and `chain`, when `from` waits for `chain` through any number of chains:
    /// for what it holds, or for a branch it began. A waiting chain lets go of nothing while the graph is locked, so
    /// what is read here stays so.
    fn waits_for(&self, from: u64, chain: u64) -> Option<Vec<String>> {
        if from == chain {
            return Some(Vec::new());
        }
        let wanted = self
            .waiting
            .get(&from)
            .and_then(|&wanted| part(wanted).get(&wanted).map(|held| (held.chain, held.name.clone())));
        if let Some((holder, name)) = wanted
            && let Some(mut path) = self.waits_for(holder, chain)
        {
            path.insert(0, name);
            return Some(path);
        }

        self.parents
            .iter()
            .filter(|(_, parent)| **parent == from)
            .find_map(|(branch, _)| self.waits_for(*branch, chain))
    }

    /// Whether `chain` is one `of` names, or a branch of one, however far.
    fn descends(&self, mut chain: u64, of: &impl Fn(u64) -> bool) -> bool {
        loop {
            if of(chain) {
                return true;
            }
            let Some(parent) = self.parents.get(&chain) else { return false };
            chain = *parent;
        }
    }

    /// Lets go of all that the chains `of` names, and their branches, hold and wait for. They stopped where they stood,
    /// so they run no `finally` that would leave what they entered.
    fn stopped(&mut self, of: impl Fn(u64) -> bool) {
        for mut part in parts() {
            part.retain(|_, held| {
                let stopped = self.descends(held.chain, &of);
                if stopped {
                    let_go(held.chain, 1);
                }
                !stopped
            });
        }
        let gone: Vec<u64> = self
            .parents
            .keys()
            .chain(self.waiting.keys())
            .copied()
            .filter(|chain| self.descends(*chain, &of))
            .collect();
        for chain in gone {
            self.wait(chain, None);
            self.parents.remove(&chain);
        }
        BRANCHES.store(self.parents.len(), Ordering::Relaxed);
    }

    /// The chain that began the request's calls `chain` is one of.
    fn request(&self, mut chain: u64) -> u64 {
        while let Some(parent) = self.parents.get(&chain) {
            chain = *parent;
        }

        chain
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

fn numbers(count: u64) -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);

    NEXT.fetch_add(count, Ordering::Relaxed)
}

fn chain() -> u64 {
    if CHAIN.get() == 0 {
        CHAIN.set(numbers(1));
    }

    CHAIN.get()
}

/// Begins `count` chains, one for each call an `Async.parallel` of the running chain starts, and gives the first.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_fork(count: i64) -> i64 {
    let (parent, count) = (chain(), count.unsigned_abs());
    let first = numbers(count);
    let mut graph = graph();
    graph.parents.extend((first..first + count).map(|branch| (branch, parent)));
    BRANCHES.store(graph.parents.len(), Ordering::Relaxed);

    first.cast_signed()
}

/// Ends the chains [`sharp_chains_fork`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chains_join(first: i64, count: i64) -> bool {
    let branches = first.cast_unsigned()..first.cast_unsigned().saturating_add(count.unsigned_abs());
    graph().stopped(|chain| branches.contains(&chain));

    true
}

/// Notes what the running chain holds, before a call it may stop, for [`sharp_chain_unwind`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_mark() -> i64 {
    let (chain, mark) = (chain(), numbers(1));
    let mut before = HashMap::default();
    if may_hold(chain) {
        for part in parts() {
            before.extend(part.iter().filter(|(_, held)| held.chain == chain).map(|(key, held)| (*key, held.depth)));
        }
    }
    graph().marks.insert(mark, before);

    mark.cast_signed()
}

/// Ends the call that began after the mark: where it was stopped, the running chain lets go of all it entered since.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_unwind(mark: i64, stopped: bool) -> bool {
    let chain = chain();
    let mut graph = graph();
    let Some(before) = graph.marks.remove(&mark.cast_unsigned()) else { return true };
    if stopped {
        graph.wait(chain, None);
        if may_hold(chain) {
            for mut part in parts() {
                part.retain(|key, held| {
                    let kept = held.chain != chain || before.contains_key(key);
                    if !kept {
                        let_go(chain, 1);
                    }
                    kept
                });
            }
        }
        for (key, depth) in before {
            if let Some(held) = part(key).get_mut(&key) {
                held.depth = depth;
            }
        }
    }

    true
}

/// Ends the running chain, which its request's end stops wherever it stands.
pub fn end_chain() {
    let chain = CHAIN.replace(0);
    if chain != 0 {
        stop_waiting(chain);
        if may_hold(chain) {
            graph().stopped(|other| other == chain);
        }
    }
}

/// Makes `next` the running chain, and gives the one it takes the place of.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chain_run(next: i64) -> i64 {
    let before = chain();
    CHAIN.set(next.cast_unsigned());

    before.cast_signed()
}

/// What the last wait that would never end says.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_deadlock() -> Text {
    Text::new(DEADLOCK.with_borrow(|said| said.clone().into_bytes()))
}

enum Entry {
    /// The chain holds it from now on.
    Taken,
    /// The chain held it already.
    Held,
    /// Another chain holds it.
    Waits,
    /// Waiting for it would never end.
    Cycle,
}

/// Takes `key` for the running chain where no chain holds it, and otherwise gives the other chain that does, with the
/// name of what it holds.
fn take(key: usize, chain: u64, name: &impl Fn() -> String) -> Result<Entry, (u64, String)> {
    let mut part = part(key);
    let Some(held) = part.get(&key) else {
        part.insert(key, Held { chain, depth: 0, name: name() });
        HOLDS.with_borrow_mut(|holds| *holds.entry(chain).or_default() += 1);
        return Ok(Entry::Taken);
    };
    if held.chain == chain {
        return Ok(Entry::Held);
    }

    Err((held.chain, held.name.clone()))
}

/// Ends the wait of the running chain, which holds nothing it waits for while it stands in the graph.
fn stop_waiting(chain: u64) {
    if WAITING.with_borrow(|waiting| waiting.contains_key(&chain)) {
        graph().wait(chain, None);
    }
}

/// Takes `key` for the running chain where no other chain holds it, and otherwise records that the chain waits for it.
fn try_enter(key: usize, name: &impl Fn() -> String) -> Entry {
    let chain = chain();
    // A chain that waits for this already was checked for a cycle, and each wait that would close one later is checked
    // as it begins, so until the holder lets go this chain only looks.
    let waits = WAITING.with_borrow(|waiting| waiting.get(&chain) == Some(&key));
    if waits && part(key).get(&key).is_some_and(|held| held.chain != chain) {
        return Entry::Waits;
    }
    stop_waiting(chain);
    if let Ok(entry) = take(key, chain, name) {
        return entry;
    }
    let mut graph = graph();
    // Looked at again, since its holder may have left it before the graph was locked.
    let (holder, wanted) = match take(key, chain, name) {
        Ok(entry) => return entry,
        Err(other) => other,
    };
    if let Some(path) = graph.waits_for(holder, chain) {
        // What the chain holds that the holder waits for is what closes the cycle.
        let said = match path.last() {
            Some(mine) => {
                format!("Deadlock: `{mine}` waits for `{wanted}`, which is held by a call that waits for `{mine}`.")
            }
            None => format!("Deadlock: `{wanted}` is held by a call that waits for the call that enters it."),
        };
        DEADLOCK.set(said);
        return Entry::Cycle;
    }
    graph.wait(chain, Some(key));

    Entry::Waits
}

/// Ends one entry of `key` by the running chain, or its wait for it.
fn leave(key: usize) {
    let chain = chain();
    stop_waiting(chain);
    let mut part = part(key);
    match part.get_mut(&key) {
        Some(held) if held.chain == chain && held.depth > 0 => held.depth -= 1,
        Some(held) if held.chain == chain => {
            part.remove(&key);
            let_go(chain, 1);
        }
        _ => {}
    }
}

/// Takes `key` for the running chain, pausing its request while another chain holds it.
fn enter(key: usize, name: impl Fn() -> String) -> Entry {
    loop {
        match try_enter(key, &name) {
            Entry::Waits => waits::pause(LOOKS),
            entry => return entry,
        }
    }
}

fn named(name: &Text) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// A synchronized method that waits for nothing of its own enters its object.
///
/// 0 where it did, and then calls
/// [`sharp_synchronized_leave`], 1 where it runs in an object another call of its request holds paused, and 2 where it
/// would wait without end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_lock(object: *const u8, name: std::mem::ManuallyDrop<Text>) -> i64 {
    loop {
        match try_enter(object.addr(), &|| named(&name)) {
            Entry::Taken => return 0,
            Entry::Held => {
                if let Some(held) = part(object.addr()).get_mut(&object.addr()) {
                    held.depth += 1;
                }
                return 0;
            }
            Entry::Cycle => return 2,
            Entry::Waits => {}
        }
        {
            let chain = chain();
            let mut graph = graph();
            let holder = part(object.addr()).get(&object.addr()).map(|held| held.chain);
            // A call of the same request is paused while this one runs, and this one can't pause for it alone.
            if holder.is_some_and(|holder| graph.request(holder) == graph.request(chain)) {
                graph.wait(chain, None);
                return 1;
            }
        }
        waits::pause(LOOKS);
    }
}

/// An `async` synchronized method asks to enter its object: 0 where it did, 1 where it pauses and asks again, and 2
/// where it would wait without end. It calls [`sharp_synchronized_leave`] however it ends.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_try(object: *const u8, name: std::mem::ManuallyDrop<Text>) -> i64 {
    match try_enter(object.addr(), &|| named(&name)) {
        Entry::Taken => 0,
        Entry::Held => {
            if let Some(held) = part(object.addr()).get_mut(&object.addr()) {
                held.depth += 1;
            }
            0
        }
        Entry::Waits => {
            let _ = waits::sharp_wait_over(waits::sharp_wait_until(LOOKS.as_nanos().try_into().unwrap_or(0)));
            1
        }
        Entry::Cycle => 2,
    }
}

/// Leaves a synchronized object once.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_synchronized_leave(object: *const u8) -> bool {
    leave(object.addr());

    true
}

/// Orders the value of a `lazy` property before the flag that says it is computed, as other threads see the two.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_publish() -> bool {
    std::sync::atomic::fence(Ordering::Release);

    true
}

/// Orders the reads of a computed `lazy` property after the read of its flag.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_acquire() -> bool {
    std::sync::atomic::fence(Ordering::Acquire);

    true
}

/// The key of the `lazy` property in the slot of the object.
fn lazy(object: *const u8, slot: i64) -> usize {
    object.addr() + 1 + usize::try_from(slot).unwrap_or(0)
}

/// What the read of a `lazy` property with no value yet does.
///
/// 1, compute it, and then call [`sharp_lazy_leave`]; 2, throw,
/// since the running chain computes it already, or another does and waits for what this one holds; 0, look again,
/// which the caller does after it calls [`sharp_lazy_leave`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_enter(object: *const u8, slot: i64, name: std::mem::ManuallyDrop<Text>) -> i64 {
    match enter(lazy(object, slot), || named(&name)) {
        Entry::Taken => 1,
        Entry::Held => {
            DEADLOCK.set(format!("Deadlock: `{}` reads itself while it is computed.", named(&name)));
            2
        }
        Entry::Cycle | Entry::Waits => 2,
    }
}

/// Ends what [`sharp_lazy_enter`] began.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lazy_leave(object: *const u8, slot: i64) -> bool {
    leave(lazy(object, slot));

    true
}

/// The flag of a class's statics that says their first values have run, which is the object's first field.
///
/// # Safety
///
/// `statics` is such an object, which lives as long as the app.
unsafe fn ready(statics: *const u8) -> &'static AtomicBool {
    // SAFETY: the caller's contract above.
    let flag = unsafe { statics.add(HEADER.size.unwrap_or_default()) };
    // SAFETY: as above, and a `bool` is one byte.
    unsafe { AtomicBool::from_ptr(flag.cast_mut().cast()) }
}

#[cfg(target_arch = "wasm32")]
use alone::{enter as enter_statics, leave as leave_statics};
#[cfg(not(target_arch = "wasm32"))]
use {enter as enter_statics, leave as leave_statics};

/// Whose first values run, where one thread is all there is. They never pause, so the code that finds them running runs
/// for them, and no other chain waits.
#[cfg(target_arch = "wasm32")]
mod alone {
    use std::cell::RefCell;

    use super::Entry;

    thread_local! {
        static RUNNING: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn enter(key: usize, _name: impl Fn() -> String) -> Entry {
        RUNNING.with_borrow_mut(|running| {
            if running.contains(&key) {
                return Entry::Held;
            }
            running.push(key);

            Entry::Taken
        })
    }

    pub(super) fn leave(key: usize) {
        RUNNING.with_borrow_mut(|running| running.retain(|held| *held != key));
    }
}

/// What the code that uses a class's statics does.
///
/// 0, read them, since their first values have run, or the running
/// chain runs them now; 1, run their first values, and then call [`sharp_statics_ready`]; 2, throw, since another
/// chain runs them and waits for what this one holds.
///
/// # Safety
///
/// As [`ready`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_statics_enter(statics: *const u8, name: std::mem::ManuallyDrop<Text>) -> i64 {
    // SAFETY: the caller's contract above.
    let ready = unsafe { ready(statics) };
    if ready.load(Ordering::Acquire) {
        return 0;
    }
    match enter_statics(statics.addr(), || named(&name)) {
        Entry::Taken if ready.load(Ordering::Acquire) => {
            leave_statics(statics.addr());

            0
        }
        Entry::Taken => 1,
        Entry::Held => 0,
        Entry::Cycle | Entry::Waits => 2,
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
    leave_statics(statics.addr());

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

/// Whether no other thread can ever lock a slot.
const ALONE: bool = cfg!(target_arch = "wasm32");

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
    if ALONE {
        return;
    }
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
    if ALONE {
        return;
    }
    let slots = slots(statics);
    if slots.writer.load(Ordering::Relaxed) != thread() {
        slots.state.fetch_sub(1, Ordering::Release);
    }
}

/// Locks the slots of a class's statics to change one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_statics_write(statics: *const u8) {
    if ALONE {
        return;
    }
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
    if ALONE {
        return;
    }
    let slots = slots(statics);
    if slots.depth.load(Ordering::Relaxed) > 0 {
        slots.depth.fetch_sub(1, Ordering::Relaxed);
        return;
    }
    slots.writer.store(0, Ordering::Relaxed);
    slots.state.store(0, Ordering::Release);
}
