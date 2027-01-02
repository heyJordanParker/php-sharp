//! One connection to PostgreSQL, which speaks version 3 of its protocol on the loop of its thread.
//!
//! Statements go out one behind the other, before the answers of those in front are back, and each ends with a `Sync` of
//! its own, so one that fails takes none of the others with it. Those of one transaction that leave together share one,
//! as the first that fails ends them all, and PostgreSQL answers them in one packet. What the loop's other tasks ask for
//! before this one runs again leaves in one packet.

#![expect(clippy::future_not_send, reason = "a connection stays on the thread that opened it")]
#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's numbers are big-endian")]

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::poll_fn;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::os::fd::AsRawFd;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;
use std::task::Context;
use std::task::Poll;
use std::task::Waker;
use std::time::Duration;
use std::time::Instant;

use hashbrown::HashMap;
use postgres_protocol::authentication::md5_hash;
use postgres_protocol::authentication::sasl::ChannelBinding;
use postgres_protocol::authentication::sasl::SCRAM_SHA_256;
use postgres_protocol::authentication::sasl::ScramSha256;
use tokio::io::Interest;
use tokio::net::TcpStream;
use tokio::net::UnixStream;
use tokio_postgres::Config;
use tokio_postgres::config::Host;
use tokio_postgres::config::LoadBalanceHosts;
use tokio_postgres::config::SslMode;
use tokio_postgres::config::TargetSessionAttrs;

use super::answer;
use super::answer::Answer;
use super::answer::Names;
use super::answer::kind_of;
use super::calls::Ended;
use super::calls::Failure;
use super::statement::Sql;
use crate::value::Text;

/// How many statements a connection keeps prepared.
const KEPT: usize = 100;

/// The `Sync` that ends a statement.
const SYNC: &[u8] = &[b'S', 0, 0, 0, 4];

/// How much one read takes at most.
const CHUNK: usize = 64 * 1024;

thread_local! {
    /// Where each connection of the thread reads into, so a waiting one holds no buffer.
    static CHUNKS: RefCell<Box<[u8]>> = RefCell::new(vec![0; CHUNK].into());
}

enum Stream {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl Stream {
    /// Reads what came. A read that leaves room took all of it, so the stream is ready again only once more comes, and
    /// no second call to the system asks for that.
    fn try_read(&self, into: &mut [u8]) -> std::io::Result<usize> {
        let fd = match self {
            Stream::Tcp(stream) => stream.as_raw_fd(),
            Stream::Unix(stream) => stream.as_raw_fd(),
        };
        let mut taken = None;
        let read = || {
            // SAFETY: the bytes are `into`'s, which the call writes at most.
            let length = unsafe { libc::recv(fd, into.as_mut_ptr().cast(), into.len(), 0) };
            let length = usize::try_from(length).map_err(|_| std::io::Error::last_os_error())?;
            taken = Some(length);
            if length > 0 && length < into.len() { Err(ErrorKind::WouldBlock.into()) } else { Ok(()) }
        };
        let read = match self {
            Stream::Tcp(stream) => stream.try_io(Interest::READABLE, read),
            Stream::Unix(stream) => stream.try_io(Interest::READABLE, read),
        };

        taken.map_or_else(|| read.and(Err(ErrorKind::WouldBlock.into())), Ok)
    }

    fn try_write(&self, bytes: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Tcp(stream) => stream.try_write(bytes),
            Stream::Unix(stream) => stream.try_write(bytes),
        }
    }

    fn poll_read_ready(&self, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self {
            Stream::Tcp(stream) => stream.poll_read_ready(context),
            Stream::Unix(stream) => stream.poll_read_ready(context),
        }
    }

    fn poll_write_ready(&self, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self {
            Stream::Tcp(stream) => stream.poll_write_ready(context),
            Stream::Unix(stream) => stream.poll_write_ready(context),
        }
    }
}

/// The columns a prepared statement gives: each one's kind in an answer, and its name.
struct Columns {
    kinds: Vec<u32>,
    names: Names,
}

/// A statement as one connection has it prepared.
struct Prepared {
    id: u32,
    /// Whether PostgreSQL said that it parsed it.
    parsed: Cell<bool>,
    /// The address's count of changed tables as it was parsed.
    era: u32,
    columns: RefCell<Option<Rc<Columns>>>,
    used: Cell<u64>,
}

/// What starts before a statement in the same packet, and keeps it from running where it fails itself.
#[derive(Clone, Default)]
pub(super) enum Before {
    #[default]
    Nothing,
    /// The transaction begins with the statement: the text that begins it.
    Begin(&'static str),
    /// The transaction goes on after the statement where the plan PostgreSQL kept of it is out of date.
    Guard,
}

/// A statement to run.
pub(super) struct Job {
    pub call: i64,
    pub sql: Rc<Sql>,
    /// The number of parameters and each one's length and bytes, as `Bind` takes them.
    pub parameters: Vec<u8>,
    pub before: Before,
    /// Whether it is part of a transaction, whose statements that leave together share a `Sync`.
    pub joins: bool,
    /// Whether it ran on a connection that broke before it answered.
    pub again: bool,
}

/// What a connection waits to hear the end of.
enum Asked {
    Statement {
        job: Job,
        prepared: Rc<Prepared>,
        /// Whether the connection had it prepared before, so its plan may be out of date.
        kept: bool,
        /// Whether the `Sync` of a later statement ends it.
        is_joined: bool,
    },
    /// Statements with no parameters, run as one.
    Batch(Option<i64>),
}

impl Asked {
    /// Whether it ends with its command that ended as the `completed`th, and not with a `Sync`.
    fn ends_after(&self, completed: usize) -> bool {
        match self {
            Asked::Statement { job, is_joined: true, .. } => {
                completed == if matches!(job.before, Before::Begin(_)) { 2 } else { 1 }
            }
            _ => false,
        }
    }
}

/// The rows that came so far of the statement in front.
#[derive(Default)]
struct Coming {
    /// How many bytes of the buffer they start behind.
    start: usize,
    rows: usize,
    affected: i64,
    /// How many commands of it ended, one of which may have begun its transaction.
    completed: usize,
    failure: Option<Failure>,
}

#[derive(Default)]
struct Reading {
    buffer: Vec<u8>,
    /// How much of the buffer was read.
    at: usize,
    coming: Option<Coming>,
}

pub(super) struct Connection {
    stream: Stream,
    out: RefCell<Vec<u8>>,
    waker: RefCell<Option<Waker>>,
    asked: RefCell<VecDeque<Asked>>,
    reading: RefCell<Reading>,
    prepared: RefCell<HashMap<u32, Rc<Prepared>, foldhash::fast::RandomState>>,
    clock: Cell<u64>,
    /// When the statement in front began to run, as far as this side knows.
    began: Cell<Instant>,
    /// The state of the transaction at the last `ReadyForQuery`.
    status: Cell<u8>,
    /// Whether one request has it for itself.
    pub is_taken: Cell<bool>,
    /// How many of its statements others don't wait behind.
    pub slow: Cell<usize>,
    /// How many statements it was given since it last wrote.
    pub fresh: Cell<usize>,
    is_closed: Cell<bool>,
    /// How often a change of a table left a prepared statement of the address out of date.
    era: Arc<AtomicU32>,
}

/// What a round of a connection's task brought.
#[derive(Default)]
pub(super) struct Heard {
    /// The calls that ended.
    pub ended: Vec<(i64, Ended)>,
    /// The statements that another connection can still run, as this one broke before they answered.
    pub left: Vec<Job>,
    /// Whether the connection broke.
    pub broke: bool,
    /// The statements whose answers it just read.
    ran: Vec<Rc<Sql>>,
}

fn put(out: &mut Vec<u8>, kind: u8, write: impl FnOnce(&mut Vec<u8>)) {
    out.push(kind);
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    write(out);
    let length = u32::try_from(out.len() - start).unwrap_or(u32::MAX);
    out[start..start + 4].copy_from_slice(&length.to_be_bytes());
}

/// Has the server forget a prepared statement.
fn forget(out: &mut Vec<u8>, id: u32) {
    put(out, b'C', |out| {
        out.push(b'S');
        name(out, id);
    });
}

/// Writes the name of a prepared statement, which takes none for 0.
fn name(out: &mut Vec<u8>, id: u32) {
    if id > 0 {
        out.push(b's');
        out.extend_from_slice(itoa::Buffer::new().format(id).as_bytes());
    }
    out.push(0);
}

fn parse(out: &mut Vec<u8>, id: u32, text: &str) {
    put(out, b'P', |out| {
        name(out, id);
        out.extend_from_slice(text.as_bytes());
        out.extend_from_slice(&[0, 0, 0]);
    });
}

/// Runs a prepared statement, whose rows come in the binary format.
fn run(out: &mut Vec<u8>, id: u32, parameters: &[u8]) {
    put(out, b'B', |out| {
        out.push(0);
        name(out, id);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(parameters);
        out.extend_from_slice(&[0, 1, 0, 1]);
    });
    out.extend_from_slice(&[b'E', 0, 0, 0, 9, 0, 0, 0, 0, 0]);
}

/// Runs a text with no parameters and no rows, as part of the packet it is written to.
fn run_text(out: &mut Vec<u8>, text: &str) {
    parse(out, 0, text);
    run(out, 0, &[0, 0]);
}

fn number(bytes: &[u8]) -> usize {
    bytes.first_chunk().map_or(0, |bytes| u32::from_be_bytes(*bytes) as usize)
}

fn short(bytes: &[u8]) -> usize {
    bytes.first_chunk().map_or(0, |bytes| usize::from(u16::from_be_bytes(*bytes)))
}

/// The text before the next zero byte, which leaves with it.
fn line<'text>(rest: &mut &'text [u8]) -> &'text [u8] {
    let end = memchr::memchr(0, rest).unwrap_or(rest.len());
    let line = &rest[..end];
    *rest = rest.get(end + 1..).unwrap_or_default();

    line
}

/// The failure an `ErrorResponse` tells.
fn refusal(mut rest: &[u8]) -> Failure {
    let (mut state, mut message) = (String::new(), String::new());
    while let Some((kind, tail)) = rest.split_first() {
        rest = tail;
        let text = String::from_utf8_lossy(line(&mut rest));
        match kind {
            b'C' => state = text.into_owned(),
            b'M' => message = text.into_owned(),
            _ => {}
        }
    }

    Failure { code: 7, message: format!("SQLSTATE[{state}]: {message}"), state, connects: false }
}

fn columns(mut rest: &[u8]) -> Columns {
    let count = short(rest);
    rest = rest.get(2..).unwrap_or_default();
    let (mut kinds, mut names) = (Vec::with_capacity(count), Vec::with_capacity(count));
    for _ in 0..count {
        names.push(Text::of(line(&mut rest)));
        kinds.push(kind_of(rest.get(6..).map_or(0, |rest| u32::try_from(number(rest)).unwrap_or(0))));
        rest = rest.get(18..).unwrap_or_default();
    }

    Columns { kinds, names: names.into() }
}

/// The count at the end of a `CommandComplete`, as of "INSERT 0 5", where it has one.
fn changed(tag: &[u8]) -> Option<i64> {
    let text = tag.strip_suffix(b"\0").unwrap_or(tag);
    let digits = &text[text.iter().rposition(|byte| !byte.is_ascii_digit()).map_or(0, |at| at + 1)..];
    let add = |count: i64, digit: &u8| count.checked_mul(10)?.checked_add(i64::from(digit - b'0'));

    (!digits.is_empty()).then(|| digits.iter().try_fold(0, add)).flatten()
}

/// The next whole message from `at` on: its kind, where its content is, and where the one after it starts.
fn message(buffer: &[u8], at: usize) -> Option<(u8, std::ops::Range<usize>)> {
    let kind = *buffer.get(at)?;
    let end = at + 1 + number(buffer.get(at + 1..at + 5)?);

    (end <= buffer.len()).then_some((kind, at + 5..end.max(at + 5)))
}

/// The answer of the rows from `start` to `end`.
fn read(buffer: &[u8], coming: &Coming, end: usize, columns: Option<&Columns>) -> Result<Answer, Failure> {
    let Some(columns) = columns else {
        return Ok(Answer { rows: None, names: Rc::new([]), affected: coming.affected });
    };
    let rows = answer::written(|writer| {
        let mut at = coming.start;
        while at < end {
            let Some((kind, content)) = message(buffer, at) else { break };
            at = content.end;
            if kind != b'D' {
                continue;
            }
            let mut rest = buffer[content].get(2..).unwrap_or_default();
            for kind in &columns.kinds {
                let length = number(rest);
                rest = rest.get(4..).unwrap_or_default();
                match rest.split_at_checked(length) {
                    Some((raw, after)) => {
                        writer.raw(*kind, raw);
                        rest = after;
                    }
                    None => writer.null(),
                }
            }
            if u32::try_from(writer.len()).is_err() {
                return Err(Failure::general("the statement gave more than 4 GB of rows"));
            }
        }

        Ok((coming.rows, columns.kinds.len()))
    })?;

    Ok(Answer { rows: Some(rows), names: Rc::clone(&columns.names), affected: coming.affected })
}

impl Connection {
    /// Opens a connection to the first of the settings' servers that takes one.
    pub async fn open(config: &Config, era: &Arc<AtomicU32>) -> Result<Rc<Self>, Failure> {
        let lost = |cause: &dyn std::fmt::Display| Failure {
            connects: true,
            ..Failure::lost(format!("error connecting to server: {cause}"))
        };
        if config.get_ssl_mode() == SslMode::Require {
            return Err(lost(&"the driver has no TLS yet, which `sslmode=require` asks for"));
        }
        let mut servers = Vec::new();
        let addresses = config.get_hostaddrs();
        for at in 0..config.get_hosts().len().max(addresses.len()) {
            let port = config.get_ports().get(at).or(config.get_ports().first()).copied().unwrap_or(5432);
            match (addresses.get(at), config.get_hosts().get(at)) {
                (Some(address), _) => servers.push((Server::Tcp(SocketAddr::new(*address, port)), port)),
                (None, Some(Host::Tcp(host))) => match tokio::net::lookup_host((host.as_str(), port)).await {
                    Ok(found) => servers.extend(found.map(|address| (Server::Tcp(address), port))),
                    Err(error) => servers.push((Server::Unknown(error), port)),
                },
                (None, Some(Host::Unix(folder))) => {
                    servers.push((Server::Unix(folder.join(format!(".s.PGSQL.{port}"))), port));
                }
                (None, None) => {}
            }
        }
        if config.get_load_balance_hosts() == LoadBalanceHosts::Random {
            rand::seq::SliceRandom::shuffle(&mut *servers, &mut rand::rng());
        }
        let mut failure = lost(&"the settings name no host");
        for (server, _) in servers {
            let opening = Self::open_one(config, server, era);
            let opened = match config.get_connect_timeout() {
                Some(longest) => {
                    tokio::time::timeout(*longest, opening).await.unwrap_or_else(|_| Err(lost(&"connection timed out")))
                }
                None => opening.await,
            };
            match opened {
                Ok(connection) => return Ok(connection),
                Err(error) => failure = Failure { connects: true, ..error },
            }
        }

        Err(failure)
    }

    async fn open_one(config: &Config, server: Server, era: &Arc<AtomicU32>) -> Result<Rc<Self>, Failure> {
        let lost = |error: std::io::Error| Failure::lost(format!("error connecting to server: {error}"));
        let stream = match server {
            Server::Tcp(address) => {
                let stream = TcpStream::connect(address).await.map_err(lost)?;
                stream.set_nodelay(true).map_err(lost)?;
                if config.get_keepalives() {
                    keep_alive(&stream, config);
                }
                Stream::Tcp(stream)
            }
            Server::Unix(path) => Stream::Unix(UnixStream::connect(path).await.map_err(lost)?),
            Server::Unknown(error) => return Err(lost(error)),
        };
        let connection = Rc::new(Self {
            stream,
            out: RefCell::default(),
            waker: RefCell::default(),
            asked: RefCell::default(),
            reading: RefCell::default(),
            prepared: RefCell::default(),
            clock: Cell::default(),
            began: Cell::new(Instant::now()),
            status: Cell::new(b'I'),
            is_taken: Cell::default(),
            slow: Cell::default(),
            fresh: Cell::default(),
            is_closed: Cell::default(),
            era: Arc::clone(era),
        });
        connection.log_in(config).await?;

        Ok(connection)
    }

    async fn log_in(&self, config: &Config) -> Result<(), Failure> {
        let user = config.get_user().unwrap_or("postgres");
        let mut hello = vec![0, 0, 0, 0, 0, 3, 0, 0];
        let settings = [
            ("user", Some(user)),
            ("database", config.get_dbname()),
            ("options", config.get_options()),
            ("application_name", config.get_application_name()),
            ("client_encoding", Some("UTF8")),
        ];
        for (key, value) in settings {
            if let Some(value) = value {
                hello.extend_from_slice(key.as_bytes());
                hello.push(0);
                hello.extend_from_slice(value.as_bytes());
                hello.push(0);
            }
        }
        hello.push(0);
        let length = u32::try_from(hello.len()).unwrap_or(u32::MAX);
        hello[..4].copy_from_slice(&length.to_be_bytes());
        self.out.borrow_mut().append(&mut hello);

        let password = config.get_password().unwrap_or_default();
        let broken = |error: std::io::Error| Failure::lost(format!("authentication error: {error}"));
        let mut scram: Option<ScramSha256> = None;
        let mut reads_only = None;
        loop {
            let (kind, content) = self.next().await?;
            match kind {
                b'E' => return Err(refusal(&content)),
                b'S' => {
                    let mut rest = &*content;
                    let (key, value) = (line(&mut rest), line(&mut rest));
                    if matches!(key, b"default_transaction_read_only" | b"in_hot_standby") && value == b"on" {
                        reads_only = Some(true);
                    }
                }
                b'Z' => break,
                b'R' => {
                    let rest = content.get(4..).unwrap_or_default();
                    let sent = match number(&content) {
                        0 => continue,
                        3 => password.to_vec(),
                        5 => {
                            let salt = rest.first_chunk().copied().unwrap_or_default();
                            md5_hash(user.as_bytes(), password, salt).into_bytes()
                        }
                        10 => {
                            if !rest.split(|byte| *byte == 0).any(|name| name == SCRAM_SHA_256.as_bytes()) {
                                return Err(Failure::lost("authentication error: unsupported SASL mechanism"));
                            }
                            let begun = scram.insert(ScramSha256::new(password, ChannelBinding::unsupported()));
                            put(&mut self.out.borrow_mut(), b'p', |out| {
                                out.extend_from_slice(SCRAM_SHA_256.as_bytes());
                                out.push(0);
                                let length = u32::try_from(begun.message().len()).unwrap_or(u32::MAX);
                                out.extend_from_slice(&length.to_be_bytes());
                                out.extend_from_slice(begun.message());
                            });
                            continue;
                        }
                        kind @ (11 | 12) => {
                            let Some(scram) = &mut scram else {
                                return Err(Failure::lost("authentication error: unexpected SASL message"));
                            };
                            if kind == 12 {
                                scram.finish(rest).map_err(broken)?;
                                continue;
                            }
                            scram.update(rest).map_err(broken)?;
                            put(&mut self.out.borrow_mut(), b'p', |out| out.extend_from_slice(scram.message()));
                            continue;
                        }
                        _ => return Err(Failure::lost("authentication error: unsupported authentication method")),
                    };
                    put(&mut self.out.borrow_mut(), b'p', |out| {
                        out.extend_from_slice(&sent);
                        out.push(0);
                    });
                }
                _ => {}
            }
        }
        let reads_only = reads_only.unwrap_or(false);
        match config.get_target_session_attrs() {
            TargetSessionAttrs::ReadWrite if reads_only => {
                Err(Failure::lost("error connecting to server: database does not allow writes"))
            }
            TargetSessionAttrs::ReadOnly if !reads_only => {
                Err(Failure::lost("error connecting to server: database is not read only"))
            }
            _ => Ok(()),
        }
    }

    /// The next message while the connection opens, once all that was written left.
    async fn next(&self) -> Result<(u8, Vec<u8>), Failure> {
        let lost = |error: std::io::Error| Failure::lost(format!("error connecting to server: {error}"));
        loop {
            poll_fn(|context| self.flush(context)).await.map_err(lost)?;
            {
                let mut reading = self.reading.borrow_mut();
                if let Some((kind, content)) = message(&reading.buffer, 0) {
                    let end = content.end;
                    let content = reading.buffer[content].to_vec();
                    reading.buffer.drain(..end);

                    return Ok((kind, content));
                }
            }
            poll_fn(|context| self.stream.poll_read_ready(context)).await.map_err(lost)?;
            self.fill().map_err(lost)?;
        }
    }

    /// Reads what came.
    fn fill(&self) -> std::io::Result<()> {
        CHUNKS.with_borrow_mut(|chunk| match self.stream.try_read(chunk) {
            Ok(0) => Err(std::io::Error::new(ErrorKind::UnexpectedEof, "connection closed")),
            Ok(length) => {
                self.reading.borrow_mut().buffer.extend_from_slice(&chunk[..length]);

                Ok(())
            }
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(()),
            Err(error) => Err(error),
        })
    }

    /// Writes what was asked for, and waits while the socket takes no more.
    fn flush(&self, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let mut out = self.out.borrow_mut();
        let mut written = 0;
        while written < out.len() {
            match self.stream.try_write(&out[written..]) {
                Ok(length) => written += length,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => match self.stream.poll_write_ready(context) {
                    Poll::Ready(Ok(())) => {}
                    Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                    Poll::Pending => {
                        out.drain(..written);

                        return Poll::Pending;
                    }
                },
                Err(error) => return Poll::Ready(Err(error)),
            }
        }
        out.clear();
        if out.capacity() > CHUNK {
            out.shrink_to(CHUNK / 16);
        }

        Poll::Ready(Ok(()))
    }

    fn wake(&self) {
        if let Some(waker) = &*self.waker.borrow() {
            waker.wake_by_ref();
        }
    }

    /// How many statements it has not answered.
    pub fn load(&self) -> usize {
        self.asked.borrow().len()
    }

    /// Whether a transaction is open, or one failed, as of its last answer.
    pub fn is_in_transaction(&self) -> bool {
        self.status.get() != b'I'
    }

    pub fn is_closed(&self) -> bool {
        self.is_closed.get()
    }

    /// Whether it is open and no request has it for itself.
    pub fn is_free(&self) -> bool {
        !self.is_taken.get() && !self.is_closed.get()
    }

    /// How long ago it last answered.
    pub fn rested(&self) -> Duration {
        self.began.get().elapsed()
    }

    /// Ends the connection, whose task then ends too.
    pub fn close(&self) {
        self.is_closed.set(true);
        self.wake();
    }

    fn asks(&self, asked: Asked) {
        let mut queue = self.asked.borrow_mut();
        if queue.is_empty() {
            self.began.set(Instant::now());
        }
        queue.push_back(asked);
        drop(queue);
        self.fresh.set(self.fresh.get() + 1);
        self.wake();
    }

    /// Runs statements with no parameters as one, and ends the call where there is one.
    pub fn batch(&self, call: Option<i64>, text: &str) {
        put(&mut self.out.borrow_mut(), b'Q', |out| {
            out.extend_from_slice(text.as_bytes());
            out.push(0);
        });
        self.slow.set(self.slow.get() + 1);
        self.asks(Asked::Batch(call));
    }

    /// Whether the connection has the statement prepared, and it gives rows.
    pub fn keeps_rows(&self, sql: &Sql) -> bool {
        self.prepared.borrow().get(&sql.id).is_some_and(|held| held.parsed.get() && held.columns.borrow().is_some())
    }

    /// Whether the statement runs without being parsed first.
    fn has_prepared(&self, sql: &Sql) -> bool {
        let era = self.era.load(Ordering::Relaxed);

        self.prepared.borrow().get(&sql.id).is_some_and(|held| held.parsed.get() && held.era == era)
    }

    /// The statement as the connection has it prepared, and whether it did before.
    fn prepare(&self, sql: &Sql, out: &mut Vec<u8>) -> (Rc<Prepared>, bool) {
        let now = self.clock.get() + 1;
        self.clock.set(now);
        let era = self.era.load(Ordering::Relaxed);
        let mut prepared = self.prepared.borrow_mut();
        if let Some(held) = prepared.get(&sql.id)
            && held.parsed.get()
        {
            if held.era == era {
                held.used.set(now);

                return (Rc::clone(held), true);
            }
            forget(out, sql.id);
            prepared.remove(&sql.id);
        }
        // One that is on its way may fail to parse, so this one is parsed for itself.
        let is_alone = prepared.contains_key(&sql.id);
        if !is_alone && prepared.len() >= KEPT {
            let oldest = prepared.values().min_by_key(|held| held.used.get()).map(|held| held.id);
            if let Some(oldest) = oldest {
                prepared.remove(&oldest);
                forget(out, oldest);
            }
        }
        let id = if is_alone { 0 } else { sql.id };
        let made =
            Rc::new(Prepared { id, parsed: Cell::default(), era, columns: RefCell::default(), used: Cell::new(now) });
        parse(out, id, &sql.text);
        put(out, b'D', |out| {
            out.push(b'S');
            name(out, id);
        });
        if !is_alone {
            prepared.insert(id, Rc::clone(&made));
        }

        (made, false)
    }

    /// Runs a statement behind those it was given before.
    pub fn statement(&self, job: Job) {
        let out = &mut *self.out.borrow_mut();
        // One that isn't prepared yet may close another first, which PostgreSQL would leave out behind one that failed.
        if job.joins
            && out.ends_with(SYNC)
            && self.has_prepared(&job.sql)
            && let Some(Asked::Statement { job: last, is_joined, .. }) = self.asked.borrow_mut().back_mut()
            && last.joins
        {
            out.truncate(out.len() - SYNC.len());
            *is_joined = true;
        }
        if let Before::Begin(text) = job.before {
            run_text(out, text);
        }
        let (prepared, kept) = self.prepare(&job.sql, out);
        let guards = kept && matches!(job.before, Before::Guard);
        if guards {
            run_text(out, "SAVEPOINT sharp");
        }
        run(out, prepared.id, &job.parameters);
        if guards {
            run_text(out, "RELEASE SAVEPOINT sharp");
        }
        out.extend_from_slice(SYNC);
        if !job.sql.is_quick() {
            self.slow.set(self.slow.get() + 1);
        }
        self.asks(Asked::Statement { job, prepared, kept, is_joined: false });
    }

    /// Writes and reads until both wait, and adds what ended to `heard`, or that the connection broke. It waits while
    /// there is neither.
    pub fn poll(&self, context: &mut Context<'_>, heard: &mut Heard) -> Poll<()> {
        {
            let mut waker = self.waker.borrow_mut();
            if waker.as_ref().is_none_or(|held| !held.will_wake(context.waker())) {
                *waker = Some(context.waker().clone());
            }
        }
        if self.is_closed.get() {
            return self.broke(&std::io::Error::other("connection closed"), heard);
        }
        self.fresh.set(0);
        if let Poll::Ready(Err(error)) = self.flush(context) {
            return self.broke(&error, heard);
        }
        loop {
            match self.stream.poll_read_ready(context) {
                Poll::Pending => break,
                Poll::Ready(Err(error)) => return self.broke(&error, heard),
                Poll::Ready(Ok(())) => {}
            }
            if let Err(error) = self.fill() {
                self.hear(heard);

                return self.broke(&error, heard);
            }
        }
        self.hear(heard);
        if heard.ended.is_empty() && self.out.borrow().is_empty() {
            return Poll::Pending;
        }

        Poll::Ready(())
    }

    /// Fails each statement the connection was given, but for those that only read, which another can still run.
    fn broke(&self, error: &std::io::Error, heard: &mut Heard) -> Poll<()> {
        self.is_closed.set(true);
        let failure = Failure::lost(format!("error communicating with the server: {error}"));
        heard.broke = true;
        for asked in self.asked.borrow_mut().drain(..) {
            match asked {
                Asked::Statement { mut job, .. }
                    if job.sql.reads && !job.again && !self.is_taken.get() && matches!(job.before, Before::Nothing) =>
                {
                    job.again = true;
                    heard.left.push(job);
                }
                Asked::Statement { job, .. } => heard.ended.push((job.call, Err(failure.clone()))),
                Asked::Batch(Some(call)) => heard.ended.push((call, Err(failure.clone()))),
                Asked::Batch(None) => {}
            }
        }

        Poll::Ready(())
    }

    /// Reads each whole message that came.
    fn hear(&self, heard: &mut Heard) {
        let mut reading = self.reading.borrow_mut();
        let Reading { buffer, at, coming } = &mut *reading;
        let before = heard.ended.len();
        heard.ran.clear();
        while let Some((kind, content)) = message(buffer, *at) {
            let start = *at;
            *at = content.end;
            let body = &buffer[content];
            let now = coming.get_or_insert_with(|| Coming { start, ..Coming::default() });
            match kind {
                b'D' => now.rows += 1,
                b'C' | b'I' => {
                    now.affected = changed(body).unwrap_or(now.affected);
                    now.completed += 1;
                    let asked = self.asked.borrow_mut().pop_front_if(|asked| asked.ends_after(now.completed));
                    if let Some(Asked::Statement { job, prepared, kept, .. }) = asked {
                        let now = coming.take().unwrap_or_default();
                        heard.ran.push(Rc::clone(&job.sql));
                        self.ended(job, &prepared, kept, now, &buffer[..start], heard);
                    }
                }
                b'1' => {
                    if let Some(Asked::Statement { prepared, .. }) = self.asked.borrow().front() {
                        prepared.parsed.set(true);
                    }
                }
                b'T' => {
                    if let Some(Asked::Statement { prepared, .. }) = self.asked.borrow().front() {
                        prepared.columns.replace(Some(Rc::new(columns(body))));
                    }
                }
                b'E' => now.failure = Some(refusal(body)),
                // A `COPY` has nothing to send or to keep what it gives.
                b'G' => put(&mut self.out.borrow_mut(), b'f', |out| out.extend_from_slice(b"COPY is not read\0")),
                b'Z' => {
                    self.status.set(body.first().copied().unwrap_or(b'I'));
                    let now = coming.take().unwrap_or_default();
                    let asked = self.asked.borrow_mut().pop_front();
                    match asked {
                        Some(Asked::Batch(call)) => {
                            self.slow.set(self.slow.get().saturating_sub(1));
                            let ended = match now.failure {
                                Some(failure) => Err(failure),
                                None => Ok(Answer { rows: None, names: Rc::new([]), affected: now.affected }),
                            };
                            heard.ended.extend(call.map(|call| (call, ended)));
                        }
                        Some(Asked::Statement { job, prepared, kept, mut is_joined }) => {
                            // PostgreSQL ran none of those behind one that failed, up to their `Sync`.
                            let mut stopped = Vec::new();
                            while is_joined
                                && let Some(Asked::Statement { job, prepared, is_joined: more, .. }) =
                                    self.asked.borrow_mut().pop_front()
                            {
                                stopped.push((job, prepared));
                                is_joined = more;
                            }
                            heard.ran.push(Rc::clone(&job.sql));
                            self.ended(job, &prepared, kept, now, &buffer[..start], heard);
                            for (job, prepared) in stopped {
                                let now = Coming { failure: Some(Failure::stopped()), ..Coming::default() };
                                self.ended(job, &prepared, false, now, &[], heard);
                            }
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
        // What is read leaves the buffer, but for the rows of a statement that gives more.
        let keep = coming.as_ref().map_or(*at, |coming| coming.start);
        if keep >= buffer.len() {
            buffer.clear();
            if buffer.capacity() > CHUNK {
                buffer.shrink_to(0);
            }
        } else if keep > 0 {
            buffer.drain(..keep);
        }
        *at -= keep;
        if let Some(coming) = coming {
            coming.start = 0;
        }
        drop(reading);
        if heard.ended.len() > before {
            let now = Instant::now();
            let each = now.duration_since(self.began.replace(now)) / u32::try_from(heard.ran.len().max(1)).unwrap_or(1);
            let changes = heard.ran.iter().filter(|sql| sql.took(each)).count();
            if changes > 0 {
                // Those still asked for were counted as what they were then.
                self.count_slow();
            }
        }
    }

    /// Counts again how many statements others don't wait behind.
    fn count_slow(&self) {
        let asked = self.asked.borrow();
        let slow = asked.iter().filter(|asked| match asked {
            Asked::Statement { job, .. } => !job.sql.is_quick(),
            Asked::Batch(_) => true,
        });
        self.slow.set(slow.count());
    }

    /// A statement's end, whose rows are in `rows`.
    fn ended(&self, mut job: Job, prepared: &Rc<Prepared>, kept: bool, now: Coming, rows: &[u8], heard: &mut Heard) {
        if !job.sql.is_quick() {
            self.slow.set(self.slow.get().saturating_sub(1));
        }
        let Some(failure) = now.failure else {
            let columns = prepared.columns.borrow();
            heard.ended.push((job.call, read(rows, &now, rows.len(), columns.as_deref())));

            return;
        };
        if !prepared.parsed.get() && prepared.id > 0 {
            self.prepared.borrow_mut().remove(&prepared.id);
        }
        // A change of a table leaves the plan PostgreSQL kept out of date, and the statement runs prepared anew.
        let is_stale = kept && failure.state == "0A000" && failure.message.contains("cached plan must not change");
        // What any connection of the address has prepared is parsed anew before it runs, so what runs again is not
        // stopped by the next statement, or on the next connection.
        if is_stale && prepared.era == self.era.load(Ordering::Relaxed) {
            self.era.fetch_add(1, Ordering::Relaxed);
        }
        // Inside a transaction, only a statement that came with its begin or a savepoint can run again.
        let is_lost = matches!(job.before, Before::Nothing) && self.is_in_transaction();
        if !is_stale || is_lost {
            heard.ended.push((job.call, Err(failure)));

            return;
        }
        {
            let out = &mut *self.out.borrow_mut();
            match job.before {
                Before::Nothing => {}
                Before::Begin(_) => run_text(out, "ROLLBACK"),
                Before::Guard => run_text(out, "ROLLBACK TO SAVEPOINT sharp"),
            }
        }
        if matches!(job.before, Before::Guard) {
            job.before = Before::Nothing;
        }
        self.statement(job);
    }
}

enum Server {
    Tcp(SocketAddr),
    Unix(std::path::PathBuf),
    Unknown(std::io::Error),
}

/// Has the system find a peer that is gone.
fn keep_alive(stream: &TcpStream, config: &Config) {
    let set = |level, option, value: u64| {
        let value = libc::c_int::try_from(value).unwrap_or(libc::c_int::MAX);
        let length = libc::socklen_t::try_from(size_of_val(&value)).unwrap_or_default();
        // SAFETY: the option's value is the `int` of this frame.
        unsafe { libc::setsockopt(stream.as_raw_fd(), level, option, (&raw const value).cast(), length) };
    };
    let seconds = |time: Duration| time.as_secs().max(1);
    set(libc::SOL_SOCKET, libc::SO_KEEPALIVE, 1);
    #[cfg(target_os = "linux")]
    {
        set(libc::IPPROTO_TCP, libc::TCP_KEEPIDLE, seconds(config.get_keepalives_idle()));
        if let Some(interval) = config.get_keepalives_interval() {
            set(libc::IPPROTO_TCP, libc::TCP_KEEPINTVL, seconds(interval));
        }
        if let Some(retries) = config.get_keepalives_retries() {
            set(libc::IPPROTO_TCP, libc::TCP_KEEPCNT, retries.into());
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (seconds, config);
}
