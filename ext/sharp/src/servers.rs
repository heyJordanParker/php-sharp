//! What the database servers a program talks to did for it: their processor time, and the time they stood in line for a
//! processor, each as the server itself counts it. A connection is read where a step or a test starts and ends, and where
//! it comes back to its pool.

use std::collections::BTreeSet;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use crate::driver::lock;

static COUNTING: AtomicBool = AtomicBool::new(false);
static SWITCHING_ON: AtomicBool = AtomicBool::new(false);
static WORK: AtomicU64 = AtomicU64::new(0);
static IN_LINE: AtomicU64 = AtomicU64::new(0);
static UNSEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// What a server has done for one connection since a start of its own, in nanoseconds.
#[derive(Clone, Copy)]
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

    /// Adds what the server did since the last reading to the process's totals.
    pub fn read(&self, now: Spent) {
        if let Some(last) = lock(&self.0).replace(now) {
            WORK.fetch_add(now.work.saturating_sub(last.work), Ordering::Relaxed);
            IN_LINE.fetch_add(now.in_line.saturating_sub(last.in_line), Ordering::Relaxed);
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

/// The totals as "<work> <in line>", then a line for each server that doesn't tell them.
pub fn totals() -> String {
    let mut totals = format!(
        "{} {}",
        WORK.load(Ordering::Relaxed),
        IN_LINE.load(Ordering::Relaxed)
    );
    for why in lock(&UNSEEN).iter() {
        totals.push('\n');
        totals.push_str(why);
    }

    totals
}
