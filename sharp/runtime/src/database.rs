//! The databases of a program, on the thread that asks.
//!
//! A call starts on the thread's event loop, and the code that started it asks `sharp_database_over` between pauses.
//! A console program has no loop of its own, so [`wait`] runs one while every paused call waits. A server's request
//! waits on its worker's loop with [`waited`].

mod answer;
pub(crate) mod calls;
mod connect;
mod lanes;
mod postgres;
mod sqlite;

use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub(crate) use self::answer::Answer;
pub(crate) use self::answer::Failure;
use self::answer::INTEGERS;
use self::answer::NAMED;
use self::answer::Rows;
use self::answer::column_of;
use self::answer::integer;
use self::answer::raw_of;
use self::answer::word_at;
pub(crate) use self::calls::wait;
pub use self::calls::waited;
use self::connect::Settings;
use crate::compiled::Words;
use crate::mixed::Mixed;
use crate::value::Held;
use crate::value::List;
use crate::value::Text;

/// Keeps what the connections of a pool of `driver` are opened with, and gives its number. Every thread opens its own as
/// its statements need them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_pool(
    driver: ManuallyDrop<Text>,
    settings: ManuallyDrop<Text>,
    user: ManuallyDrop<Text>,
    password: ManuallyDrop<Text>,
) -> i64 {
    let text = |value: &Text| String::from_utf8_lossy(value).into_owned();

    lanes::pool(Settings {
        freed: Arc::default(),
        driver: text(&driver),
        written: text(&settings),
        user: text(&user),
        password: text(&password),
        sets_up: AtomicBool::new(false),
    })
}

/// Has the program set up each connection of the pool before its first statement.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_sets_up(pool: i64) {
    lanes::set_up_by_program(pool);
}

/// Starts the statement `sql` with its parameters on a connection of the pool, or on the lane, and gives its call.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_query(at: i64, sql: ManuallyDrop<Text>, parameters: ManuallyDrop<List<Held>>) -> i64 {
    lanes::statement(at, &sql, &parameters)
}

/// [`sharp_database_query`] for a statement of a save on a lane, which [`sharp_database_sent`] follows once all of them
/// were started.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_send(at: i64, sql: ManuallyDrop<Text>, parameters: ManuallyDrop<List<Held>>) -> i64 {
    lanes::tied(at, &sql, &parameters)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_sent(at: i64) -> bool {
    lanes::sync(at);

    true
}

/// Starts statements with no parameters, run as one, as `BEGIN`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_batch(at: i64, sql: ManuallyDrop<Text>) -> i64 {
    lanes::batch(at, &sql)
}

/// Starts to take a connection of the pool as a lane, which no statement but those started on it gets.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_take(pool: i64) -> i64 {
    lanes::take(pool)
}

/// The lane an ended `sharp_database_take` took.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_taken(call: i64) -> i64 {
    match calls::take(call) {
        Some(Ok(Answer::Taken(lane))) => lane,
        _ => 0,
    }
}

/// Gives the lane to its pool again.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_give_back(lane: i64) {
    lanes::give_back(lane);
}

/// The lane of a new connection the program sets up before it makes the ended call again, or 0 for a call that ran.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_fresh(call: i64) -> i64 {
    calls::take_fresh(call)
}

/// Gives the lane to its pool once it is set up, and closes one that could not be.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_set_up(lane: i64, is_done: bool) {
    if is_done {
        lanes::give_back(lane);
    } else {
        lanes::give_up(lane);
    }
}

/// Closes the pool, and this thread's connections of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_close(pool: i64) {
    lanes::close(pool);
}

/// Whether the call has ended.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_over(call: i64) -> bool {
    calls::is_over(call)
}

/// Whether the ended call failed, which [`sharp_database_failure`] then says.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failed(call: i64) -> bool {
    calls::has_failed(call)
}

/// The SQLSTATE, the driver's code and the message of an ended call that failed, and whether no connection was opened.
/// The call is then forgotten.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_failure(call: i64) -> List<Held> {
    let Some(Err(failure)) = calls::take(call) else {
        return List::new(Vec::new());
    };

    list([
        Mixed::text(failure.state.as_bytes()),
        Mixed::Int(failure.code),
        Mixed::text(failure.message.as_bytes()),
        Mixed::Bool(failure.connecting),
    ])
}

/// A `List<Any?>` of `values`.
fn list(values: impl IntoIterator<Item = Mixed>) -> List<Held> {
    let slots: Vec<_> = values.into_iter().map(Mixed::into_slot).collect();

    // SAFETY: each slot is a value of any type the list alone holds.
    unsafe { crate::value::sharp_list_mixed(slots.as_ptr(), slots.len()) }
}

fn rows_of(call: i64) -> Option<Rows> {
    match calls::take(call)? {
        Ok(Answer::Rows(rows)) => Some(rows),
        _ => None,
    }
}

/// How many rows the statement of an ended call changed.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_affected(call: i64) -> i64 {
    rows_of(call).map_or(0, |rows| i64::try_from(rows.affected).unwrap_or(i64::MAX))
}

/// The rows of an ended call, each a `Map` of its columns.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_rows(call: i64) -> List<crate::value::Reference> {
    let rows = rows_of(call);
    let maps = rows.iter().flat_map(|rows| (0..rows.count()).map(|row| rows.map(row).into_reference()));

    List::new(maps.collect())
}

/// The rows of an ended call as one `string`, as [`Rows`] holds them, which lives while anything holds it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_answer(call: i64) -> Text {
    rows_of(call).map_or_else(|| Text::new(vec![0; 8]), |rows| rows.held)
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

/// The OIDs of `text`, `char` and `varchar`, as [`answer::INTEGERS`].
const TEXTS: [u32; 3] = [25, 1042, 1043];

/// The bytes of a column that holds an `int2`, `int4` or `int8`.
fn int_at(answer: &Text, row: i64, at: i64) -> Option<&[u8]> {
    match raw_of(answer, place(row), place(at))? {
        (NAMED, [b'i', raw @ ..]) => Some(raw),
        (oid, raw) => INTEGERS.contains(&oid).then_some(raw),
    }
}

/// The bytes of a column that holds a `text`, `varchar` or `char`.
fn text_at(answer: &Text, row: i64, at: i64) -> Option<&[u8]> {
    match raw_of(answer, place(row), place(at))? {
        (NAMED, [b's', raw @ ..]) => Some(raw),
        (oid, raw) => TEXTS.contains(&oid).then_some(raw),
    }
}

/// Whether `sharp_database_int` reads the column.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    int_at(&answer, row, at).is_some()
}

/// The `int` of a column `sharp_database_is_int` holds for, with no value of any type made for it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_int(answer: ManuallyDrop<Text>, row: i64, at: i64) -> i64 {
    int_at(&answer, row, at).map_or(0, integer)
}

/// Whether `sharp_database_text` reads the column.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_is_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> bool {
    text_at(&answer, row, at).is_some()
}

/// The text of a column `sharp_database_is_text` holds for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_text(answer: ManuallyDrop<Text>, row: i64, at: i64) -> Text {
    Text::of(text_at(&answer, row, at).unwrap_or_default())
}

/// The first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_first(call: i64) -> Option<crate::value::Reference> {
    rows_of(call).filter(|rows| rows.count() > 0).map(|rows| rows.map(0).into_reference())
}

/// The first column of the first row of an ended call, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_database_scalar(call: i64) -> Words {
    Words::of(rows_of(call).map_or(Mixed::Null, |rows| column_of(&rows.held, 0, 0)))
}
