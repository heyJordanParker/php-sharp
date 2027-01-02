//! The connections of a thread, and which of them a statement goes to.
//!
//! A [`Pool`] holds a thread's connections to one database. A statement goes to one that is idle, and else to the one
//! with the fewest statements on their way, behind those. A transaction takes a whole connection, a lane, until it ends.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::time::Instant;

use super::answer::Answer;
use super::answer::Failure;
use super::calls;
use super::connect;
use super::connect::Settings;
use super::postgres;
use super::sqlite;
use crate::value::Held;
use crate::value::List;
use crate::value::Text;

/// How many connections a thread opens to one database.
const LANES: usize = 4;
/// How many connections the process has beyond the first of each thread, so a program on many processors stays below the
/// 100 that PostgreSQL takes.
const EXTRA: usize = 32;
/// How many statements are on their way on a connection before the thread opens another.
const DEEP: usize = 4;
/// How many statements are on their way on a connection at most, where a thread has more than one. PostgreSQL answers them
/// one after another, so those behind a slow one wait with it, and the next goes to whichever connection is done first.
const DEEPEST: usize = 8;
/// How long a thread that was refused one more connection asks for none.
const REFUSED: Duration = Duration::from_secs(10);

/// The settings of each pool of the process, by its number.
static SETTINGS: Mutex<BTreeMap<i64, Arc<Settings>>> = Mutex::new(BTreeMap::new());
/// The next pool's number.
static POOLS: AtomicI64 = AtomicI64::new(1);
/// How many of the process's [`EXTRA`] connections are open.
static OPENED: AtomicUsize = AtomicUsize::new(0);

/// A lane's number as a program holds it, which is below zero, so it is never a pool's.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Number(usize);

impl Number {
    fn of(held: i64) -> Option<Self> {
        usize::try_from(held.checked_add(1)?.checked_neg()?).ok().map(Self)
    }

    fn held(self) -> i64 {
        -1 - i64::try_from(self.0).unwrap_or(i64::MAX - 1)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    /// The program sets the connection up.
    Fresh,
    Shared,
    /// A transaction's.
    Taken,
}

/// A connection to one of the databases there is a driver for.
enum Wire {
    Postgres(Box<postgres::Wire>),
    Sqlite(Box<sqlite::Wire>),
}

impl Wire {
    fn load(&self) -> usize {
        match self {
            Self::Postgres(wire) => wire.load(),
            Self::Sqlite(wire) => wire.load(),
        }
    }

    fn is_lost(&self) -> bool {
        match self {
            Self::Postgres(wire) => wire.is_lost(),
            Self::Sqlite(wire) => wire.is_lost(),
        }
    }

    /// Starts the statement, and gives whether it may be one the connection has not run before.
    fn statement(&mut self, lane: Number, call: i64, sql: &Text, parameters: &List<Held>, tied: bool) -> bool {
        match self {
            Self::Postgres(wire) => wire.statement(call, sql, parameters, tied),
            Self::Sqlite(wire) => {
                wire.statement(lane.held(), call, sql, parameters);

                false
            }
        }
    }

    fn batch(&mut self, lane: Number, call: i64, sql: &Text) {
        match self {
            Self::Postgres(wire) => wire.batch(call, sql),
            Self::Sqlite(wire) => wire.batch(lane.held(), call, sql),
        }
    }

    fn settle(&mut self, lane: Number) {
        match self {
            Self::Postgres(wire) => wire.settle(),
            Self::Sqlite(wire) => wire.settle(lane.held()),
        }
    }

    fn close(&mut self) {
        match self {
            Self::Postgres(wire) => wire.close(),
            Self::Sqlite(wire) => wire.close(),
        }
    }
}

struct Lane {
    pool: i64,
    wire: Wire,
    used: Use,
    /// Whether it counts as one of the process's [`EXTRA`].
    extra: bool,
}

enum Waiting {
    Statement { call: i64, sql: Text, parameters: List<Held>, tied: bool },
    Batch { call: i64, sql: Text },
    Take { call: i64 },
}

impl Waiting {
    fn call(&self) -> i64 {
        let (Self::Statement { call, .. } | Self::Batch { call, .. } | Self::Take { call }) = self;

        *call
    }
}

struct Pool {
    settings: Arc<Settings>,
    lanes: Vec<Number>,
    opening: bool,
    waiting: VecDeque<Waiting>,
    /// The one connection for all from now on, since a statement changed its session.
    pinned: Option<Number>,
    refused: Option<Instant>,
}

impl Pool {
    fn new(settings: Arc<Settings>) -> Self {
        Self { settings, lanes: Vec::new(), opening: false, waiting: VecDeque::new(), pinned: None, refused: None }
    }

    /// How many connections the thread opens. SQLite runs a statement on the thread itself, so a second connection would
    /// only wait for the first.
    fn most(&self) -> usize {
        if self.settings.driver == "sqlite" { 1 } else { LANES }
    }
}

#[derive(Default)]
struct Here {
    /// Each lane the thread ever opened by its number, which no later one gets, so a number never names another's.
    lanes: Vec<Option<Box<Lane>>>,
    pools: HashMap<i64, Pool, foldhash::fast::FixedState>,
}

thread_local! {
    static HERE: RefCell<Here> = RefCell::default();
}

/// Keeps what a pool connects with until it is closed, and gives its number.
pub(super) fn pool(settings: Settings) -> i64 {
    let number = POOLS.fetch_add(1, Ordering::Relaxed);
    registry().insert(number, Arc::new(settings));

    number
}

/// Has the program set up each connection of the pool from now on.
pub(super) fn set_up_by_program(pool: i64) {
    if let Some(settings) = settings(pool) {
        settings.sets_up.store(true, Ordering::Relaxed);
    }
}

fn registry() -> MutexGuard<'static, BTreeMap<i64, Arc<Settings>>> {
    SETTINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn settings(pool: i64) -> Option<Arc<Settings>> {
    registry().get(&pool).cloned()
}

/// Whether the statement changes what later statements of its session find, so they need the same connection.
fn pins(sql: &[u8]) -> bool {
    const STARTS: [&[u8]; 9] =
        [b"SET ", b"RESET ", b"LISTEN ", b"PREPARE ", b"DECLARE ", b"LOAD ", b"BEGIN", b"START ", b"DISCARD "];
    const HOLDS: [&[u8]; 3] = [b"SET_CONFIG(", b"PG_ADVISORY_LOCK", b"PG_TRY_ADVISORY_LOCK"];

    let sql = sql.trim_ascii_start();
    let starts = |start: &[u8]| sql.get(..start.len()).is_some_and(|first| first.eq_ignore_ascii_case(start));
    if starts(b"SET LOCAL ") || starts(b"SET TRANSACTION ") {
        return false;
    }
    let upper = || sql.to_ascii_uppercase();

    STARTS.iter().any(|start| starts(start))
        || starts(b"CREATE") && {
            let words = upper();
            let mut words = words.split(u8::is_ascii_whitespace).filter(|word| !word.is_empty()).skip(1).take(2);

            words.any(|word| word == b"TEMP" || word == b"TEMPORARY")
        }
        || starts(b"SELECT") && {
            let upper = upper();

            HOLDS.iter().any(|call| memchr::memmem::find(&upper, call).is_some())
        }
}

impl Here {
    fn lane(&mut self, number: Number) -> Option<&mut Lane> {
        self.lanes.get_mut(number.0)?.as_deref_mut()
    }

    /// The connection for a statement or a transaction, where one can take it now.
    fn pick(&mut self, pool: i64, alone: bool) -> Option<Number> {
        let Self { lanes, pools } = self;
        let pool = pools.get(&pool)?;
        let load = |number: &Number| {
            let lane = lanes.get(number.0)?.as_ref()?;

            (lane.used == Use::Shared && !lane.wire.is_lost()).then(|| lane.wire.load())
        };
        if let Some(pinned) = pool.pinned {
            return load(&pinned).map(|_| pinned);
        }
        let mut best = None;
        for number in &pool.lanes {
            match load(number) {
                Some(0) => return Some(*number),
                Some(load) if best.is_none_or(|(least, _)| load < least) => best = Some((load, *number)),
                _ => {}
            }
        }
        let (load, number) = best?;
        // One that is opened for it has no statements before the transaction's.
        if alone && load >= DEEP && pool.opening || load >= DEEPEST && pool.most() > 1 {
            return None;
        }

        Some(number)
    }

    /// Whether the thread may open one more connection of the pool.
    fn may_open(&self, pool: i64) -> bool {
        let Some(pool) = self.pools.get(&pool) else { return false };
        if pool.opening || pool.pinned.is_some() && !pool.lanes.is_empty() {
            return false;
        }

        pool.lanes.is_empty()
            || pool.lanes.len() < pool.most()
                && pool.refused.is_none_or(|until| Instant::now() >= until)
                && OPENED.load(Ordering::Relaxed) < EXTRA
    }

    /// Sends what waits, as far as a connection takes it.
    fn serve(&mut self, number: i64) {
        while let Some(pool) = self.pools.get_mut(&number)
            && let Some(first) = pool.waiting.pop_front()
        {
            let alone = matches!(first, Waiting::Take { .. });
            let Some(picked) = self.pick(number, alone) else {
                if let Some(pool) = self.pools.get_mut(&number) {
                    pool.waiting.push_front(first);
                }
                break;
            };
            self.give(picked, first);
        }
        self.grow(number);
    }

    /// Starts the work on the lane.
    fn give(&mut self, number: Number, work: Waiting) {
        let Some(lane) = self.lane(number) else { return };
        let (pool, used) = (lane.pool, lane.used);
        let pinning = match work {
            // One the connection keeps prepared was looked at before.
            Waiting::Statement { call, sql, parameters, tied } => {
                lane.wire.statement(number, call, &sql, &parameters, tied) && pins(&sql)
            }
            Waiting::Batch { call, sql } => {
                lane.wire.batch(number, call, &sql);

                // The program begins a transaction of its own on no lane it took.
                pins(&sql) && !(used == Use::Taken && sql.starts_with(b"BEGIN"))
            }
            Waiting::Take { call } => {
                lane.used = Use::Taken;
                calls::end(call, Ok(Answer::Taken(number.held())));

                false
            }
        };
        if pinning
            && used != Use::Fresh
            && let Some(pool) = self.pools.get_mut(&pool)
        {
            pool.pinned.get_or_insert(number);
        }
    }

    /// Opens another connection where statements wait, or many are on their way on each there is.
    fn grow(&mut self, number: i64) {
        let Self { lanes, pools } = self;
        let Some(pool) = pools.get(&number) else { return };
        let busy = |number: &Number| {
            let lane = lanes.get(number.0).and_then(Option::as_ref);

            lane.is_none_or(|lane| lane.used != Use::Shared || lane.wire.load() >= DEEP)
        };
        let waits = !pool.waiting.is_empty() || !pool.lanes.is_empty() && pool.lanes.iter().all(busy);
        if !waits || !self.may_open(number) {
            return;
        }
        let Some(pool) = self.pools.get_mut(&number) else { return };
        pool.opening = true;
        let extra = !pool.lanes.is_empty();
        if extra {
            OPENED.fetch_add(1, Ordering::Relaxed);
        }
        let settings = Arc::clone(&pool.settings);
        calls::event_loop().spawn(open(number, settings, extra));
    }

    /// Takes the lane out of its pool.
    fn remove(&mut self, number: Number) -> Option<i64> {
        let lane = self.lanes.get_mut(number.0)?.take()?;
        if lane.extra {
            OPENED.fetch_sub(1, Ordering::Relaxed);
        }
        self.leave(number, lane.pool);

        Some(lane.pool)
    }

    /// Has the pool give the lane no more work.
    fn leave(&mut self, number: Number, pool: i64) {
        if let Some(pool) = self.pools.get_mut(&pool) {
            pool.lanes.retain(|held| *held != number);
            pool.pinned = pool.pinned.filter(|pinned| *pinned != number);
        }
    }

    /// Adds the connection to its pool. One the program sets up goes to the call that waited longest.
    fn add(&mut self, number: i64, extra: bool, wire: Wire) -> Number {
        let lane = Number(self.lanes.len());
        let Some(pool) = self.pools.get_mut(&number) else { return lane };
        let sets_up = pool.settings.sets_up.load(Ordering::Relaxed);
        let used = if sets_up { Use::Fresh } else { Use::Shared };
        self.lanes.push(Some(Box::new(Lane { pool: number, wire, used, extra })));
        pool.opening = false;
        pool.lanes.push(lane);
        if sets_up {
            match pool.waiting.pop_front() {
                Some(first) => calls::end(first.call(), Ok(Answer::Fresh(lane.held()))),
                None => drop(self.remove(lane)),
            }
        }

        lane
    }

    fn start(&mut self, at: i64, work: Waiting) {
        if let Some(number) = Number::of(at) {
            match self.lane(number) {
                Some(_) => self.give(number, work),
                None => calls::end(work.call(), Err(Failure::refused("the connection is closed"))),
            }
            return;
        }
        let first = match self.pools.get(&at) {
            Some(pool) => pool.waiting.is_empty(),
            None => {
                let Some(settings) = settings(at) else {
                    return calls::end(work.call(), Err(Failure::refused("the connection is closed")));
                };
                self.pools.insert(at, Pool::new(settings));

                true
            }
        };
        match self.pick(at, matches!(work, Waiting::Take { .. })).filter(|_| first) {
            Some(number) => self.give(number, work),
            None => {
                if let Some(pool) = self.pools.get_mut(&at) {
                    pool.waiting.push_back(work);
                }
            }
        }
        self.grow(at);
    }
}

/// Opens a connection of the pool.
async fn open(number: i64, settings: Arc<Settings>, extra: bool) {
    let opened = match &*settings.driver {
        "postgres" => connect::connect(&settings).await.map(Some),
        "sqlite" => Ok(None),
        _ => Err(Failure::refused("a native program reads PostgreSQL and SQLite only")),
    };
    HERE.with_borrow_mut(|here| {
        // The pool may have been closed meanwhile.
        if !here.pools.contains_key(&number) {
            if extra {
                OPENED.fetch_sub(1, Ordering::Relaxed);
            }
            return;
        }
        let added = opened.and_then(|socket| match socket {
            Some(socket) => {
                let lane = here.add(number, extra, Wire::Postgres(Box::default()));
                calls::event_loop().spawn(postgres::drive(lane.held(), socket));

                Ok(())
            }
            None => {
                let wire = sqlite::open(number, &settings)?;
                here.add(number, extra, Wire::Sqlite(Box::new(wire)));

                Ok(())
            }
        });
        match added {
            Ok(()) => here.serve(number),
            Err(failure) => refused(here, number, extra, &failure),
        }
    });
}

/// A connection was not opened. Calls that wait go on with the others, and fail where there are none.
fn refused(here: &mut Here, number: i64, extra: bool, failure: &Failure) {
    if extra {
        OPENED.fetch_sub(1, Ordering::Relaxed);
    }
    let Some(pool) = here.pools.get_mut(&number) else { return };
    pool.opening = false;
    if !pool.lanes.is_empty() {
        pool.refused = Some(Instant::now() + REFUSED);
        return here.serve(number);
    }
    for waiting in std::mem::take(&mut pool.waiting) {
        calls::end(waiting.call(), Err(Failure { connecting: true, ..failure.again() }));
    }
}

/// Runs `with` with the connection of the lane, while there is one.
pub(super) fn with_wire<R>(lane: i64, with: impl FnOnce(Option<&mut postgres::Wire>) -> R) -> R {
    HERE.with_borrow_mut(|here| {
        with(match Number::of(lane).and_then(|number| here.lane(number)) {
            Some(Lane { wire: Wire::Postgres(wire), .. }) => Some(wire),
            _ => None,
        })
    })
}

/// As [`with_wire`], with a connection to SQLite.
pub(super) fn with_sqlite<R>(lane: i64, with: impl FnOnce(Option<&mut sqlite::Wire>) -> R) -> R {
    HERE.with_borrow_mut(|here| {
        with(match Number::of(lane).and_then(|number| here.lane(number)) {
            Some(Lane { wire: Wire::Sqlite(wire), .. }) => Some(wire),
            _ => None,
        })
    })
}

/// The connection of the lane is gone. Who took the lane finds that out as it goes on with it.
pub(super) fn lost(lane: i64) {
    HERE.with_borrow_mut(|here| {
        let Some(number) = Number::of(lane) else { return };
        let Some(lane) = here.lane(number) else { return };
        let (pool, is_held) = (lane.pool, lane.used != Use::Shared);
        here.leave(number, pool);
        if !is_held {
            here.remove(number);
        }
        here.serve(pool);
    });
}

/// The lane's connection answered statements, so it takes what waited for one.
pub(super) fn answered(lane: i64) {
    HERE.with_borrow_mut(|here| {
        let Some(pool) = Number::of(lane).and_then(|number| here.lane(number)).map(|lane| lane.pool) else { return };
        if here.pools.get(&pool).is_some_and(|pool| !pool.waiting.is_empty()) {
            here.serve(pool);
        }
    });
}

/// The lane's connection to SQLite ran what waited for a lock.
pub(super) fn went_on(lane: i64) {
    HERE.with_borrow_mut(|here| {
        let Some(number) = Number::of(lane) else { return };
        let Some(lane) = here.lane(number) else { return };
        let pool = lane.pool;
        if lane.wire.is_lost() && lane.used == Use::Shared {
            here.remove(number);
        }
        here.serve(pool);
    });
}

/// Starts the work on the pool or the lane, and gives its call.
fn start(at: i64, work: impl FnOnce(i64) -> Waiting) -> i64 {
    let call = calls::start();
    HERE.with_borrow_mut(|here| here.start(at, work(call)));

    call
}

pub(super) fn statement(at: i64, sql: &Text, parameters: &List<Held>) -> i64 {
    start(at, |call| Waiting::Statement { call, sql: sql.clone(), parameters: parameters.clone(), tied: false })
}

/// Starts a statement that [`sync`] follows, with others between them. A statement on no lane is not tied, since those of
/// others come between.
pub(super) fn tied(at: i64, sql: &Text, parameters: &List<Held>) -> i64 {
    let tied = Number::of(at).is_some();

    start(at, |call| Waiting::Statement { call, sql: sql.clone(), parameters: parameters.clone(), tied })
}

/// Ends the statements that were tied on the lane.
pub(super) fn sync(at: i64) {
    with_wire(at, |wire| wire.into_iter().for_each(postgres::Wire::sync));
}

/// Starts statements with no parameters, which run as one.
pub(super) fn batch(at: i64, sql: &Text) -> i64 {
    start(at, |call| Waiting::Batch { call, sql: sql.clone() })
}

/// Takes a connection of the pool for the caller alone.
pub(super) fn take(pool: i64) -> i64 {
    start(pool, |call| Waiting::Take { call })
}

/// Gives the lane to its pool, with no transaction left open on it.
pub(super) fn give_back(lane: i64) {
    HERE.with_borrow_mut(|here| {
        let Some(number) = Number::of(lane) else { return };
        let Some(lane) = here.lane(number) else { return };
        let pool = lane.pool;
        lane.used = Use::Shared;
        lane.wire.settle(number);
        if lane.wire.is_lost() {
            here.remove(number);
        }
        here.serve(pool);
    });
}

/// Closes a lane the program could not set up.
pub(super) fn give_up(lane: i64) {
    HERE.with_borrow_mut(|here| {
        if let Some(pool) = Number::of(lane).and_then(|number| here.remove(number)) {
            here.serve(pool);
        }
    });
}

/// Closes the pool, and the thread's connections of it, each once it gave its answers.
pub(super) fn close(pool: i64) {
    registry().remove(&pool);
    HERE.with_borrow_mut(|here| {
        let Some(held) = here.pools.remove(&pool) else { return };
        for waiting in held.waiting {
            calls::end(waiting.call(), Err(Failure::refused("the connection is closed")));
        }
        for number in held.lanes {
            let Some(lane) = here.lane(number) else { continue };
            lane.wire.close();
            if lane.wire.is_lost() && lane.used == Use::Shared {
                here.remove(number);
            }
        }
    });
}
