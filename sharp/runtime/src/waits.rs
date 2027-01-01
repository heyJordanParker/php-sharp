//! The waits of paused `Async` calls. A call that waits for a time pauses its caller, and so on up to the code that
//! runs them, which sleeps until the soonest of the times once every call is paused.

use std::cell::Cell;
use std::time::Duration;

use crate::clock::hrtime;
use crate::hook::Hook;
use crate::value::Text;

/// A wait of at most the time it is given.
type Pause = fn(Option<Duration>);

/// What runs the database calls until one ends, in a program that started one. No other program links their event loop.
static CALLS: Hook<fn(Option<Duration>) -> bool> = Hook::new();

/// Makes [`sharp_wait`] run the database calls by `wait`, which says whether there was one to run.
pub(crate) fn run_calls_with(wait: fn(Option<Duration>) -> bool) {
    CALLS.set(wait);
}

thread_local! {
    /// The soonest time a paused call asked for since the last sleep.
    static SOONEST: Cell<Option<i64>> = const { Cell::new(None) };
    /// What waits in place of the thread's sleep, for a program whose thread has other work meanwhile.
    static PAUSE: Cell<Option<Pause>> = const { Cell::new(None) };
}

/// Makes this thread's [`sharp_wait`] call `pause`, with the longest it may wait.
pub fn pause_with(pause: Pause) {
    PAUSE.set(Some(pause));
}

/// Waits at most `longest`, while a thread with other work does it.
pub(crate) fn pause(longest: Duration) {
    match PAUSE.get() {
        Some(pause) => pause(Some(longest)),
        None => std::thread::sleep(longest),
    }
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

/// Sleeps until the soonest time a paused call asked for, or runs the database calls until one ends before it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_wait() {
    let longest =
        SOONEST.take().map(|soonest| Duration::from_nanos(soonest.saturating_sub(hrtime()).max(0).unsigned_abs()));
    if let Some(pause) = PAUSE.get() {
        return pause(longest);
    }
    if !CALLS.get().is_some_and(|wait| wait(longest))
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
