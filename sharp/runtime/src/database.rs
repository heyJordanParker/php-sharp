//! PostgreSQL on the thread that asks.
//!
//! A call starts on the thread's event loop, and the code that started it asks `sharp_database_over` between pauses.
//! A console program has no loop of its own, so [`wait`] runs one while every paused call waits. A server's request
//! waits on its worker's loop with [`waited`].

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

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

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside quotes and comments.
fn numbered(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut count = 0;
    let mut characters = sql.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == character {
                        break;
                    }
                }
            }
            '-' if characters.peek() == Some(&'-') => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == '\n' {
                        break;
                    }
                }
            }
            '?' if characters.peek() == Some(&'?') => {
                characters.next();
                out.push('?');
            }
            '?' => {
                count += 1;
                let _ = write!(out, "${count}");
            }
            _ => out.push(character),
        }
    }

    out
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

/// Each row as a `Map<string, Any?>` of its columns, in their order. The rows of one answer have the same columns, so
/// each map is a copy of the first one's keys with the values of its own.
fn maps(rows: &[Row]) -> impl Iterator<Item = Keyed> {
    let mut keys = Keyed::of_mixed();
    let names = rows.first().map(Row::columns).unwrap_or_default().iter().map(|column| {
        let name = Key::Text(Text::copied(column.name().as_bytes()));
        keys.put(name.clone(), Mixed::Null.into_slot());

        name
    });
    let names: Vec<Key> = names.collect();
    let places: Vec<usize> = names.iter().filter_map(|name| keys.place(name)).collect();

    rows.iter().map(move |row| {
        let mut map = keys.clone();
        for (at, &place) in places.iter().enumerate() {
            map.replace_at(place, cell(row, at).into_slot());
        }

        map
    })
}

/// The rows of an ended call, each a `Map` of its columns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_rows(call: i64) -> List<crate::value::Reference> {
    List::new(maps(&rows_of(call)).map(Keyed::into_reference).collect())
}

/// The rows of an ended call as one `string`, which lives while anything holds it.
///
/// It holds the counts of rows and columns, each column's type, where each value of each row starts and how long it is,
/// then the values as PostgreSQL gave them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_answer(call: i64) -> Text {
    Text::new(answer(&rows_of(call)))
}

/// The OIDs of PostgreSQL's types that most columns have.
const BOOL: u32 = 16;
const INT8: u32 = 20;
const INT2: u32 = 21;
const INT4: u32 = 23;
const TEXT: u32 = 25;
const FLOAT8: u32 = 701;
const BPCHAR: u32 = 1042;
const VARCHAR: u32 = 1043;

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
    for column in rows.first().map(Row::columns).unwrap_or_default() {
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
                    u32::try_from(raw.len()).unwrap_or(NULL_LENGTH)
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
    let Some((oid, raw)) = raw_of(held, row, at) else {
        return Mixed::Null;
    };
    match oid {
        BOOL => Mixed::Bool(flag(raw)),
        INT2 | INT4 | INT8 => Mixed::Int(integer(raw)),
        TEXT | VARCHAR | BPCHAR => Mixed::text(raw),
        _ => decoded(Type::from_oid(oid).as_ref(), raw),
    }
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
    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| matches!(oid, INT2 | INT4 | INT8))
}

/// The `int` of a column `sharp_database_is_int` holds for, with no value of any type made for it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> i64 {
    raw_of(&answer, place(row), place(at)).map_or(0, |(_, raw)| integer(raw))
}

/// Whether the column holds a `text`, `varchar` or `char`, which `sharp_database_text` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| matches!(oid, TEXT | VARCHAR | BPCHAR))
}

/// The text of a column `sharp_database_is_text` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Text {
    Text::copied(raw_of(&answer, place(row), place(at)).map_or(b"", |(_, raw)| raw))
}

/// Whether the column holds a `float8`, which `sharp_database_float` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_float(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| oid == FLOAT8)
}

/// The `float` of a column `sharp_database_is_float` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_float(answer: ManuallyDrop<Text>, row: i64, at: i64) -> f64 {
    raw_of(&answer, place(row), place(at))
        .map_or(0.0, |(_, raw)| f64::from_be_bytes(raw.try_into().unwrap_or_default()))
}

/// Whether the column holds a `bool`, which `sharp_database_bool` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_bool(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    raw_of(&answer, place(row), place(at)).is_some_and(|(oid, _)| oid == BOOL)
}

/// The `bool` of a column `sharp_database_is_bool` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_bool(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    raw_of(&answer, place(row), place(at)).is_some_and(|(_, raw)| flag(raw))
}

/// What a column of a `bool` holds, as a `bool`, where the database gives a number or a text for one, or null.
///
/// # Safety
///
/// `value` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_database_flag(value: *const Slot) -> Words {
    // SAFETY: the caller's contract above.
    Words::of(match Mixed::of_slot(unsafe { &*value }) {
        Mixed::Null => Mixed::Null,
        Mixed::Bool(flag) => Mixed::Bool(flag),
        Mixed::Int(number) => Mixed::Bool(number != 0),
        Mixed::String(text) => Mixed::Bool(*text == *b"1"),
        _ => Mixed::Bool(false),
    })
}

fn flag(raw: &[u8]) -> bool {
    raw.first() == Some(&1)
}

/// The first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_first(call: i64) -> Option<crate::value::Reference> {
    maps(rows_of(call).get(..1)?).next().map(Keyed::into_reference)
}

/// The first column of the first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_scalar(call: i64) -> Words {
    Words::of(rows_of(call).first().filter(|row| !row.is_empty()).map_or(Mixed::Null, |row| cell(row, 0)))
}

/// A cell's bytes in PostgreSQL's binary format.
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

/// A signed integer from its bytes, the most significant first.
fn integer(bytes: &[u8]) -> i64 {
    let sign = if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) { -1 } else { 0 };

    bytes.iter().fold(sign, |value, byte| (value << 8) | i64::from(*byte))
}

/// A value from its bytes and its column's type, or as its text for a type that is not built in.
fn decoded(kind: Option<&Type>, raw: &[u8]) -> Mixed {
    let Some(kind) = kind else {
        return Mixed::text(raw);
    };
    match *kind {
        Type::BOOL => Mixed::Bool(flag(raw)),
        Type::INT2 | Type::INT4 | Type::INT8 => Mixed::Int(integer(raw)),
        Type::OID => Mixed::Int(integer(raw) & 0xFFFF_FFFF),
        Type::FLOAT4 => Mixed::Float(f64::from(f32::from_be_bytes(raw.try_into().unwrap_or_default()))),
        Type::FLOAT8 => Mixed::Float(f64::from_be_bytes(raw.try_into().unwrap_or_default())),
        Type::NUMERIC => Mixed::text(numeric(raw).as_bytes()),
        Type::TIMESTAMPTZ => Mixed::text(timestamp(integer(raw), true).as_bytes()),
        Type::TIMESTAMP => Mixed::text(timestamp(integer(raw), false).as_bytes()),
        Type::DATE => Mixed::text(date(integer(raw)).as_bytes()),
        Type::TIME => Mixed::text(time_of_day(integer(raw)).as_bytes()),
        Type::JSONB => Mixed::text(raw.get(1..).unwrap_or_default()),
        Type::UUID => {
            let mut text = String::with_capacity(36);
            for (position, byte) in raw.iter().enumerate() {
                if matches!(position, 4 | 6 | 8 | 10) {
                    text.push('-');
                }
                let _ = write!(text, "{byte:02x}");
            }

            Mixed::text(text.as_bytes())
        }
        _ => Mixed::text(raw),
    }
}

/// PostgreSQL's binary `numeric` as its text, with its scale's digits.
fn numeric(raw: &[u8]) -> String {
    let word =
        |at: usize| u16::from_be_bytes([raw.get(at).copied().unwrap_or(0), raw.get(at + 1).copied().unwrap_or(0)]);
    let count = usize::from(word(0));
    let weight = i32::from(word(2).cast_signed());
    let sign = word(4);
    let scale = usize::from(word(6));
    if sign == 0xC000 {
        return "NaN".to_owned();
    }
    let group = |at: i32| usize::try_from(at).ok().filter(|at| *at < count).map_or(0, |at| word(8 + at * 2));
    let mut text = if sign == 0x4000 { "-".to_owned() } else { String::new() };
    if weight < 0 {
        text.push('0');
    } else {
        let _ = write!(text, "{}", group(0));
        for at in 1..=weight {
            let _ = write!(text, "{:04}", group(at));
        }
    }
    if scale > 0 {
        let mut fraction = String::new();
        let mut at = weight + 1;
        while fraction.len() < scale {
            let _ = write!(fraction, "{:04}", group(at));
            at += 1;
        }
        fraction.truncate(scale);
        text.push('.');
        text.push_str(&fraction);
    }

    text
}

const DAY: i64 = 86_400_000_000;

/// The date `days` after 2000-01-01.
fn date(days: i64) -> String {
    match days {
        0x7FFF_FFFF => return "infinity".to_owned(),
        -0x8000_0000 => return "-infinity".to_owned(),
        _ => {}
    }
    let shifted = days + 10_957 + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!("{year:04}-{month:02}-{day:02}")
}

fn time_of_day(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let fraction = micros.rem_euclid(1_000_000);
    let mut text = format!("{:02}:{:02}:{:02}", seconds / 3600, (seconds / 60).rem_euclid(60), seconds.rem_euclid(60));
    if fraction != 0 {
        let digits = format!("{fraction:06}");
        let _ = write!(text, ".{}", digits.trim_end_matches('0'));
    }

    text
}

/// A timestamp as PostgreSQL's ISO output in UTC gives it, with `+00` for one with a time zone.
fn timestamp(micros: i64, zoned: bool) -> String {
    match micros {
        i64::MAX => return "infinity".to_owned(),
        i64::MIN => return "-infinity".to_owned(),
        _ => {}
    }
    let zone = if zoned { "+00" } else { "" };

    format!("{} {}{zone}", date(micros.div_euclid(DAY)), time_of_day(micros.rem_euclid(DAY)))
}
