//! The PostgreSQL connections of one thread, and which of them runs a statement.
//!
//! A connection belongs to the process, and a request has one for itself only from the start of a transaction to its
//! end, and from a statement that may leave something on its connection until its `Database` is disposed. Any other
//! statement goes to whichever connection is free, and a quick read may wait behind others of its kind, so the reads of
//! many requests leave in one packet.

#![expect(clippy::future_not_send, reason = "a connection stays on the thread that opened it")]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use tokio_postgres::Config;

use super::answer::Answer;
use super::calls;
use super::calls::Failure;
use super::spawn;
use super::wire::Before;
use super::wire::Connection;
use super::wire::Heard;
use super::wire::Job;

/// The most connections one address, user and password have open, how long a statement waits for one of them, and how
/// long one that nobody uses stays open: Npgsql's `Maximum Pool Size`, `Timeout` and `Connection Idle Lifetime`.
const MOST: usize = 100;
const WAIT: Duration = Duration::from_secs(15);
const IDLE: Duration = Duration::from_mins(5);

/// How many quick reads may leave in one packet, and how many may wait for one connection.
const BATCH: usize = 16;
const QUEUE: usize = 32;

/// How many connections quick reads alone open.
const FEW: usize = 4;

/// How many connections a thread has in use before what comes next waits for one of them to be given back. Transactions
/// that run side by side past a few for each processor only wait for each other's locks in the server.
const ENOUGH: usize = 8;

/// How often a thread looks at what waits: where nothing that waited got a connection since the last look, all of it goes
/// on beside the others, and where the first has waited for long, one more does.
const LOOK: Duration = Duration::from_millis(10);
const LONG: Duration = Duration::from_millis(100);

/// Everything `DISCARD ALL` does but `DEALLOCATE ALL`, as Npgsql sends it on a connection that keeps prepared
/// statements.
const RESET: &str = "CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; UNLISTEN *; \
    SELECT pg_advisory_unlock_all(); DISCARD PLANS; DISCARD SEQUENCES; DISCARD TEMP";

/// A database server, a database on it and who reads it, for every thread of the process.
pub(super) struct Address {
    config: Config,
    open: AtomicUsize,
    /// How often a change of a table left a prepared statement out of date.
    era: Arc<AtomicU32>,
}

impl Address {
    pub fn new(config: Config) -> Self {
        Self { config, open: AtomicUsize::new(0), era: Arc::default() }
    }
}

/// A place among the address's connections, which its end gives back.
struct Place(Arc<Address>);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}

/// What one `DriverConnection` has a connection for itself for.
struct Session {
    owner: i64,
    connection: Option<Rc<Connection>>,
    /// The statements that wait for the connection.
    waiting: Vec<Job>,
    /// What begins its transaction, which leaves with the first statement of it.
    begin: Option<&'static str>,
    is_in_transaction: bool,
    /// Whether nothing runs its transaction again that a change of a table stopped: `Database.transaction` does, and
    /// `Database.readTransaction` does not.
    runs_once: bool,
    /// Whether something may be left on the connection.
    is_used: bool,
    /// The statements its transaction ran, whose tables no one changes until it ends.
    ran: Vec<u32>,
}

/// The connections of one address on one thread.
pub(super) struct Pool {
    address: Arc<Address>,
    members: RefCell<Vec<Rc<Connection>>>,
    opening: Cell<usize>,
    /// What waits for a connection, and since when.
    waiting: RefCell<VecDeque<(Waiting, Instant)>>,
    sessions: RefCell<Vec<Session>>,
    /// How many connections may be in use now, and how often one that waited got its own.
    allowed: Cell<usize>,
    served: Cell<usize>,
    is_watched: Cell<bool>,
    is_tidied: Cell<bool>,
}

/// What waits for a connection: a statement, or the owner of a session.
enum Waiting {
    Job(Job),
    Owner(i64),
}

impl Pool {
    pub fn new(address: Arc<Address>) -> Self {
        Self {
            address,
            members: RefCell::default(),
            opening: Cell::default(),
            waiting: RefCell::default(),
            sessions: RefCell::default(),
            allowed: Cell::new(ENOUGH),
            served: Cell::default(),
            is_watched: Cell::default(),
            is_tidied: Cell::default(),
        }
    }

    /// Whether the owner has a connection for itself that its next statements see what was left on.
    pub fn has_session(&self, owner: i64) -> bool {
        self.sessions.borrow().iter().any(|session| session.owner == owner && session.is_used)
    }

    /// Runs the statement: on the owner's own connection where its transaction asks or it has one, and else on any.
    pub fn run(self: &Rc<Self>, owner: i64, is_inside: bool, job: Job) {
        let leaves_nothing = job.sql.leaves_nothing;
        let mut sessions = self.sessions.borrow_mut();
        let found = sessions.iter().position(|session| session.owner == owner);
        let at = match found {
            Some(at) if is_inside || !sessions[at].is_in_transaction => at,
            _ if leaves_nothing => {
                drop(sessions);

                return self.give(job);
            }
            _ => {
                sessions.push(Session::new(owner));
                sessions.len() - 1
            }
        };
        let session = &mut sessions[at];
        session.is_used |= !leaves_nothing;
        session.add(job);
        drop(sessions);
        self.ask(owner);
    }

    /// Begins a transaction of the owner's with its next statement.
    pub fn begin(&self, owner: i64, text: &'static str) {
        let mut sessions = self.sessions.borrow_mut();
        let at = sessions.iter().position(|session| session.owner == owner).unwrap_or_else(|| {
            sessions.push(Session::new(owner));
            sessions.len() - 1
        });
        let session = &mut sessions[at];
        session.begin = Some(text);
        session.is_in_transaction = true;
        session.runs_once = text.ends_with("READ ONLY");
        session.ran.clear();
    }

    /// Ends the owner's transaction with `text`, and then the call. One in which nothing ran ends at once.
    pub fn end(self: &Rc<Self>, owner: i64, call: i64, text: &str) {
        let mut sessions = self.sessions.borrow_mut();
        let found = sessions.iter().position(|session| session.owner == owner);
        let Some(at) = found else {
            drop(sessions);

            return calls::end(call, Ok(Answer::empty()));
        };
        let session = &mut sessions[at];
        session.is_in_transaction = false;
        let began = session.begin.take().is_none();
        let connection = session.connection.clone();
        let keeps = session.is_used;
        match connection {
            Some(connection) if began && !connection.is_closed() => {
                connection.batch(Some(call), text);
                if !keeps {
                    sessions.swap_remove(at);
                    drop(sessions);
                    self.release(&connection, false);
                }
            }
            connection => {
                if !keeps {
                    sessions.swap_remove(at);
                }
                drop(sessions);
                // PostgreSQL takes back what a transaction wrote whose connection broke.
                let is_lost = began && connection.is_some() && text != "ROLLBACK";
                calls::end(call, if is_lost { Err(Failure::lost("connection closed")) } else { Ok(Answer::empty()) });
            }
        }
    }

    /// Runs statements with no parameters as one on a connection of the owner's own.
    pub fn batch(self: &Rc<Self>, owner: i64, job: Job) {
        let mut sessions = self.sessions.borrow_mut();
        let at = sessions.iter().position(|session| session.owner == owner).unwrap_or_else(|| {
            sessions.push(Session::new(owner));
            sessions.len() - 1
        });
        sessions[at].is_used = true;
        sessions[at].add(job);
        drop(sessions);
        self.ask(owner);
    }

    /// Gives back the connection the owner has, without anything left on it.
    pub fn close(self: &Rc<Self>, owner: i64) {
        let mut sessions = self.sessions.borrow_mut();
        let Some(at) = sessions.iter().position(|session| session.owner == owner) else { return };
        let session = sessions.swap_remove(at);
        drop(sessions);
        let Some(connection) = session.connection else { return };
        let is_open = session.is_in_transaction && session.begin.is_none();
        if is_open || connection.load() > 0 || connection.is_in_transaction() {
            // PostgreSQL takes back what an unfinished transaction wrote as its connection closes.
            connection.close();
        } else {
            self.release(&connection, session.is_used);
        }
    }

    fn release(self: &Rc<Self>, connection: &Rc<Connection>, is_used: bool) {
        if is_used {
            connection.batch(None, RESET);
        }
        connection.is_taken.set(false);
        self.serve();
    }

    /// Has the owner's session take a connection where it has none, and runs what waits for it.
    fn ask(self: &Rc<Self>, owner: i64) {
        let connection = {
            let mut sessions = self.sessions.borrow_mut();
            let Some(session) = sessions.iter_mut().find(|session| session.owner == owner) else { return };
            let broke = session.connection.as_ref().is_some_and(|connection| connection.is_closed());
            if broke && (!session.is_in_transaction || session.begin.is_some()) {
                session.connection = None;
            }
            match &session.connection {
                Some(connection) => Some(Rc::clone(connection)),
                // It waits for one already.
                None if session.waiting.len() > 1 => return,
                None => self.next(),
            }
        };
        match connection {
            Some(connection) => self.seat(owner, &connection),
            None => self.wait(Waiting::Owner(owner)),
        }
    }

    /// Gives the owner's session the connection, and runs what waited for it.
    fn seat(&self, owner: i64, connection: &Rc<Connection>) {
        let mut sessions = self.sessions.borrow_mut();
        let Some(session) = sessions.iter_mut().find(|session| session.owner == owner) else { return };
        if session.connection.is_none() {
            connection.is_taken.set(true);
            session.connection = Some(Rc::clone(connection));
        }
        let Session { waiting, begin, runs_once, ran, is_in_transaction, .. } = session;
        for mut job in waiting.drain(..) {
            if connection.is_closed() {
                calls::end(job.call, Err(Failure::lost("connection closed")));
                continue;
            }
            if job.parameters.is_empty() {
                connection.batch(Some(job.call), &job.sql.text);
                continue;
            }
            if let Some(begin) = begin.take() {
                job.before = Before::Begin(begin);
            } else if *runs_once && !ran.contains(&job.sql.id) && connection.keeps_rows(&job.sql) {
                job.before = Before::Guard;
            }
            job.joins = *is_in_transaction && !matches!(job.before, Before::Guard);
            if *runs_once {
                ran.push(job.sql.id);
            }
            connection.statement(job);
        }
    }

    /// A connection that runs nothing and no one has, the first opened first, so the others go unused and close.
    fn idle(&self) -> Option<Rc<Connection>> {
        let members = self.members.borrow();

        members.iter().find(|connection| connection.is_free() && connection.load() == 0).map(Rc::clone)
    }

    /// A connection for the next owner of a session, where nothing waited for one before and no more are in use than may
    /// be.
    fn next(&self) -> Option<Rc<Connection>> {
        (self.waiting.borrow().is_empty() && self.taken() < self.allowed.get()).then(|| self.idle()).flatten()
    }

    /// How many connections someone has for itself.
    fn taken(&self) -> usize {
        self.members.borrow().iter().filter(|connection| connection.is_taken.get()).count()
    }

    /// Runs the statement on a connection that no one has for itself.
    fn give(self: &Rc<Self>, job: Job) {
        if !job.sql.is_quick() {
            return match self.idle() {
                Some(connection) => connection.statement(job),
                None => self.wait(Waiting::Job(job)),
            };
        }
        let shared = {
            let members = self.members.borrow();
            let open = members.iter().filter(|connection| connection.is_free() && connection.slow.get() == 0);
            // One that leaves in this turn of the loop, then an idle one, then the one with the fewest before it.
            open.filter(|connection| connection.load() < QUEUE)
                .min_by_key(|connection| {
                    let fresh = connection.fresh.get();

                    (!(1..BATCH).contains(&fresh), connection.load())
                })
                .map(Rc::clone)
        };
        let Some(connection) = shared else { return self.wait(Waiting::Job(job)) };
        if connection.load() >= BATCH && self.members.borrow().len() < FEW && self.opening.get() == 0 {
            self.open();
        }
        connection.statement(job);
    }

    fn wait(self: &Rc<Self>, waiting: Waiting) {
        self.waiting.borrow_mut().push_back((waiting, Instant::now()));
        self.open_allowed();
        self.watch();
    }

    /// Opens connections for what waits, as many as may be in use.
    fn open_allowed(self: &Rc<Self>) {
        while self.opening.get() < self.waiting.borrow().len()
            && self.members.borrow().len() + self.opening.get() < self.allowed.get()
            && self.open()
        {}
    }

    /// Looks at what waits until nothing does.
    fn watch(self: &Rc<Self>) {
        if self.is_watched.replace(true) {
            return;
        }
        let (pool, mut served) = (Rc::downgrade(self), self.served.get());
        spawn(async move {
            loop {
                tokio::time::sleep(LOOK).await;
                let Some(pool) = pool.upgrade() else { return };
                let Some(since) = pool.waiting.borrow().front().map(|(_, since)| *since) else {
                    pool.allowed.set(ENOUGH);
                    pool.is_watched.set(false);

                    return;
                };
                let waited = since.elapsed();
                if waited >= WAIT && pool.opening.get() == 0 {
                    pool.fail_late();
                }
                let allowed = pool.allowed.get();
                let stands = std::mem::replace(&mut served, pool.served.get()) == served;
                pool.allowed.set(if stands {
                    allowed.max(pool.members.borrow().len() + pool.waiting.borrow().len()).min(MOST)
                } else if waited >= LONG {
                    (allowed + 1).min(MOST)
                } else {
                    ENOUGH.max(allowed - 1)
                });
                pool.serve();
                pool.open_allowed();
            }
        });
    }

    /// Fails what waited as long as it may.
    fn fail_late(&self) {
        let message = format!(
            "all {MOST} connections a process opens to one database were in use for {} seconds",
            WAIT.as_secs()
        );
        let late = self.waiting.borrow().iter().filter(|(_, since)| since.elapsed() >= WAIT).count();
        for _ in 0..late {
            let Some(call) = self.first() else {
                // Its owner is gone.
                self.waiting.borrow_mut().pop_front();
                continue;
            };
            self.fail_waiting(Some(call), &Failure { connects: true, ..Failure::general(message.clone()) });
        }
    }

    /// The call of what waits first.
    fn first(&self) -> Option<i64> {
        self.waiting.borrow().front().and_then(|(waiting, _)| match waiting {
            Waiting::Job(job) => Some(job.call),
            Waiting::Owner(owner) => self.first_of(*owner),
        })
    }

    /// The call the owner's session waits for a connection with.
    fn first_of(&self, owner: i64) -> Option<i64> {
        let sessions = self.sessions.borrow();
        let session = sessions.iter().find(|session| session.owner == owner)?;

        session.waiting.first().map(|job| job.call)
    }

    /// Fails what waits for a connection: what waits with `call`, or all of it.
    fn fail_waiting(&self, call: Option<i64>, failure: &Failure) {
        let mut waiting = self.waiting.borrow_mut();
        let mut failed = Vec::new();
        waiting.retain(|(held, _)| {
            let with = match held {
                Waiting::Job(job) => Some(job.call),
                Waiting::Owner(owner) => self.first_of(*owner),
            };
            if call.is_some() && call != with {
                return true;
            }
            match held {
                Waiting::Job(job) => failed.push(job.call),
                Waiting::Owner(owner) => {
                    if let Some(session) = self.sessions.borrow_mut().iter_mut().find(|session| session.owner == *owner)
                    {
                        failed.extend(session.waiting.drain(..).map(|job| job.call));
                    }
                }
            }

            false
        });
        drop(waiting);
        for call in failed {
            calls::end(call, Err(failure.clone()));
        }
    }

    /// Starts to open another connection where the address may have one more, and a thread may always have one.
    fn open(self: &Rc<Self>) -> bool {
        let address = &self.address;
        if address.open.fetch_add(1, Ordering::Relaxed) >= MOST
            && !(self.members.borrow().is_empty() && self.opening.get() == 0)
        {
            address.open.fetch_sub(1, Ordering::Relaxed);

            return false;
        }
        let place = Place(Arc::clone(address));
        self.opening.set(self.opening.get() + 1);
        if !self.is_tidied.replace(true) {
            self.tidy();
        }
        let pool = Rc::clone(self);
        spawn(async move {
            let opened = Connection::open(&pool.address.config, &pool.address.era).await;
            pool.opening.set(pool.opening.get() - 1);
            match opened {
                Ok(connection) => {
                    pool.members.borrow_mut().push(Rc::clone(&connection));
                    pool.serve();
                    pool.keep(&connection).await;
                }
                Err(failure) => {
                    drop(place);
                    // The others may still get a connection that is open.
                    let is_last = pool.members.borrow().is_empty() && pool.opening.get() == 0;
                    let first = pool.first();
                    pool.fail_waiting(first.filter(|_| !is_last), &failure);
                }
            }
        });

        true
    }

    /// Runs the connection until it closes.
    async fn keep(self: &Rc<Self>, connection: &Rc<Connection>) {
        let mut heard = Heard::default();
        loop {
            poll_fn(|context| connection.poll(context, &mut heard)).await;
            if heard.broke {
                self.members.borrow_mut().retain(|member| !Rc::ptr_eq(member, connection));
            }
            let waits = !self.waiting.borrow().is_empty();
            for (call, ended) in heard.ended.drain(..) {
                calls::end(call, ended);
            }
            for job in heard.left.drain(..) {
                self.give(job);
            }
            if heard.broke {
                // What waits for a connection opens one in the place of this.
                if !self.waiting.borrow().is_empty() {
                    self.open();
                }

                return;
            }
            if waits {
                self.serve();
            }
        }
    }

    /// Gives the free connections what waits for one.
    fn serve(self: &Rc<Self>) {
        while !self.waiting.borrow().is_empty() {
            let Some(connection) = self.idle() else { return };
            let is_owner = matches!(self.waiting.borrow().front(), Some((Waiting::Owner(_), _)));
            if is_owner && self.taken() >= self.allowed.get() {
                return;
            }
            self.served.set(self.served.get() + 1);
            let next = self.waiting.borrow_mut().pop_front();
            match next {
                Some((Waiting::Job(job), _)) => connection.statement(job),
                Some((Waiting::Owner(owner), _)) => self.seat(owner, &connection),
                None => return,
            }
        }
    }

    /// Closes each connection that nothing used for a while.
    fn tidy(self: &Rc<Self>) {
        let pool = Rc::downgrade(self);
        spawn(async move {
            loop {
                tokio::time::sleep(IDLE / 5).await;
                let Some(pool) = pool.upgrade() else { return };
                for connection in &*pool.members.borrow() {
                    if connection.is_free() && connection.load() == 0 && connection.rested() >= IDLE {
                        connection.close();
                    }
                }
            }
        });
    }
}

impl Session {
    fn new(owner: i64) -> Self {
        Self {
            owner,
            connection: None,
            waiting: Vec::new(),
            begin: None,
            is_in_transaction: false,
            runs_once: false,
            is_used: false,
            ran: Vec::new(),
        }
    }

    fn add(&mut self, job: Job) {
        self.waiting.push(job);
    }
}
