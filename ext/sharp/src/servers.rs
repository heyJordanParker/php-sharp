//! What the database servers a program talks to did for it: their processor time, and the time they stood in line for a
//! processor, each as the server itself counts it. A connection is read where a step or a test starts and ends, and where
//! it comes back to its pool.

use std::collections::BTreeSet;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread::ThreadId;

use crate::driver::lock;

tokio::task_local! {
    /// The thread that started the call the I/O thread runs: a web server's request, or a program.
    pub static OWNER: ThreadId;
}

static COUNTING: AtomicBool = AtomicBool::new(false);
static SWITCHING_ON: AtomicBool = AtomicBool::new(false);
/// The totals of each thread's connections, so a web server's requests don't count each other's.
static TOTALS: LazyLock<Mutex<HashMap<ThreadId, Spent>>> = LazyLock::new(Mutex::default);
static UNSEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The thread a connection is borrowed for.
pub fn owner() -> ThreadId {
    OWNER
        .try_with(|owner| *owner)
        .unwrap_or_else(|_| std::thread::current().id())
}

/// What a server has done for one connection since a start of its own, in nanoseconds.
#[derive(Clone, Copy, Default)]
pub struct Spent {
    pub work: u64,
    pub in_line: u64,
}

/// What a connection's server had done when it was last read.
#[derive(Default)]
pub struct Meter(Mutex<Option<Spent>>);

impl Meter {
    /// Forgets the last reading, as a connection does that another borrows.
    pub fn forget(&self) {
        *lock(&self.0) = None;
    }

    /// Adds what the server did since the last reading to the totals of `owner`.
    pub fn read(&self, owner: ThreadId, now: Spent) {
        if let Some(last) = lock(&self.0).replace(now) {
            let mut totals = lock(&TOTALS);
            let total = totals.entry(owner).or_default();
            total.work += now.work.saturating_sub(last.work);
            total.in_line += now.in_line.saturating_sub(last.in_line);
        }
    }
}

/// Whether anything counts, so that a program that times nothing asks no server.
pub fn counting() -> bool {
    COUNTING.load(Ordering::Relaxed)
}

/// Whether a server that keeps its numbers only once they are switched on may be switched on: `sharp` started the program.
pub fn switching_on() -> bool {
    SWITCHING_ON.load(Ordering::Relaxed)
}

/// Starts counting, which lasts as long as the process.
pub fn count(switch_on: bool) {
    COUNTING.store(true, Ordering::Relaxed);
    if switch_on {
        SWITCHING_ON.store(true, Ordering::Relaxed);
    }
}

/// A server that doesn't tell its work, and what ends that.
pub fn unseen(why: String) {
    lock(&UNSEEN).insert(why);
}

/// The totals of `owner` as "<work> <in line>", then a line for each server that doesn't tell them.
pub fn totals(owner: ThreadId) -> String {
    let total = lock(&TOTALS).get(&owner).copied().unwrap_or_default();
    let mut totals = format!("{} {}", total.work, total.in_line);
    for why in lock(&UNSEEN).iter() {
        totals.push('\n');
        totals.push_str(why);
    }

    totals
}
