//! One connection to SQLite, whose statements run as they are made.
//!
//! A statement that meets another connection's lock is run again until the lock is gone, and those after it wait for it,
//! while the thread does its other work.

#![expect(clippy::big_endian_bytes, reason = "an answer keeps a number as PostgreSQL writes it")]

use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_int;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Once;
use std::time::Duration;

use rusqlite::Connection;
use rusqlite::ErrorCode;
use rusqlite::OpenFlags;
use rusqlite::config::DbConfig;
use rusqlite::ffi;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::ToSql;
use rusqlite::types::ValueRef;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::answer::Answer;
use super::answer::Builder;
use super::answer::Column;
use super::answer::Columns;
use super::answer::Failure;
use super::answer::NAMED;
use super::answer::Rows;
use super::calls;
use super::connect::Settings;
use super::lanes;
use crate::mixed::Mixed;
use crate::value::Chars;
use crate::value::Held;
use crate::value::List;
use crate::value::Text;

/// How many prepared statements a connection keeps.
const KEPT: usize = 100;
/// How long a statement waits for another connection's lock, as PDO's sqlite driver does.
const LONGEST: Duration = Duration::from_mins(1);
/// The first and the longest time between two looks at a lock.
const LOOKS: [Duration; 2] = [Duration::from_micros(50), Duration::from_millis(2)];

/// What a statement fails with that meets the lock of another thread's on a table of a database in memory.
const TABLE_LOCKED: c_int = ffi::SQLITE_LOCKED_SHAREDCACHE;

thread_local! {
    /// Whether the statement that runs met a lock that ends. SQLite asks for a wait only then, and for none where two
    /// connections would wait for each other.
    static LOCKED: Cell<bool> = const { Cell::new(false) };
}

enum Work {
    Statement { call: i64, sql: Text, parameters: List<Held> },
    Batch { call: i64, sql: Text },
    Settle,
}

pub(super) struct Wire {
    connection: Connection,
    freed: Arc<Notify>,
    /// How many rows the connection had changed when it last let go of SQLite's lock.
    wrote: u64,
    builder: Builder,
    /// The work that waits for a lock, and what came after it.
    waiting: VecDeque<Work>,
    until: Instant,
    closing: bool,
}

/// Opens the database's file, or ":memory:". The connection enforces foreign keys from the start, as every other database
/// does.
pub(super) fn open(pool: i64, settings: &Settings) -> Result<Wire, Failure> {
    static CONFIGURED: Once = Once::new();
    // SQLite counts what it allocates behind one lock, which every thread's statements would wait for.
    CONFIGURED.call_once(|| {
        // SAFETY: nothing of SQLite ran before the first connection, and a config that it refuses changes nothing.
        unsafe { ffi::sqlite3_config(ffi::SQLITE_CONFIG_MEMSTATUS, 0) };
    });
    let shared = format!("file:sharp-{pool}?mode=memory&cache=shared");
    // Each thread has a connection of its own, so those of one database in memory share it by a name.
    let path = if settings.written == ":memory:" { &shared } else { &settings.written };
    let mut connection = Connection::open_with_flags(path, OpenFlags::default())?;
    connection.busy_handler(Some(|_| {
        LOCKED.set(true);

        false
    }))?;
    connection.set_prepared_statement_cache_capacity(KEPT);
    connection.execute_batch("PRAGMA foreign_keys = 1")?;
    // A kept statement keeps its plan, where SQLite would prepare it again for each value it compares an index with.
    connection.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_QPSG, true)?;
    add_regexp(&connection)?;

    Ok(Wire {
        connection,
        freed: Arc::clone(&settings.freed),
        wrote: 0,
        builder: Builder::default(),
        waiting: VecDeque::new(),
        until: Instant::now(),
        closing: false,
    })
}

/// SQLite reads `text REGEXP pattern` as a call of `regexp(pattern, text)`, which it leaves to its caller to define. A
/// null text matches nothing.
fn add_regexp(connection: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;

    connection.create_scalar_function("regexp", 2, flags, |context| {
        let pattern = context.get_or_create_aux(0, |value| {
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(regex::Regex::new(value.as_str()?)?)
        })?;

        Ok(context.get_raw(1).as_str_or_null()?.map(|text| pattern.is_match(text)))
    })
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        let (failure, message) = match &error {
            rusqlite::Error::SqliteFailure(failure, Some(message)) => (Some(failure), message.clone()),
            rusqlite::Error::SqlInputError { error, msg, .. } => (Some(error), msg.clone()),
            rusqlite::Error::SqliteFailure(failure, None) => (Some(failure), error.to_string()),
            other => (None, other.to_string()),
        };
        let code = failure.map_or(0, |failure| i64::from(failure.extended_code.get() & 0xFF));
        let constraint = failure.is_some_and(|failure| failure.code == ErrorCode::ConstraintViolation);
        let (state, kind) =
            if constraint { ("23000", "Integrity constraint violation") } else { ("HY000", "General error") };

        Self::stated_by_sqlite(state, kind, code, &message)
    }
}

impl Failure {
    fn stated_by_sqlite(state: &str, kind: &str, code: i64, message: &str) -> Self {
        Self {
            state: state.to_owned(),
            code,
            message: format!("SQLSTATE[{state}]: {kind}: {code} {message}"),
            connecting: false,
        }
    }
}

impl Wire {
    /// How many statements wait for a lock.
    pub(super) fn load(&self) -> usize {
        self.waiting.len()
    }

    pub(super) fn is_lost(&self) -> bool {
        self.closing && self.waiting.is_empty()
    }

    pub(super) fn statement(&mut self, lane: i64, call: i64, sql: &Text, parameters: &List<Held>) {
        if self.waiting.is_empty() && self.try_statement(call, sql, parameters, true) {
            return;
        }
        self.hold(lane, Work::Statement { call, sql: sql.clone(), parameters: parameters.clone() });
    }

    pub(super) fn batch(&mut self, lane: i64, call: i64, sql: &Text) {
        if self.waiting.is_empty() && self.try_batch(call, sql, true) {
            return;
        }
        self.hold(lane, Work::Batch { call, sql: sql.clone() });
    }

    /// Ends the transaction a holder of the connection left open, if it did.
    pub(super) fn settle(&mut self, lane: i64) {
        if self.waiting.is_empty() {
            self.roll_back();
        } else {
            self.hold(lane, Work::Settle);
        }
    }

    /// Closes the connection once what waits has run.
    pub(super) fn close(&mut self) {
        self.closing = true;
    }

    fn roll_back(&mut self) {
        if !self.connection.is_autocommit() {
            // It fails only where SQLite already ended the transaction.
            let _ = self.connection.execute_batch("ROLLBACK");
            self.let_go();
        }
    }

    /// Wakes a thread that waits for the lock, once what this connection wrote is in the database or taken back.
    fn let_go(&mut self) {
        let wrote = self.connection.total_changes();
        if wrote != self.wrote && self.connection.is_autocommit() {
            self.wrote = wrote;
            self.freed.notify_one();
        }
    }

    fn hold(&mut self, lane: i64, work: Work) {
        if self.waiting.is_empty() {
            self.until = Instant::now() + LONGEST;
            calls::event_loop().spawn(look_again(lane, Arc::clone(&self.freed)));
        }
        self.waiting.push_back(work);
    }

    /// Runs what waits until it meets a lock, and gives whether all of it ran.
    fn go_on(&mut self) -> bool {
        while let Some(work) = self.waiting.pop_front() {
            let waits = Instant::now() < self.until;
            let ran = match &work {
                Work::Statement { call, sql, parameters } => self.try_statement(*call, sql, parameters, waits),
                Work::Batch { call, sql } => self.try_batch(*call, sql, waits),
                Work::Settle => {
                    self.roll_back();

                    true
                }
            };
            if !ran {
                self.waiting.push_front(work);

                return false;
            }
            self.until = Instant::now() + LONGEST;
        }

        true
    }

    fn try_statement(&mut self, call: i64, sql: &Text, parameters: &[Held], waits: bool) -> bool {
        LOCKED.set(false);
        let answer = self.run(sql, parameters);

        self.end(call, answer.map(Answer::Rows), waits)
    }

    fn try_batch(&mut self, call: i64, sql: &Text, waits: bool) -> bool {
        LOCKED.set(false);
        let answer = self.connection.execute_batch(&String::from_utf8_lossy(sql));

        self.end(call, answer.map(|()| Answer::Done), waits)
    }

    /// Ends the call, unless it met a lock it can wait for.
    fn end(&mut self, call: i64, answer: rusqlite::Result<Answer>, waits: bool) -> bool {
        self.builder.clear();
        let mut answer = answer.map_err(|error| {
            // Threads that share a database in memory lock its tables, for which SQLite asks for no wait.
            let is_table = error.sqlite_error().is_some_and(|error| error.extended_code.get() == TABLE_LOCKED);

            (Failure::from(error), is_table)
        });
        if let Err((failure, true)) = &mut answer {
            if self.connection.is_autocommit() {
                LOCKED.set(true);
            } else {
                *failure =
                    Failure::stated_by_sqlite("HY000", "General error", i64::from(ffi::SQLITE_BUSY), &failure.message);
            }
        }
        if answer.is_err() && waits && LOCKED.get() {
            return false;
        }
        calls::end(call, answer.map_err(|(failure, _)| failure));
        self.let_go();

        true
    }

    fn run(&mut self, sql: &Text, parameters: &[Held]) -> rusqlite::Result<Rows> {
        let mut prepared = self.connection.prepare_cached(&String::from_utf8_lossy(sql))?;
        let wanted = prepared.parameter_count();
        if wanted != parameters.len() {
            return Err(rusqlite::Error::InvalidParameterCount(parameters.len(), wanted));
        }
        for (at, parameter) in parameters.iter().enumerate() {
            let value = Mixed::of_slot(parameter.slot());
            let bytes: &[u8] = if let Mixed::String(text) = &value { text } else { &[] };
            let written = if let Mixed::String(text) = &value { text.utf8() } else { None };
            let given: &dyn ToSql = match &value {
                Mixed::Bool(flag) => flag,
                Mixed::Int(number) => number,
                Mixed::Float(real) => real,
                // Text that is no UTF-8 is a blob.
                Mixed::String(_) if written.is_none() => &bytes,
                Mixed::String(_) => &written,
                _ => &rusqlite::types::Null,
            };
            prepared.raw_bind_parameter(at + 1, given)?;
        }
        let columns: Columns =
            prepared.column_names().map(|name| Column { name: Text::of(name.as_bytes()), kind: NAMED }).collect();
        let reads = prepared.readonly();
        let before = self.connection.total_changes();
        let mut rows = prepared.raw_query();
        while let Some(row) = rows.next()? {
            self.builder.row();
            for at in 0..columns.len() {
                match row.get_ref(at)? {
                    ValueRef::Null => self.builder.value(None),
                    ValueRef::Integer(number) => self.builder.named_value(b'i', &number.to_be_bytes()),
                    ValueRef::Real(real) => self.builder.named_value(b'd', &real.to_be_bytes()),
                    ValueRef::Text(bytes) | ValueRef::Blob(bytes) => self.builder.named_value(b's', bytes),
                }
            }
        }
        drop(rows);
        let affected = if reads || self.connection.total_changes() == before { 0 } else { self.connection.changes() };

        Ok(Rows { held: self.builder.finish(&columns), columns: Rc::clone(&columns), affected })
    }
}

/// Runs the lane's waiting work once the lock it met is gone. A thread of this program says so, and another program does
/// not, so the lane looks by itself too.
async fn look_again(lane: i64, freed: Arc<Notify>) {
    let [mut pause, longest] = LOOKS;
    loop {
        // Which of the two it was makes no difference.
        let _ = tokio::time::timeout(pause, freed.notified()).await;
        pause = (pause * 2).min(longest);
        let done = lanes::with_sqlite(lane, |wire| wire.is_none_or(Wire::go_on));
        if done {
            break;
        }
    }
    lanes::went_on(lane);
}
