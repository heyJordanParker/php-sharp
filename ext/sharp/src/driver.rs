//! What the database drivers share: a call's lines and fields, the open connections of this process, the pool a scope
//! borrows one from, and an answer in PHP's `serialize` format.
//!
//! A call is one operation line, the connection's number line, and the operation's input. Its answer starts with `+`
//! and the result, or with `!` and the failure.

use std::collections::HashMap;
use std::future::poll_fn;
use std::io::Write as _;
use std::pin::pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::task::Poll;
use std::thread::ThreadId;
use std::time::Duration;

use tokio::sync::OwnedSemaphorePermit;
use tokio::sync::Semaphore;
use tokio::time::Instant;

pub struct Failure {
    pub state: String,
    pub code: i64,
    pub message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure {
            state: "HY000".to_owned(),
            code: 0,
            message,
        }
    }
}

/// The answer to a call: `+` and the result, or `!`, the SQLSTATE, the driver's own error code and the message, each
/// after a line break.
pub fn answer(result: Result<Vec<u8>, Failure>) -> Vec<u8> {
    match result {
        Ok(result) => [b"+".as_slice(), &result].concat(),
        Err(failure) => {
            format!("!{}\n{}\n{}", failure.state, failure.code, failure.message).into_bytes()
        }
    }
}

/// What a process holds: a child `pcntl_fork` makes starts its own, and keeps each value its parents held, which it
/// never drops, as `io.rs` keeps an inherited runtime.
pub struct PerProcess<T>(Mutex<Held<T>>);

/// The value of this process, and each value its parents held, each with the process that made it.
type Held<T> = (Option<(u32, T)>, Vec<(u32, T)>);

impl<T: Default> PerProcess<T> {
    pub const fn new() -> Self {
        PerProcess(Mutex::new((None, Vec::new())))
    }

    pub fn with<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let process = std::process::id();
        let mut held = lock(&self.0);
        let (current, inherited) = &mut *held;
        if current.as_ref().is_none_or(|(owner, _)| *owner != process) {
            // The parent's connections wake the parent's I/O thread when they drop, which a child doesn't have, so a
            // child keeps them, never dropped.
            inherited.extend(current.replace((process, T::default())));
        }

        change(&mut current.get_or_insert_with(|| (process, T::default())).1)
    }
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A connection's number, which no other connection of any driver has.
pub fn number() -> u64 {
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The open connections, by number, of this process.
pub struct Connections<T>(PerProcess<HashMap<u64, Arc<T>>>);

impl<T> Connections<T> {
    pub const fn new() -> Self {
        Connections(PerProcess::new())
    }

    pub fn open(&self, connection: T) -> u64 {
        let id = number();
        self.0.with(|open| open.insert(id, Arc::new(connection)));

        id
    }

    pub fn get(&self, id: u64) -> Result<Arc<T>, String> {
        self.0
            .with(|open| open.get(&id).cloned())
            .ok_or_else(|| "the connection is not open".to_owned())
    }

    /// Each open connection, and whether a call runs on it.
    pub fn all(&self) -> Vec<(Arc<T>, bool)> {
        self.0.with(|open| {
            open.values()
                .map(|one| {
                    // Counted before the clone below adds its own.
                    let busy = Arc::strong_count(one) > 1;

                    (Arc::clone(one), busy)
                })
                .collect()
        })
    }

    /// Takes the connection out: it closes once the last call on it ends.
    pub fn close(&self, id: u64) -> Option<Arc<T>> {
        self.0.with(|open| open.remove(&id))
    }
}

/// The most connections one address, user and password have open, how long a scope waits for one of them, and how long
/// one that nobody uses stays open: Npgsql's `Maximum Pool Size`, `Timeout` and `Connection Idle Lifetime`.
pub const MOST: usize = 100;
pub const WAIT: Duration = Duration::from_secs(15);
pub const IDLE: Duration = Duration::from_secs(300);

/// The clock a pool's deadlines read.
pub trait Clock: Clone + Send + Sync + 'static {
    /// The time since a start of the clock's own.
    fn now(&self) -> Duration;

    /// Ends once `now` is `time` or later.
    fn reaches(&self, time: Duration) -> impl Future<Output = ()> + Send;
}

/// The process's monotonic clock.
#[derive(Clone, Copy)]
pub struct Monotonic;

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();

    *START.get_or_init(Instant::now)
}

impl Clock for Monotonic {
    fn now(&self) -> Duration {
        start().elapsed()
    }

    fn reaches(&self, time: Duration) -> impl Future<Output = ()> + Send {
        tokio::time::sleep_until(start() + time)
    }
}

/// What `work` gives, unless `deadline` ends first.
async fn before<T>(work: impl Future<Output = T>, deadline: impl Future<Output = ()>) -> Option<T> {
    let mut work = pin!(work);
    let mut deadline = pin!(deadline);

    poll_fn(|context| match work.as_mut().poll(context) {
        Poll::Ready(done) => Poll::Ready(Some(done)),
        Poll::Pending => deadline.as_mut().poll(context).map(|()| None),
    })
    .await
}

/// Runs `stop` when a call is dropped before it ended, as at a `timeout` or a step's limit: dropping it here leaves its
/// statement running on the server.
pub struct StopsStatement<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> StopsStatement<F> {
    pub fn new(stop: F) -> Self {
        StopsStatement(Some(stop))
    }

    pub fn ended(mut self) {
        self.0 = None;
    }
}

impl<F: FnOnce()> Drop for StopsStatement<F> {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

/// A connection one scope after another borrows.
pub trait Pooled: Send + Sync + 'static {
    /// Whether an idle connection still reaches its server.
    fn reusable(&self) -> impl Future<Output = bool> + Send;

    /// Takes away all a scope left on the connection. False closes it instead.
    fn reset(&self) -> impl Future<Output = bool> + Send;

    /// Forgets what its server had done, when another borrows it.
    fn forget(&self) {}

    /// Reads what its server has done for `owner`, where the connection tells it.
    fn count(&self, _owner: ThreadId) -> impl Future<Output = ()> + Send {
        async {}
    }

    /// Reads the same while a statement runs on the connection, through a second one.
    fn peek(&self, _owner: ThreadId) -> impl Future<Output = ()> + Send {
        async {}
    }
}

/// A connection a `Database` has borrowed, and its place among its address's connections.
pub struct Borrowed<T> {
    connection: T,
    place: OwnedSemaphorePermit,
    address: Arc<Address<T>>,
    owner: ThreadId,
}

impl<T> std::ops::Deref for Borrowed<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.connection
    }
}

/// The connections of one address, user and password. A borrowed connection holds a place, and an idle one none, since
/// the next borrower takes an idle one before it opens another.
struct Address<T> {
    places: Arc<Semaphore>,
    idle: Mutex<Idle<T>>,
}

struct Idle<T> {
    /// Each idle connection and the time it came back, the newest last.
    connections: Vec<(T, Duration)>,
    /// Whether a task waits to close the oldest.
    reaped: bool,
}

/// A process's connections to databases that many clients share.
pub struct Pool<T, C = Monotonic> {
    clock: C,
    addresses: PerProcess<HashMap<Vec<u8>, Arc<Address<T>>>>,
    borrowed: Connections<Borrowed<T>>,
}

impl<T: Pooled> Pool<T> {
    pub const fn new() -> Self {
        Pool::timed_by(Monotonic)
    }
}

impl<T: Pooled> Default for Pool<T> {
    fn default() -> Self {
        Pool::new()
    }
}

impl<T: Pooled, C: Clock> Pool<T, C> {
    pub const fn timed_by(clock: C) -> Self {
        Pool {
            clock,
            addresses: PerProcess::new(),
            borrowed: Connections::new(),
        }
    }

    /// Borrows a connection to `address`: an idle one, or the one `connect` opens. Gives its number.
    pub async fn open<E: From<String>>(
        &self,
        address: &[u8],
        connect: impl Future<Output = Result<T, E>>,
    ) -> Result<u64, E> {
        let address = self.addresses.with(|addresses| {
            Arc::clone(addresses.entry(address.to_vec()).or_insert_with(|| {
                Arc::new(Address {
                    places: Arc::new(Semaphore::new(MOST)),
                    idle: Mutex::new(Idle {
                        connections: Vec::new(),
                        reaped: false,
                    }),
                })
            }))
        });
        let deadline = self.clock.reaches(self.clock.now() + WAIT);
        let place = before(Arc::clone(&address.places).acquire_owned(), deadline)
            .await
            .and_then(Result::ok)
            .ok_or_else(|| {
                E::from(format!(
                    "all {MOST} connections a process opens to one database were in use for {} seconds",
                    WAIT.as_secs()
                ))
            })?;
        let connection = loop {
            let idle = lock(&address.idle).connections.pop();
            let Some((connection, _)) = idle else {
                break connect.await?;
            };
            if connection.reusable().await {
                break connection;
            }
        };

        connection.forget();
        if crate::servers::counting() {
            connection.count(crate::servers::owner()).await;
        }

        Ok(self.borrowed.open(Borrowed {
            connection,
            place,
            address,
            owner: crate::servers::owner(),
        }))
    }

    pub fn get(&self, id: u64) -> Result<Arc<Borrowed<T>>, String> {
        self.borrowed.get(id)
    }

    /// Reads what the server of each connection borrowed for `owner` has done. With `running`, one a statement runs on
    /// is read through a second connection, and else once that statement has ended.
    pub async fn count(&self, owner: ThreadId, running: bool) {
        for (borrowed, busy) in self.borrowed.all() {
            if borrowed.owner != owner {
                continue;
            }
            if !busy {
                borrowed.connection.count(owner).await;
            } else if running {
                borrowed.connection.peek(owner).await;
            }
        }
    }

    /// Gives the connection back. One a call still runs on closes once that call ends.
    pub async fn close(&self, id: u64) {
        let Some(borrowed) = self.borrowed.close(id).and_then(Arc::into_inner) else {
            return;
        };
        if crate::servers::counting() {
            borrowed.connection.count(borrowed.owner).await;
        }
        if !borrowed.connection.reset().await {
            return;
        }
        let Borrowed {
            connection,
            place,
            address,
            ..
        } = borrowed;
        let mut idle = lock(&address.idle);
        idle.connections.push((connection, self.clock.now()));
        if !std::mem::replace(&mut idle.reaped, true) {
            tokio::spawn(reap(Arc::clone(&address), self.clock.clone()));
        }
        drop(idle);
        drop(place);
    }
}

/// Closes each connection of `address` once nobody used it for `IDLE`.
async fn reap<T: Pooled>(address: Arc<Address<T>>, clock: impl Clock) {
    loop {
        let next = {
            let mut idle = lock(&address.idle);
            let now = clock.now();
            idle.connections.retain(|(_, since)| now < *since + IDLE);
            let Some((_, oldest)) = idle.connections.first() else {
                idle.reaped = false;
                return;
            };
            *oldest + IDLE
        };
        clock.reaches(next).await;
    }
}

pub fn line<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("the call is cut short")?;
    let (head, tail) = rest.split_at(end);
    *rest = &tail[1..];

    Ok(head)
}

/// Reads one `<length>:<bytes>` field.
pub fn field<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let colon = rest
        .iter()
        .position(|byte| *byte == b':')
        .ok_or("a field has no length")?;
    let length: usize = String::from_utf8_lossy(&rest[..colon])
        .parse()
        .map_err(|_| "a field's length is no number")?;
    let end = colon + 1 + length;
    if end > rest.len() {
        return Err("a field is cut short".to_owned());
    }
    let value = &rest[colon + 1..end];
    *rest = &rest[end..];

    Ok(value)
}

/// Takes `sharp run`'s mark out of `settings`, and says whether it was there. It stands in the address the migrations
/// get, whose own user makes the roles whatever user the app passes, so only the database `sharp` starts takes it.
pub fn owner_mark(settings: &mut Vec<(String, String)>) -> Result<bool, Failure> {
    let marked = settings.iter().any(|(key, _)| key == "sharp_owner");
    let local = settings.iter().any(|(key, _)| key == "host")
        && settings.iter().all(|(key, value)| match key.as_str() {
            "host" => value == "127.0.0.1",
            "hostaddr" | "unix_socket" => false,
            _ => true,
        });
    if marked && !local {
        return Err(Failure::from(
            "sharp_owner is only for the database `sharp run` starts at 127.0.0.1: take it out of the address."
                .to_owned(),
        ));
    }
    settings.retain(|(key, _)| key != "sharp_owner");

    Ok(marked)
}

/// The settings PDO reads from a DSN's body, as "host=db;dbname=shop", in their order.
pub fn settings(dsn: &str) -> Vec<(String, String)> {
    dsn.split(';')
        .filter(|pair| !pair.trim().is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key.trim().to_owned(), value.trim().to_owned())
        })
        .collect()
}

pub fn serialized_string(out: &mut Vec<u8>, bytes: &[u8]) {
    let _ = write!(out, "s:{}:\"", bytes.len());
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\";");
}

/// A float as PHP's `serialize` writes it.
pub fn serialized_float(out: &mut Vec<u8>, value: f64) {
    let text = if value.is_nan() {
        "NAN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "INF" } else { "-INF" }.to_owned()
    } else {
        format!("{value:?}")
    };
    let _ = write!(out, "d:{text};");
}
