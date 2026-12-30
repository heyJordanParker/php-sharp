//! A `string`: an object that ends in its own bytes, or that says where they are.
//!
//! A short one is one piece of memory. A long one keeps its bytes in a buffer, which a program that adds to it in a loop
//! fills up in place. A part of another one points into that one, which it holds.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the operations on one new object are safe for one reason")]

use std::cell::Cell;
use std::cell::OnceCell;
use std::hash::BuildHasher;
use std::mem::ManuallyDrop;
use std::mem::offset_of;
use std::ops::Deref;
use std::ops::Range;
use std::ptr::NonNull;
use std::sync::LazyLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use super::Body;
use super::Header;
use super::Object;
use super::Reference;
use super::Table;
use crate::heap::sharp_allocate;
use crate::heap::sharp_free;
use crate::layout::Layout;

/// What hashes a `string` key, seeded once for the process.
static TEXT_HASHER: LazyLock<foldhash::fast::RandomState> = LazyLock::new(foldhash::fast::RandomState::default);

const UTF8_VALID: u64 = 1 << 55;
const UTF8_INVALID: u64 = 1 << 56;
const UTF8_CHECKED: u64 = UTF8_VALID | UTF8_INVALID;

pub trait Chars {
    fn chars_bytes(&self) -> &[u8];

    fn utf8(&self) -> Option<&str> {
        std::str::from_utf8(self.chars_bytes()).ok()
    }
}

impl Chars for [u8] {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl<const N: usize> Chars for [u8; N] {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl Chars for Vec<u8> {
    fn chars_bytes(&self) -> &[u8] {
        self
    }
}

impl Chars for Text {
    fn chars_bytes(&self) -> &[u8] {
        self
    }

    #[inline]
    fn utf8(&self) -> Option<&str> {
        let kept = &self.bytes().hash;
        match kept.load(Ordering::Relaxed) & UTF8_CHECKED {
            // SAFETY: the mark is set below, on these bytes, which never change.
            UTF8_VALID => Some(unsafe { std::str::from_utf8_unchecked(self) }),
            UTF8_INVALID => None,
            _ => {
                let checked = std::str::from_utf8(self).ok();
                kept.fetch_or(if checked.is_some() { UTF8_VALID } else { UTF8_INVALID }, Ordering::Relaxed);

                checked
            }
        }
    }
}

/// One holder of a `string`.
#[repr(transparent)]
#[derive(Clone, Debug)]
pub struct Text(pub(super) Reference);

/// What every `string` object holds. Compiled code writes a literal as one that no holder ever frees.
#[repr(C)]
struct Bytes {
    start: NonNull<u8>,
    length: usize,
    /// The hash the bytes have as a key, or 0 until one is asked for, as PHP's `zend_string` keeps it. Two of its bits
    /// say whether the bytes are UTF-8, once that was asked.
    hash: AtomicU64,
}

impl Body for Bytes {}

pub const STRING: Layout = Layout {
    name: "string",
    offsets: &[
        offset_of!(Object<Bytes>, header.holders),
        offset_of!(Object<Bytes>, header.table),
        offset_of!(Object<Bytes>, body.start),
        offset_of!(Object<Bytes>, body.length),
        offset_of!(Object<Bytes>, body.hash),
    ],
    size: Some(size_of::<Object<Bytes>>()),
};

/// A `string` whose bytes are in a buffer of its own, with room for `capacity`.
#[repr(C)]
struct Buffered {
    bytes: Bytes,
    capacity: usize,
}

/// A `string` whose bytes are a part of another's.
#[repr(C)]
struct View {
    bytes: Bytes,
    of: Text,
}

impl Body for Buffered {}
impl Body for View {}

impl Drop for Buffered {
    fn drop(&mut self) {
        // SAFETY: the parts are a `Vec`'s, and each view of it holds this object, so none is left.
        drop(unsafe { Vec::from_raw_parts(self.bytes.start.as_ptr(), self.bytes.length, self.capacity) });
    }
}

/// The tables of a `string` that ends in its bytes, of one with a buffer, and of a part of another. Each is one place,
/// so its address says what an object is.
static WHOLE: Table = table(free_whole);
static BUFFERED: Table = table(Object::<Buffered>::free);
static VIEW: Table = table(Object::<View>::free);

const fn table(free: unsafe extern "C" fn(NonNull<Header>)) -> Table {
    Table { free, visit: None, numbered: 0, json: None, keyed: None, value: 0, shared: free }
}

unsafe extern "C" fn free_whole(object: NonNull<Header>) {
    // SAFETY: only a text that ends in its bytes has this table, and its last holder is gone.
    unsafe {
        let length = object.cast::<Object<Bytes>>().as_ref().body.length;
        sharp_free(object.as_ptr().cast(), size_of::<Object<Bytes>>() + length);
    }
}

/// The most bytes a text has that ends in them. A longer one is seldom one of many, and may grow.
const WHOLE_MOST: usize = 1024 - size_of::<Object<Bytes>>();

/// The shortest text that takes room for more when something is added to it.
const GROWS: usize = 64;

impl Text {
    #[must_use]
    pub fn new(bytes: Vec<u8>) -> Self {
        if bytes.len() <= WHOLE_MOST {
            return Self::of(&bytes);
        }
        let mut bytes = bytes;
        if bytes.capacity() - bytes.len() > bytes.len() / 8 {
            bytes.shrink_to_fit();
        }

        Self::buffered(bytes)
    }

    fn buffered(bytes: Vec<u8>) -> Self {
        let mut bytes = ManuallyDrop::new(bytes);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(bytes.as_mut_ptr()) };
        let held = Bytes { start, length: bytes.len(), hash: AtomicU64::new(0) };

        Self(Reference::tabled(&BUFFERED, Buffered { bytes: held, capacity: bytes.capacity() }))
    }

    /// A text with a copy of the bytes.
    #[must_use]
    #[inline]
    pub fn of(bytes: &[u8]) -> Self {
        // SAFETY: `write` fills the room, which is as long as the bytes and apart from them.
        unsafe {
            Self::written(bytes.len(), |room| {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), room, bytes.len());
            })
        }
    }

    /// A text of `length` bytes, which `write` writes.
    ///
    /// # Safety
    ///
    /// `write` writes each of the `length` bytes from the place it is given.
    #[inline]
    #[expect(clippy::cast_ptr_alignment, reason = "a piece of memory starts at a multiple of 8")]
    pub(crate) unsafe fn written(length: usize, write: impl FnOnce(*mut u8)) -> Self {
        if length > WHOLE_MOST {
            let mut bytes = Vec::with_capacity(length);
            write(bytes.as_mut_ptr());
            // SAFETY: the caller's contract above.
            unsafe { bytes.set_len(length) };

            return Self::buffered(bytes);
        }
        let object = sharp_allocate(size_of::<Object<Bytes>>() + length).cast::<Object<Bytes>>();
        // SAFETY: the object has room for its header and `length` bytes after it.
        unsafe {
            let start = object.add(1).cast::<u8>();
            write(start);
            let header = Header { holders: Cell::new(1), table: Cell::new(&WHOLE) };
            let body = Bytes { start: NonNull::new_unchecked(start), length, hash: AtomicU64::new(0) };
            object.write(Object { header, body });

            Self(Reference(NonNull::new_unchecked(object).cast()))
        }
    }

    /// What `wrap` makes of the text of each byte, which each thread makes once and then shares, as PHP interns its
    /// `ZSTR_CHAR`.
    pub(crate) fn of_each_byte<T>(bytes: impl Iterator<Item = u8>, wrap: impl Fn(Self) -> T) -> Vec<T> {
        thread_local! {
            static MADE: [OnceCell<Text>; 256] = const { [const { OnceCell::new() }; 256] };
        }

        // The thread's table is found once for them all.
        MADE.with(|made| {
            bytes.map(|byte| wrap(made[usize::from(byte)].get_or_init(|| Self::of(&[byte])).clone())).collect()
        })
    }

    /// The bytes of `range`: a copy of a few, and else a part of this text's.
    ///
    /// # Panics
    ///
    /// When `range` is not inside the text.
    #[must_use]
    #[inline]
    pub fn view(&self, range: Range<usize>) -> Self {
        let part = &self[range];
        // A view takes as much memory as this many bytes do, and holds the whole text.
        if part.len() <= size_of::<Object<View>>() - size_of::<Object<Bytes>>() {
            return Self::of(part);
        }
        let bytes = Bytes { start: NonNull::from(part).cast(), length: part.len(), hash: AtomicU64::new(0) };

        Self(Reference::tabled(&VIEW, View { bytes, of: self.owner().clone() }))
    }

    /// The text whose bytes these are.
    fn owner(&self) -> &Self {
        if std::ptr::eq(self.0.header().table.get(), &raw const VIEW) {
            // SAFETY: only a view has this table.
            &unsafe { self.0.body::<View>() }.of
        } else {
            self
        }
    }

    /// The hash of the bytes as a key, worked out once for each text.
    #[inline]
    pub(crate) fn key_hash(&self) -> u64 {
        let kept = &self.bytes().hash;
        let hash = kept.load(Ordering::Relaxed) & !UTF8_CHECKED;
        if hash != 0 {
            return hash;
        }
        let hash = TEXT_HASHER.hash_one(&**self) & !UTF8_CHECKED;
        kept.fetch_or(hash, Ordering::Relaxed);

        hash
    }

    /// How many hold the text.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    fn bytes(&self) -> &Bytes {
        // SAFETY: a `Text` refers to an object whose body starts with its `Bytes`.
        unsafe { self.0.body() }
    }

    /// This text and then `more` bytes that `write` writes, in the room behind its own where nobody else reads it.
    ///
    /// # Safety
    ///
    /// `write` writes each of the bytes from the place it is given.
    unsafe fn longer(self, more: usize, write: impl FnOnce(*mut u8)) -> Self {
        let length = self.len();
        let total = length + more;
        if self.holders() != 1 || total < GROWS {
            // SAFETY: `write` writes what follows the text's own bytes.
            return unsafe {
                Self::written(total, |room| {
                    std::ptr::copy_nonoverlapping(self.as_ptr(), room, length);
                    write(room.add(length));
                })
            };
        }
        if std::ptr::eq(self.0.header().table.get(), &raw const BUFFERED) {
            // SAFETY: only a text with a buffer has this table, and nobody else holds it.
            unsafe {
                let held = &mut self.0.0.cast::<Object<Buffered>>().as_mut().body;
                let mut bytes = Vec::from_raw_parts(held.bytes.start.as_ptr(), length, held.capacity);
                bytes.reserve(more);
                write(bytes.as_mut_ptr().add(length));
                bytes.set_len(total);
                let mut bytes = ManuallyDrop::new(bytes);
                held.bytes.start = NonNull::new_unchecked(bytes.as_mut_ptr());
                held.bytes.length = total;
                held.bytes.hash = AtomicU64::new(0);
                held.capacity = bytes.capacity();
            }

            return self;
        }
        let mut bytes = Vec::with_capacity(total * 2);
        bytes.extend_from_slice(&self);
        // SAFETY: there is room for `more` bytes behind the text's own.
        unsafe {
            write(bytes.as_mut_ptr().add(length));
            bytes.set_len(total);
        }

        Self::buffered(bytes)
    }
}

impl Deref for Text {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        let bytes = self.bytes();
        // SAFETY: `start` points at `length` bytes the object, or the one it views, keeps unchanged.
        unsafe { std::slice::from_raw_parts(bytes.start.as_ptr(), bytes.length) }
    }
}

/// A part of a `string` compiled code joins: where its bytes start and how many there are, or an `int`, which
/// [`INT`] stands beside.
type Part = [u64; 2];

/// What a part has in place of a length where it is an `int`.
const INT: u64 = u64::MAX;

fn length_of([word, length]: Part) -> usize {
    if length == INT { digits_of(word.cast_signed()) } else { length as usize }
}

/// How many bytes the `int` takes in decimal.
#[inline]
fn digits_of(value: i64) -> usize {
    usize::from(value < 0) + value.unsigned_abs().checked_ilog10().map_or(1, |log| log as usize + 1)
}

/// Writes the parts one after another from `to`.
///
/// # Safety
///
/// There is room for them, which none of them is in, and each part's bytes are there to read.
#[inline]
unsafe fn write_parts(parts: &[Part], mut to: *mut u8) {
    for &part in parts {
        let length = length_of(part);
        // SAFETY: the caller's contract above.
        unsafe {
            if part[1] == INT {
                write_int(part[0].cast_signed(), length, to);
            } else {
                std::ptr::copy_nonoverlapping(part[0] as *const u8, to, length);
            }
            to = to.add(length);
        }
    }
}

/// Each number below 100, in two digits.
static PAIRS: [[u8; 2]; 100] = {
    let mut pairs = [[0; 2]; 100];
    let mut at = 0;
    while at < 100 {
        pairs[at] = [b'0' + (at / 10) as u8, b'0' + (at % 10) as u8];
        at += 1;
    }

    pairs
};

/// Writes the `int` in decimal in `length` bytes from `to`.
///
/// # Safety
///
/// `length` is what [`digits_of`] gives, and there is room for as many bytes.
#[inline]
unsafe fn write_int(value: i64, length: usize, to: *mut u8) {
    let mut left = value.unsigned_abs();
    // SAFETY: the number has as many digits as there are places before `end`.
    unsafe {
        if value < 0 {
            to.write(b'-');
        }
        let mut end = to.add(length);
        while left >= 100 {
            end = end.sub(2);
            end.cast::<[u8; 2]>().write(PAIRS[(left % 100) as usize]);
            left /= 100;
        }
        if left >= 10 {
            end.sub(2).cast::<[u8; 2]>().write(PAIRS[left as usize]);
        } else {
            end.sub(1).write(b'0' + left as u8);
        }
    }
}

/// The `string` that holds each of `count` parts at `parts` one after another.
///
/// # Safety
///
/// `parts` points at `count` parts, whose bytes stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join(parts: *const Part, count: usize) -> Text {
    // SAFETY: the caller's contract above.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    let length = parts.iter().map(|part| length_of(*part)).sum();

    // SAFETY: the parts take as many bytes as this counted.
    unsafe { Text::written(length, |room| write_parts(parts, room)) }
}

/// `text`, whose holder this takes, and then each of `count` parts at `parts`.
///
/// # Safety
///
/// As [`sharp_text_join`]'s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_append(text: Text, parts: *const Part, count: usize) -> Text {
    // SAFETY: the caller's contract above.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    let own = text.as_ptr_range();
    let within = parts.iter().any(|part| part[1] != INT && own.contains(&(part[0] as *const u8)));
    let length = parts.iter().map(|part| length_of(*part)).sum();
    // A text added to itself is read as it grows, so another holder keeps it as it is.
    let _kept = within.then(|| text.clone());

    // SAFETY: the parts take as many bytes as this counted.
    unsafe { text.longer(length, |room| write_parts(parts, room)) }
}

/// Adds `value` in decimal to `out`, digit by digit where they end up.
#[inline(always)]
pub(crate) fn push_int(out: &mut Vec<u8>, value: i64) {
    let length = digits_of(value);
    out.reserve(length);
    // SAFETY: there is room for as many bytes as the number takes, which `write_int` writes.
    unsafe {
        write_int(value, length, out.as_mut_ptr().add(out.len()));
        out.set_len(out.len() + length);
    }
}

/// `value` in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_int(value: i64) -> Text {
    let length = digits_of(value);

    // SAFETY: the number takes as many bytes as this counted.
    unsafe { Text::written(length, |room| write_int(value, length, room)) }
}

/// Whether two `string?`s are both null or hold the same bytes. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_equals(left: ManuallyDrop<Option<Text>>, right: ManuallyDrop<Option<Text>>) -> bool {
    left.as_deref() == right.as_deref()
}

/// The order of two `string`s by their bytes: -1, 0 or 1. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_compare(left: ManuallyDrop<Text>, right: ManuallyDrop<Text>) -> i64 {
    let (left, right): (&[u8], &[u8]) = (&left, &right);

    left.cmp(right) as i64
}
