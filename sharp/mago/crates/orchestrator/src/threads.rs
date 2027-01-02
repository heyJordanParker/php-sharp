//! The threads a run works on.
//!
//! Each thread of a pool costs the run its stack, its own memory of the allocator and the time the system takes to start
//! it. A run that has one changed file to work on is over before most of them have started, so a run that finds a last
//! compile to start from begins with a few, and takes the rest when a step has work for them.

use std::sync::OnceLock;

use rayon::ThreadPool;
use rayon::ThreadPoolBuildError;
use rayon::ThreadPoolBuilder;

/// The threads a run with little work starts with.
const FEW: usize = 8;

/// The most items a step works on without the rest of the threads.
const LITTLE: usize = 32;

/// What the rest of the run's threads are started with, when it started with a few.
static EVERY: OnceLock<(ThreadPoolSettings, OnceLock<Option<ThreadPool>>)> = OnceLock::new();

#[derive(Debug, Clone, Copy)]
struct ThreadPoolSettings {
    threads: usize,
    stack_size: usize,
}

/// Starts the run's threads, each with a stack of `stack_size` bytes: `threads` of them, or a few when `little` says the
/// run may have little to do.
///
/// # Errors
///
/// Returns the error of a second call, or of a thread the system can't start.
pub fn start(threads: usize, stack_size: usize, little: bool) -> Result<(), ThreadPoolBuildError> {
    let few = if little { threads.min(FEW) } else { threads };
    ThreadPoolBuilder::new().num_threads(few).stack_size(stack_size).build_global()?;
    if few < threads {
        let _ = EVERY.set((ThreadPoolSettings { threads, stack_size }, OnceLock::new()));
    }

    Ok(())
}

/// The most threads a step of the run works on.
#[must_use]
pub fn most() -> usize {
    EVERY.get().map_or_else(rayon::current_num_threads, |(settings, _)| settings.threads)
}

/// Runs `work` on one of the run's threads, unless there is only one.
///
/// A step that shares its work from one of them goes on with it at once, and the others take parts of it as they wake.
/// From a thread of its own it would hand the whole step over and wait, and a run has many small ones.
pub fn inside<T>(work: impl FnOnce() -> T + Send) -> T
where
    T: Send,
{
    // The command waits on a thread of its own for the walk of the tests, which a pool of one thread would never run.
    if rayon::current_num_threads() > 1 { rayon::scope(|_| work()) } else { work() }
}

/// Runs `work`, which works on `items` items, on every thread the run may use when they are more than a few threads are
/// for, and else where it is.
pub fn spread<T>(items: usize, work: impl FnOnce() -> T + Send) -> T
where
    T: Send,
{
    let Some((settings, pool)) = EVERY.get().filter(|_| items > LITTLE) else {
        return work();
    };
    let pool = pool.get_or_init(|| {
        // Without the rest of the threads, the few do the work.
        ThreadPoolBuilder::new().num_threads(settings.threads).stack_size(settings.stack_size).build().ok()
    });

    match pool {
        Some(pool) => pool.install(work),
        None => work(),
    }
}
