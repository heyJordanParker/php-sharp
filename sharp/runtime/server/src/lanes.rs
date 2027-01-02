//! The connections each loop of an app that waits keeps, and how another loop answers for one that stands still.
//!
//! Each connection stays on the loop it was spawned on, which costs a request nothing. The system may take that loop's
//! processor from it for milliseconds, or one request of it may compute for as long. A loop that runs then reads and
//! answers the requests that arrived on its connections meanwhile, so they wait for no more than [`STILL`].

use std::cell::Cell;
use std::cell::RefCell;
use std::os::fd::AsRawFd;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU8;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::task::Waker;
use std::time::Duration;
use std::time::Instant;

use crate::Generation;
use crate::Peer;
use crate::Transport;
use crate::lock;

/// How long a loop may pass no mark before the others look at its connections, and how long each waits between looks.
const STILL: Duration = Duration::from_micros(200);

/// How many requests one look answers, so what else waits on the loop that looks waits no longer for them.
const AT_ONCE: usize = 4;

/// No loop uses the connection: its own waits for its next request.
const IDLE: u8 = 0;
/// Its own loop uses it.
const OWNED: u8 = 1;
/// Another loop answers a request of it.
const HELPED: u8 = 2;
/// Another loop left it what its own alone goes on with.
const LEFT: u8 = 3;

/// A connection as the loops share it. The one that takes it reads and writes it alone, until it gives it back.
pub(crate) struct Shared {
    pub(crate) transport: Transport,
    pub(crate) peer: Peer,
    pub(crate) generation: Arc<Generation>,
    state: AtomicU8,
    /// Wakes its own loop's task, which is the same for the connection's life.
    waker: OnceLock<Waker>,
    /// Whether another loop used the connection since its own did last, and what it left.
    helped: AtomicBool,
    left: Mutex<Left>,
}

/// What a loop leaves of a connection of another.
#[derive(Default)]
pub(crate) struct Left {
    /// Whether it answered a request.
    pub(crate) answered: bool,
    /// Whether the connection ends with it.
    pub(crate) ended: bool,
    /// The bytes it read and did not answer.
    pub(crate) rest: Vec<u8>,
}

impl Shared {
    pub(crate) fn new(transport: Transport, peer: Peer, generation: Arc<Generation>) -> Arc<Self> {
        Arc::new(Self {
            transport,
            peer,
            generation,
            state: AtomicU8::new(OWNED),
            waker: OnceLock::new(),
            helped: AtomicBool::new(false),
            left: Mutex::default(),
        })
    }

    fn take(&self, by: u8) -> bool {
        self.state.compare_exchange(IDLE, by, Ordering::Acquire, Ordering::Relaxed).is_ok()
    }

    /// Takes the connection for its own loop, or has the one that uses it wake `waker` as it gives it back.
    pub(crate) fn own(&self, waker: &Waker) -> bool {
        self.waker.get_or_init(|| waker.clone());

        match self.state.load(Ordering::Acquire) {
            OWNED => true,
            // No other loop takes what is left.
            LEFT => {
                self.state.store(OWNED, Ordering::Relaxed);

                true
            }
            _ => self.take(OWNED),
        }
    }

    /// Leaves the connection to whichever loop its next request finds running.
    pub(crate) fn leave(&self) {
        self.state.store(IDLE, Ordering::Release);
    }

    /// What another loop left of the connection, where one used it since its own did last.
    pub(crate) fn left(&self) -> Option<Left> {
        (self.helped.load(Ordering::Relaxed) && self.helped.swap(false, Ordering::Relaxed))
            .then(|| std::mem::take(&mut *lock(&self.left)))
    }

    /// Gives the connection another loop took back to its own.
    pub(crate) fn give_back(&self, left: Left) {
        // Another loop may answer the next request too, unless this one left bytes, an end, or a request it could not
        // answer.
        let state = if left.answered && !left.ended && left.rest.is_empty() { IDLE } else { LEFT };
        {
            let mut held = lock(&self.left);
            held.answered |= left.answered;
            held.ended = left.ended;
            held.rest = left.rest;
        }
        self.helped.store(true, Ordering::Relaxed);
        self.state.store(state, Ordering::Release);
        if let Some(waker) = self.waker.get() {
            waker.wake_by_ref();
        }
    }
}

/// One loop, as the others see it.
#[repr(align(128))]
pub(crate) struct Lane {
    /// When the loop last passed a mark, in nanoseconds since [`START`], or 0 while it waits for events.
    mark: AtomicU64,
    connections: Mutex<Vec<Arc<Shared>>>,
}

impl Lane {
    pub(crate) fn new() -> Self {
        Self { mark: AtomicU64::new(0), connections: Mutex::default() }
    }

    /// Whether the loop runs, and passed no mark for [`STILL`] before `now`.
    pub(crate) fn stands_still(&self, now: Instant) -> bool {
        let marked = self.mark.load(Ordering::Relaxed);

        marked != 0 && nanoseconds(now).saturating_sub(marked) > nanoseconds_of(STILL)
    }
}

/// A connection's place among its loop's, until this drops.
pub(crate) struct Listed {
    lane: Arc<Lane>,
    pub(crate) shared: Arc<Shared>,
}

impl Drop for Listed {
    fn drop(&mut self) {
        lock(&self.lane.connections).retain(|held| !Arc::ptr_eq(held, &self.shared));
    }
}

static START: OnceLock<Instant> = OnceLock::new();

fn nanoseconds(now: Instant) -> u64 {
    nanoseconds_of(now.duration_since(*START.get_or_init(|| now))).max(1)
}

fn nanoseconds_of(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

/// The loop a thread runs: its own lane, every lane of its generation, and when it looks at the others next.
struct Running {
    own: usize,
    lanes: Arc<Vec<Arc<Lane>>>,
}

thread_local! {
    static RUNNING: RefCell<Option<Running>> = const { RefCell::new(None) };
    static NEXT_LOOK: Cell<u64> = const { Cell::new(0) };
    /// The lane that waits for events which the next look reads, one at each look.
    static NEXT_WAITING: Cell<usize> = const { Cell::new(0) };
}

/// Names the calling thread the one that runs the loop of the lane `own`.
pub(crate) fn run(own: usize, lanes: Arc<Vec<Arc<Lane>>>) {
    RUNNING.set(Some(Running { own, lanes }));
}

/// Lists a connection among the calling thread's loop's, or none where its loop has no lane.
pub(crate) fn list(shared: impl FnOnce() -> Option<Arc<Shared>>) -> Option<Listed> {
    RUNNING.with_borrow(|running| {
        let lane = Arc::clone(running.as_ref().and_then(|running| running.lanes.get(running.own))?);
        let shared = shared()?;
        lock(&lane.connections).push(Arc::clone(&shared));

        Some(Listed { lane, shared })
    })
}

/// Says that the calling thread's loop waits for events.
pub(crate) fn waits() {
    mark(0);
}

/// Says that the calling thread's loop runs again at `at`.
pub(crate) fn runs(at: Instant) {
    mark(nanoseconds(at));
}

/// Says that the calling thread's loop runs at `at`, and gives the connections it takes over from the loops that do
/// not, each with a request to read.
pub(crate) fn passes(at: Instant) -> Vec<Arc<Shared>> {
    let now = nanoseconds(at);
    mark(now);
    if now < NEXT_LOOK.get() {
        return Vec::new();
    }
    let taken = look(at);
    // A loop that stood still left more than one look takes.
    let still = if taken.is_empty() { nanoseconds_of(STILL) } else { 0 };
    NEXT_LOOK.set(now + still);

    taken
}

fn mark(at: u64) {
    RUNNING.with_borrow(|running| {
        if let Some(lane) = running.as_ref().and_then(|running| running.lanes.get(running.own)) {
            lane.mark.store(at, Ordering::Relaxed);
        }
    });
}

#[cold]
#[inline(never)]
fn look(now: Instant) -> Vec<Arc<Shared>> {
    RUNNING.with_borrow(|running| {
        let mut taken = Vec::new();
        let Some(Running { own, lanes }) = running else { return taken };
        let waiting = NEXT_WAITING.get() % lanes.len().max(1);
        NEXT_WAITING.set(waiting + 1);
        for step in 1..lanes.len() {
            let at = (own + step) % lanes.len();
            let Some(lane) = lanes.get(at) else { continue };
            // A loop that waits for events may have some, and wait for a processor to run on.
            let waits = at == waiting && lane.mark.load(Ordering::Relaxed) == 0;
            if waits || lane.stands_still(now) {
                take_ready(lane, &mut taken);
            }
            if taken.len() >= AT_ONCE {
                break;
            }
        }

        taken
    })
}

/// Takes the idle connections of `lane` that have something to read, as many as a look may.
fn take_ready(lane: &Lane, taken: &mut Vec<Arc<Shared>>) {
    let Ok(connections) = lane.connections.try_lock() else { return };
    let idle: Vec<&Arc<Shared>> =
        connections.iter().filter(|shared| shared.state.load(Ordering::Relaxed) == IDLE).collect();
    if idle.is_empty() {
        return;
    }
    let of = |shared: &&Arc<Shared>| libc::pollfd {
        fd: shared.transport.stream.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let mut polled: Vec<libc::pollfd> = idle.iter().map(of).collect();
    // SAFETY: poll reads and writes the array's descriptors, whose connections the lane's list holds open.
    let ready = unsafe { libc::poll(polled.as_mut_ptr(), libc::nfds_t::try_from(polled.len()).unwrap_or(0), 0) };
    if ready <= 0 {
        return;
    }
    for (shared, polled) in idle.into_iter().zip(&polled) {
        if taken.len() >= AT_ONCE {
            return;
        }
        if polled.revents != 0 && shared.take(HELPED) {
            taken.push(Arc::clone(shared));
        }
    }
}
