//! PostgreSQL on the thread that asks.
//!
//! A call starts on the thread's event loop, and the code that started it asks `sharp_database_over` between pauses.
//! A console program has no loop of its own, so [`wait`] runs one while every paused call waits. A server's request
//! waits on its worker's loop with [`waited`].

#![expect(clippy::big_endian_bytes, reason = "the counts and places of an answer are big-endian")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt::Write as _;
use std::future::poll_fn;
use std::mem::ManuallyDrop;
use std::pin::pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;

use bytes::BytesMut;
use tokio::runtime::Handle;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio_postgres::AsyncMessage;
use tokio_postgres::Client;
use tokio_postgres::NoTls;
use tokio_postgres::Row;
use tokio_postgres::Statement;
use tokio_postgres::types::Format;
use tokio_postgres::types::FromSql;
use tokio_postgres::types::IsNull;
use tokio_postgres::types::ToSql;
use tokio_postgres::types::Type;
use tokio_postgres::types::to_sql_checked;

use crate::compiled::Words;
use crate::mixed::Mixed;
use crate::value::Held;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Slot;
use crate::value::Text;

/// How many prepared statements a connection keeps.
const KEPT: usize = 100;

struct Connection {
    client: Client,
    /// The statements kept prepared, the one used last at the end.
    kept: Mutex<Vec<(String, Statement)>>,
}

struct Failure {
    state: String,
    code: i64,
    message: String,
}

enum Answer {
    Opened(i64),
    Rows(Vec<Row>, u64),
    Done,
}

#[derive(Default)]
struct Calls {
    last: i64,
    connections: HashMap<i64, Arc<Connection>>,
    answers: HashMap<i64, Result<Answer, Failure>>,
    running: usize,
}

/// The calls of one thread, which the tasks that run them write their answers to.
#[derive(Default)]
struct Here {
    calls: Mutex<Calls>,
    ended: Notify,
}

thread_local! {
    static HERE: Arc<Here> = Arc::default();
    /// The loop of a program whose thread has none, as a console program's.
    static OWN: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

fn here() -> Arc<Here> {
    HERE.with(Arc::clone)
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The loop the thread runs in, or else its own.
fn event_loop() -> Handle {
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

/// Starts `work`, and gives the number its answer is kept under.
fn start(work: impl Future<Output = Result<Answer, Failure>> + Send + 'static) -> i64 {
    let here = here();
    let number = {
        let mut calls = lock(&here.calls);
        calls.last += 1;
        calls.running += 1;

        calls.last
    };
    event_loop().spawn(async move {
        let answer = work.await;
        let mut calls = lock(&here.calls);
        calls.running -= 1;
        calls.answers.insert(number, answer);
        drop(calls);
        here.ended.notify_waiters();
    });

    number
}

/// Waits until a call of this thread ends or `longest` passes.
pub async fn waited(longest: Option<Duration>) {
    let here = here();
    // Made before the loop runs a call again, so no end goes unheard.
    let ended = here.ended.notified();
    let running = lock(&here.calls).running > 0;
    match (running, longest) {
        (true, Some(longest)) => drop(tokio::time::timeout(longest, ended).await),
        (true, None) => ended.await,
        (false, Some(longest)) => tokio::time::sleep(longest).await,
        (false, None) => tokio::task::yield_now().await,
    }
}

/// Whether a call of this thread runs.
pub(crate) fn is_running() -> bool {
    lock(&here().calls).running > 0
}

/// Runs the thread's own loop until `until` is over.
pub(crate) fn run(until: impl Future<Output = ()>) {
    event_loop();
    OWN.with_borrow(|own| {
        if let Some(own) = own {
            own.block_on(until);
        }
    });
}

/// Runs the thread's own loop until a call ends or `longest` passes. Gives false, having waited for nothing, when no
/// call runs.
pub(crate) fn wait(longest: Option<Duration>) -> bool {
    if lock(&here().calls).running == 0 {
        return false;
    }
    OWN.with_borrow(|own| {
        let Some(own) = own else { return false };
        own.block_on(waited(longest));

        true
    })
}

impl From<tokio_postgres::Error> for Failure {
    fn from(error: tokio_postgres::Error) -> Self {
        match error.as_db_error() {
            Some(refused) => Failure {
                state: refused.code().code().to_owned(),
                code: 7,
                message: format!("SQLSTATE[{}]: {}", refused.code().code(), refused.message()),
            },
            None => Failure {
                state: "08006".to_owned(),
                code: 7,
                message: match error.source() {
                    Some(cause) => format!("{error}: {cause}"),
                    None => error.to_string(),
                },
            },
        }
    }
}

fn refused(message: &str) -> Failure {
    Failure { state: "HY000".to_owned(), code: 0, message: message.to_owned() }
}

fn connection(here: &Here, number: i64) -> Result<Arc<Connection>, Failure> {
    lock(&here.calls).connections.get(&number).cloned().ok_or_else(|| refused("the connection is closed"))
}

fn text(value: &Text) -> String {
    String::from_utf8_lossy(value).into_owned()
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

thread_local! {
    /// What this thread keeps for a `DriverConnection`: its connection's number, and the turn on it.
    static HELD: RefCell<HashMap<Vec<u8>, Mixed>> = RefCell::default();
}

/// What [`sharp_database_hold`] keeps under `key` for this thread, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_held(key: ManuallyDrop<Text>) -> Words {
    let held = HELD.with_borrow(|kept| kept.get(&key[..]).cloned());

    Words::of(held.unwrap_or(Mixed::Null))
}

/// Keeps `value` under `key` for this thread alone, and nothing for null.
///
/// # Safety
///
/// `value` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_database_hold(key: ManuallyDrop<Text>, value: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });
    // What it replaces is dropped after the borrow, since its end may run code that reads here.
    let replaced = HELD.with_borrow_mut(|kept| match value {
        Mixed::Null => kept.remove(&key[..]),
        value => kept.insert(key.to_vec(), value),
    });
    drop(replaced);

    true
}

/// The text of a value depends on these settings, whatever the server's defaults are, so each connection sets them.
const SESSION: &str =
    "SET datestyle = 'ISO'; SET intervalstyle = 'postgres'; SET bytea_output = 'hex'; SET extra_float_digits = 1";

/// Opens a connection of `driver` from PDO's settings, as "host=db;dbname=shop".
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_open(
    driver: ManuallyDrop<Text>,
    settings: ManuallyDrop<Text>,
    user: ManuallyDrop<Text>,
    password: ManuallyDrop<Text>,
) -> i64 {
    let driver = text(&driver);
    let mut config = String::new();
    for pair in text(&settings).split(';').filter(|pair| !pair.trim().is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let _ = write!(config, "{}={} ", key.trim(), quoted(value.trim()));
    }
    for (key, value) in [("user", text(&user)), ("password", text(&password))] {
        if !value.is_empty() {
            let _ = write!(config, "{key}={} ", quoted(&value));
        }
    }

    let here = here();
    start(async move {
        if driver != "postgres" {
            return Err(refused("a native program reads PostgreSQL only"));
        }
        let (client, mut messages) = tokio_postgres::connect(config.trim(), NoTls).await?;
        tokio::spawn(async move {
            while let Some(Ok(message)) = poll_fn(|context| messages.poll_message(context)).await {
                // Nothing listens yet.
                if !matches!(message, AsyncMessage::Notice(_) | AsyncMessage::Notification(_)) {
                    break;
                }
            }
        });
        client.batch_execute(SESSION).await?;
        let mut calls = lock(&here.calls);
        calls.last += 1;
        let number = calls.last;
        calls.connections.insert(number, Arc::new(Connection { client, kept: Mutex::default() }));

        Ok(Answer::Opened(number))
    })
}

/// A parameter in text, as PDO's pgsql driver sends it, so the server reads it as its column's type.
struct Parameter(Option<Vec<u8>>);

impl std::fmt::Debug for Parameter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Parameter")
    }
}

impl ToSql for Parameter {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match &self.0 {
            Some(text) => {
                out.extend_from_slice(text);
                Ok(IsNull::No)
            }
            None => Ok(IsNull::Yes),
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }

    to_sql_checked!();
}

fn parameter(value: &Held) -> Parameter {
    Parameter(match Mixed::of_slot(value.slot()) {
        Mixed::Null => None,
        Mixed::Bool(flag) => Some(if flag { b"t".to_vec() } else { b"f".to_vec() }),
        Mixed::Int(number) => Some(number.to_string().into_bytes()),
        Mixed::Float(real) => Some(real.to_string().into_bytes()),
        Mixed::String(text) => Some(text.to_vec()),
        _ => Some(Vec::new()),
    })
}

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside texts, names and comments.
fn numbered(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut count = 0;
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'?' {
            at += unread(bytes, at);
            continue;
        }
        out.push_str(&sql[copied..at]);
        if bytes.get(at + 1) == Some(&b'?') {
            out.push('?');
            at += 2;
        } else {
            count += 1;
            let _ = write!(out, "${count}");
            at += 1;
        }
        copied = at;
    }
    out.push_str(&sql[copied..]);

    out
}

/// How many bytes from `at` hold no placeholder: a whole text, quoted name or comment as PostgreSQL reads it, else one.
fn unread(sql: &[u8], at: usize) -> usize {
    let named = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii();
    let follows_a_name = |place: usize| place > 0 && named(sql[place - 1]);
    let rest = &sql[at..];
    // Where the first `end` from `from` on ends, or the statement's end.
    let past = |from: usize, end: &[u8]| {
        rest[from..]
            .windows(end.len())
            .position(|window| window == end)
            .map_or(rest.len(), |found| from + found + end.len())
    };
    match rest {
        [quote @ (b'\'' | b'"'), ..] => {
            // A backslash escapes only in a text written as `E'...'`.
            let escapes = *quote == b'\'' && at > 0 && matches!(sql[at - 1], b'e' | b'E') && !follows_a_name(at - 1);
            let mut end = 1;
            while end < rest.len() && rest[end] != *quote {
                end += if escapes && rest[end] == b'\\' { 2 } else { 1 };
            }

            rest.len().min(end + 1)
        }
        [b'-', b'-', ..] => past(2, b"\n"),
        [b'/', b'*', ..] => {
            let (mut end, mut depth) = (2, 1);
            while end < rest.len() && depth > 0 {
                let (step, deeper) = match &rest[end..] {
                    [b'/', b'*', ..] => (2, 1),
                    [b'*', b'/', ..] => (2, -1),
                    _ => (1, 0),
                };
                end += step;
                depth += deeper;
            }

            end
        }
        // A text between dollars, as `$$...$$` or `$tag$...$tag$`. A `$` inside a name starts none.
        [b'$', tail @ ..] if !follows_a_name(at) => {
            let tag = tail.iter().take_while(|byte| named(**byte) && **byte != b'$').count();
            if tail.get(tag) != Some(&b'$') || tail.first().is_some_and(u8::is_ascii_digit) {
                return 1;
            }

            past(tag + 2, &rest[..tag + 2])
        }
        _ => 1,
    }
}

impl Connection {
    /// The statement of `sql`, prepared once while the connection keeps it.
    async fn prepared(&self, sql: &str) -> Result<Statement, Failure> {
        let kept = {
            let mut kept = lock(&self.kept);
            let found = kept.iter().rposition(|(held, _)| held == sql);
            found.map(|at| {
                let entry = kept.remove(at);
                let statement = entry.1.clone();
                kept.push(entry);

                statement
            })
        };
        if let Some(statement) = kept {
            return Ok(statement);
        }
        let statement = self.client.prepare(&numbered(sql)).await?;
        let mut kept = lock(&self.kept);
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((sql.to_owned(), statement.clone()));

        Ok(statement)
    }

    async fn run(&self, sql: &str, parameters: &[Parameter]) -> Result<Answer, Failure> {
        let statement = self.prepared(sql).await?;
        let parameters = parameters.iter().map(|parameter| parameter as &(dyn ToSql + Sync));
        let mut stream = pin!(self.client.query_raw(&statement, parameters).await?);
        let mut rows = Vec::new();
        while let Some(row) = poll_fn(|context| futures_core::Stream::poll_next(stream.as_mut(), context)).await {
            rows.push(row?);
        }

        Ok(Answer::Rows(rows, stream.rows_affected().unwrap_or(0)))
    }
}

/// Starts the statement `sql` with its parameters on the connection.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_query(
    number: i64,
    sql: ManuallyDrop<Text>,
    parameters: ManuallyDrop<List<Held>>,
) -> i64 {
    let sql = text(&sql);
    let parameters: Vec<Parameter> = parameters.iter().map(parameter).collect();

    let here = here();
    start(async move { connection(&here, number)?.run(&sql, &parameters).await })
}

/// Starts statements with no parameters, run as one, as `BEGIN`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_batch(number: i64, sql: ManuallyDrop<Text>) -> i64 {
    let sql = text(&sql);

    let here = here();
    start(async move {
        connection(&here, number)?.client.batch_execute(&sql).await?;

        Ok(Answer::Done)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_close(number: i64) {
    lock(&here().calls).connections.remove(&number);
}

/// Whether the call has ended.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_over(call: i64) -> bool {
    lock(&here().calls).answers.contains_key(&call)
}

/// The SQLSTATE, the driver's code and the message of an ended call that failed, which is then forgotten, and nothing of
/// one that answered.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failure(call: i64) -> List<Held> {
    let here = here();
    let mut calls = lock(&here.calls);
    if !matches!(calls.answers.get(&call), Some(Err(_))) {
        return List::new(Vec::new());
    }
    let Some(Err(failure)) = calls.answers.remove(&call) else {
        return List::new(Vec::new());
    };
    list([Mixed::text(failure.state.as_bytes()), Mixed::Int(failure.code), Mixed::text(failure.message.as_bytes())])
}

/// A `List<Any?>` of `values`.
fn list(values: impl IntoIterator<Item = Mixed>) -> List<Held> {
    let slots: Vec<_> = values.into_iter().map(Mixed::into_slot).collect();

    // SAFETY: each slot is a value of any type the list alone holds.
    unsafe { crate::value::sharp_list_mixed(slots.as_ptr(), slots.len()) }
}

fn taken(call: i64) -> Option<Answer> {
    lock(&here().calls).answers.remove(&call).and_then(Result::ok)
}

fn rows_of(call: i64) -> Vec<Row> {
    match taken(call) {
        Some(Answer::Rows(rows, _)) => rows,
        _ => Vec::new(),
    }
}

/// The connection an ended `sharp_database_open` opened.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_opened(call: i64) -> i64 {
    match taken(call) {
        Some(Answer::Opened(number)) => number,
        _ => 0,
    }
}

/// How many rows the statement of an ended call changed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_affected(call: i64) -> i64 {
    match taken(call) {
        Some(Answer::Rows(_, affected)) => i64::try_from(affected).unwrap_or(i64::MAX),
        _ => 0,
    }
}

/// The row as a `Map<string, Any?>` of its columns, in their order.
fn map(row: &Row) -> Keyed {
    let mut map = Keyed::of_mixed();
    for (at, column) in row.columns().iter().enumerate() {
        let name = Text::new(column.name().as_bytes().to_vec());
        map.put(Key::Text(name), cell(row, at).into_slot());
    }

    map
}

/// The rows of an ended call, each a `Map` of its columns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_rows(call: i64) -> List<crate::value::Reference> {
    List::new(rows_of(call).iter().map(|row| map(row).into_reference()).collect())
}

/// The rows of an ended call as one `string`, which lives while anything holds it.
///
/// It holds the counts of rows and columns, each column's type, where each value of each row starts and how long it is,
/// then the values as PostgreSQL gave them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_answer(call: i64) -> Text {
    Text::new(answer(&rows_of(call)))
}

/// The length that stands for a null value in an answer.
const NULL_LENGTH: u32 = u32::MAX;

fn answer(rows: &[Row]) -> Vec<u8> {
    let columns = rows.first().map_or(0, Row::len);
    let start = 8 + 4 * columns + 8 * columns * rows.len();
    let mut held = Vec::with_capacity(start + 16 * columns * rows.len());
    let word = |held: &mut Vec<u8>, value: usize| {
        held.extend_from_slice(&u32::try_from(value).unwrap_or(NULL_LENGTH).to_be_bytes());
    };
    word(&mut held, rows.len());
    word(&mut held, columns);
    let columns_of = rows.first().map(Row::columns).unwrap_or_default();
    for column in columns_of {
        word(&mut held, column.type_().oid() as usize);
    }
    held.resize(start, 0);
    let mut place = 8 + 4 * columns;
    for row in rows {
        for at in 0..columns {
            let offset = held.len();
            let length = match row.try_get::<_, Cell<'_>>(at) {
                Ok(Cell(Some(raw))) => {
                    held.extend_from_slice(raw);
                    u32::try_from(held.len() - offset).unwrap_or(NULL_LENGTH)
                }
                _ => NULL_LENGTH,
            };
            let offset = u32::try_from(offset).unwrap_or(NULL_LENGTH);
            held[place..place + 4].copy_from_slice(&offset.to_be_bytes());
            held[place + 4..place + 8].copy_from_slice(&length.to_be_bytes());
            place += 8;
        }
    }

    held
}

/// The `u32` of an answer at `place`.
fn word_at(held: &[u8], place: usize) -> u32 {
    held.get(place..place + 4).and_then(|word| word.try_into().ok()).map_or(0, u32::from_be_bytes)
}

/// The type's OID and the bytes of the column `at` of the row `row` of an answer, or none for a null or a place
/// outside it.
fn raw_of(held: &[u8], row: usize, at: usize) -> Option<(u32, &[u8])> {
    let columns = word_at(held, 4) as usize;
    if row >= word_at(held, 0) as usize || at >= columns {
        return None;
    }
    let place = 8 + 4 * columns + 8 * (columns * row + at);
    let offset = word_at(held, place) as usize;
    let length = word_at(held, place + 4);
    let raw = held.get(offset..offset + length as usize).filter(|_| length != NULL_LENGTH)?;

    Some((word_at(held, 8 + 4 * at), raw))
}

/// The value of the column `at` of the row `row` of an answer, or null outside it.
fn column_of(held: &[u8], row: usize, at: usize) -> Mixed {
    raw_of(held, row, at).map_or(Mixed::Null, |(oid, raw)| decoded(Type::from_oid(oid).as_ref(), raw))
}

/// A row or column as a place in an answer, which holds none for a number below zero.
fn place(value: i64) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// How many rows an answer holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_count(answer: ManuallyDrop<Text>) -> i64 {
    i64::from(word_at(&answer, 0))
}

/// The value of one column of one row of an answer, by their places.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_column(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Words {
    Words::of(column_of(&answer, place(row), place(at)))
}

/// Whether the column holds an `int2`, `int4` or `int8`, which `sharp_database_int` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    let kinds = [Type::INT2.oid(), Type::INT4.oid(), Type::INT8.oid()];

    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| kinds.contains(&oid))
}

/// The `int` of a column `sharp_database_is_int` holds for, with no value of any type made for it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> i64 {
    raw_of(&answer, place(row), place(at)).map_or(0, |(_, raw)| integer(raw))
}

/// Whether the column holds a `text`, `varchar` or `char`, which `sharp_database_text` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    let kinds = [Type::TEXT.oid(), Type::VARCHAR.oid(), Type::BPCHAR.oid()];

    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| kinds.contains(&oid))
}

/// The text of a column `sharp_database_is_text` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Text {
    Text::new(raw_of(&answer, place(row), place(at)).map_or_else(Vec::new, |(_, raw)| raw.to_vec()))
}

/// The first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_first(call: i64) -> Option<crate::value::Reference> {
    rows_of(call).first().map(|row| map(row).into_reference())
}

/// The first column of the first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_scalar(call: i64) -> Words {
    Words::of(rows_of(call).first().filter(|row| !row.is_empty()).map_or(Mixed::Null, |row| cell(row, 0)))
}

/// The text PostgreSQL writes of a cell.
struct Cell<'row>(Option<&'row [u8]>);

impl<'row> FromSql<'row> for Cell<'row> {
    fn from_sql(_: &Type, raw: &'row [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Cell(Some(raw)))
    }

    fn from_sql_null(_: &Type) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Cell(None))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

/// A cell as PDO's pgsql driver gives it.
fn cell(row: &Row, at: usize) -> Mixed {
    let Ok(Cell(Some(raw))) = row.try_get::<_, Cell<'_>>(at) else {
        return Mixed::Null;
    };

    decoded(Some(row.columns()[at].type_()), raw)
}

/// A value from its text and its column's type: a bool, an int, a float, the bytes of a `bytea`, and the text of every
/// other type.
fn decoded(kind: Option<&Type>, raw: &[u8]) -> Mixed {
    let Some(kind) = kind else {
        return Mixed::text(raw);
    };
    match *kind {
        Type::BOOL => Mixed::Bool(raw == b"t"),
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => Mixed::Int(integer(raw)),
        Type::FLOAT4 | Type::FLOAT8 => Mixed::Float(String::from_utf8_lossy(raw).parse().unwrap_or(f64::NAN)),
        Type::BYTEA => Mixed::text(&unhexed(raw)),
        Type::TIMESTAMPTZ => match in_utc(&String::from_utf8_lossy(raw)) {
            Some(text) => Mixed::text(text.as_bytes()),
            None => Mixed::text(raw),
        },
        _ => Mixed::text(raw),
    }
}

/// The `int` of an `int2`, `int4`, `int8` or `oid` from its text.
fn integer(raw: &[u8]) -> i64 {
    std::str::from_utf8(raw).ok().and_then(|text| text.parse().ok()).unwrap_or(0)
}

/// A `timestamptz`'s text in UTC, as `2027-01-01 10:00:00+00`, from its text in the session's time zone. None for one
/// that is already there, and for `infinity`.
fn in_utc(text: &str) -> Option<String> {
    let (text, before_christ) = match text.strip_suffix(" BC") {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (date, time) = text.split_once(' ')?;
    let (clock, zone) = time.split_at(time.find(['+', '-'])?);
    if zone == "+00" {
        return None;
    }
    let (clock, fraction) = clock.split_at(clock.find('.').unwrap_or(clock.len()));
    let seconds = |parts: &str| {
        parts
            .split(':')
            .zip([3600, 60, 1])
            .try_fold(0i64, |sum, (part, unit)| Some(sum + part.parse::<i64>().ok()? * unit))
    };
    let ahead = seconds(&zone[1..])? * if zone.starts_with('-') { -1 } else { 1 };
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    let year = if before_christ { 1 - year } else { year };

    // Howard Hinnant's days of a civil date and back, counted from 0000-03-01.
    let march_year = year - i64::from(month <= 2);
    let in_era = march_year.rem_euclid(400);
    let days = march_year.div_euclid(400) * 146_097 + in_era * 365 + in_era / 4 - in_era / 100
        + (153 * (month + 9).rem_euclid(12) + 2) / 5
        + day
        - 1;
    let total = days * 86_400 + seconds(clock)? - ahead;
    let (days, of_day) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    let (era, in_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
    let of_year = in_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * march_month + 2) / 5 + 1;
    let month = (march_month + 2).rem_euclid(12) + 1;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (year, era) = if year > 0 { (year, "") } else { (1 - year, " BC") };

    Some(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}{fraction}+00{era}",
        of_day / 3600,
        (of_day / 60).rem_euclid(60),
        of_day.rem_euclid(60)
    ))
}

/// The bytes of a `bytea`'s text, which is `\x` and two hex digits a byte.
fn unhexed(text: &[u8]) -> Vec<u8> {
    let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or(0) as u8;

    text.get(2..)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[high, low]| (digit(*high) << 4) | digit(*low))
        .collect()
}
