//! The rows a statement gave, as one `string` that compiled code reads a column of a row from.
//!
//! It holds the counts of rows and columns, then twelve bytes for each value, row by row, then the bytes of the values
//! that are no `int`. The twelve are the value's kind, and either its `int`, or where its bytes start among those and how
//! many they are.

#![expect(clippy::host_endian_bytes, reason = "an answer is read by the program that wrote it")]
#![expect(clippy::big_endian_bytes, reason = "a float is kept in PostgreSQL's binary format")]
#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the writes of one answer are safe for one reason")]
use std::cell::RefCell;
use std::rc::Rc;

use tokio_postgres::types::Type;

use super::decode::decoded;
use super::decode::integer;
use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Text;

/// What a statement gave.
pub(super) struct Answer {
    /// The rows, or none of a statement that gives no rows.
    pub rows: Option<Text>,
    pub names: Names,
    /// How many rows it changed.
    pub affected: i64,
}

/// The names of an answer's columns.
pub(super) type Names = Rc<[Text]>;

const NULL: u32 = 0;
const INT: u32 = 1;
const TEXT: u32 = 2;
// Any other kind is the OID of a type of PostgreSQL's, which start at 16.

/// How many bytes the counts take, and how many each value does before its bytes.
const HEAD: usize = 8;
const CELL: usize = 12;

/// The kind of the values of a column of the type.
pub(super) fn kind_of(oid: u32) -> u32 {
    match Type::from_oid(oid) {
        Some(Type::INT2 | Type::INT4 | Type::INT8) => INT,
        Some(Type::TEXT | Type::VARCHAR | Type::BPCHAR) => TEXT,
        _ => oid,
    }
}

/// Writes an answer, whose cells come in order.
#[derive(Default)]
pub(super) struct Writer {
    cells: Vec<u8>,
    bytes: Vec<u8>,
}

thread_local! {
    /// The writer each answer of the thread is written with, whose room the next one takes again.
    static WRITER: RefCell<Writer> = RefCell::default();
}

/// How much room a thread keeps for the next answer.
const ROOM: usize = 64 * 1024;

/// The answer `write` writes, which gives how many rows and columns there are.
pub(super) fn written<E>(write: impl FnOnce(&mut Writer) -> Result<(usize, usize), E>) -> Result<Text, E> {
    written_to(write, Writer::finish)
}

/// The bytes of the answer `write` writes, for a thread that runs none of the program's code.
pub(super) fn written_apart<E>(write: impl FnOnce(&mut Writer) -> Result<(usize, usize), E>) -> Result<Vec<u8>, E> {
    written_to(write, Writer::finish_apart)
}

fn written_to<T, E>(
    write: impl FnOnce(&mut Writer) -> Result<(usize, usize), E>,
    finish: fn(&Writer, (usize, usize)) -> T,
) -> Result<T, E> {
    WRITER.with_borrow_mut(|writer| {
        writer.cells.clear();
        writer.bytes.clear();
        let counts = write(writer)?;
        let answer = finish(writer, counts);
        for held in [&mut writer.cells, &mut writer.bytes] {
            if held.capacity() > ROOM {
                *held = Vec::new();
            }
        }

        Ok(answer)
    })
}

impl Writer {
    #[inline]
    fn put(&mut self, kind: u32, held: [u8; 8]) {
        let mut cell = [0; CELL];
        cell[..4].copy_from_slice(&kind.to_ne_bytes());
        cell[4..].copy_from_slice(&held);
        self.cells.extend_from_slice(&cell);
    }

    pub fn null(&mut self) {
        self.put(NULL, [0; 8]);
    }

    pub fn int(&mut self, value: i64) {
        self.put(INT, value.to_ne_bytes());
    }

    fn bytes(&mut self, kind: u32, bytes: &[u8]) {
        let start = u32::try_from(self.bytes.len()).unwrap_or(u32::MAX);
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        self.bytes.extend_from_slice(bytes);
        self.put(kind, ((u64::from(length) << 32) | u64::from(start)).to_ne_bytes());
    }

    pub fn text(&mut self, bytes: &[u8]) {
        self.bytes(TEXT, bytes);
    }

    pub fn float(&mut self, value: f64) {
        self.bytes(Type::FLOAT8.oid(), &value.to_be_bytes());
    }

    /// The value PostgreSQL gave in its binary format, of a column [`kind_of`] has a kind for.
    #[inline]
    pub fn raw(&mut self, kind: u32, raw: &[u8]) {
        if kind == INT {
            self.int(integer(raw));
        } else {
            self.bytes(kind, raw);
        }
    }

    /// How many bytes it holds.
    pub fn len(&self) -> usize {
        HEAD + self.cells.len() + self.bytes.len()
    }

    fn finish_apart(&self, counted: (usize, usize)) -> Vec<u8> {
        let [rows, columns] =
            <[usize; 2]>::from(counted).map(|count| u32::try_from(count).unwrap_or(u32::MAX).to_ne_bytes());

        [&rows, &columns, &*self.cells, &self.bytes].concat()
    }

    fn finish(&self, counted: (usize, usize)) -> Text {
        let head = <[usize; 2]>::from(counted).map(|count| u32::try_from(count).unwrap_or(u32::MAX));
        let write = |room: *mut u8| {
            // SAFETY: the room is as long as the three parts, which are apart from it.
            unsafe {
                room.cast::<[u32; 2]>().write_unaligned(head);
                let room = room.add(HEAD);
                std::ptr::copy_nonoverlapping(self.cells.as_ptr(), room, self.cells.len());
                std::ptr::copy_nonoverlapping(self.bytes.as_ptr(), room.add(self.cells.len()), self.bytes.len());
            }
        };

        // SAFETY: `write` writes every byte.
        unsafe { Text::written(self.len(), write) }
    }
}

fn word(held: &[u8], place: usize) -> u32 {
    held.get(place..place + 4).and_then(|word| word.try_into().ok()).map_or(0, u32::from_ne_bytes)
}

/// How many rows the answer holds.
#[inline]
pub(super) fn count(held: &[u8]) -> usize {
    word(held, 0) as usize
}

/// A value of an answer: its kind, and the eight bytes after it.
#[inline]
fn cell(held: &[u8], row: i64, at: i64) -> (u32, u64) {
    let columns = word(held, 4) as usize;
    let (row, at) = (usize::try_from(row).unwrap_or(usize::MAX), usize::try_from(at).unwrap_or(usize::MAX));
    if row >= count(held) || at >= columns {
        return (NULL, 0);
    }
    let place = HEAD + CELL * (columns * row + at);
    let Some(cell) = held.get(place..place + CELL).and_then(|cell| cell.as_array::<CELL>()) else {
        return (NULL, 0);
    };
    let [a, b, c, d, rest @ ..] = *cell;

    (u32::from_ne_bytes([a, b, c, d]), u64::from_ne_bytes(rest))
}

/// The bytes of a value that is no `int`.
#[inline]
#[expect(clippy::cast_possible_truncation, reason = "the low half is the start")]
fn bytes(answer: &[u8], held: u64) -> &[u8] {
    let values = HEAD + CELL * count(answer) * word(answer, 4) as usize;
    let start = values + held as u32 as usize;

    answer.get(start..start + (held >> 32) as usize).unwrap_or_default()
}

/// The value of the column `at` of the row `row`, or null outside the answer.
pub(super) fn column(answer: &Text, row: i64, at: i64) -> Mixed {
    let (kind, held) = cell(answer, row, at);
    match kind {
        NULL => Mixed::Null,
        INT => Mixed::Int(held.cast_signed()),
        TEXT => Mixed::String(answer.part(bytes(answer, held))),
        _ => decoded(Type::from_oid(kind).as_ref(), bytes(answer, held)),
    }
}

#[inline]
pub(super) fn is_int(answer: &[u8], row: i64, at: i64) -> bool {
    cell(answer, row, at).0 == INT
}

/// The `int` of a column [`is_int`] holds for.
#[inline]
pub(super) fn int(answer: &[u8], row: i64, at: i64) -> i64 {
    cell(answer, row, at).1.cast_signed()
}

#[inline]
pub(super) fn is_text(answer: &[u8], row: i64, at: i64) -> bool {
    cell(answer, row, at).0 == TEXT
}

/// The text of a column [`is_text`] holds for.
#[inline]
pub(super) fn text(answer: &Text, row: i64, at: i64) -> Text {
    answer.part(text_bytes(answer, row, at))
}

/// The bytes of a column that [`is_text`] holds for.
pub(super) fn text_bytes(answer: &Text, row: i64, at: i64) -> &[u8] {
    bytes(answer, cell(answer, row, at).1)
}

impl Answer {
    /// That of a statement that changed nothing.
    pub fn empty() -> Self {
        Self { rows: None, names: Rc::new([]), affected: 0 }
    }

    /// The row as a `Map<string, Any?>` of its columns, in their order.
    fn map(&self, rows: &Text, row: i64) -> Keyed {
        let mut map = Keyed::of_mixed();
        for (at, name) in (0..).zip(self.names.iter()) {
            map.put(Key::Text(name.clone()), column(rows, row, at).into_slot());
        }

        map
    }

    /// Each row as a `Map` of its columns.
    pub fn maps(&self) -> Vec<Keyed> {
        let Some(rows) = &self.rows else { return Vec::new() };
        let count = i64::try_from(count(rows)).unwrap_or(0);
        if count == 0 {
            return Vec::new();
        }
        let first = self.map(rows, 0);
        // Two columns of one name are one entry, which holds the last one's value.
        let columns = i64::try_from(self.names.len()).unwrap_or(0);
        let rest = (1..count).map(|row| {
            if first.len() == self.names.len() {
                first.alike((0..columns).map(|at| column(rows, row, at).into_slot()))
            } else {
                self.map(rows, row)
            }
        });
        let mut maps: Vec<Keyed> = rest.collect();
        maps.insert(0, first);

        maps
    }

    /// The first row, or none.
    pub fn first(&self) -> Option<Keyed> {
        let rows = self.rows.as_ref().filter(|rows| count(rows) > 0)?;

        Some(self.map(rows, 0))
    }

    /// The first column of the first row, or null.
    pub fn scalar(&self) -> Mixed {
        self.rows.as_ref().map_or(Mixed::Null, |rows| column(rows, 0, 0))
    }
}

#[cfg(test)]
mod tests {
    use tokio_postgres::types::Type;

    use super::column;
    use super::count;
    use super::int;
    use super::is_int;
    use super::is_text;
    use super::kind_of;
    use super::text;
    use super::written;
    use crate::mixed::Mixed;

    #[test]
    fn an_answer_gives_back_each_value() {
        let Ok::<_, ()>(answer) = written(|writer| {
            writer.raw(kind_of(Type::INT4.oid()), &[0xFF, 0xFF, 0xFF, 0xFE]);
            writer.raw(kind_of(Type::TEXT.oid()), b"a text of more than a few bytes, which a view reads");
            writer.null();
            writer.int(i64::MIN);
            writer.raw(kind_of(Type::BOOL.oid()), &[1]);
            writer.float(1.5);

            Ok((2, 3))
        }) else {
            panic!("an answer is written");
        };

        assert_eq!(count(&answer), 2);
        assert!(is_int(&answer, 0, 0));
        assert_eq!(int(&answer, 0, 0), -2);
        assert!(is_text(&answer, 0, 1));
        assert_eq!(&*text(&answer, 0, 1), b"a text of more than a few bytes, which a view reads");
        assert!(matches!(column(&answer, 0, 2), Mixed::Null));
        assert!(matches!(column(&answer, 1, 0), Mixed::Int(i64::MIN)));
        assert!(matches!(column(&answer, 1, 1), Mixed::Bool(true)));
        assert!(matches!(column(&answer, 1, 2), Mixed::Float(value) if value == 1.5));
        for (row, at) in [(2, 0), (0, 3), (-1, 0), (0, -1)] {
            assert!(matches!(column(&answer, row, at), Mixed::Null));
            assert!(!is_int(&answer, row, at));
        }
    }
}
