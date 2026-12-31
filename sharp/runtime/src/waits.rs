//! The waits of paused `Async` calls. A call that waits for a time pauses its caller, and so on up to the code that
//! runs them, which sleeps until the soonest of the times once every call is paused.

use std::cell::Cell;
use std::cell::RefCell;
use std::os::fd::RawFd;
use std::sync::OnceLock;
use std::task::Poll;
use std::time::Duration;

use tokio::io::Interest;
use tokio::io::unix::AsyncFd;

use crate::clock::hrtime;
use crate::database;
use crate::value::Text;

/// A wait of at most the time it is given.
type Pause = fn(Option<Duration>);

thread_local! {
    /// The soonest time a paused call asked for since the last sleep.
    static SOONEST: Cell<Option<i64>> = const { Cell::new(None) };
    /// What waits in place of the thread's sleep, for a program whose thread has other work meanwhile.
    static PAUSE: Cell<Option<Pause>> = const { Cell::new(None) };
    /// The descriptors whose being readable or writable may end a paused call's wait, since the last sleep.
    static WANTED: RefCell<Vec<(RawFd, Interest)>> = const { RefCell::new(Vec::new()) };
}

/// Waits on the thread's event loop, once some call needs one. No program without such a call links the loop.
static LOOPS: OnceLock<Pause> = OnceLock::new();

/// Has each wait from now on run the thread's event loop.
pub(crate) fn on_a_loop() {
    LOOPS.get_or_init(|| wait_on_the_loop);
}

/// Has the next sleep end once `descriptor` is readable.
pub(crate) fn want(descriptor: RawFd) {
    on_a_loop();
    WANTED.with_borrow_mut(|wanted| wanted.push((descriptor, Interest::READABLE)));
}

/// Has the next sleep end once `descriptor` takes more.
pub(crate) fn want_write(descriptor: RawFd) {
    on_a_loop();
    WANTED.with_borrow_mut(|wanted| wanted.push((descriptor, Interest::WRITABLE)));
}

/// Waits until a descriptor a paused call asked for is ready, a database call of this thread ends, or `longest`
/// passes. The thread's loop watches them on kqueue or epoll, so a wait does no work.
pub fn waited(longest: Option<Duration>) -> impl Future<Output = ()> {
    let mut wanted = WANTED.take();
    wanted.sort_unstable_by_key(|&(descriptor, _)| descriptor);
    // The loop watches a descriptor once, for all that is asked of it.
    wanted.dedup_by(|next, kept| {
        let same = next.0 == kept.0;
        if same {
            kept.1 = kept.1.add(next.1);
        }

        same
    });

    async move {
        if wanted.is_empty() {
            return database::waited(longest).await;
        }
        let watched: Vec<(AsyncFd<RawFd>, Interest)> = wanted
            .into_iter()
            .filter_map(|(descriptor, interest)| {
                // SAFETY: each descriptor belongs to a program a paused call holds, and no call runs while this one
                // sleeps, so it stays open until the watch is dropped.
                let watched = unsafe { AsyncFd::register_with_interest(descriptor, interest) }.ok()?;

                Some((watched, interest))
            })
            .collect();
        // One the loop can't watch is asked again at once.
        if watched.is_empty() {
            return;
        }
        let ready = std::future::poll_fn(|context| {
            let ready = watched.iter().any(|(descriptor, interest)| {
                interest.is_readable() && descriptor.poll_read_ready(context).is_ready()
                    || interest.is_writable() && descriptor.poll_write_ready(context).is_ready()
            });

            if ready { Poll::Ready(()) } else { Poll::Pending }
        });
        if longest.is_none() && !database::is_running() {
            return ready.await;
        }
        tokio::select! {
            () = ready => {}
            () = database::waited(longest) => {}
        }
    }
}

/// Makes this thread's [`sharp_wait`] call `pause`, with the longest it may wait.
pub fn pause_with(pause: Pause) {
    PAUSE.set(Some(pause));
}

/// The time `nanoseconds` from now.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_until(nanoseconds: i64) -> i64 {
    hrtime().saturating_add(nanoseconds)
}

/// Whether the time has come, and otherwise keeps it, for the next sleep to end by it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait_over(time: i64) -> bool {
    let over = hrtime() >= time;
    if !over {
        SOONEST.set(Some(SOONEST.get().map_or(time, |soonest| soonest.min(time))));
    }

    over
}

/// Sleeps until the soonest time a paused call asked for, or until what one waits for is there before it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait() {
    let longest =
        SOONEST.take().map(|soonest| Duration::from_nanos(soonest.saturating_sub(hrtime()).max(0).unsigned_abs()));
    if let Some(pause) = PAUSE.get() {
        return pause(longest);
    }
    match (LOOPS.get(), longest) {
        (Some(wait), _) => wait(longest),
        (None, Some(longest)) => std::thread::sleep(longest),
        (None, None) => {}
    }
}

fn wait_on_the_loop(longest: Option<Duration>) {
    if WANTED.with_borrow(|wanted| !wanted.is_empty()) {
        return database::run(waited(longest));
    }
    if !database::wait(longest)
        && let Some(longest) = longest
    {
        std::thread::sleep(longest);
    }
}

/// Why `Async.parallelAtMost` can't run `at_once` calls together, or nothing where it can.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_at_once_refusal(at_once: i64) -> Text {
    let why = format!("Async.parallelAtMost: atOnce is {at_once}, and it must be 1 or more");

    Text::new(if at_once < 1 { why.into_bytes() } else { Vec::new() })
}
