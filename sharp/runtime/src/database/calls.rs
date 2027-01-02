//! The database calls of one thread, and the code that waits for them.
//!
//! A call starts on the thread's event loop, and ends there. The code that started it asks [`is_over`] between pauses,
//! which notes each call it found running, so [`waited`] wakes that code alone, as its own call ends.

use std::cell::RefCell;
use std::future::poll_fn;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::runtime::Runtime;

use super::answer::Answer;
use super::answer::Failure;

/// What a call stands at.
enum Call {
    /// Nobody's, until a call takes the place.
    Free,
    Running(Option<Waker>),
    Ended(Result<Answer, Failure>),
}

#[derive(Default)]
struct Calls {
    places: Vec<Call>,
    free: Vec<usize>,
    running: usize,
    /// The calls the running code found running since it last paused.
    asked: Vec<i64>,
    /// Who waits for the end of any call, as code that waits for another's turn does.
    anyone: Vec<Waker>,
    /// How many calls have ended.
    ended: u64,
}

thread_local! {
    static CALLS: RefCell<Calls> = RefCell::default();
    /// The loop of a program whose thread has none, as a console program's.
    static OWN: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

impl Calls {
    fn place(&mut self, call: i64) -> Option<&mut Call> {
        self.places.get_mut(usize::try_from(call).ok()?)
    }
}

/// The loop the thread runs in, or else its own.
pub(crate) fn event_loop() -> Handle {
    Handle::try_current().unwrap_or_else(|_| {
        OWN.with_borrow_mut(|own| {
            own.get_or_insert_with(|| {
                let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
                let Ok(runtime) = runtime else {
                    crate::console::end("error: the database driver cannot start its event loop");
                };

                runtime
            })
            .handle()
            .clone()
        })
    })
}

/// Starts a call, and gives its number.
pub(crate) fn start() -> i64 {
    CALLS.with_borrow_mut(|calls| {
        calls.running += 1;
        let place = calls.free.pop().unwrap_or_else(|| {
            calls.places.push(Call::Free);

            calls.places.len() - 1
        });
        calls.places[place] = Call::Running(None);

        i64::try_from(place).unwrap_or(-1)
    })
}

/// Ends the call, which wakes whoever waits for it.
pub(crate) fn end(call: i64, answer: Result<Answer, Failure>) {
    let (waker, anyone) = CALLS.with_borrow_mut(|calls| {
        calls.running = calls.running.saturating_sub(1);
        calls.ended += 1;
        let waker = match calls.place(call) {
            Some(place) => match std::mem::replace(place, Call::Ended(answer)) {
                Call::Running(waker) => waker,
                _ => None,
            },
            None => None,
        };

        (waker, std::mem::take(&mut calls.anyone))
    });
    waker.into_iter().chain(anyone).for_each(Waker::wake);
}

/// Whether the call has ended. One that has not is what the next [`waited`] waits for.
pub(crate) fn is_over(call: i64) -> bool {
    CALLS.with_borrow_mut(|calls| {
        let running = matches!(calls.place(call), Some(Call::Running(_)));
        if running {
            calls.asked.push(call);
        }

        !running
    })
}

/// Takes what an ended call gave, and forgets the call.
pub(crate) fn take(call: i64) -> Option<Result<Answer, Failure>> {
    CALLS.with_borrow_mut(|calls| {
        let place = calls.place(call)?;
        if !matches!(place, Call::Ended(_)) {
            return None;
        }
        let Call::Ended(answer) = std::mem::replace(place, Call::Free) else {
            return None;
        };
        calls.free.push(usize::try_from(call).ok()?);

        Some(answer)
    })
}

/// Forgets the call, whether it ended or not.
pub(crate) fn forget(call: i64) {
    CALLS.with_borrow_mut(|calls| {
        let Some(place) = calls.place(call) else { return };
        match std::mem::replace(place, Call::Free) {
            Call::Free => return,
            Call::Running(_) => calls.running = calls.running.saturating_sub(1),
            Call::Ended(_) => {}
        }
        calls.free.extend(usize::try_from(call));
    });
}

pub(crate) fn has_failed(call: i64) -> bool {
    CALLS.with_borrow_mut(|calls| matches!(calls.place(call), Some(Call::Ended(Err(_)))))
}

/// The lane of an ended call that was given a new one, which forgets the call, or 0 for any other.
pub(super) fn take_fresh(call: i64) -> i64 {
    let fresh = CALLS.with_borrow_mut(|calls| match calls.place(call) {
        Some(Call::Ended(Ok(Answer::Fresh(lane)))) => *lane,
        _ => 0,
    });
    if fresh != 0 {
        take(call);
    }

    fresh
}

/// What one pause waits for.
struct Wait {
    calls: Vec<i64>,
    /// How many calls had ended as it began, where it waits for no call of its own.
    ended: u64,
}

impl Wait {
    /// What the running code found running since its last pause.
    fn begin() -> Self {
        CALLS.with_borrow_mut(|calls| Self { calls: std::mem::take(&mut calls.asked), ended: calls.ended })
    }

    fn poll(&self, context: &Context<'_>) -> Poll<()> {
        CALLS.with_borrow_mut(|calls| {
            if self.calls.is_empty() {
                // With no call running, only code of this thread changes what is waited for.
                if calls.ended != self.ended || calls.running == 0 {
                    return Poll::Ready(());
                }
                calls.anyone.push(context.waker().clone());
                return Poll::Pending;
            }
            for call in &self.calls {
                match calls.place(*call) {
                    Some(Call::Running(waker)) => match waker {
                        Some(held) if held.will_wake(context.waker()) => {}
                        _ => *waker = Some(context.waker().clone()),
                    },
                    _ => return Poll::Ready(()),
                }
            }

            Poll::Pending
        })
    }
}

/// Waits until a call the running code asked about ends or `longest` passes. Code that asked about none waits for the
/// end of any call.
pub fn waited(longest: Option<Duration>) -> impl Future<Output = ()> + 'static {
    let wait = Wait::begin();
    async move {
        let idle = wait.calls.is_empty() && CALLS.with_borrow(|calls| calls.running) == 0;
        match longest {
            Some(longest) if idle => tokio::time::sleep(longest).await,
            None if idle => tokio::task::yield_now().await,
            Some(longest) => drop(tokio::time::timeout(longest, poll_fn(|context| wait.poll(context))).await),
            None => poll_fn(|context| wait.poll(context)).await,
        }
    }
}

/// Runs the thread's own loop until a call ends or `longest` passes. Gives false, having waited for nothing, when no
/// call runs.
pub(crate) fn wait(longest: Option<Duration>) -> bool {
    if CALLS.with_borrow(|calls| calls.running) == 0 {
        return false;
    }
    OWN.with_borrow(|own| {
        let Some(own) = own else { return false };
        own.block_on(waited(longest));

        true
    })
}
