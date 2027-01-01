//! Stops a page's script that never ends, so a test fails with the reason in place of a run that hangs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

/// How long scripts may run between two answers of the test.
const LIMIT: Duration = Duration::from_secs(20);

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
static ALL: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());

struct Inner {
    isolate: v8::IsolateHandle,
    /// When the work started, in milliseconds since the browser did, or 0.
    since: AtomicU64,
}

#[derive(Clone)]
pub struct Watched(Arc<Inner>);

impl Watched {
    pub fn start(&self) {
        let now = u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.0.since.store(now.max(1), Ordering::Relaxed);
    }

    pub fn stop(&self) {
        self.0.since.store(0, Ordering::Relaxed);
    }
}

pub fn watch(isolate: v8::IsolateHandle) -> Watched {
    let inner = Arc::new(Inner { isolate, since: AtomicU64::new(0) });
    ALL.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(Arc::downgrade(&inner));
    Watched(inner)
}

/// Looks after every page, for as long as the browser runs.
pub fn keep_watch() {
    LazyLock::force(&START);
    std::thread::spawn(|| {
        loop {
            std::thread::park_timeout(Duration::from_secs(1));
            let limit = u64::try_from((START.elapsed().saturating_sub(LIMIT)).as_millis()).unwrap_or_default();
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
