//! SQLite, whose statements run on the thread that asks while they are quick, and on a thread of their own where they
//! may take long, so they never hold up the thread's other requests.
//!
//! Each thread opens connections of its own to a file. What writes waits in line for a gate the whole process has, as
//! SQLite lets one connection write at a time. A database in memory is one connection, which its `Database` has.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the calls about one statement are safe for one reason")]
#![expect(clippy::future_not_send, reason = "a connection stays on the thread that opened it")]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use hashbrown::HashMap;
use libsqlite3_sys as ffi;
use tokio::sync::Semaphore;

use self::gate::Gate;
use self::gate::Turn;
use super::answer;
use super::answer::Answer;
use super::answer::Names;
use super::answer::Writer;
use super::calls;
use super::calls::Ended;
use super::calls::Failure;
use super::spawn;
use super::statement::Sql;
use crate::mixed::Mixed;
use crate::value::Held;
use crate::value::Text;

mod gate;
mod memory;

/// How many statements a connection keeps prepared.
const KEPT: usize = 100;

/// How many connections a thread keeps open that run nothing.
const IDLE: usize = 4;

/// How many statements of the process run on threads of their own at once.
const APART: usize = 32;

/// How many steps of SQLite's machine pass between two looks at the budget, and how many looks a read on the thread
/// that asks has: about a third of a millisecond.
const STEPS: c_int = 1000;
const LOOKS: u32 = 20;

/// PDO's sqlite driver waits 60 seconds for another process's lock before it fails with `SQLITE_BUSY`.
const PATIENCE: c_int = 60_000;

/// A commit this fast happens on the thread that asks.
const QUICK: Duration = Duration::from_micros(500);

/// A database file for every thread of the process, or one in memory.
pub(super) struct File {
    path: CString,
    /// The turn to write.
    gate: Arc<Semaphore>,
    /// The room for statements that run apart.
    apart: Arc<Semaphore>,
    /// Each database in memory, by its owner.
    memory: Option<Mutex<HashMap<i64, Arc<Kept>>>>,
}

/// The one connection of a database in memory, or none while it runs a statement.
struct Kept {
    /// The turn to use it.
    gate: Arc<Semaphore>,
    connection: Mutex<Option<Connection>>,
}

impl Default for Kept {
    fn default() -> Self {
        Self { gate: Arc::new(Semaphore::new(1)), connection: Mutex::new(None) }
    }
}

impl File {
    pub fn new(path: &[u8]) -> Result<Self, String> {
        let is_memory = path.is_empty() || path == b":memory:";

        Ok(Self {
            path: CString::new(path).map_err(|_| "a path of a database holds no zero byte".to_owned())?,
            gate: Arc::new(Semaphore::new(1)),
            apart: Arc::new(Semaphore::new(APART)),
            memory: is_memory.then(Mutex::default),
        })
    }
}

/// A parameter, as SQLite takes it.
enum Value {
    Null,
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

fn value(given: &Held) -> Value {
    match &*crate::mixed::borrowed(given.slot()) {
        Mixed::Null => Value::Null,
        Mixed::Bool(flag) => Value::Int(i64::from(*flag)),
        Mixed::Int(number) => Value::Int(*number),
        Mixed::Float(real) => Value::Float(*real),
        Mixed::String(text) if std::str::from_utf8(text).is_ok() => Value::Text(text.to_vec()),
        Mixed::String(text) => Value::Blob(text.to_vec()),
        _ => Value::Text(Vec::new()),
    }
}

/// One thing to do on a connection, and the call it ends.
pub(super) struct Step {
    call: i64,
    /// The statement's text, where it is one with an answer.
    sql: Option<Rc<Sql>>,
    does: Does,
}

/// What a step does, as any thread does it.
enum Does {
    /// A statement by its number on the thread that asks, its text and its parameters.
    Statement(u32, Arc<[u8]>, Vec<Value>),
    /// Statements with no parameters, one after another.
    Text(CString),
    /// The end of a transaction.
    End(&'static CStr),
    Nothing,
}

impl Step {
    pub fn statement(call: i64, sql: Rc<Sql>, parameters: &[Held]) -> Self {
        let does = Does::Statement(sql.id, Arc::clone(&sql.given), parameters.iter().map(value).collect());

        Self { call, sql: Some(sql), does }
    }

    fn reads(&self) -> bool {
        self.sql.as_ref().is_some_and(|sql| sql.reads)
    }
}

impl Does {
    /// Does it after what begins its transaction, or again from where SQLite refused it a lock.
    fn run(
        &self,
        begin: Option<&'static CStr>,
        connection: &mut Connection,
        is_apart: bool,
    ) -> Result<Answered, Failure> {
        if let Some(begin) = begin
            && !connection.is_in_transaction()
        {
            connection.control(begin)?;
        }
        match self {
            Does::Statement(id, text, values) => return connection.run(*id, text, values, is_apart),
            Does::Text(text) => connection.exec(text)?,
            // Some failures end the transaction themselves.
            Does::End(text) if connection.is_in_transaction() => connection.control(text)?,
            Does::End(_) | Does::Nothing => {}
        }

        Ok(Answered { rows: None, names: Arc::new([]), affected: 0 })
    }
}

struct Statement {
    raw: *mut ffi::sqlite3_stmt,
    /// The names of its columns, and how often SQLite had prepared it again when they were read, as that may change them.
    names: Arc<[Vec<u8>]>,
    prepared: c_int,
    used: u64,
}

/// The rows of a statement, as the program's values where the thread that asks ran it.
enum Rows {
    Here(Text),
    Apart(Vec<u8>),
}

/// What a statement gave.
struct Answered {
    rows: Option<Rows>,
    names: Arc<[Vec<u8>]>,
    affected: i64,
}

/// An open connection, which one thread uses at a time.
struct Connection {
    raw: *mut ffi::sqlite3,
    statements: HashMap<u32, Statement, foldhash::fast::RandomState>,
    clock: u64,
    /// What begins and ends transactions, each prepared once.
    controls: Vec<(&'static CStr, *mut ffi::sqlite3_stmt)>,
    /// How many looks the running statement has left.
    budget: Box<Cell<u32>>,
}

// SAFETY: SQLite lets any thread use a connection as long as one does at a time, which owning it says.
unsafe impl Send for Connection {}

/// Why a statement gave no answer.
enum Stop {
    Failed(Failure),
    /// It took longer than the thread that asks has for it, or waits for another connection's lock.
    Late,
}

extern "C" fn look(budget: *mut c_void) -> c_int {
    // SAFETY: the connection that calls it owns the cell.
    let budget = unsafe { &*budget.cast::<Cell<u32>>() };
    match budget.get() {
        u32::MAX => 0,
        0 => 1,
        left => {
            budget.set(left - 1);

            0
        }
    }
}

/// SQLite reads `text REGEXP pattern` as a call of `regexp(pattern, text)`, which it leaves to its caller to define. A
/// null text matches nothing.
unsafe extern "C" fn regexp(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
    extern "C" fn free(pattern: *mut c_void) {
        // SAFETY: the pointer is the box `regexp` gave SQLite.
        drop(unsafe { Box::from_raw(pattern.cast::<regex::Regex>()) });
    }
    if count != 2 {
        return;
    }
    // SAFETY: SQLite gives the function's two values, whose text lives until the next conversion of them.
    unsafe {
        let (pattern, text) = (*values, *values.add(1));
        let read = |value: *mut ffi::sqlite3_value| {
            let start = ffi::sqlite3_value_text(value);
            if start.is_null() {
                return None;
            }
            let length = usize::try_from(ffi::sqlite3_value_bytes(value)).unwrap_or(0);

            std::str::from_utf8(std::slice::from_raw_parts(start, length)).ok()
        };
        let Some(text) = read(text) else { return ffi::sqlite3_result_null(context) };
        let kept = ffi::sqlite3_get_auxdata(context, 0).cast::<regex::Regex>();
        if kept.is_null() {
            let made = match regex::Regex::new(read(pattern).unwrap_or_default()) {
                Ok(made) => made,
                Err(error) => {
                    let message = error.to_string();
                    let length = c_int::try_from(message.len()).unwrap_or(c_int::MAX);

                    return ffi::sqlite3_result_error(context, message.as_ptr().cast(), length);
                }
            };
            let matches = made.is_match(text);
            ffi::sqlite3_set_auxdata(context, 0, Box::into_raw(Box::new(made)).cast(), Some(free));

            return ffi::sqlite3_result_int(context, c_int::from(matches));
        }
        ffi::sqlite3_result_int(context, c_int::from((*kept).is_match(text)));
    }
}

/// The failure of the code SQLite gave, as PDO reports one.
fn failure(raw: *mut ffi::sqlite3, code: c_int) -> Failure {
    // SAFETY: SQLite's messages are C strings, and it takes a null connection, as of one that found no memory.
    let message = unsafe { CStr::from_ptr(ffi::sqlite3_errmsg(raw)) }.to_string_lossy();
    let code = i64::from(code & 0xFF);
    let (state, kind) = if code == i64::from(ffi::SQLITE_CONSTRAINT) {
        ("23000", "Integrity constraint violation")
    } else {
        ("HY000", "General error")
    };

    Failure {
        state: state.to_owned(),
        code,
        message: format!("SQLSTATE[{state}]: {kind}: {code} {message}"),
        connects: false,
    }
}

impl Connection {
    fn open(path: &CStr) -> Result<Self, Failure> {
        memory::give();
        let flags = ffi::SQLITE_OPEN_READWRITE
            | ffi::SQLITE_OPEN_CREATE
            | ffi::SQLITE_OPEN_URI
            | ffi::SQLITE_OPEN_NOMUTEX
            | ffi::SQLITE_OPEN_EXRESCODE;
        let mut raw = null_mut();
        // SAFETY: the path is a C string, and the place for the connection is this frame's.
        let code = unsafe { ffi::sqlite3_open_v2(path.as_ptr(), &raw mut raw, flags, std::ptr::null()) };
        let budget = Box::new(Cell::new(u32::MAX));
        let connection = Self { raw, statements: HashMap::default(), clock: 0, controls: Vec::new(), budget };
        if code != ffi::SQLITE_OK {
            return Err(Failure { connects: true, ..failure(raw, code) });
        }
        let flags = ffi::SQLITE_UTF8 | ffi::SQLITE_DETERMINISTIC;
        // SAFETY: the connection is open, the budget lives as long as it does, and the strings are C's.
        unsafe {
            ffi::sqlite3_progress_handler(raw, STEPS, Some(look), (&raw const *connection.budget).cast_mut().cast());
            let name = c"regexp".as_ptr();
            ffi::sqlite3_create_function_v2(raw, name, 2, flags, null_mut(), Some(regexp), None, None, None);
        }
        // The connection enforces foreign keys from the moment it opens, as every other database does.
        connection.exec(c"PRAGMA foreign_keys = 1").map_err(|failure| Failure { connects: true, ..failure })?;

        Ok(connection)
    }

    /// Runs statements with no parameters, one after another.
    fn exec(&self, sql: &CStr) -> Result<(), Failure> {
        // SAFETY: the connection is open and the text a C string.
        let code = unsafe { ffi::sqlite3_exec(self.raw, sql.as_ptr(), None, null_mut(), null_mut()) };

        if code == ffi::SQLITE_OK { Ok(()) } else { Err(failure(self.raw, code)) }
    }

    /// Begins or ends a transaction.
    fn control(&mut self, text: &'static CStr) -> Result<(), Failure> {
        let known = self.controls.iter().find(|(known, _)| *known == text).map(|(_, raw)| *raw);
        let raw = match known {
            Some(raw) => raw,
            None => {
                let raw = self.prepared(text.to_bytes())?;
                self.controls.push((text, raw));

                raw
            }
        };
        // SAFETY: the statement is this connection's and stands at its start, where the reset brings it back to.
        let code = unsafe {
            let code = ffi::sqlite3_step(raw);
            ffi::sqlite3_reset(raw);

            code
        };

        if code == ffi::SQLITE_DONE { Ok(()) } else { Err(failure(self.raw, code)) }
    }

    /// Runs `work` with the patience of a thread of its own, or that of the thread that asks.
    fn within<T>(
        &mut self,
        is_apart: bool,
        is_read: bool,
        work: impl FnOnce(&mut Self) -> Result<T, Failure>,
    ) -> Result<T, Stop> {
        self.budget.set(if is_read && !is_apart { LOOKS } else { u32::MAX });
        // SAFETY: the connection is open.
        unsafe { ffi::sqlite3_busy_timeout(self.raw, if is_apart { PATIENCE } else { 0 }) };
        let done = work(self);
        self.budget.set(u32::MAX);

        done.map_err(|failure| {
            let is_late = [ffi::SQLITE_BUSY, ffi::SQLITE_INTERRUPT].map(i64::from).contains(&failure.code);

            if is_late && !is_apart { Stop::Late } else { Stop::Failed(failure) }
        })
    }

    /// The prepared statement of the text, which has the number `id` on this thread.
    fn prepare(&mut self, id: u32, text: &[u8]) -> Result<*mut ffi::sqlite3_stmt, Failure> {
        self.clock += 1;
        if let Some(held) = self.statements.get_mut(&id) {
            held.used = self.clock;

            return Ok(held.raw);
        }
        let raw = self.prepared(text)?;
        if raw.is_null() {
            return Err(Failure::general("the statement is empty"));
        }
        if self.statements.len() >= KEPT {
            let oldest = self.statements.iter().min_by_key(|(_, held)| held.used).map(|(id, _)| *id);
            if let Some(held) = oldest.and_then(|oldest| self.statements.remove(&oldest)) {
                // SAFETY: nothing else holds the statement.
                unsafe { ffi::sqlite3_finalize(held.raw) };
            }
        }
        self.statements.insert(id, Statement { raw, names: Arc::new([]), prepared: -1, used: self.clock });

        Ok(raw)
    }

    /// A statement of the text that is kept, or null for a text with none.
    fn prepared(&self, text: &[u8]) -> Result<*mut ffi::sqlite3_stmt, Failure> {
        let mut raw = null_mut();
        let length = c_int::try_from(text.len()).unwrap_or(c_int::MAX);
        // SAFETY: the text has `length` bytes, and the place for the statement is this frame's.
        let code = unsafe {
            ffi::sqlite3_prepare_v3(
                self.raw,
                text.as_ptr().cast::<c_char>(),
                length,
                ffi::SQLITE_PREPARE_PERSISTENT,
                &raw mut raw,
                null_mut(),
            )
        };

        if code == ffi::SQLITE_OK { Ok(raw) } else { Err(failure(self.raw, code)) }
    }

    fn run(&mut self, id: u32, text: &[u8], values: &[Value], is_apart: bool) -> Result<Answered, Failure> {
        let raw = self.prepare(id, text)?;
        for (at, value) in (1..).zip(values) {
            let length = |bytes: &[u8]| c_int::try_from(bytes.len()).unwrap_or(c_int::MAX);
            // SAFETY: the statement is at its start, and each value outlives its run, after which it is cleared.
            let code = unsafe {
                match value {
                    Value::Null => ffi::sqlite3_bind_null(raw, at),
                    Value::Int(number) => ffi::sqlite3_bind_int64(raw, at, *number),
                    Value::Float(real) => ffi::sqlite3_bind_double(raw, at, *real),
                    Value::Text(text) => {
                        ffi::sqlite3_bind_text(raw, at, text.as_ptr().cast(), length(text), ffi::SQLITE_STATIC())
                    }
                    Value::Blob(blob) => {
                        ffi::sqlite3_bind_blob(raw, at, blob.as_ptr().cast(), length(blob), ffi::SQLITE_STATIC())
                    }
                }
            };
            if code != ffi::SQLITE_OK {
                return Err(failure(self.raw, code));
            }
        }
        let rows = self.rows(raw, is_apart);
        // SAFETY: the statement is this connection's.
        unsafe {
            ffi::sqlite3_reset(raw);
            if !values.is_empty() {
                ffi::sqlite3_clear_bindings(raw);
            }
        }
        let rows = rows?;
        // SAFETY: the connection and the statement are open.
        let affected =
            unsafe { if ffi::sqlite3_stmt_readonly(raw) == 0 { ffi::sqlite3_changes64(self.raw) } else { 0 } };

        Ok(Answered { rows, names: self.names(id), affected })
    }

    /// Steps through the statement's rows.
    fn rows(&self, raw: *mut ffi::sqlite3_stmt, is_apart: bool) -> Result<Option<Rows>, Failure> {
        // SAFETY: the statement is open.
        let columns = unsafe { ffi::sqlite3_column_count(raw) };
        let write = |writer: &mut Writer| {
            let mut count = 0;
            loop {
                // SAFETY: the statement is open.
                match unsafe { ffi::sqlite3_step(raw) } {
                    ffi::SQLITE_ROW => count += 1,
                    ffi::SQLITE_DONE => break,
                    code => return Err(failure(self.raw, code)),
                }
                for at in 0..columns {
                    // SAFETY: the statement stands at a row, whose bytes stay until the next step.
                    unsafe {
                        match ffi::sqlite3_column_type(raw, at) {
                            ffi::SQLITE_INTEGER => writer.int(ffi::sqlite3_column_int64(raw, at)),
                            ffi::SQLITE_FLOAT => writer.float(ffi::sqlite3_column_double(raw, at)),
                            ffi::SQLITE_NULL => writer.null(),
                            _ => {
                                let start = ffi::sqlite3_column_blob(raw, at).cast::<u8>();
                                let length = usize::try_from(ffi::sqlite3_column_bytes(raw, at)).unwrap_or(0);
                                let is_empty = start.is_null() || length == 0;
                                writer.text(if is_empty { &[] } else { std::slice::from_raw_parts(start, length) });
                            }
                        }
                    }
                }
                if u32::try_from(writer.len()).is_err() {
                    return Err(Failure::general("the statement gave more than 4 GB of rows"));
                }
            }

            Ok((count, usize::try_from(columns).unwrap_or(0)))
        };
        let rows =
            if is_apart { Rows::Apart(answer::written_apart(write)?) } else { Rows::Here(answer::written(write)?) };

        Ok((columns > 0).then_some(rows))
    }

    /// The names of the columns of a statement that ran.
    fn names(&mut self, id: u32) -> Arc<[Vec<u8>]> {
        let Some(held) = self.statements.get_mut(&id) else { return Arc::new([]) };
        // SAFETY: the statement is open, and its names are C strings that stay until it is prepared again.
        unsafe {
            let prepared = ffi::sqlite3_stmt_status(held.raw, ffi::SQLITE_STMTSTATUS_REPREPARE, 0);
            if prepared != held.prepared {
                held.prepared = prepared;
                held.names = (0..ffi::sqlite3_column_count(held.raw))
                    .map(|at| ffi::sqlite3_column_name(held.raw, at))
                    .map(|name| if name.is_null() { Vec::new() } else { CStr::from_ptr(name).to_bytes().to_vec() })
                    .collect();
            }
        }

        Arc::clone(&held.names)
    }

    /// Whether a transaction is open.
    fn is_in_transaction(&self) -> bool {
        // SAFETY: the connection is open.
        unsafe { ffi::sqlite3_get_autocommit(self.raw) == 0 }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: nothing else holds the statements or the connection, which SQLite takes null too.
        unsafe {
            for raw in self.statements.values().map(|held| held.raw).chain(self.controls.iter().map(|(_, raw)| *raw)) {
                ffi::sqlite3_finalize(raw);
            }
            ffi::sqlite3_close(self.raw);
        }
    }
}

/// What a `DriverConnection` has a connection for itself for.
struct Session {
    owner: i64,
    /// None while a step of it runs, and before the first.
    connection: Option<Connection>,
    waiting: VecDeque<Step>,
    /// What begins its transaction, until its first statement does.
    begin: Option<&'static CStr>,
    is_in_transaction: bool,
    /// Whether something may be left on the connection.
    is_used: bool,
    /// The turn to write, which its transaction has.
    turn: Option<Turn>,
    /// Whether a step of it runs or waits for its turn.
    is_busy: bool,
}

/// The names of the columns a text gives, and the same as the program's values.
type Named = (Arc<[Vec<u8>]>, Names);

/// The connections of one file on one thread.
pub(super) struct Files {
    file: Arc<File>,
    gate: Rc<Gate>,
    idle: RefCell<Vec<Connection>>,
    sessions: RefCell<Vec<Session>>,
    names: RefCell<HashMap<u32, Named, foldhash::fast::RandomState>>,
    /// Whether the last commit was quick.
    commits_quickly: Cell<bool>,
}

/// What a step that ran apart brings back.
struct Back {
    connection: Connection,
    done: Result<Answered, Stop>,
    took: Duration,
}

// SAFETY: what ran apart gives its rows as `Rows::Apart`, which are none of the program's values.
unsafe impl Send for Back {}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Files {
    pub fn new(file: Arc<File>) -> Self {
        Self {
            gate: Gate::new(Arc::clone(&file.gate)),
            file,
            idle: RefCell::default(),
            sessions: RefCell::default(),
            names: RefCell::default(),
            commits_quickly: Cell::default(),
        }
    }

    /// Whether the owner has a connection for itself that its next statements see what was left on.
    pub fn has_session(&self, owner: i64) -> bool {
        self.sessions.borrow().iter().any(|session| session.owner == owner && session.is_used)
    }

    /// Runs the statement: on the owner's own connection where its transaction asks or it has one, and else on any.
    pub fn run(self: &Rc<Self>, owner: i64, is_inside: bool, step: Step) {
        let leaves_nothing = step.sql.as_ref().is_none_or(|sql| sql.leaves_nothing);
        let mut sessions = self.sessions.borrow_mut();
        let found = sessions.iter().position(|session| session.owner == owner);
        let own = found.filter(|at| is_inside || !sessions[*at].is_in_transaction);
        if own.is_none() && leaves_nothing && self.file.memory.is_none() {
            drop(sessions);

            return if step.reads() { self.alone(step, None) } else { self.write(step) };
        }
        let at = own.unwrap_or_else(|| Session::add(&mut sessions, owner));
        sessions[at].is_used |= !leaves_nothing;
        sessions[at].waiting.push_back(step);
        drop(sessions);
        self.go_on(owner);
    }

    /// Runs statements with no parameters one after another for the owner, or begins or ends its transaction.
    pub fn batch(self: &Rc<Self>, owner: i64, call: i64, text: &[u8]) {
        let does = match text {
            // One that may write takes the lock as it begins, so what it read is still so as it writes.
            b"BEGIN" => return self.begin(owner, call, c"BEGIN IMMEDIATE"),
            b"BEGIN DEFERRED" => return self.begin(owner, call, c"BEGIN DEFERRED"),
            b"COMMIT" => Does::End(c"COMMIT"),
            b"ROLLBACK" => Does::End(c"ROLLBACK"),
            _ => match CString::new(text) {
                Ok(text) => Does::Text(text),
                Err(_) => return calls::end(call, Err(Failure::general("a statement holds no zero byte"))),
            },
        };
        let mut sessions = self.sessions.borrow_mut();
        let is_end = matches!(does, Does::End(_));
        let found = sessions.iter().position(|session| session.owner == owner);
        if found.is_none() && is_end {
            drop(sessions);

            return calls::end(call, Ok(Answer::empty()));
        }
        let at = found.unwrap_or_else(|| Session::add(&mut sessions, owner));
        sessions[at].is_used |= !is_end;
        sessions[at].waiting.push_back(Step { call, sql: None, does });
        drop(sessions);
        self.go_on(owner);
    }

    fn begin(&self, owner: i64, call: i64, text: &'static CStr) {
        {
            let mut sessions = self.sessions.borrow_mut();
            let found = sessions.iter().position(|session| session.owner == owner);
            let at = found.unwrap_or_else(|| Session::add(&mut sessions, owner));
            sessions[at].begin = Some(text);
            sessions[at].is_in_transaction = true;
        }
        calls::end(call, Ok(Answer::empty()));
    }

    /// Closes what the owner has. SQLite takes back what an unfinished transaction wrote.
    pub fn close(&self, owner: i64) {
        let closed: Vec<Session> = {
            let mut sessions = self.sessions.borrow_mut();
            sessions.extract_if(.., |session| session.owner == owner).collect()
        };
        drop(closed);
        if let Some(memory) = &self.file.memory {
            lock(memory).remove(&owner);
        }
    }

    fn open(&self) -> Result<Connection, Failure> {
        let idle = self.idle.borrow_mut().pop();

        idle.map_or_else(|| Connection::open(&self.file.path), Ok)
    }

    fn put_back(&self, connection: Connection) {
        let mut idle = self.idle.borrow_mut();
        if idle.len() < IDLE && !connection.is_in_transaction() {
            idle.push(connection);
        }
    }

    /// Runs a statement that writes and is a transaction of its own, once it is its turn.
    fn write(self: &Rc<Self>, step: Step) {
        if let Some(turn) = self.gate.try_take() {
            return self.alone(step, Some(turn));
        }
        let (files, turn) = (Rc::clone(self), self.gate.take());
        spawn(async move {
            files.alone(step, turn.await);
        });
    }

    /// Runs a statement on a connection no one has, and keeps the turn to write until it ended.
    fn alone(self: &Rc<Self>, step: Step, turn: Option<Turn>) {
        let mut connection = match self.open() {
            Ok(connection) => connection,
            Err(failure) => return calls::end(step.call, Err(failure)),
        };
        if let Some(done) = self.here(&step, None, &mut connection) {
            self.put_back(connection);
            drop(turn);

            return calls::end(step.call, done);
        }
        let files = Rc::clone(self);
        spawn(async move {
            let call = step.call;
            let (connection, done) = files.apart(step, None, connection).await;
            files.idle.borrow_mut().extend(connection);
            drop(turn);
            calls::end(call, done);
        });
    }

    /// Runs the step on this thread where such steps are quick, and gives none where it takes too long after all.
    fn here(&self, step: &Step, begin: Option<&'static CStr>, connection: &mut Connection) -> Option<Ended> {
        let is_quick = match (&step.sql, &step.does) {
            (Some(sql), _) => sql.is_fast(),
            (None, Does::End(_)) => self.commits_quickly.get(),
            (None, Does::Nothing) => true,
            _ => false,
        };
        if !is_quick {
            return None;
        }
        let started = Instant::now();
        let done = connection.within(false, step.reads(), |connection| step.does.run(begin, connection, false));
        if matches!(done, Err(Stop::Late)) {
            return None;
        }

        Some(self.ended(step, done, started.elapsed()))
    }

    /// Runs the step on a thread of its own, and gives back the connection.
    async fn apart(
        &self,
        mut step: Step,
        begin: Option<&'static CStr>,
        mut connection: Connection,
    ) -> (Option<Connection>, Ended) {
        let room = Arc::clone(&self.file.apart).acquire_owned().await;
        let does = std::mem::replace(&mut step.does, Does::Nothing);
        let is_end = matches!(does, Does::End(_));
        let ran = tokio::task::spawn_blocking(move || {
            let started = Instant::now();
            let done = connection.within(true, false, |connection| does.run(begin, connection, true));
            let took = started.elapsed();
            drop(room);

            Back { connection, done, took }
        });
        let Ok(Back { connection, done, took }) = ran.await else {
            return (None, Err(Failure::general("the statement's thread ended")));
        };
        if is_end {
            self.commits_quickly.set(took < QUICK);
        }

        (Some(connection), self.ended(&step, done, took))
    }

    /// What a step gave, as the program's values, and keeps how long it took.
    fn ended(&self, step: &Step, done: Result<Answered, Stop>, took: Duration) -> Ended {
        if matches!(step.does, Does::End(_)) {
            self.commits_quickly.set(took < QUICK);
        }
        let answered = match done {
            Ok(answered) => answered,
            Err(Stop::Failed(failure)) => return Err(failure),
            Err(Stop::Late) => return Err(Failure::general("the statement took too long")),
        };
        let Some(sql) = &step.sql else { return Ok(Answer::empty()) };
        sql.took(took);
        let rows = answered.rows.map(|rows| match rows {
            Rows::Here(text) => text,
            Rows::Apart(bytes) => Text::new(bytes),
        });
        let mut known = self.names.borrow_mut();
        if known.len() > 2 * KEPT {
            known.clear();
        }
        let (given, names) = known.entry(sql.id).or_insert_with(|| (Arc::new([]), Rc::new([])));
        if !Arc::ptr_eq(given, &answered.names) {
            *names = answered.names.iter().map(|name| Text::of(name)).collect();
            *given = answered.names;
        }

        Ok(Answer { rows, names: Rc::clone(names), affected: answered.affected })
    }

    /// The one connection of the owner's database in memory, where the file is one.
    fn kept(&self, owner: i64) -> Option<Arc<Kept>> {
        let memory = self.file.memory.as_ref()?;

        Some(Arc::clone(lock(memory).entry(owner).or_default()))
    }

    /// Runs the steps the owner's session waits with, until one waits for its turn or runs apart.
    fn go_on(self: &Rc<Self>, owner: i64) {
        loop {
            let mut sessions = self.sessions.borrow_mut();
            let Some(at) = sessions.iter().position(|session| session.owner == owner) else { return };
            let session = &mut sessions[at];
            if session.is_busy {
                return;
            }
            let kept = self.kept(owner);
            let Some(next) = session.waiting.front() else {
                if session.is_in_transaction {
                    return;
                }
                if kept.is_none() && session.is_used {
                    session.turn = None;

                    return;
                }
                let Session { connection, turn, .. } = sessions.swap_remove(at);
                drop(sessions);
                match kept {
                    Some(kept) => *lock(&kept.connection) = connection,
                    None => connection.into_iter().for_each(|connection| self.put_back(connection)),
                }
                drop(turn);

                return;
            };
            let writes = match &next.does {
                Does::Statement(..) if session.is_in_transaction => session.begin == Some(c"BEGIN IMMEDIATE"),
                Does::Statement(..) => !next.reads(),
                Does::Text(_) => !session.is_in_transaction,
                Does::End(_) | Does::Nothing => false,
            };
            let gate = match &kept {
                _ if session.turn.is_some() => None,
                // The turn to use a database in memory is its owner's alone.
                Some(kept) => Some(Gate::new(Arc::clone(&kept.gate))),
                None => writes.then(|| Rc::clone(&self.gate)),
            };
            if let Some(gate) = gate {
                match gate.try_take() {
                    Some(turn) => session.turn = Some(turn),
                    None => {
                        session.is_busy = true;
                        drop(sessions);

                        return self.wait(owner, gate.take());
                    }
                }
            }
            let Some(step) = session.waiting.pop_front() else { return };
            let begin = session.begin.take();
            let held = session.connection.take().or_else(|| kept.and_then(|kept| lock(&kept.connection).take()));
            session.is_busy = true;
            drop(sessions);
            // Nothing ran in a transaction that ends before it began.
            if begin.is_some() && matches!(step.does, Does::End(_)) {
                self.stepped(owner, held, true);
                calls::end(step.call, Ok(Answer::empty()));
                continue;
            }
            let mut connection = match held.map_or_else(|| self.open(), Ok) {
                Ok(connection) => connection,
                Err(failure) => {
                    self.stepped(owner, None, false);
                    calls::end(step.call, Err(failure));
                    continue;
                }
            };
            let is_end = matches!(step.does, Does::End(_));
            if let Some(done) = self.here(&step, begin, &mut connection) {
                self.stepped(owner, Some(connection), is_end);
                calls::end(step.call, done);
                continue;
            }
            let files = Rc::clone(self);

            return spawn(async move {
                let call = step.call;
                let (connection, done) = files.apart(step, begin, connection).await;
                files.stepped(owner, connection, is_end);
                calls::end(call, done);
                files.go_on(owner);
            });
        }
    }

    /// Goes on with the owner's session once it is its turn to write.
    fn wait(self: &Rc<Self>, owner: i64, waits: impl Future<Output = Option<Turn>> + 'static) {
        let files = Rc::clone(self);
        spawn(async move {
            let turn = waits.await;
            let mut sessions = files.sessions.borrow_mut();
            let waiting = sessions.iter_mut().find(|session| session.owner == owner);
            if let Some(session) = waiting {
                session.turn = turn;
                session.is_busy = false;
            }
            drop(sessions);
            files.go_on(owner);
        });
    }

    /// Gives the owner's session its connection back after a step. One that closed meanwhile closes the connection.
    fn stepped(&self, owner: i64, connection: Option<Connection>, is_end: bool) {
        let mut sessions = self.sessions.borrow_mut();
        let Some(session) = sessions.iter_mut().find(|session| session.owner == owner) else { return };
        session.is_busy = false;
        if is_end {
            session.is_in_transaction = connection.as_ref().is_some_and(Connection::is_in_transaction);
        }
        session.connection = connection;
    }
}

impl Session {
    /// Adds a session of the owner's, and gives its place.
    fn add(sessions: &mut Vec<Self>, owner: i64) -> usize {
        sessions.push(Self {
            owner,
            connection: None,
            waiting: VecDeque::new(),
            begin: None,
            is_in_transaction: false,
            is_used: false,
            turn: None,
            is_busy: false,
        });

        sessions.len() - 1
    }
}
