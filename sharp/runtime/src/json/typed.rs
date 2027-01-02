//! Reads JSON into the types of a program, with no value of any type between the two.
//!
//! The program has a function for each type it reads, which asks a [`Reader`] for one piece after the other. A document
//! that is not written as such a type is not read here: the reader fails, and the program reads it as a value of any
//! type, which names each problem. So this says no more than that something does not fit, also where the text is JSON.
//!
//! A reader is a number to the program, its address, which [`sharp_typed_open`] gives and [`sharp_typed_close`] ends.

#![expect(clippy::little_endian_bytes, reason = "the compiler writes the low byte of each first")]

use std::mem::ManuallyDrop;

use super::DEPTH;
use super::Decoder;
use super::text_of;
use crate::mixed::Mixed;
use crate::parse::Given;
use crate::value::List;
use crate::value::Text;

/// What [`sharp_typed_field`] gives in place of a field: the object ended, or the reader failed.
const END: i64 = -1;
const FAILED: i64 = -2;

struct Reader {
    decoder: Decoder<'static, true>,
    failed: bool,
}

/// The powers of ten a `float` holds exactly.
const EXACT: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20,
    1e21, 1e22,
];

impl Reader {
    /// The reader has no next piece, so each later question fails too.
    #[cold]
    #[inline(never)]
    fn fail(&mut self) {
        self.failed = true;
        self.decoder.at = self.decoder.json.len();
    }

    /// The next byte that is no space, without reading it, or 0 at the end.
    #[inline(always)]
    fn next(&mut self) -> u8 {
        let decoder = &mut self.decoder;
        loop {
            match decoder.json.get(decoder.at) {
                Some(b' ' | b'\t' | b'\n' | b'\r') => decoder.at += 1,
                Some(&byte) => return byte,
                None => return 0,
            }
        }
    }

    /// The byte at the reader's place, or 0 at the end.
    #[inline(always)]
    fn byte(&self) -> u8 {
        self.decoder.json.get(self.decoder.at).copied().unwrap_or(0)
    }

    /// Reads `byte`, or fails.
    #[inline(always)]
    fn expect(&mut self, byte: u8) -> bool {
        if self.next() == byte {
            self.decoder.at += 1;

            return true;
        }
        self.fail();

        false
    }

    /// Reads the start of a list or an object.
    #[inline(always)]
    fn enter(&mut self, byte: u8) -> bool {
        if self.expect(byte) && self.decoder.level + 1 < self.decoder.depth {
            self.decoder.level += 1;

            return true;
        }
        self.fail();

        false
    }

    /// Whether another element or member follows, after the first one unless `first` is set. It reads the end.
    #[inline(always)]
    fn more(&mut self, first: bool, end: u8) -> bool {
        let next = self.next();
        if next == end {
            self.decoder.at += 1;
            self.decoder.level -= 1;

            return false;
        }
        if first {
            return !self.failed;
        }
        if next == b',' {
            self.decoder.at += 1;

            return true;
        }
        self.fail();

        false
    }

    /// The digits from the reader's place on as one number, and how many there are. The number is right for 19 or less.
    #[inline(always)]
    fn digits(&mut self, mut number: u64) -> (u64, usize) {
        let from = self.decoder.at;
        loop {
            let digit = self.byte().wrapping_sub(b'0');
            if digit > 9 {
                return (number, self.decoder.at - from);
            }
            number = number.wrapping_mul(10).wrapping_add(u64::from(digit));
            self.decoder.at += 1;
        }
    }

    /// The whole part of a number: whether it is below zero, its digits as a number, and how many they are.
    #[inline(always)]
    fn whole(&mut self) -> (bool, u64, usize) {
        let below = self.next() == b'-';
        self.decoder.at += usize::from(below);
        let zero = self.byte() == b'0';
        let (number, count) = self.digits(0);
        if count == 0 || zero && count > 1 {
            self.fail();
        }

        (below, number, count)
    }

    #[inline(always)]
    fn int(&mut self) -> i64 {
        let from = self.decoder.at;
        let (below, number, count) = self.whole();
        if matches!(self.byte(), b'.' | b'e' | b'E') {
            self.fail();
        }
        if count > 18 {
            return self.long_int(from);
        }

        if below { -number.cast_signed() } else { number.cast_signed() }
    }

    /// The `int` of 19 digits or more that starts after the spaces at `from`.
    #[cold]
    #[inline(never)]
    fn long_int(&mut self, from: usize) -> i64 {
        let written = std::str::from_utf8(&self.decoder.json[from..self.decoder.at]).unwrap_or_default();

        written.trim_ascii_start().parse().unwrap_or_else(|_| {
            self.fail();

            0
        })
    }

    #[inline(always)]
    #[expect(clippy::float_arithmetic, reason = "both numbers are exact, so their quotient is rounded once")]
    fn float(&mut self) -> f64 {
        self.next();
        let from = self.decoder.at;
        let (below, whole, count) = self.whole();
        if self.byte() == b'.' {
            self.decoder.at += 1;
            let (number, places) = self.digits(whole);
            if places == 0 {
                self.fail();
            }
            if count + places <= 18 && number < 1 << 53 && !matches!(self.byte(), b'e' | b'E') {
                let value = number as f64 / EXACT[places.min(22)];

                return if below { -value } else { value };
            }

            return self.long_float(from);
        }
        if count > 18 || matches!(self.byte(), b'e' | b'E') {
            return self.long_float(from);
        }

        // A number without a fraction is an `int`, which has no zero below zero.
        (if below { -whole.cast_signed() } else { whole.cast_signed() }) as f64
    }

    /// The `float` that starts at `from`, whichever way it is written.
    #[cold]
    #[inline(never)]
    fn long_float(&mut self, from: usize) -> f64 {
        if self.failed {
            return 0.0;
        }
        self.decoder.at = from;
        match self.decoder.number() {
            Ok(Mixed::Int(int)) => int as f64,
            Ok(Mixed::Float(float)) => float,
            _ => {
                self.fail();

                0.0
            }
        }
    }

    /// The bytes of the string at the reader's place, where none is written as an escape, and passes its end.
    #[inline(always)]
    fn plain(&mut self) -> Option<&'static [u8]> {
        if self.next() != b'"' {
            return None;
        }
        let json = self.decoder.json;
        let from = self.decoder.at + 1;
        let mut at = from;
        let mut seen = 0;
        // Eight bytes at a time, where none is a quote, a backslash or a control character.
        while let Some(bytes) = json.get(at..at + 8) {
            let bytes = u64::from_le_bytes(bytes.try_into().unwrap_or_default());
            let stops = stops(bytes);
            if stops != 0 {
                let before = stops.trailing_zeros() / 8;
                seen |= bytes & ((1 << (before * 8)) - 1);
                at += before as usize;
                break;
            }
            seen |= bytes;
            at += 8;
        }
        loop {
            match json.get(at) {
                Some(b'"') => break,
                Some(b'\\' | 0..0x20) | None => return None,
                Some(&byte) => {
                    seen |= u64::from(byte);
                    at += 1;
                }
            }
        }
        let bytes = &json[from..at];
        if seen & HIGH != 0 && std::str::from_utf8(bytes).is_err() {
            return None;
        }
        self.decoder.at = at + 1;

        Some(bytes)
    }

    #[inline(always)]
    fn text(&mut self) -> Option<Text> {
        match self.plain() {
            Some(bytes) => Some(Text::of(bytes)),
            None => self.escaped(),
        }
    }

    /// The string at the reader's place, with an escape in it, or none where it is no string.
    #[cold]
    #[inline(never)]
    fn escaped(&mut self) -> Option<Text> {
        if self.byte() == b'"'
            && let Ok(bytes) = self.decoder.string()
        {
            return Some(text_of(bytes));
        }
        self.fail();

        None
    }

    /// Reads the word, or leaves it.
    #[inline(always)]
    fn word(&mut self, word: &[u8]) -> bool {
        let found = self.decoder.json[self.decoder.at..].starts_with(word);
        self.decoder.at += if found { word.len() } else { 0 };

        found
    }

    /// Reads the key of the next member and the colon after it, and gives the field it names. `names` holds the fields'
    /// names as [`name_of`] reads them, and `next` is the field that most likely follows.
    #[inline(always)]
    fn field(&mut self, names: &[u8], first: bool, next: usize) -> i64 {
        loop {
            if !self.more(first, b'}') {
                return if self.failed { FAILED } else { END };
            }
            self.next();
            let field = if self.names(name_of(names, next)) { next as i64 } else { self.other_field(names) };
            if field != END {
                return field;
            }
            // The value of a key that names no field was passed over.
            if self.next() == b'}' || self.failed {
                continue;
            }
            return self.field_after_other(names);
        }
    }

    /// Reads the key at the reader's place and its colon where it is `name`, which ends in a quote.
    #[inline(always)]
    fn names(&mut self, name: &[u8]) -> bool {
        let json = self.decoder.json;
        let at = self.decoder.at;
        if at + 1 + name.len() >= json.len() || json[at] != b'"' || !same(&json[at + 1..=at + name.len()], name) {
            return false;
        }
        self.decoder.at = at + 1 + name.len();
        if self.byte() == b':' {
            self.decoder.at += 1;

            return true;
        }

        self.expect(b':')
    }

    /// The field another key than the likely one names, or [`END`] for none, whose value is read then.
    #[inline(never)]
    fn other_field(&mut self, names: &[u8]) -> i64 {
        for field in 0..count_of(names) {
            if self.names(name_of(names, field)) {
                return field as i64;
            }
        }
        // A key with an escape in it may still name a field.
        if self.failed || self.plain().is_none() || !self.expect(b':') {
            self.fail();

            return FAILED;
        }
        let decoder = &mut self.decoder;
        let mut passes = Decoder::<false> {
            json: decoder.json,
            at: decoder.at,
            depth: decoder.depth,
            level: decoder.level,
            maps: false,
            objects: false,
        };
        let skipped = passes.value().is_ok();
        decoder.at = passes.at;
        if !skipped {
            self.fail();

            return FAILED;
        }

        END
    }

    /// [`Reader::field`] after a member that names no field.
    #[inline(never)]
    fn field_after_other(&mut self, names: &[u8]) -> i64 {
        loop {
            if !self.more(false, b'}') {
                return if self.failed { FAILED } else { END };
            }
            self.next();
            let field = self.other_field(names);
            if field != END {
                return field;
            }
        }
    }
}

const LOW: u64 = 0x0101_0101_0101_0101;
const HIGH: u64 = 0x8080_8080_8080_8080;

/// The highest bit of each of the eight bytes a string does not simply go on with: a quote, a backslash or a control
/// character. A bit above the lowest one set may be wrong.
#[inline(always)]
const fn stops(bytes: u64) -> u64 {
    let quote = bytes ^ (LOW * b'"' as u64);
    let backslash = bytes ^ (LOW * b'\\' as u64);

    ((quote.wrapping_sub(LOW) & !quote)
        | (backslash.wrapping_sub(LOW) & !backslash)
        | (bytes.wrapping_sub(LOW * 0x20) & !bytes))
        & HIGH
}

/// Whether the two, of one length, are equal. Names are short, so it calls nothing.
#[inline(always)]
fn same(one: &[u8], other: &[u8]) -> bool {
    let (mut ones, mut others) = (one.chunks_exact(8), other.chunks_exact(8));
    for (one, other) in ones.by_ref().zip(others.by_ref()) {
        if one != other {
            return false;
        }
    }

    ones.remainder().iter().zip(others.remainder()).all(|(one, other)| one == other)
}

/// How many names a program's `names` holds: two bytes for the count, then for each name where it starts and how long it
/// is, two bytes each, and then the names, each with a quote after it.
#[inline(always)]
fn count_of(names: &[u8]) -> usize {
    word_at(names, 0)
}

#[inline(always)]
fn name_of(names: &[u8], field: usize) -> &[u8] {
    let start = word_at(names, 2 + field * 4);

    names.get(start..start + word_at(names, 4 + field * 4)).unwrap_or_default()
}

#[inline(always)]
fn word_at(names: &[u8], at: usize) -> usize {
    match names.get(at..at + 2) {
        Some(&[low, high]) => usize::from(u16::from_le_bytes([low, high])),
        _ => 0,
    }
}

/// The reader the program has the address of.
#[inline(always)]
fn reader<'open>(address: i64) -> &'open mut Reader {
    // SAFETY: the program gives the address `sharp_typed_open` gave it, between that call and `sharp_typed_close`, and
    // each function here ends its use of the reader before it returns.
    unsafe { &mut *(address as *mut Reader) }
}

/// A reader of `json`, which the program holds until it closes the reader.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_open(json: ManuallyDrop<Text>) -> i64 {
    // SAFETY: the bytes stay where they are while the program holds the text.
    let json = unsafe { std::slice::from_raw_parts(json.as_ptr(), json.len()) };
    let decoder = Decoder { json, at: 0, depth: DEPTH, level: 0, maps: true, objects: false };

    Box::into_raw(Box::new(Reader { decoder, failed: false })) as i64
}

/// Ends the reader, and gives whether all of the document was read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_close(address: i64) -> bool {
    // SAFETY: `sharp_typed_open` made it, and the program gives it up here.
    let mut reader = unsafe { Box::from_raw(address as *mut Reader) };
    reader.next();

    !reader.failed && reader.decoder.at == reader.decoder.json.len()
}

/// Says that what was read does not fit.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_fail(address: i64) -> bool {
    reader(address).fail();

    false
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_failed(address: i64) -> bool {
    reader(address).failed
}

/// Reads the start of an object.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_object(address: i64) -> bool {
    reader(address).enter(b'{')
}

/// The field the next member names, or one of [`END`] and [`FAILED`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_field(address: i64, names: ManuallyDrop<Text>, first: bool, next: i64) -> i64 {
    reader(address).field(&names, first, next as usize)
}

/// The key of a `Map`'s next entry, or null after the last one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_key(address: i64, first: bool) -> Option<Text> {
    let reader = reader(address);
    if !reader.more(first, b'}') {
        return None;
    }
    let key = reader.text();

    key.filter(|_| reader.expect(b':'))
}

/// Reads the start of a list.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_list(address: i64) -> bool {
    reader(address).enter(b'[')
}

/// Whether a list has another element.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_more(address: i64, first: bool) -> bool {
    reader(address).more(first, b']')
}

/// Whether null is next, which is then read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_null(address: i64) -> bool {
    let reader = reader(address);

    reader.next() == b'n' && reader.word(b"null")
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_int(address: i64) -> i64 {
    reader(address).int()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_float(address: i64) -> f64 {
    reader(address).float()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_bool(address: i64) -> bool {
    let reader = reader(address);
    if reader.next() == b't' && reader.word(b"true") {
        return true;
    }
    if !reader.word(b"false") {
        reader.fail();
    }

    false
}

/// A `string`, or null where the next value is none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_text(address: i64) -> Option<Text> {
    reader(address).text()
}

/// A value of any type, or null where the text is no JSON.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_any(address: i64) -> Given {
    let reader = reader(address);
    let read = reader.decoder.value();
    if read.is_err() || reader.failed {
        reader.fail();
    }

    Given::of(read.unwrap_or(Mixed::Null))
}

/// The whole list, whose elements `read` reads, or null where it does not fit.
#[inline(always)]
fn listed<T>(address: i64, read: impl Fn(&mut Reader) -> Option<T>) -> Option<List<T>>
where
    T: 'static,
{
    let reader = reader(address);
    let mut read_so_far = Vec::new();
    let mut first = true;
    if !reader.enter(b'[') {
        return None;
    }
    while reader.more(first, b']') {
        read_so_far.push(read(reader)?);
        first = false;
    }
    if reader.failed {
        return None;
    }
    // Many lists of a document are short, and stay.
    read_so_far.shrink_to_fit();

    Some(List::new(read_so_far))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_ints(address: i64) -> Option<List<i64>> {
    listed(address, |reader| Some(reader.int()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_floats(address: i64) -> Option<List<f64>> {
    listed(address, |reader| Some(reader.float()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_typed_texts(address: i64) -> Option<List<Text>> {
    listed(address, Reader::text)
}
