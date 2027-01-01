//! The turn to write a file, which one request of the process has at a time.
//!
//! It passes from one request to the next of the same thread, up to [`IN_A_ROW`] of them, before another thread has it:
//! a lock cohort. That thread then wakes no other, and writes through one connection, whose pages stay those of the
//! file. Each time another connection wrote, SQLite reads its pages again.

#![expect(clippy::future_not_send, reason = "a connection stays on the thread that opened it")]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::sync::oneshot;

use super::spawn;

/// How many requests of one thread write one after another while those of others wait.
const IN_A_ROW: usize = 16;

/// The requests of one thread that wait for the turn.
pub(super) struct Gate {
    turn: Arc<Semaphore>,
    waiting: RefCell<VecDeque<oneshot::Sender<Turn>>>,
    /// Whether the thread waits in line with the others.
    asks: Cell<bool>,
    /// How many of them had the turn since the thread got it.
    passed: Cell<usize>,
}

impl Gate {
    pub fn new(turn: Arc<Semaphore>) -> Rc<Self> {
        Rc::new(Self { turn, waiting: RefCell::default(), asks: Cell::default(), passed: Cell::default() })
    }

    /// The turn, where no one has it or waits for it.
    pub fn try_take(self: &Rc<Self>) -> Option<Turn> {
        if !self.waiting.borrow().is_empty() {
            return None;
        }

        Arc::clone(&self.turn).try_acquire_owned().ok().map(|permit| self.got(permit))
    }

    /// The turn, once the requests before this one had it.
    pub fn take(self: &Rc<Self>) -> impl Future<Output = Option<Turn>> + use<> {
        let (sender, given) = oneshot::channel();
        self.waiting.borrow_mut().push_back(sender);
        self.ask();

        async move { given.await.ok() }
    }

    fn ask(self: &Rc<Self>) {
        if self.asks.replace(true) {
            return;
        }
        let gate = Rc::clone(self);
        spawn(async move {
            let permit = Arc::clone(&gate.turn).acquire_owned().await;
            gate.asks.set(false);
            // Dropped, it goes to the first that waits.
            drop(permit.map(|permit| gate.got(permit)));
        });
    }

    fn got(self: &Rc<Self>, permit: OwnedSemaphorePermit) -> Turn {
        self.passed.set(0);

        Turn { permit: Some(permit), gate: Rc::clone(self) }
    }
}

/// The turn, which its drop passes on.
pub(super) struct Turn {
    permit: Option<OwnedSemaphorePermit>,
    gate: Rc<Gate>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let passed = self.gate.passed.get();
        let next = if passed < IN_A_ROW { self.gate.waiting.borrow_mut().pop_front() } else { None };
        if let Some(next) = next {
            self.gate.passed.set(passed + 1);
            // One that ended meanwhile gives it back, which passes it on again.
            drop(next.send(Self { permit: self.permit.take(), gate: Rc::clone(&self.gate) }));
            return;
        }
        drop(self.permit.take());
        if !self.gate.waiting.borrow().is_empty() {
            self.gate.ask();
        }
    }
}
