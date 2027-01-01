//! The work a thread's paused calls wait for, which ends on the thread's own event loop.
//!
//! A call starts its work with [`start`], and the code that started it asks whether it is over between pauses. A
//! console program has no loop of its own, so [`wait`] runs one while every paused call waits. A server's request waits
//! on its worker's loop with [`waited`].

use std::cell::RefCell;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::runtime::Runtime;
use tokio::sync::Notify;

#[derive(Default)]
struct Here {
    running: AtomicUsize,
    ended: Notify,
}

thread_local! {
    static HERE: Arc<Here> = Arc::default();
    /// The loop of a program whose thread has none, as a console program's.
    static OWN: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

/// The loop the thread runs in, or else its own.
fn event_loop() -> Handle {
    Handle::try_current().unwrap_or_else(|_| {
        OWN.with_borrow_mut(|own| {
            own.get_or_insert_with(|| {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                let Ok(runtime) = runtime else {
                    crate::console::end("error: the program cannot start its event loop");
                };

                runtime
            })
            .handle()
            .clone()
        })
    })
}

/// Runs `work` on the thread's loop, whose end wakes the calls that wait.
pub(crate) fn start(work: impl Future<Output = ()> + Send + 'static) {
    let here = HERE.with(Arc::clone);
    here.running.fetch_add(1, Ordering::Relaxed);
    event_loop().spawn(async move {
        work.await;
        here.running.fetch_sub(1, Ordering::Relaxed);
        here.ended.notify_waiters();
    });
}

/// Waits until some work of this thread ends or `longest` passes.
pub async fn waited(longest: Option<Duration>) {
    let here = HERE.with(Arc::clone);
    // Made before the loop runs the work again, so no end goes unheard.
    let ended = here.ended.notified();
    let running = here.running.load(Ordering::Relaxed) > 0;
    match (running, longest) {
        (true, Some(longest)) => drop(tokio::time::timeout(longest, ended).await),
        (true, None) => ended.await,
        (false, Some(longest)) => tokio::time::sleep(longest).await,
        (false, None) => tokio::task::yield_now().await,
    }
}

/// Runs the thread's own loop until some work ends or `longest` passes. Gives false, having waited for nothing, when
/// none runs.
pub(crate) fn wait(longest: Option<Duration>) -> bool {
    if HERE.with(|here| here.running.load(Ordering::Relaxed)) == 0 {
        return false;
    }
    OWN.with_borrow(|own| {
        let Some(own) = own else { return false };
        own.block_on(waited(longest));

        true
    })
}
