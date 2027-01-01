//! The waits of paused `Async` calls. A call that waits for a time pauses its caller, and so on up to the code that
//! runs them, which sleeps until the soonest of the times once every call is paused.

use std::cell::Cell;
use std::time::Duration;

use crate::clock::hrtime;
use crate::value::Text;

/// A wait of at most the time it is given.
type Pause = fn(Option<Duration>);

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
        None => crate::clock::sleep(longest),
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
    // A module reaches no database, so none of its calls waits for one.
    #[cfg(not(target_arch = "wasm32"))]
    if crate::database::wait(longest) {
        return;
    }
    if let Some(longest) = longest {
        crate::clock::sleep(longest);
    }
}

/// `Internal.restOfPage`: the milliseconds until the soonest time a paused call asked for, rounded up, or -1 for none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_page_rest() -> i64 {
    SOONEST.take().map_or(-1, |soonest| soonest.saturating_sub(hrtime()).max(0).saturating_add(999_999) / 1_000_000)
}

/// Why `Async.parallelAtMost` can't run `at_once` calls together, or nothing where it can.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_at_once_refusal(at_once: i64) -> Text {
    let why = format!("Async.parallelAtMost: atOnce is {at_once}, and it must be 1 or more");

    Text::new(if at_once < 1 { why.into_bytes() } else { Vec::new() })
}
