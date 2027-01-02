//! The databases of a program, on the thread that asks.
//!
//! A call starts on the thread's event loop, and the code that started it asks `sharp_database_over` between pauses.
//! A console program has no loop of its own, so [`wait`] runs one while every paused call waits. A server's request
//! waits on its worker's loop with [`waited`].

mod answer;
mod calls;
mod decode;
mod pool;
mod sqlite;
mod statement;
mod wire;

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::mem::ManuallyDrop;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::task::Context;
use std::task::Poll;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::runtime::Runtime;

use self::answer::Answer;
use self::calls::Failure;
use self::pool::Address;
use self::pool::Pool;
use self::sqlite::File;
use self::sqlite::Files;
use self::sqlite::Step;
use self::wire::Before;
use self::wire::Job;
use crate::compiled::Words;
use crate::mixed::Mixed;
use crate::throw::Exception;
use crate::value::Held;
use crate::value::List;
use crate::value::Slot;
use crate::value::Text;

/// What a `DriverConnection` reads, by its settings: each thread has connections of its own to it.
enum Source {
    Postgres(Arc<Address>),
    Sqlite(Arc<File>),
    /// Settings no driver reads, and why.
    Refused(String),
}

/// A source as one thread reads it.
#[derive(Clone)]
enum Here {
    Postgres(Rc<Pool>),
    Sqlite(Rc<Files>),
    Refused(Rc<str>),
}

/// A source, by the driver, the settings, the user and the password.
type Known = ([Vec<u8>; 4], Arc<Source>);

/// Each source of the process.
static SOURCES: Mutex<Vec<Known>> = Mutex::new(Vec::new());

/// How many settings a thread knows the source of with no look at their bytes.
const ASKED_MOST: usize = 8;

thread_local! {
    /// The source of each of the last settings this thread asked for.
    static ASKED: RefCell<Vec<([Text; 4], i64)>> = const { RefCell::new(Vec::new()) };
    /// The sources this thread read, by their number.
    static KNOWN: RefCell<Vec<Option<Here>>> = const { RefCell::new(Vec::new()) };
    /// The loop of a program whose thread has none, as a console program's.
    static OWN: RefCell<Option<Runtime>> = const { RefCell::new(None) };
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

/// A future of one thread's own loop.
struct Stays<F>(F);

// SAFETY: it is spawned only on the loop of the thread that made it, which runs its tasks itself.
unsafe impl<F> Send for Stays<F> {}

impl<F: Future> Future for Stays<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        // SAFETY: the field is pinned with the whole, and nothing moves it out.
        unsafe { self.map_unchecked_mut(|stays| &mut stays.0) }.poll(context)
    }
}

/// Runs the work on the loop of this thread.
fn spawn(work: impl Future<Output = ()> + 'static) {
    event_loop().spawn(Stays(work));
}

/// A wait until a call of this thread ends that the running code asked about, or `longest` passes.
pub fn waited(longest: Option<Duration>) -> impl Future<Output = ()> + use<> {
    calls::Waiting::new(longest)
}

/// Runs the thread's own loop until a call ends or `longest` passes. Gives false, having waited for nothing, when no
/// call runs.
pub(crate) fn wait(longest: Option<Duration>) -> bool {
    if !calls::any_awaited() {
        return false;
    }
    OWN.with_borrow(|own| {
        let Some(own) = own else { return false };
        own.block_on(async { waited(longest).await });

        true
    })
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

impl Source {
    fn of([driver, settings, user, password]: &[Vec<u8>; 4]) -> Self {
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        if driver == b"sqlite" {
            return match File::new(settings) {
                Ok(file) => Self::Sqlite(Arc::new(file)),
                Err(message) => Self::Refused(message),
            };
        }
        if driver != b"postgres" {
            return Self::Refused("a native program reads PostgreSQL and SQLite only".to_owned());
        }
        let mut config = String::new();
        for pair in text(settings).split(';').filter(|pair| !pair.trim().is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let _ = write!(config, "{}={} ", key.trim(), quoted(value.trim()));
        }
        for (key, value) in [("user", text(user)), ("password", text(password))] {
            if !value.is_empty() {
                let _ = write!(config, "{key}={} ", quoted(&value));
            }
        }

        match config.trim().parse() {
            Ok(config) => Self::Postgres(Arc::new(Address::new(config))),
            Err(error) => Self::Refused(tokio_postgres::Error::to_string(&error)),
        }
    }
}

/// The number of the source of the settings, as "host=db;dbname=shop", in this process.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_source(
    driver: ManuallyDrop<Text>,
    settings: ManuallyDrop<Text>,
    user: ManuallyDrop<Text>,
    password: ManuallyDrop<Text>,
) -> i64 {
    let asked = [&*driver, &*settings, &*user, &*password];
    // A literal is one object, and most programs write the settings as such, so this compares no bytes of them.
    let known = ASKED.with_borrow(|known| {
        let same = |(held, _): &&([Text; 4], i64)| held.iter().zip(asked).all(|(held, asked)| held.is(asked));

        known.iter().find(same).map(|(_, source)| *source)
    });
    if let Some(source) = known {
        return source;
    }
    let source = source_of(asked.map(|asked| &**asked));
    ASKED.with_borrow_mut(|known| {
        if known.len() == ASKED_MOST {
            known.remove(0);
        }
        known.push((asked.map(Text::clone), source));
    });

    source
}

/// The number of the source that the four name, which the first to ask makes.
fn source_of(asked: [&[u8]; 4]) -> i64 {
    let mut sources = SOURCES.lock().unwrap_or_else(PoisonError::into_inner);
    let found = sources.iter().position(|(held, _)| held.iter().zip(asked).all(|(held, asked)| held == asked));
    let at = found.unwrap_or_else(|| {
        let asked = asked.map(<[u8]>::to_vec);
        let source = Arc::new(Source::of(&asked));
        sources.push((asked, source));

        sources.len() - 1
    });

    i64::try_from(at).unwrap_or(0)
}

/// The source as this thread reads it.
fn here(source: i64) -> Here {
    let at = usize::try_from(source).unwrap_or(usize::MAX);
    KNOWN.with_borrow_mut(|known| {
        if let Some(Some(here)) = known.get(at) {
            return here.clone();
        }
        let source = {
            let sources = SOURCES.lock().unwrap_or_else(PoisonError::into_inner);
            sources.get(at).map(|(_, source)| Arc::clone(source))
        };
        let here = match source.as_deref() {
            Some(Source::Postgres(address)) => Here::Postgres(Rc::new(Pool::new(Arc::clone(address)))),
            Some(Source::Sqlite(file)) => Here::Sqlite(Rc::new(Files::new(Arc::clone(file)))),
            Some(Source::Refused(message)) => Here::Refused(message.as_str().into()),
            None => return Here::Refused("the connection is not open".into()),
        };
        if known.len() <= at {
            known.resize(at + 1, None);
        }
        known[at] = Some(here.clone());

        here
    })
}

fn refused(owner: i64, message: &str) -> i64 {
    calls::ended(owner, Err(Failure { connects: true, ..Failure::general(message) }))
}

/// The parameters in text, as PDO's pgsql driver sends them, so the server reads each as its column's type: how many
/// there are, then each one's length and bytes.
#[expect(clippy::big_endian_bytes, reason = "PostgreSQL's numbers are big-endian")]
fn encoded(parameters: &[Held]) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 + 16 * parameters.len());
    out.extend_from_slice(&u16::try_from(parameters.len()).unwrap_or(u16::MAX).to_be_bytes());
    for parameter in parameters {
        let start = out.len();
        out.extend_from_slice(&[0; 4]);
        match &*crate::mixed::borrowed(parameter.slot()) {
            Mixed::Null => {
                out[start..].copy_from_slice(&u32::MAX.to_be_bytes());
                continue;
            }
            Mixed::Bool(flag) => out.push(if *flag { b't' } else { b'f' }),
            Mixed::Int(number) => out.extend_from_slice(itoa::Buffer::new().format(*number).as_bytes()),
            Mixed::Float(real) => out.extend_from_slice(real.to_string().as_bytes()),
            Mixed::String(text) => out.extend_from_slice(text),
            _ => {}
        }
        let length = u32::try_from(out.len() - start - 4).unwrap_or(u32::MAX);
        out[start..start + 4].copy_from_slice(&length.to_be_bytes());
    }

    out
}

/// Starts the statement `sql` with its parameters for the `DriverConnection` `owner`. `is_inside` says whether it is a
/// part of the transaction that is open on it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_query(
    source: i64,
    owner: i64,
    is_inside: bool,
    sql: ManuallyDrop<Text>,
    parameters: ManuallyDrop<List<Held>>,
) -> i64 {
    let source = here(source);
    if let Here::Refused(message) = source {
        return refused(owner, &message);
    }
    let sql = statement::of(&sql);
    if parameters.len() > usize::from(u16::MAX) {
        return calls::ended(owner, Err(Failure::general("a statement takes at most 65535 parameters")));
    }
    let call = calls::start(owner, sql.reads);
    match source {
        Here::Postgres(pool) => {
            let job = Job {
                call,
                sql,
                parameters: encoded(&parameters),
                before: Before::Nothing,
                joins: false,
                again: false,
            };
            pool.run(owner, is_inside, job);
        }
        Here::Sqlite(files) => files.run(owner, is_inside, Step::statement(call, sql, &parameters)),
        Here::Refused(_) => {}
    }

    call
}

/// What begins a transaction, which leaves with the first statement of it.
const BEGINS: [&str; 3] = [
    "BEGIN ISOLATION LEVEL SERIALIZABLE",
    "BEGIN ISOLATION LEVEL READ COMMITTED",
    "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY",
];

/// Starts statements with no parameters, run as one, for the `DriverConnection` `owner`, as `COMMIT` or `LISTEN`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_batch(source: i64, owner: i64, sql: ManuallyDrop<Text>) -> i64 {
    let pool = match here(source) {
        Here::Postgres(pool) => pool,
        Here::Sqlite(files) => {
            let call = calls::start(owner, false);
            files.batch(owner, call, &sql);

            return call;
        }
        Here::Refused(message) => return refused(owner, &message),
    };
    if let Some(begin) = BEGINS.into_iter().find(|begin| begin.as_bytes() == &sql[..]) {
        pool.begin(owner, begin);

        return calls::ended(owner, Ok(Answer::empty()));
    }
    let call = calls::start(owner, false);
    match &sql[..] {
        b"COMMIT" => pool.end(owner, call, "COMMIT"),
        b"ROLLBACK" => pool.end(owner, call, "ROLLBACK"),
        sql => {
            let sql = statement::of(sql);
            pool.batch(
                owner,
                Job { call, sql, parameters: Vec::new(), before: Before::Nothing, joins: false, again: false },
            );
        }
    }

    call
}

/// Gives back what the `DriverConnection` `owner` has on this thread.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_close(source: i64, owner: i64) -> bool {
    calls::forget(owner);
    // It is dropped after the borrow, since its end may run code that reads there.
    drop(HELD.with_borrow_mut(|kept| if kept.is_empty() { None } else { kept.remove(&owner) }));
    match here(source) {
        Here::Postgres(pool) => pool.close(owner),
        Here::Sqlite(files) => files.close(owner),
        Here::Refused(_) => {}
    }

    true
}

/// Whether the statement waits for the others of the `DriverConnection` `owner`: each does but a read, and that too
/// while one of the others runs or has left something on a connection of the owner's own.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_takes_turn(source: i64, owner: i64, sql: ManuallyDrop<Text>) -> bool {
    let has_session = match here(source) {
        Here::Postgres(pool) => pool.has_session(owner),
        Here::Sqlite(files) => files.has_session(owner),
        Here::Refused(_) => false,
    };

    has_session || !statement::of(&sql).reads || calls::any_writes(owner)
}

/// Whether the call has ended.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_over(call: i64) -> bool {
    calls::is_over(call)
}

/// Whether the ended call failed, which [`sharp_database_failure`] then tells.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failed(call: i64) -> bool {
    calls::failed(call)
}

/// The SQLSTATE, the driver's code, the message and whether no connection opened, of an ended call that failed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failure(call: i64) -> List<Held> {
    let Err(failure) = calls::take(call) else { return List::new(Vec::new()) };
    let Failure { state, code, message, connects } = failure;

    list([Mixed::text(state.as_bytes()), Mixed::Int(code), Mixed::text(message.as_bytes()), Mixed::Bool(connects)])
}

/// The code of a `PDOException`, the SQLSTATE its message starts with, or 0 as an exception with no code has.
///
/// # Safety
///
/// `exception` points at an exception object whose message is a `string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_database_state(exception: *const Exception) -> Words {
    // SAFETY: the caller's contract above.
    let message = unsafe { &*exception }.message();
    let state = message.strip_prefix(b"SQLSTATE[").and_then(|rest| rest.split_at_checked(5));

    Words::of(match state {
        Some((state, rest)) if rest.first() == Some(&b']') => Mixed::text(state),
        _ => Mixed::Int(0),
    })
}

/// The driver's own code that a message as "SQLSTATE[HY000]: General error: 5 database is locked" holds, or 0.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_code(message: ManuallyDrop<Text>) -> i64 {
    let message = String::from_utf8_lossy(&message);
    let told = message.splitn(3, ": ").nth(2).and_then(|told| told.split(' ').next());

    told.and_then(|code| code.parse().ok()).unwrap_or(0)
}

/// A `List<Any?>` of `values`.
fn list(values: impl IntoIterator<Item = Mixed>) -> List<Held> {
    let slots: Vec<_> = values.into_iter().map(Mixed::into_slot).collect();

    // SAFETY: each slot is a value of any type the list alone holds.
    unsafe { crate::value::sharp_list_mixed(slots.as_ptr(), slots.len()) }
}

fn taken(call: i64) -> Answer {
    calls::take(call).unwrap_or_else(|_| Answer::empty())
}

/// How many rows the statement of an ended call changed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_affected(call: i64) -> i64 {
    taken(call).affected
}

/// The rows of an ended call, each a `Map` of its columns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_rows(call: i64) -> List<crate::value::Reference> {
    List::new(taken(call).maps().into_iter().map(crate::value::Keyed::into_reference).collect())
}

/// The rows of an ended call as one `string`, which [`answer`] describes.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_answer(call: i64) -> Text {
    taken(call).rows.unwrap_or_else(|| Text::new(vec![0; 8]))
}

/// The first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_first(call: i64) -> Option<crate::value::Reference> {
    taken(call).first().map(crate::value::Keyed::into_reference)
}

/// The first column of the first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_scalar(call: i64) -> Words {
    Words::of(taken(call).scalar())
}

/// How many rows an answer holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_count(answer: ManuallyDrop<Text>) -> i64 {
    i64::try_from(answer::count(&answer)).unwrap_or(0)
}

/// The value of one column of one row of an answer, by their places.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_column(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Words {
    Words::of(answer::column(&answer, row, at))
}

/// Whether the column holds an `int2`, `int4` or `int8`, which `sharp_database_int` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    answer::is_int(&answer, row, at)
}

/// The `int` of a column `sharp_database_is_int` holds for, with no value of any type made for it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> i64 {
    answer::int(&answer, row, at)
}

/// Whether the column holds a `text`, `varchar` or `char`, which `sharp_database_text` reads.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    answer::is_text(&answer, row, at)
}

/// The text of a column `sharp_database_is_text` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Text {
    answer::text(&answer, row, at)
}

/// Whether the column holds this `int`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_same_int(answer: ManuallyDrop<Text>, row: i64, at: i64, value: i64) -> bool {
    answer::is_int(&answer, row, at) && answer::int(&answer, row, at) == value
}

/// Whether the column holds this `string`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_same_text(
    answer: ManuallyDrop<Text>,
    row: i64,
    at: i64,
    value: ManuallyDrop<Text>,
) -> bool {
    answer::is_text(&answer, row, at) && *answer::text_bytes(&answer, row, at) == **value
}

thread_local! {
    /// What this thread keeps for a `DriverConnection`: the turn on it.
    static HELD: RefCell<HashMap<i64, Mixed>> = RefCell::default();
}

/// What [`sharp_database_hold`] keeps under `key` for this thread, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_held(key: i64) -> Words {
    let held = HELD.with_borrow(|kept| kept.get(&key).cloned());

    Words::of(held.unwrap_or(Mixed::Null))
}

/// Keeps `value` under `key` for this thread alone, and nothing for null.
///
/// # Safety
///
/// `value` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_database_hold(key: i64, value: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });
    // What it replaces is dropped after the borrow, since its end may run code that reads here.
    let replaced = HELD.with_borrow_mut(|kept| match value {
        Mixed::Null => kept.remove(&key),
        value => kept.insert(key, value),
    });
    drop(replaced);

    true
}
