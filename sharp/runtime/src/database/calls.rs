//! The database calls of one thread: each has a number, which compiled code asks about until it ended, and then an
//! answer.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;
use std::time::Duration;

use super::answer::Answer;

/// Why a call failed.
#[derive(Clone)]
pub(super) struct Failure {
    /// The SQLSTATE, or none of a call that no database answered.
    pub state: String,
    /// The driver's own code.
    pub code: i64,
    pub message: String,
    /// Whether no connection opened.
    pub connects: bool,
}

impl Failure {
    /// A failure of the driver itself, as PDO reports one.
    pub fn general(message: impl Into<String>) -> Self {
        Self { state: "HY000".to_owned(), code: 0, message: message.into(), connects: false }
    }

    /// One of a statement behind one that failed in the same transaction, as PostgreSQL words it.
    pub fn stopped() -> Self {
        let state = "25P02".to_owned();
        let message = "current transaction is aborted, commands ignored until end of transaction block";

        Self { message: format!("SQLSTATE[{state}]: {message}"), state, code: 7, connects: false }
    }

    /// One of a connection that broke or never opened.
    pub fn lost(message: impl Into<String>) -> Self {
        Self { state: "08006".to_owned(), code: 7, message: message.into(), connects: false }
    }
}

pub(super) type Ended = Result<Answer, Failure>;

enum State {
    Free,
    Running(Option<Waker>),
    Ended(Ended),
}

struct Call {
    state: State,
    /// How often the place was taken, so a number names one call alone.
    turn: u32,
    /// The `DriverConnection` that started it.
    owner: i64,
    /// Whether it only reads.
    reads: bool,
}

#[derive(Default)]
struct Calls {
    all: Vec<Call>,
    free: Vec<u32>,
    /// Those the running code found unfinished since it last waited.
    awaited: Vec<i64>,
    /// The room of a list of them that was waited for, for the next one.
    spare: Vec<i64>,
}

thread_local! {
    static CALLS: RefCell<Calls> = RefCell::default();
}

fn number(at: u32, turn: u32) -> i64 {
    (i64::from(turn) << 32) | i64::from(at)
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "`number` packs these two halves")]
fn places(call: i64) -> (usize, u32) {
    (call as u32 as usize, (call >> 32) as u32)
}

impl Calls {
    fn of(&mut self, call: i64) -> Option<&mut Call> {
        let (at, turn) = places(call);

        self.all.get_mut(at).filter(|held| held.turn == turn && !matches!(held.state, State::Free))
    }

    fn free(&mut self, call: i64) -> State {
        let (at, _) = places(call);
        let Some(held) = self.of(call) else { return State::Free };
        let state = std::mem::replace(&mut held.state, State::Free);
        // The number stays positive.
        held.turn = (held.turn + 1) & 0x7FFF_FFFF;
        self.free.push(u32::try_from(at).unwrap_or_default());

        state
    }
}

/// The number of a new call of `owner`, which runs until [`end`].
pub(super) fn start(owner: i64, reads: bool) -> i64 {
    CALLS.with_borrow_mut(|calls| {
        if let Some(at) = calls.free.pop() {
            let held = &mut calls.all[at as usize];
            held.state = State::Running(None);
            held.owner = owner;
            held.reads = reads;

            return number(at, held.turn);
        }
        let at = u32::try_from(calls.all.len()).unwrap_or_default();
        calls.all.push(Call { state: State::Running(None), turn: 1, owner, reads });

        number(at, 1)
    })
}

/// Ends the call, and wakes the code that waits for it.
pub(super) fn end(call: i64, ended: Ended) {
    let was = CALLS.with_borrow_mut(|calls| {
        let held = calls.of(call)?;

        Some(std::mem::replace(&mut held.state, State::Ended(ended)))
    });
    if let Some(State::Running(Some(waker))) = was {
        waker.wake();
    }
}

/// A call that ended as it started.
pub(super) fn ended(owner: i64, with: Ended) -> i64 {
    let call = start(owner, true);
    end(call, with);

    call
}

/// Forgets each call of `owner`, whose answers nothing reads any more.
pub(super) fn forget(owner: i64) {
    let dropped: Vec<State> = CALLS.with_borrow_mut(|calls| {
        if calls.free.len() == calls.all.len() {
            return Vec::new();
        }
        let of_owner = |held: &Call| held.owner == owner && !matches!(held.state, State::Free);
        // The calls are freed after they are found, as that changes them.
        #[expect(clippy::needless_collect, reason = "the calls are borrowed while they are looked at")]
        let theirs: Vec<i64> = (0u32..)
            .zip(&calls.all)
            .filter(|(_, held)| of_owner(held))
            .map(|(at, held)| number(at, held.turn))
            .collect();

        theirs.into_iter().map(|call| calls.free(call)).collect()
    });
    drop(dropped);
}

/// Whether a call of `owner` runs that does more than read.
pub(super) fn any_writes(owner: i64) -> bool {
    CALLS.with_borrow(|calls| {
        calls.all.iter().any(|held| held.owner == owner && !held.reads && matches!(held.state, State::Running(_)))
    })
}

/// Whether the call ended. One that runs is among those the next wait ends with.
pub(super) fn is_over(call: i64) -> bool {
    CALLS.with_borrow_mut(|calls| {
        if calls.of(call).is_some_and(|held| matches!(held.state, State::Running(_))) {
            calls.awaited.push(call);

            return false;
        }

        true
    })
}

/// Whether the ended call failed.
pub(super) fn failed(call: i64) -> bool {
    CALLS.with_borrow_mut(|calls| calls.of(call).is_none_or(|held| !matches!(held.state, State::Ended(Ok(_)))))
}

/// The ended call's answer, which is then forgotten.
pub(super) fn take(call: i64) -> Ended {
    match CALLS.with_borrow_mut(|calls| calls.free(call)) {
        State::Ended(ended) => ended,
        _ => Err(Failure::general("the call has no answer")),
    }
}

/// Whether a call of this thread runs that the code which waits next asked about.
pub(super) fn any_awaited() -> bool {
    CALLS.with_borrow(|calls| !calls.awaited.is_empty())
}

/// A wait until one of the calls the running code asked about ends, or `longest` passes.
pub struct Waiting {
    calls: Vec<i64>,
    sleep: Option<Pin<Box<tokio::time::Sleep>>>,
    yielded: bool,
}

impl Waiting {
    /// Takes the calls the running code asked about, so it is made before other code of this thread runs.
    pub(super) fn new(longest: Option<Duration>) -> Self {
        let calls = CALLS.with_borrow_mut(|calls| {
            let spare = std::mem::take(&mut calls.spare);

            std::mem::replace(&mut calls.awaited, spare)
        });

        Self { calls, sleep: longest.map(|longest| Box::pin(tokio::time::sleep(longest))), yielded: false }
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut waited = std::mem::take(&mut self.calls);
        waited.clear();
        // The thread's own end takes its calls first.
        let _ = CALLS.try_with(|calls| calls.borrow_mut().spare = waited);
    }
}

impl Future for Waiting {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        let over = CALLS.with_borrow_mut(|calls| {
            let mut over = false;
            for call in &self.calls {
                match calls.of(*call).map(|held| &mut held.state) {
                    Some(State::Running(Some(waker))) if waker.will_wake(context.waker()) => {}
                    Some(State::Running(waker)) => *waker = Some(context.waker().clone()),
                    _ => over = true,
                }
            }

            over
        });
        if over {
            return Poll::Ready(());
        }
        if let Some(sleep) = &mut self.sleep {
            return sleep.as_mut().poll(context);
        }
        if self.calls.is_empty() {
            if self.yielded {
                return Poll::Ready(());
            }
            self.yielded = true;
            context.waker().wake_by_ref();
        }

        Poll::Pending
    }
}
