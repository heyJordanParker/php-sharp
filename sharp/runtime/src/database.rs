//! PostgreSQL on the thread that asks.
//!
//! A call starts on the thread's own event loop, and the code that started it asks `sharp_database_over` between
//! pauses. The loop runs only while every paused call waits, in [`wait`].

#![expect(clippy::future_not_send, reason = "each connection stays on its thread's own loop")]
#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::fmt::Write as _;
use std::future::poll_fn;
use std::mem::ManuallyDrop;
use std::pin::pin;
use std::rc::Rc;
use std::time::Duration;

use bytes::BytesMut;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio::task::LocalSet;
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
use crate::value::Text;

/// How many prepared statements a connection keeps.
const KEPT: usize = 100;

struct Connection {
    client: Client,
    /// The statements kept prepared, the one used last at the end.
    kept: RefCell<Vec<(String, Statement)>>,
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
    connections: HashMap<i64, Rc<Connection>>,
    answers: HashMap<i64, Result<Answer, Failure>>,
    running: usize,
}

struct Loop {
    runtime: Runtime,
    tasks: LocalSet,
    ended: Rc<Notify>,
    calls: Rc<RefCell<Calls>>,
}

thread_local! {
    static LOOP: RefCell<Option<Rc<Loop>>> = const { RefCell::new(None) };
}

fn here() -> Rc<Loop> {
    LOOP.with_borrow_mut(|held| {
        Rc::clone(held.get_or_insert_with(|| {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let Ok(runtime) = runtime else {
                crate::console::end("error: the database driver cannot start its event loop");
            };

            Rc::new(Loop { runtime, tasks: LocalSet::new(), ended: Rc::default(), calls: Rc::default() })
        }))
    })
}

/// Starts `work`, and gives the number its answer is kept under.
fn start(work: impl Future<Output = Result<Answer, Failure>> + 'static) -> i64 {
    // A web program's request runs inside the server's own loop, which this one cannot run within.
    if tokio::runtime::Handle::try_current().is_ok() {
        crate::console::end("error: a native web program does not query a database yet");
    }
    let here = here();
    let number = {
        let mut calls = here.calls.borrow_mut();
        calls.last += 1;
        calls.running += 1;

        calls.last
    };
    let (calls, ended) = (Rc::clone(&here.calls), Rc::clone(&here.ended));
    here.tasks.spawn_local(async move {
        let answer = work.await;
        let mut calls = calls.borrow_mut();
        calls.running -= 1;
        calls.answers.insert(number, answer);
        ended.notify_one();
    });

    number
}

/// Runs the thread's calls until one ends or `longest` passes. Gives false, having waited for nothing, when none runs.
pub(crate) fn wait(longest: Option<Duration>) -> bool {
    let Some(here) = LOOP.with_borrow(|held| held.as_ref().map(Rc::clone)) else {
        return false;
    };
    if here.calls.borrow().running == 0 {
        return false;
    }
    let ended = Rc::clone(&here.ended);
    here.tasks.block_on(&here.runtime, async move {
        match longest {
            Some(longest) => drop(tokio::time::timeout(longest, ended.notified()).await),
            None => ended.notified().await,
        }
    });

    true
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

fn connection(number: i64) -> Result<Rc<Connection>, Failure> {
    here().calls.borrow().connections.get(&number).cloned().ok_or_else(|| refused("the connection is closed"))
}

fn text(value: &Text) -> String {
    String::from_utf8_lossy(value).into_owned()
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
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

    start(async move {
        if driver != "postgres" {
            return Err(refused("a native program reads PostgreSQL only"));
        }
        let (client, mut messages) = tokio_postgres::connect(config.trim(), NoTls).await?;
        tokio::task::spawn_local(async move {
            while let Some(Ok(message)) = poll_fn(|context| messages.poll_message(context)).await {
                // Nothing listens yet.
                if !matches!(message, AsyncMessage::Notice(_) | AsyncMessage::Notification(_)) {
                    break;
                }
            }
        });
        let here = here();
        let mut calls = here.calls.borrow_mut();
        calls.last += 1;
        let number = calls.last;
        calls.connections.insert(number, Rc::new(Connection { client, kept: RefCell::default() }));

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
            let mut kept = self.kept.borrow_mut();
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
        let mut kept = self.kept.borrow_mut();
        if kept.len() == KEPT {
            kept.remove(0);
        }
        kept.push((sql.to_owned(), statement.clone()));

        Ok(statement)
    }

    async fn run(&self, sql: &str, parameters: &[Parameter]) -> Result<Answer, Failure> {
        let statement = self.prepared(sql).await?;
        let parameters = parameters.iter().map(|parameter| parameter as &dyn ToSql);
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

    start(async move { connection(number)?.run(&sql, &parameters).await })
}

/// Starts statements with no parameters, run as one, as `BEGIN`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_batch(number: i64, sql: ManuallyDrop<Text>) -> i64 {
    let sql = text(&sql);

    start(async move {
        connection(number)?.client.batch_execute(&sql).await?;

        Ok(Answer::Done)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_close(number: i64) {
    here().calls.borrow_mut().connections.remove(&number);
}

/// Whether the call has ended.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_over(call: i64) -> bool {
    here().calls.borrow().answers.contains_key(&call)
}

/// The SQLSTATE, the driver's code and the message of an ended call that failed, which is then forgotten, and nothing of
/// one that answered.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failure(call: i64) -> List<Held> {
    let here = here();
    let mut calls = here.calls.borrow_mut();
    if !matches!(calls.answers.get(&call), Some(Err(_))) {
        return List::new(Vec::new());
    }
    let Some(Err(failure)) = calls.answers.remove(&call) else {
        return List::new(Vec::new());
    };
    let parts =
        [Mixed::text(failure.state.as_bytes()), Mixed::Int(failure.code), Mixed::text(failure.message.as_bytes())];
    let slots = parts.map(Mixed::into_slot);

    // SAFETY: each slot is a value of any type the list alone holds.
    unsafe { crate::value::sharp_list_mixed(slots.as_ptr(), slots.len()) }
}

fn taken(call: i64) -> Option<Answer> {
    here().calls.borrow_mut().answers.remove(&call).and_then(Result::ok)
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
    let integer = |bytes: &[u8]| -> i64 {
        let sign = if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) { -1 } else { 0 };

        bytes.iter().fold(sign, |value, byte| (value << 8) | i64::from(*byte))
    };
    match *row.columns()[at].type_() {
        Type::BOOL => Mixed::Bool(raw.first() == Some(&1)),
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
