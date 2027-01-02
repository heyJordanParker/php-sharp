//! What a database call answered with.

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::fmt::Write as _;
use std::rc::Rc;

use tokio_postgres::types::Type;

use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Text;

/// A column of an answer: its name, and its type's OID.
pub(super) struct Column {
    pub(super) name: Text,
    pub(super) kind: u32,
}

pub(super) type Columns = Rc<[Column]>;

pub(crate) struct Failure {
    pub(super) state: String,
    pub(super) code: i64,
    pub(crate) message: String,
    /// Whether it kept a connection from being opened.
    pub(super) connecting: bool,
}

impl Failure {
    /// What the driver itself refuses.
    pub(crate) fn refused(message: &str) -> Self {
        Self { state: "HY000".to_owned(), code: 0, message: message.to_owned(), connecting: false }
    }

    /// What ended the connection.
    pub(super) fn lost(message: String) -> Self {
        Self { state: "08006".to_owned(), code: 7, message, connecting: false }
    }

    /// What PostgreSQL refused, under its SQLSTATE.
    pub(super) fn stated(state: &str, message: &str) -> Self {
        Self { state: state.to_owned(), code: 7, message: format!("SQLSTATE[{state}]: {message}"), connecting: false }
    }

    pub(super) fn again(&self) -> Self {
        Self { state: self.state.clone(), message: self.message.clone(), ..*self }
    }
}

pub(crate) enum Answer {
    /// The lane a transaction has for itself.
    Taken(i64),
    /// A lane that was opened for the call, which the program sets up before it makes the call again.
    Fresh(i64),
    Rows(Rows),
    Done,
    /// What the answer to an HTTP request holds.
    Bytes(Vec<u8>),
}

/// The rows of a statement.
///
/// `held` is one `string`, which `DbContext` reads columns of: the counts of rows and columns, each column's type, where
/// each value of each row starts and how long it is, then the values as PostgreSQL gave them.
pub(crate) struct Rows {
    pub(super) held: Text,
    pub(super) columns: Columns,
    pub(super) affected: u64,
}

impl Rows {
    pub(super) fn count(&self) -> usize {
        word_at(&self.held, 0) as usize
    }

    /// The row as a `Map<string, Any?>` of its columns, in their order.
    pub(super) fn map(&self, row: usize) -> Keyed {
        let mut map = Keyed::of_mixed();
        for (at, column) in self.columns.iter().enumerate() {
            map.put(Key::Text(column.name.clone()), column_of(&self.held, row, at).into_slot());
        }

        map
    }
}

/// The kind of a column whose every value names its own, as SQLite gives them: one byte before the value, `i` for an
/// integer, `d` for a float and `s` for text.
pub(super) const NAMED: u32 = 0;

/// The length that stands for a null value in an answer.
const NULL_LENGTH: u32 = u32::MAX;

/// The rows of the statement whose answer is arriving.
#[derive(Default)]
pub(super) struct Builder {
    rows: usize,
    /// Where each value starts among the values, and how long it is.
    places: Vec<[u32; 2]>,
    values: Vec<u8>,
    whole: Vec<u8>,
}

/// The most bytes a builder keeps room for between two answers.
const ROOM: usize = 64 * 1024;

impl Builder {
    pub(super) fn clear(&mut self) {
        self.rows = 0;
        self.places.clear();
        self.values.clear();
        self.whole.clear();
        if self.values.capacity() > ROOM {
            *self = Self::default();
        }
    }

    pub(super) fn row(&mut self) {
        self.rows += 1;
    }

    pub(super) fn value(&mut self, value: Option<&[u8]>) {
        let start = u32::try_from(self.values.len()).unwrap_or(NULL_LENGTH);
        let length = value.map_or(NULL_LENGTH, |value| {
            self.values.extend_from_slice(value);

            u32::try_from(value.len()).unwrap_or(NULL_LENGTH)
        });
        self.places.push([start, length]);
    }

    /// A value of a [`NAMED`] column.
    pub(super) fn named_value(&mut self, kind: u8, value: &[u8]) {
        let start = u32::try_from(self.values.len()).unwrap_or(NULL_LENGTH);
        self.values.push(kind);
        self.values.extend_from_slice(value);
        self.places.push([start, u32::try_from(value.len() + 1).unwrap_or(NULL_LENGTH)]);
    }

    pub(super) fn finish(&mut self, columns: &[Column]) -> Text {
        let columns = if self.rows == 0 { &[] } else { columns };
        let start = 8 + 4 * columns.len() + 8 * self.places.len();
        let whole = &mut self.whole;
        whole.clear();
        whole.reserve(start + self.values.len());
        for count in [self.rows, columns.len()] {
            whole.extend_from_slice(&u32::try_from(count).unwrap_or(NULL_LENGTH).to_be_bytes());
        }
        for column in columns {
            whole.extend_from_slice(&column.kind.to_be_bytes());
        }
        let start = u32::try_from(start).unwrap_or(NULL_LENGTH);
        for [offset, length] in &self.places {
            whole.extend_from_slice(&offset.saturating_add(start).to_be_bytes());
            whole.extend_from_slice(&length.to_be_bytes());
        }
        whole.extend_from_slice(&self.values);

        Text::of(whole)
    }
}

/// The `u32` of an answer at `place`.
pub(super) fn word_at(held: &[u8], place: usize) -> u32 {
    held.get(place..place + 4).and_then(|word| word.try_into().ok()).map_or(0, u32::from_be_bytes)
}

/// The type's OID and the bytes of the column `at` of the row `row` of an answer, or none for a null or a place
/// outside it.
pub(super) fn raw_of(held: &[u8], row: usize, at: usize) -> Option<(u32, &[u8])> {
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

/// The OIDs of `int8`, `int2` and `int4`, which no release of PostgreSQL changes.
pub(super) const INTEGERS: [u32; 3] = [20, 21, 23];

/// The value of the column `at` of the row `row` of an answer, or null outside it.
pub(super) fn column_of(held: &[u8], row: usize, at: usize) -> Mixed {
    match raw_of(held, row, at) {
        None => Mixed::Null,
        Some((NAMED, [b'i', raw @ ..])) => Mixed::Int(integer(raw)),
        Some((NAMED, [b'd', raw @ ..])) => Mixed::Float(f64::from_be_bytes(raw.try_into().unwrap_or_default())),
        Some((NAMED, raw)) => Mixed::text(raw.get(1..).unwrap_or_default()),
        Some((oid, raw)) if INTEGERS.contains(&oid) => Mixed::Int(integer(raw)),
        Some((oid, raw)) => decoded(Type::from_oid(oid).as_ref(), raw),
    }
}

/// A signed integer from its bytes, the most significant first.
pub(super) fn integer(bytes: &[u8]) -> i64 {
    let sign = if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) { -1 } else { 0 };

    bytes.iter().fold(sign, |value, byte| (value << 8) | i64::from(*byte))
}

/// A value from its bytes and its column's type, or as its text for a type that is not built in.
fn decoded(kind: Option<&Type>, raw: &[u8]) -> Mixed {
    let Some(kind) = kind else {
        return Mixed::text(raw);
    };
    match *kind {
        Type::BOOL => Mixed::Bool(raw.first() == Some(&1)),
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
