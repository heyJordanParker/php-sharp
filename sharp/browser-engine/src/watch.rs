//! Stops a page's script that never ends, so a test fails with the reason in place of a run that hangs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

/// How many milliseconds of the processor scripts may take between two answers of the test. A busy computer, which lets
/// a page stand still for a while, takes none of them.
const LIMIT: u64 = 20_000;

static ALL: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());

struct Inner {
    isolate: v8::IsolateHandle,
    /// What this process had taken of the processor when the work started, or 0.
    since: AtomicU64,
}

#[derive(Clone)]
pub struct Watched(Arc<Inner>);

impl Watched {
    pub fn start(&self) {
        self.0.since.store(taken().max(1), Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.0.since.store(0, Ordering::Relaxed);
    }
}

/// The milliseconds of the processor that this process took, which has one visitor at a time.
fn taken() -> u64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the call only writes the time it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut time) };
    u64::try_from(time.tv_sec * 1000 + time.tv_nsec / 1_000_000).unwrap_or_default()
}

pub fn watch(isolate: v8::IsolateHandle) -> Watched {
    let inner = Arc::new(Inner { isolate, since: AtomicU64::new(0) });
    ALL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Arc::downgrade(&inner));
    Watched(inner)
}

/// Looks after every page, for as long as the browser runs.
pub fn keep_watch() {
    std::thread::spawn(|| {
        loop {
            std::thread::park_timeout(Duration::from_secs(1));
            let limit = taken().saturating_sub(LIMIT);
            ALL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|one| {
                let Some(one) = one.upgrade() else { return false };
                let since = one.since.load(Ordering::Relaxed);
                if since != 0 && since < limit {
                    one.isolate.terminate_execution();
                }
                true
            });
        }
    });
}
