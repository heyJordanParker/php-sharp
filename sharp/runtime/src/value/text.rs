//! A `string`: an object that ends in its own bytes, or that says where they are.
//!
//! A short one is one piece of memory. A long one keeps its bytes in a buffer, which a program that adds to it in a loop
//! fills up in place. A part of another one points into that one, which it holds.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the operations on one new object are safe for one reason")]
#![expect(clippy::little_endian_bytes, reason = "zeros after a word's bytes are its high ones")]

use std::borrow::Cow;
use std::cell::Cell;
use std::hash::BuildHasher;
use std::mem::ManuallyDrop;
use std::mem::MaybeUninit;
use std::mem::offset_of;
use std::ops::Deref;
use std::ops::Range;
use std::ptr::NonNull;
use std::ptr::null_mut;
use std::sync::LazyLock;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use memchr::memmem;

use super::Body;
use super::Header;
use super::List;
use super::Object;
use super::Reference;
use super::Table;
use crate::decimal::Decimal;
use crate::decimal::Number;
use crate::heap::Passing;
use crate::heap::has_room;
use crate::heap::sharp_allocate;
use crate::heap::sharp_free;
use crate::layout::Layout;
use crate::string::are_same;
use crate::string::find_byte;
use crate::string::ordered;
use crate::string::str_contains;

/// What hashes a `string` key, seeded once for the process.
static TEXT_HASHER: LazyLock<(foldhash::fast::RandomState, [u64; 3])> = LazyLock::new(|| {
    let hasher = foldhash::fast::RandomState::default();
    let seeds = [1u64, 2, 3].map(|seed| hasher.hash_one(seed) | 1);

    (hasher, seeds)
});

/// The bits of a text's word that hold the hash its bytes have as a key, or 0 until one is asked for, as PHP's
/// `zend_string` keeps it.
const HASH: u64 = (1 << 24) - 1;
/// Set where the text ends in its bytes and grew, so it has the room [`room_of`] says, and zeros in what is left of it.
const GROWN: u64 = 1 << 24;
/// Set where the bytes are elsewhere, at the place the object names after its word.
const APART: u64 = 1 << 25;
/// Set with [`UTF8_VALID`] where each character is one byte.
const ASCII: u64 = 1 << 26;
const UTF8_VALID: u64 = 1 << 27;
const UTF8_INVALID: u64 = 1 << 28;
const UTF8_ASCII: u64 = UTF8_VALID | ASCII;
const UTF8_CHECKED: u64 = UTF8_VALID | UTF8_INVALID | ASCII;
/// The first of the bits that say how many bytes the text has. No bit is above them, so one shift gives the length, and
/// every other bit is in the low half, where an instruction can name it.
const LENGTH: u32 = 29;
/// The most bytes a text has, 32 GB.
const MOST: u64 = (1 << (u64::BITS - LENGTH)) - 1;

/// The bits of a word that say how many bytes there are.
#[inline(always)]
const fn word_of(length: usize) -> u64 {
    (length as u64) << LENGTH
}

/// How many bytes the word says there are.
#[inline(always)]
const fn length_in(word: u64) -> usize {
    (word >> LENGTH) as usize
}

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
        match self.bytes().known() & UTF8_CHECKED {
            // SAFETY: the mark is set below, on these bytes, which never change.
            UTF8_VALID | UTF8_ASCII => Some(unsafe { std::str::from_utf8_unchecked(self) }),
            UTF8_INVALID => None,
            // SAFETY: as above.
            _ => (self.checked() != UTF8_INVALID).then(|| unsafe { std::str::from_utf8_unchecked(self) }),
        }
    }
}

/// One holder of a `string`.
#[repr(transparent)]
#[derive(Clone, Debug)]
pub struct Text(pub(super) Reference);

/// What every `string` object holds: one word of how many bytes it has, where they are, whether they are UTF-8 once that
/// was asked, and their hash. The bytes follow it, unless it is one of [`Apart`]. Compiled code writes a literal as one
/// that no holder ever frees.
#[repr(C)]
struct Bytes {
    word: AtomicU64,
}

impl Body for Bytes {}

impl Bytes {
    const fn new(length: usize) -> Self {
        Self { word: AtomicU64::new(word_of(length)) }
    }

    /// The word, read as compiled code reads it, so LLVM reads it once where nothing in between writes one. Another thread
    /// only ever adds what it found out, in one step, which whoever reads the word before finds out again.
    #[inline(always)]
    fn known(&self) -> u64 {
        // SAFETY: the word is there, and a processor reads and writes it whole.
        unsafe { self.word.as_ptr().read() }
    }

    /// Keeps what was found out about the bytes. What another thread finds out meanwhile may be lost, and is then found
    /// out again. A locked `or` would wait for every write before it.
    #[inline(always)]
    fn keep(&self, found: u64) {
        self.word.store(self.known() | found, Ordering::Relaxed);
    }

    #[inline(always)]
    fn length(&self) -> usize {
        length_in(self.known())
    }

    /// Says how many bytes there are now, of which nothing is known yet.
    #[inline(always)]
    fn set_length(&mut self, length: usize) {
        let word = self.word.get_mut();
        *word = *word & (APART | GROWN) | word_of(length);
    }
}

/// What a `string` whose bytes are elsewhere holds.
#[repr(C)]
struct Apart {
    bytes: Bytes,
    start: NonNull<u8>,
}

impl Apart {
    #[inline]
    fn new(start: NonNull<u8>, length: usize) -> Self {
        Self { bytes: Bytes { word: AtomicU64::new(word_of(fitting(length)) | APART) }, start }
    }

    /// Says where the bytes are now, and how many.
    #[inline]
    fn place(&mut self, start: NonNull<u8>, length: usize) {
        self.start = start;
        self.bytes.set_length(fitting(length));
    }
}

/// The length, which a text can have.
#[inline]
fn fitting(length: usize) -> usize {
    if length as u64 > MOST {
        too_long(length);
    }

    length
}

#[cold]
#[inline(never)]
fn too_long(length: usize) -> ! {
    crate::console::end(&format!("error: a string holds {MOST} bytes at most, and this one has {length}"))
}

pub const STRING: Layout = Layout {
    name: "string",
    offsets: &[
        offset_of!(Object<Bytes>, header.holders),
        offset_of!(Object<Bytes>, header.table),
        offset_of!(Object<Bytes>, body.word),
        offset_of!(Object<Apart>, body.start),
    ],
    size: Some(size_of::<Object<Apart>>()),
};

/// A `string` whose bytes are in a buffer of its own, with room for `capacity`.
#[repr(C)]
struct Buffered {
    apart: Apart,
    capacity: usize,
}

/// The characters of a text whose characters are not one byte each, to be read by index: four bytes for each, filled up
/// with zeros. Its length is how many characters there are. No other function than [`Text::letters`]' own reads one.
#[repr(C)]
struct Wide(Buffered);

/// The bytes that hold a character of a [`Wide`] text.
const WIDE_LETTER: usize = 4;

/// A `string` whose bytes are a part of another's.
#[repr(C)]
struct View {
    apart: Apart,
    of: Text,
}

/// A `string` that holds a number in place of its bytes, which are none: whoever reads them asks for its digits first.
/// Only a field of `Decimal` or `BigInteger` holds one, and the runtime's functions of numbers read one as it is. This
/// one's integer fits in a word, and how many of its digits are decimals stands where a text has its hash.
#[repr(C)]
struct Few {
    bytes: Bytes,
    value: i64,
}

/// A [`Few`] of more digits, which it keeps once they are written.
#[repr(C)]
struct Numeric {
    bytes: Bytes,
    /// The number in digits, once somebody asked, or null.
    digits: AtomicPtr<Header>,
    number: Number,
}

impl Body for Apart {}
impl Body for Buffered {}
impl Body for Wide {}
impl Body for View {}
impl Body for Few {}
impl Body for Numeric {}

impl Drop for Numeric {
    fn drop(&mut self) {
        if let Some(digits) = NonNull::new(*self.digits.get_mut()) {
            drop(Text(Reference(digits)));
        }
    }
}

impl Buffered {
    fn holding(bytes: Vec<u8>) -> Self {
        let mut bytes = ManuallyDrop::new(bytes);
        // SAFETY: a `Vec`'s pointer is never null.
        let start = unsafe { NonNull::new_unchecked(bytes.as_mut_ptr()) };

        Self { apart: Apart::new(start, bytes.len()), capacity: bytes.capacity() }
    }
}

impl Drop for Buffered {
    fn drop(&mut self) {
        // SAFETY: the parts are a `Vec`'s, and each view of it holds this object, so none is left.
        drop(unsafe { Vec::from_raw_parts(self.apart.start.as_ptr(), self.apart.bytes.length(), self.capacity) });
    }
}

/// The tables of a `string` that ends in its bytes, of one with a buffer, of a part of another and of a number. Each is
/// one place, so its address says what an object is.
static WHOLE: Table = table(free_whole);
/// As [`WHOLE`], of one that is [`GROWN`].
static GROWN_WHOLE: Table = table(free_grown);
static BUFFERED: Table = table(Object::<Buffered>::free);
static WIDE: Table = table(Object::<Wide>::free);
static VIEW: Table = table(Object::<View>::free);
static FEW: Table = table(Object::<Few>::free);
static NUMERIC: Table = table(Object::<Numeric>::free);

const fn table(free: unsafe extern "C" fn(NonNull<Header>)) -> Table {
    Table { free, visit: None, numbered: 0, json: None, keyed: None, value: 0, shared: free }
}

unsafe extern "C" fn free_whole(object: NonNull<Header>) {
    // SAFETY: only a text that ends in its bytes has this table, and its last holder is gone.
    unsafe {
        let length = object.cast::<Object<Bytes>>().as_ref().body.length();
        sharp_free(object.as_ptr().cast(), size_of::<Object<Bytes>>() + length);
    }
}

unsafe extern "C" fn free_grown(object: NonNull<Header>) {
    // SAFETY: only a text that grew has this table, and its last holder is gone.
    unsafe {
        let length = object.cast::<Object<Bytes>>().as_ref().body.length();
        sharp_free(object.as_ptr().cast(), size_of::<Object<Bytes>>() + room_of(length));
    }
}

/// How many bytes a text of so many that grew has room for, so not each letter that is added to it makes another.
#[inline(always)]
const fn room_of(length: usize) -> usize {
    if length <= GROWS / 2 { GROWS / 2 } else { GROWS }
}

/// The most bytes a text has that ends in them. A longer one is seldom one of many, and may grow.
const WHOLE_MOST: usize = 1024 - size_of::<Object<Bytes>>();

/// The most bytes that are copied and compared word by word, with no call.
const SHORT: usize = 64;

/// The bytes, eight at most, as one word with zeros after them.
#[inline(always)]
fn padded(bytes: &[u8]) -> u64 {
    match *bytes {
        [] => 0,
        [_, _, _, _, ..] => {
            let end = bytes.len() - 4;
            let half = |at: usize| u64::from(u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap_or_default()));

            half(0) | (half(end) << (end * 8))
        }
        [first, .., last] => {
            let middle = bytes.len() / 2;

            u64::from(first) | (u64::from(bytes[middle]) << (middle * 8)) | (u64::from(last) << ((bytes.len() - 1) * 8))
        }
        [only] => u64::from(only),
    }
}

/// How many bytes [`copy`] copies with no call.
const MANY: usize = 16;

/// Copies the bytes to `to`, with no call for as few as most pieces of a text have.
///
/// # Safety
///
/// There are `length` bytes at each place, and those at `to` are apart from the others.
#[inline(always)]
unsafe fn copy(from: *const u8, to: *mut u8, length: usize) {
    /// Copies the first and the last bytes as two `Part`s, which meet or overlap.
    #[inline(always)]
    unsafe fn ends<Part>(from: *const u8, to: *mut u8, length: usize) {
        let last = length - size_of::<Part>();
        // SAFETY: both lie inside the bytes, by the caller's contract.
        unsafe {
            let (one, other) = (from.cast::<Part>().read_unaligned(), from.add(last).cast::<Part>().read_unaligned());
            to.cast::<Part>().write_unaligned(one);
            to.add(last).cast::<Part>().write_unaligned(other);
        }
    }

    // SAFETY: the caller's contract above.
    unsafe {
        match length {
            0 => {}
            1 => to.write(from.read()),
            2..=3 => ends::<u16>(from, to, length),
            4..=7 => ends::<u32>(from, to, length),
            8..=MANY => ends::<u64>(from, to, length),
            _ => std::ptr::copy_nonoverlapping(from, to, length),
        }
    }
}

/// Adds the piece to the bytes, with no call where it is short and they have room.
#[inline]
pub(crate) fn add(bytes: &mut Vec<u8>, piece: &[u8]) {
    bytes.reserve(piece.len());
    let length = bytes.len();
    // SAFETY: there is room for the piece behind the bytes, which it is none of.
    unsafe {
        copy(piece.as_ptr(), bytes.as_mut_ptr().add(length), piece.len());
        bytes.set_len(length + piece.len());
    }
}

/// Writes the bytes from `to` on, with zeros up to the end of the last word. It writes whole words, since a processor
/// waits to read a word it just wrote in parts, as the hash of a text reads it.
///
/// # Safety
///
/// There is room for as many words, which start at a multiple of 8.
#[inline(always)]
unsafe fn write_words(bytes: &[u8], to: *mut u8) {
    let mut to = to.cast::<[u8; 8]>();
    let mut words = bytes.chunks_exact(8);
    // SAFETY: the caller's contract above.
    unsafe {
        for word in words.by_ref() {
            to.write(*word.as_ptr().cast());
            to = to.add(1);
        }
        if !words.remainder().is_empty() {
            to.write(padded(words.remainder()).to_le_bytes());
        }
    }
}

/// The two halves of the product, one over the other, which every bit of both numbers changes.
#[inline(always)]
const fn folded(one: u64, other: u64) -> u64 {
    let product = one as u128 * other as u128;

    product as u64 ^ (product >> 64) as u64
}

/// The shortest text that takes room for more when something is added to it.
const GROWS: usize = 64;

/// The text of each byte, which no holder ever frees, so a program that goes over a text byte by byte makes none.
#[repr(C)]
struct One {
    object: Object<Bytes>,
    word: [u8; 8],
}

struct Ones([One; 256]);

// SAFETY: compiled code and `Header::count` leave the count of a lasting object alone while threads share it.
unsafe impl Sync for Ones {}

static ONES: Ones = Ones({
    let mut ones = [const { MaybeUninit::<One>::uninit() }; 256];
    let mut byte = 0;
    while byte < ones.len() {
        let known = if byte < 128 { UTF8_ASCII } else { UTF8_INVALID };
        ones[byte].write(One {
            object: Object {
                header: Header { holders: Cell::new(1 << 62), table: Cell::new(&WHOLE) },
                body: Bytes { word: AtomicU64::new(word_of(1) | known) },
            },
            word: [byte as u8, 0, 0, 0, 0, 0, 0, 0],
        });
        byte += 1;
    }

    // SAFETY: each was written above.
    unsafe { std::mem::transmute::<[MaybeUninit<One>; 256], [One; 256]>(ones) }
});

impl Text {
    /// The text of the byte alone.
    #[must_use]
    #[inline]
    pub fn of_byte(byte: u8) -> Self {
        ManuallyDrop::new(Self::lent_byte(byte)).deref().clone()
    }

    #[inline]
    fn lent_byte(byte: u8) -> Self {
        Self(Reference(NonNull::from(&ONES.0[usize::from(byte)].object).cast()))
    }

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
        Self(Reference::tabled(&BUFFERED, Buffered::holding(bytes)))
    }

    /// The characters of the text, to be read by index: the text itself where each is one byte.
    pub(crate) fn letters(&self) -> Self {
        if self.has_one_byte_each() {
            return self.clone();
        }
        let signs = self.utf8().map_or_else(|| String::from_utf8_lossy(self), Cow::Borrowed);
        let mut wide = vec![0; signs.chars().count() * WIDE_LETTER];
        for (sign, held) in signs.chars().zip(wide.as_chunks_mut::<WIDE_LETTER>().0) {
            sign.encode_utf8(held);
        }

        let count = wide.len() / WIDE_LETTER;
        let mut wide = Buffered::holding(wide);
        wide.apart.bytes.set_length(count);

        Self(Reference::tabled(&WIDE, Wide(wide)))
    }

    #[inline(always)]
    fn is_wide(&self) -> bool {
        std::ptr::eq(self.0.header().table.get(), &raw const WIDE)
    }

    /// How many characters [`Self::letters`] gave.
    #[inline(always)]
    pub(crate) fn count_letters(&self) -> usize {
        self.len()
    }

    /// The character at an index [`Self::letters`] gave.
    #[inline(always)]
    pub(crate) fn letter(&self, index: usize) -> Self {
        let character = self.character(index);

        u8::try_from(character).map_or_else(|_| Self::of_character(character), Self::of_byte)
    }

    /// The bytes of the character at an index the letters have, which the compiled code asked for before.
    #[inline(always)]
    fn character(&self, index: usize) -> u32 {
        let start = self.as_ptr();
        // SAFETY: there are as many characters as the text says, of four bytes each where it is wide.
        unsafe {
            if self.is_wide() {
                u32::from_le_bytes(start.cast::<[u8; WIDE_LETTER]>().add(index).read())
            } else {
                start.add(index).read().into()
            }
        }
    }

    /// The text of the character whose bytes the number holds, the first one the lowest.
    #[inline(never)]
    fn of_character(held: u32) -> Self {
        // Only the character of one zero byte starts with a zero.
        match (u32::BITS - held.leading_zeros()).div_ceil(u8::BITS) {
            0 | 1 => Self::of_byte(held as u8),
            // SAFETY: the bytes after those of the character are zeros.
            length => unsafe { Self::of_word(held.into(), length as usize) },
        }
    }

    /// A text with a copy of the bytes.
    #[must_use]
    #[inline]
    pub fn of(bytes: &[u8]) -> Self {
        match bytes.len() {
            1 => Self::of_byte(bytes[0]),
            2..=16 => Self::of_two_words(bytes),
            _ => Self::of_many(bytes),
        }
    }

    /// [`Self::of`] for 2 to 16 bytes, whose text takes one or two words that are made up whole.
    #[inline(always)]
    fn of_two_words(bytes: &[u8]) -> Self {
        let length = bytes.len();
        if length <= 8 {
            // SAFETY: the word has the bytes and zeros after them.
            return unsafe { Self::of_word(padded(bytes), length) };
        }
        let [first, last] = [&bytes[..8], &bytes[length - 8..]].map(padded);
        // SAFETY: the words have the bytes and zeros after them.
        unsafe { Self::of_words(length, [first.to_le(), (last >> (8 * (16 - length))).to_le()]) }
    }

    #[inline(never)]
    fn of_many(bytes: &[u8]) -> Self {
        // SAFETY: `write` fills the room, which is as long as the bytes and apart from them.
        unsafe {
            Self::written(bytes.len(), |room| {
                if bytes.len() > SHORT {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), room, bytes.len());
                    return;
                }
                write_words(bytes, room);
            })
        }
    }

    /// The text of the first `length` bytes of the word, from its lowest on.
    ///
    /// # Safety
    ///
    /// `length` is from 1 to 8, and the bytes after them are zeros.
    #[inline]
    pub(crate) unsafe fn of_word(word: u64, length: usize) -> Self {
        // SAFETY: the object has room for its header and the word, whose memory the same list takes back for fewer bytes.
        unsafe { Self::of_words(length, [word.to_le()]) }
    }

    /// The text of the first `length` bytes of the words, which are no more than it takes.
    ///
    /// # Safety
    ///
    /// The bytes after them are zeros.
    #[inline(always)]
    #[expect(clippy::cast_ptr_alignment, reason = "a piece of memory starts at a multiple of 8")]
    unsafe fn of_words<const WORDS: usize>(length: usize, words: [u64; WORDS]) -> Self {
        let object = sharp_allocate(size_of::<Object<Bytes>>() + size_of_val(&words)).cast::<Object<Bytes>>();
        // SAFETY: the object has room for its header and the words after it.
        unsafe {
            object.add(1).cast::<[u64; WORDS]>().write(words);
            object.write(Object { header: Header::of(&WHOLE), body: Bytes::new(length) });

            Self(Reference(NonNull::new_unchecked(object).cast()))
        }
    }

    /// The text as many times after itself.
    ///
    /// # Panics
    ///
    /// Panics where that is longer than memory can be.
    #[must_use]
    pub fn repeated(&self, times: usize) -> Self {
        let length = self.len().saturating_mul(times);
        let text = match **self {
            _ if length == 0 => return Self::of(&[]),
            // A processor waits to read a word that was written in parts, so a short one is made whole.
            [byte] if length <= 16 => {
                let word = u64::from(byte) * 0x0101_0101_0101_0101;
                let last = |length: usize| word >> (8 * (8 - length));
                // SAFETY: the bytes after the text's own are zeros.
                unsafe {
                    if length <= 8 {
                        Self::of_word(last(length), length)
                    } else {
                        Self::of_words(length, [word, last(length - 8).to_le()])
                    }
                }
            }
            // SAFETY: this writes each of the bytes.
            [byte] => unsafe { Self::written(length, |to| to.write_bytes(byte, length)) },
            _ => Self::new(self.repeat(times)),
        };

        text.knowing(self.bytes().known())
    }

    /// The text with the one byte at each place of the other.
    pub(crate) fn with_each(&self, from: u8, to: u8) -> Self {
        let write = |start: *mut u8| {
            // SAFETY: the text that is made has as many bytes.
            let room = unsafe { std::slice::from_raw_parts_mut(start.cast::<MaybeUninit<u8>>(), self.len()) };
            for (place, &byte) in room.iter_mut().zip(&**self) {
                place.write(if byte == from { to } else { byte });
            }
        };

        // SAFETY: this writes each of the bytes.
        unsafe { Self::written(self.len(), write) }
    }

    /// A text of `length` bytes, which `write` writes.
    ///
    /// # Safety
    ///
    /// `write` writes each of the `length` bytes from the place it is given, and may write zeros up to the end of the
    /// last word.
    #[inline]
    pub(crate) unsafe fn written(length: usize, write: impl FnOnce(*mut u8)) -> Self {
        if length > WHOLE_MOST {
            let mut bytes = Vec::with_capacity(length);
            write(bytes.as_mut_ptr());
            // SAFETY: the caller's contract above.
            unsafe { bytes.set_len(length) };

            return Self::buffered(bytes);
        }
        // SAFETY: the caller's contract above.
        unsafe {
            let text = Self::unwritten(length);
            write(text.0.0.cast::<Object<Bytes>>().add(1).cast().as_ptr());

            text
        }
    }

    /// A text of `length` bytes, [`WHOLE_MOST`] at most, which are yet to be written, with zeros up to the end of the last
    /// word.
    ///
    /// # Safety
    ///
    /// The caller writes each of the bytes, which start behind the object, before it reads one.
    #[inline(always)]
    #[expect(clippy::cast_ptr_alignment, reason = "a piece of memory starts at a multiple of 8")]
    unsafe fn unwritten(length: usize) -> Self {
        let object = sharp_allocate(size_of::<Object<Bytes>>() + length).cast::<Object<Bytes>>();
        // SAFETY: the object has room for its header and `length` bytes after it, which come in words.
        unsafe {
            if !length.is_multiple_of(8) {
                object.add(1).cast::<u8>().add(length & !7).cast::<u64>().write(0);
            }
            let header = Header::of(&WHOLE);
            object.write(Object { header, body: Bytes::new(length) });

            Self(Reference(NonNull::new_unchecked(object).cast()))
        }
    }

    /// The bytes of `range`: a copy of a few, and else a part of this text's.
    ///
    /// # Panics
    ///
    /// When `range` is not inside the text.
    #[must_use]
    #[inline]
    pub fn view(&self, range: Range<usize>) -> Self {
        self.view_of(&self[range])
    }

    /// [`Text::view`] of some of its own bytes.
    #[inline]
    fn view_of(&self, part: &[u8]) -> Self {
        // A view takes as much memory as this many bytes do, and holds the whole text.
        if part.len() <= size_of::<Object<View>>() - size_of::<Object<Bytes>>() {
            return Self::of(part).plain_as(self.bytes().known());
        }
        let apart = Apart::new(NonNull::from(part).cast(), part.len());

        Self(Reference::tabled(&VIEW, View { apart, of: self.owner().clone() })).plain_as(self.bytes().known())
    }

    /// The text of `part`, some of this one's bytes: this one where that is all of them, a copy of a few, and else a view.
    #[must_use]
    pub(crate) fn part(&self, part: &[u8]) -> Self {
        if part.len() == self.len() {
            return self.clone();
        }
        // A view holds all of this text, so it is one of most of it alone.
        if part.len() <= SHORT || part.len() < self.len() / 4 {
            return Self::new_of(part).plain_as(self.bytes().known());
        }

        self.view_of(part)
    }

    /// Whether both are holders of one object.
    pub(crate) fn same_object(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }

    /// Says that the bytes are UTF-8 of so many characters.
    pub(super) fn keep_utf8(&self, characters: usize) {
        if self.bytes().known() & UTF8_CHECKED == 0 {
            self.bytes().keep(if self.len() == characters { UTF8_ASCII } else { UTF8_VALID });
        }
    }

    /// The text, some bytes of one whose word was `whole`: its characters are one byte each where all of that one's are.
    #[inline(always)]
    fn plain_as(self, whole: u64) -> Self {
        if whole & ASCII != 0 && self.bytes().known() & ASCII == 0 {
            self.bytes().keep(UTF8_ASCII);
        }

        self
    }

    /// A text of one-byte characters with each letter in the case: this one where they all are.
    pub(crate) fn in_case(&self, is_upper: bool) -> Self {
        let bytes: &[u8] = self;
        let changes = if is_upper { u8::is_ascii_lowercase } else { u8::is_ascii_uppercase };
        if !bytes.iter().fold(false, |found, byte| found | changes(byte)) {
            return self.clone();
        }

        // SAFETY: each byte is written.
        unsafe {
            Self::written(bytes.len(), |to| {
                for (at, byte) in bytes.iter().enumerate() {
                    to.add(at).write(if is_upper { byte.to_ascii_uppercase() } else { byte.to_ascii_lowercase() });
                }
            })
        }
    }

    /// The number, whose digits are written once [`Self::digits`] is asked for them.
    pub(crate) fn of_number(number: Number) -> Self {
        let number = match number {
            Number::Few(few) => match few.in_a_word() {
                Some((value, scale)) => return Self::of_few(value, scale),
                None => Number::Few(few),
            },
            many => many,
        };

        Self(Reference::tabled(&NUMERIC, Numeric { bytes: Bytes::new(0), digits: AtomicPtr::new(null_mut()), number }))
    }

    #[inline]
    fn of_few(value: i64, scale: u32) -> Self {
        let bytes = Bytes { word: AtomicU64::new(u64::from(scale)) };

        Self(Reference::tabled(&FEW, Few { bytes, value }))
    }

    /// The number the text holds in place of its bytes, where it fits in a word.
    #[inline]
    pub(crate) fn few(&self) -> Option<Decimal> {
        if !std::ptr::eq(self.0.header().table.get(), &raw const FEW) {
            return None;
        }
        // SAFETY: only a text that holds such a number has this table.
        let held: &Few = unsafe { self.0.body() };

        Some(Decimal::of_a_word(held.value, (held.bytes.known() & HASH) as u32))
    }

    fn numeric(&self) -> Option<&Numeric> {
        // SAFETY: only a text that holds a number has this table.
        std::ptr::eq(self.0.header().table.get(), &raw const NUMERIC).then(|| unsafe { self.0.body() })
    }

    /// The number the text holds in place of its bytes, where it is more than [`Self::few`] gives.
    #[inline]
    pub(crate) fn number(&self) -> Option<&Number> {
        self.numeric().map(|held| &held.number)
    }

    pub(crate) fn holds_number(&self) -> bool {
        self.few().is_some() || self.number().is_some()
    }

    /// The text with its bytes: itself, but for one that holds a number.
    pub(crate) fn digits(&self) -> Self {
        if let Some(few) = self.few() {
            return few.text();
        }
        let Some(held) = self.numeric() else {
            return self.clone();
        };
        let mut digits = held.digits.load(Ordering::Acquire);
        if digits.is_null() {
            let written = ManuallyDrop::new(held.number.text());
            let new = written.0.0.as_ptr();
            match held.digits.compare_exchange(null_mut(), new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => digits = new,
                // Another thread wrote them meanwhile.
                Err(other) => {
                    digits = other;
                    drop(ManuallyDrop::into_inner(written));
                }
            }
        }
        // SAFETY: the number holds its digits for as long as it lives.
        let digits = ManuallyDrop::new(Self(Reference(unsafe { NonNull::new_unchecked(digits) })));

        Self::clone(&digits)
    }

    /// `whole` in decimal, and where `scale` is not 0 a point and `rest` in as many digits.
    pub(crate) fn of_decimal(is_negative: bool, whole: u64, rest: u64, scale: usize) -> Self {
        let digits = whole.checked_ilog10().map_or(1, |log| log as usize + 1);
        let start = usize::from(is_negative);
        let length = start + digits + if scale > 0 { scale + 1 } else { 0 };

        // SAFETY: the parts written are as long as this counted.
        unsafe {
            Self::written(length, |to| {
                if is_negative {
                    to.write(b'-');
                }
                write_digits(whole, to.add(start + digits));
                if scale > 0 {
                    let point = to.add(start + digits);
                    point.write_bytes(b'0', scale + 1);
                    if rest > 0 {
                        write_digits(rest, to.add(length));
                    }
                    point.write(b'.');
                }
            })
        }
    }

    /// The text with the byte `missing` times before it, or after it.
    pub(crate) fn padded(&self, byte: u8, missing: usize, is_before: bool) -> Self {
        let (padding, text) = if is_before { (0, missing) } else { (self.len(), 0) };

        // SAFETY: the padding and the text are as long as the whole.
        unsafe {
            Self::written(self.len() + missing, |to| {
                to.add(padding).write_bytes(byte, missing);
                std::ptr::copy_nonoverlapping(self.as_ptr(), to.add(text), self.len());
            })
        }
    }

    /// A text with a copy of the bytes, however many there are.
    fn new_of(bytes: &[u8]) -> Self {
        if bytes.len() > WHOLE_MOST { Self::buffered(bytes.to_vec()) } else { Self::of(bytes) }
    }

    /// The parts of the text between each `byte`.
    #[must_use]
    pub fn cut(&self, byte: u8) -> Vec<Self> {
        let bytes: &[u8] = self;
        // Each part is asked for its characters, and the whole says once what each is.
        self.has_one_byte_each();
        let known = self.bytes().known();
        if bytes.len() <= u64::BITS as usize {
            let mut places = places_of(bytes, byte);
            let mut parts = Vec::with_capacity(places.count_ones() as usize + 1);
            let mut start = 0;
            while places != 0 {
                let end = places.trailing_zeros() as usize;
                parts.push(Self::of(&bytes[start..end]).plain_as(known));
                start = end + 1;
                places &= places - 1;
            }
            parts.push(Self::of(&bytes[start..]).plain_as(known));

            return parts;
        }
        // They are counted first, because most texts have few parts, which then take no more room than they need.
        #[expect(clippy::naive_bytecount, reason = "a text is short, and the compiler counts many bytes at a time")]
        let count = bytes.iter().filter(|&&held| held == byte).count();
        let mut parts = Vec::with_capacity(count + 1);
        let mut start = 0;
        loop {
            let end = find_byte(bytes, start, byte);
            parts.push(Self::new_of(&bytes[start..end]).plain_as(known));
            if end == bytes.len() {
                return parts;
            }
            start = end + 1;
        }
    }

    /// The texts one after another, with `separator` between each two.
    pub(crate) fn joined(separator: &[u8], pieces: &[Self]) -> Self {
        let Some((first, rest)) = pieces.split_first() else {
            return Self::of(b"");
        };
        let length = pieces.iter().map(|piece| piece.len()).sum::<usize>() + separator.len() * rest.len();

        // SAFETY: the bytes written are those this counted.
        unsafe {
            Self::written(length, |mut to| {
                let mut put = |bytes: &[u8]| {
                    copy(bytes.as_ptr(), to, bytes.len());
                    to = to.add(bytes.len());
                };
                put(first);
                for piece in rest {
                    match separator {
                        &[byte] => put(&[byte]),
                        separator => put(separator),
                    }
                    put(piece);
                }
            })
        }
        .knowing(pieces.iter().fold(known_of_bytes(separator), |known, piece| known & piece.bytes().known()))
    }

    /// The text once it holds what is known of its bytes, of which the bits of [`UTF8_ASCII`] of `known` alone say
    /// something.
    #[inline(always)]
    fn knowing(self, known: u64) -> Self {
        self.bytes().keep(known & UTF8_ASCII);

        self
    }

    /// The text, which is made of whole ones of these, once it holds what is known of all of them.
    pub(crate) fn knowing_all(self, parts: &[&Self]) -> Self {
        let known = parts.iter().fold(UTF8_ASCII, |known, part| known & part.bytes().known());

        self.knowing(known)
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

    /// Whether each character is one byte, which is worked out once for each text.
    #[inline]
    pub(crate) fn has_one_byte_each(&self) -> bool {
        match self.bytes().known() & UTF8_CHECKED {
            0 => self.checked() & ASCII != 0,
            known => known & ASCII != 0,
        }
    }

    /// Says whether the bytes are UTF-8 and whether each character is one, and keeps it.
    #[inline(never)]
    fn checked(&self) -> u64 {
        let found = if self.is_short_ascii() {
            UTF8_ASCII
        } else {
            match std::str::from_utf8(self) {
                Ok(text) if text.is_ascii() => UTF8_ASCII,
                Ok(_) => UTF8_VALID,
                Err(_) => UTF8_INVALID,
            }
        };
        self.bytes().keep(found);

        found
    }

    /// The bytes of a text of 8 at most that ends in them, the first in the lowest byte, after which there are zeros.
    #[inline(always)]
    pub(crate) fn only_word(&self) -> Option<u64> {
        if self.len() > 8 || !self.is_whole() {
            return None;
        }

        // SAFETY: a text that ends in its bytes has zeros up to the end of the last word.
        Some(u64::from_le_bytes(unsafe { self.as_ptr().cast::<[u8; 8]>().read() }))
    }

    /// Whether the text is one of few bytes, all of them ASCII, as its words say.
    #[inline]
    fn is_short_ascii(&self) -> bool {
        if self.len() > SHORT || !self.is_whole() {
            return false;
        }
        let words = self.as_ptr().cast::<[u8; 8]>();
        // SAFETY: a text that ends in its bytes has zeros up to the end of the last word.
        let all =
            (0..self.len().div_ceil(8)).fold(0, |all, at| all | u64::from_le_bytes(unsafe { words.add(at).read() }));

        all & 0x8080_8080_8080_8080 == 0
    }

    /// The hash of the bytes as a key, worked out once for each text.
    #[inline]
    pub(crate) fn key_hash(&self) -> u64 {
        let known = self.bytes().known() & HASH;
        if known != 0 {
            return known;
        }

        self.hash_now()
    }

    #[inline(never)]
    fn hash_now(&self) -> u64 {
        let hash = self.hashed() >> HASH.leading_zeros();
        self.bytes().keep(hash);

        hash
    }

    #[inline]
    fn hashed(&self) -> u64 {
        let bytes: &[u8] = self;
        let (hasher, [first, second, third]) = &*TEXT_HASHER;
        if bytes.len() > 16 {
            return hasher.hash_one(bytes);
        }
        let [low, high] = if self.is_whole() {
            // SAFETY: a text that ends in its bytes has zeros up to the end of the last word.
            let word = |at: usize| unsafe { bytes.as_ptr().add(at).cast::<[u8; 8]>().read() };
            [
                if bytes.is_empty() { 0 } else { u64::from_le_bytes(word(0)) },
                if bytes.len() > 8 { u64::from_le_bytes(word(8)) } else { 0 },
            ]
        } else {
            let (low, high) = bytes.split_at(bytes.len().min(8));
            [padded(low), padded(high)]
        };

        folded(folded(low ^ first, high ^ second) ^ bytes.len() as u64, *third)
    }

    /// The first eight bytes as one number, which orders two texts as their first bytes do. A shorter text has zeros after
    /// its bytes.
    pub(crate) fn first_bytes(&self) -> u64 {
        let bytes: &[u8] = self;

        padded(&bytes[..bytes.len().min(8)]).swap_bytes()
    }

    /// Whether the object ends in its bytes.
    #[inline(always)]
    fn is_whole(&self) -> bool {
        self.bytes().known() & APART == 0
    }

    /// Whether both hold the same bytes.
    #[inline]
    pub(crate) fn same(&self, other: &Self) -> bool {
        let words = [self.bytes().known(), other.bytes().known()];
        if (words[0] ^ words[1]) >> LENGTH != 0 {
            return false;
        }
        let length = length_in(words[0]);
        if (words[0] | words[1]) & APART != 0 {
            return sharp_text_same_apart(self.0.0, other.0.0);
        }
        if length == 0 {
            return true;
        }
        let (one, other) = (self.held(word_of(length)), other.held(word_of(length)));
        // SAFETY: each ends in its bytes, the last word of which is filled up with zeros.
        let starts = unsafe { *one.as_ptr().cast::<[u8; 8]>() == *other.as_ptr().cast::<[u8; 8]>() };

        starts && (length <= 8 || same_for(one, other))
    }

    /// [`Self::same`] where that takes no call: for two that are one text, and for those that differ in their length or
    /// their first word, or have two at most.
    #[inline(always)]
    pub(crate) fn same_at_once(&self, other: &Self) -> Option<bool> {
        if self.0.0 == other.0.0 {
            return Some(true);
        }
        let words = [self.bytes().known(), other.bytes().known()];
        if (words[0] ^ words[1]) >> LENGTH != 0 {
            return Some(false);
        }
        if (words[0] | words[1]) & APART != 0 {
            return None;
        }
        let length = length_in(words[0]);
        if length == 0 {
            return Some(true);
        }
        let starts =
            [self.held(word_of(length)), other.held(word_of(length))].map(|bytes| bytes.as_ptr().cast::<[u8; 8]>());
        // SAFETY: each ends in its bytes, the last word of which is filled up with zeros.
        let is_same = |word: usize| unsafe { *starts[0].add(word) == *starts[1].add(word) };
        if !is_same(0) {
            return Some(false);
        }
        match length {
            0..=8 => Some(true),
            9..=16 => Some(is_same(1)),
            _ => None,
        }
    }

    /// How many hold the text.
    #[must_use]
    pub fn holders(&self) -> i64 {
        self.0.holders()
    }

    /// The bytes of the text, whose word is `word`: each read of the word is one LLVM keeps.
    #[inline(always)]
    fn held(&self, word: u64) -> &[u8] {
        let start = if word & APART == 0 {
            // SAFETY: the bytes follow the object.
            unsafe { self.0.0.cast::<Object<Bytes>>().add(1).cast::<u8>() }
        } else {
            // SAFETY: the word says that the object names where its bytes are.
            unsafe { self.0.body::<Apart>() }.start
        };

        // SAFETY: as many bytes are there, which the object, or the one it views, keeps unchanged.
        unsafe { std::slice::from_raw_parts(start.as_ptr(), length_in(word)) }
    }

    fn bytes(&self) -> &Bytes {
        // SAFETY: a `Text` refers to an object whose body starts with its `Bytes`.
        unsafe { self.0.body() }
    }

    /// Whether the text ends in its bytes, is in one place alone, and its memory has room for `total` bytes of text.
    #[inline(always)]
    fn has_room(&self, total: usize) -> bool {
        const BEFORE: usize = size_of::<Object<Bytes>>();

        self.holders() == 1
            && std::ptr::eq(self.0.header().table.get(), &raw const WHOLE)
            && has_room(BEFORE + self.len(), BEFORE + total)
    }

    /// The text with `more` bytes that `write` writes, in an object with room for more than those.
    ///
    /// # Safety
    ///
    /// `write` writes each of the bytes from the place it is given, and the text has [`GROWS`] bytes at most with them.
    #[expect(clippy::cast_ptr_alignment, reason = "a piece of memory starts at a multiple of 8")]
    unsafe fn grown(&self, more: usize, write: impl FnOnce(*mut u8)) -> Self {
        let (length, total) = (self.len(), self.len() + more);
        let object = sharp_allocate(size_of::<Object<Bytes>>() + room_of(total)).cast::<Object<Bytes>>();
        // SAFETY: the object has room for its header and as many bytes after it, by the caller's contract.
        unsafe {
            let start = object.add(1).cast::<u8>();
            start.write_bytes(0, room_of(total));
            std::ptr::copy_nonoverlapping(self.as_ptr(), start, length);
            write(start.add(length));
            let header = Header::of(&GROWN_WHOLE);
            object.write(Object { header, body: Bytes { word: AtomicU64::new(word_of(total) | GROWN) } });

            Self(Reference(NonNull::new_unchecked(object).cast()))
        }
    }

    /// What a text with a buffer holds, where it has room for `more` bytes, and how many bytes it has with them.
    ///
    /// # Safety
    ///
    /// Nobody reads the text while it is written.
    #[inline(always)]
    unsafe fn buffer_with_room<'held>(&self, more: usize) -> Option<(&'held mut Buffered, usize)> {
        if self.holders() != 1 || !std::ptr::eq(self.0.header().table.get(), &raw const BUFFERED) {
            return None;
        }
        // SAFETY: only a text with a buffer has this table, and nobody else holds it.
        let held = unsafe { &mut self.0.0.cast::<Object<Buffered>>().as_mut().body };
        let total = self.len() + more;

        (held.capacity >= total).then_some((held, total))
    }

    /// The text with as many bytes as `total` says, of which `write` writes those behind its own.
    ///
    /// # Safety
    ///
    /// [`Self::has_room`] said so, and `write` writes each of the bytes from the place it is given.
    #[inline]
    unsafe fn lengthened(self, total: usize, write: impl FnOnce(*mut u8)) -> Self {
        // SAFETY: the caller's contract above.
        unsafe {
            let length = self.len();
            let start = self.0.0.cast::<Object<Bytes>>().add(1).cast::<u8>().as_ptr();
            // What is left of the last word is zeros.
            if total.next_multiple_of(8) > length.next_multiple_of(8) && !total.is_multiple_of(8) {
                start.add(total & !7).cast::<u64>().write_unaligned(0);
            }
            write(start.add(length));
            self.0.0.cast::<Object<Bytes>>().as_mut().body.set_length(total);
        }

        self
    }

    /// This text and then `more` bytes that `write` writes, in the room behind its own where nobody else reads it, of
    /// which `known` says what is known.
    ///
    /// # Safety
    ///
    /// `write` writes each of the bytes from the place it is given.
    unsafe fn longer(self, more: usize, known: u64, write: impl FnOnce(*mut u8)) -> Self {
        let known = known & self.bytes().known();
        // SAFETY: the caller's contract above.
        unsafe { self.with_more(more, write) }.knowing(known)
    }

    /// [`Self::longer`], which says nothing of the bytes.
    ///
    /// # Safety
    ///
    /// As there.
    unsafe fn with_more(self, more: usize, write: impl FnOnce(*mut u8)) -> Self {
        let length = self.len();
        let total = length + more;
        if self.has_room(total) {
            // SAFETY: nobody else holds the text, and its memory has room.
            return unsafe { self.lengthened(total, write) };
        }
        let is_alone = self.holders() == 1;
        if is_alone && self.bytes().known() & GROWN != 0 && total <= room_of(length) {
            // SAFETY: nobody else holds the text, and there is room for the bytes behind its own.
            unsafe {
                let object = self.0.0.cast::<Object<Bytes>>();
                write(object.add(1).cast::<u8>().as_ptr().add(length));
                (*object.as_ptr()).body.set_length(total);
            }

            return self;
        }
        if is_alone && total < GROWS {
            // SAFETY: `write` writes what follows the text's own bytes.
            return unsafe { self.grown(more, write) };
        }
        if !is_alone {
            // SAFETY: `write` writes what follows the text's own bytes.
            return unsafe {
                Self::written(total, |room| {
                    copy(self.as_ptr(), room, length);
                    write(room.add(length));
                })
            };
        }
        if std::ptr::eq(self.0.header().table.get(), &raw const BUFFERED) {
            // SAFETY: only a text with a buffer has this table, and nobody else holds it.
            unsafe {
                let held = &mut self.0.0.cast::<Object<Buffered>>().as_mut().body;
                let mut bytes = Vec::from_raw_parts(held.apart.start.as_ptr(), length, held.capacity);
                bytes.reserve(more);
                write(bytes.as_mut_ptr().add(length));
                bytes.set_len(total);
                let mut bytes = ManuallyDrop::new(bytes);
                held.apart.place(NonNull::new_unchecked(bytes.as_mut_ptr()), total);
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
        self.held(self.bytes().known())
    }
}

/// [`Text::same`], for two texts of one length that don't both end in their bytes.
#[inline(never)]
#[unsafe(no_mangle)]
extern "C" fn sharp_text_same_apart(one: NonNull<Header>, other: NonNull<Header>) -> bool {
    let [one, other] = [one, other].map(|object| ManuallyDrop::new(Text(Reference(object))));

    are_same(&one, &other)
}

/// [`Text::same`], for the bytes of two texts of one length that end in them.
#[inline(never)]
fn same_for(one: &[u8], other: &[u8]) -> bool {
    if one.len() > SHORT {
        return are_same(one, other);
    }
    let (first, second) = (one.as_ptr().cast::<[u8; 8]>(), other.as_ptr().cast::<[u8; 8]>());

    // SAFETY: each has as many words, the last filled up with zeros.
    (0..one.len().div_ceil(8)).all(|at| unsafe { *first.add(at) == *second.add(at) })
}

/// A part of a `string` compiled code joins: where its bytes start and how many there are, or an `int`, which
/// [`INT`] stands beside. The bits of [`UTF8_ASCII`] beside the length say what is known of the bytes, as in a text's word.
type Part = [u64; 2];

/// What a part has in place of a length where it is an `int`.
const INT: u64 = u64::MAX;

/// The most digits that an `int` is written with zeros up to as a part, whose width [`INT`] is less by.
const PADDED: u64 = 18;

#[inline(always)]
fn length_of([word, length]: Part) -> usize {
    if length < INT - PADDED { length_in(length) } else { number_length(word.cast_signed(), INT - length) }
}

/// How many bytes the `int` takes in decimal with zeros before it, up to `width` digits.
#[inline(always)]
fn number_length(value: i64, width: u64) -> usize {
    // A number below zero has its sign after the zeros.
    if value < 0 { digits_of(value) + width.saturating_sub(1) as usize } else { digits_of(value).max(width as usize) }
}

/// What is known of a few bytes, which are looked at.
#[inline]
fn known_of_bytes(bytes: &[u8]) -> u64 {
    if bytes.is_ascii() { UTF8_ASCII } else { 0 }
}

/// How many bytes the parts take, and what is known of the bytes of every part, and so of the text they make.
#[inline(always)]
fn whole_of(parts: &[Part]) -> (usize, u64) {
    let (mut length, mut known) = (0, UTF8_ASCII);
    for part in parts {
        length += length_of(*part);
        known &= part[1];
    }

    (length, known)
}

/// What to add to a number whose highest bit is the place's, so that how many digits it has stands above its 32 bits. The
/// numbers of one highest bit have as many digits as its lowest one, or one more from a power of ten on.
static DIGITS: [u64; 32] = {
    let mut digits = [0; 32];
    let mut bit = 0;
    while bit < 32 {
        let least = 1u64 << bit;
        let count = least.ilog10() as u64 + 1;
        let power = 10u64.pow(count as u32);
        digits[bit] = if power < least * 2 { ((count + 1) << 32) - power } else { count << 32 };
        bit += 1;
    }

    digits
};

/// How many bytes the `int` takes in decimal.
#[inline(always)]
fn digits_of(value: i64) -> usize {
    let number = value.unsigned_abs();
    let digits = if let Ok(few) = u32::try_from(number) {
        ((number + DIGITS[(few | 1).ilog2() as usize]) >> 32) as usize
    } else {
        number.ilog10() as usize + 1
    };

    usize::from(value < 0) + digits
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
            write_part(part, length, to);
            to = to.add(length);
        }
    }
}

/// Writes the part in `length` bytes from `to`.
///
/// # Safety
///
/// `length` is what [`length_of`] gives, and there is room for as many bytes, which none of the part's is one of.
#[inline(always)]
unsafe fn write_part([word, kind]: Part, length: usize, to: *mut u8) {
    // SAFETY: the caller's contract above.
    unsafe {
        if kind == INT {
            write_int(word.cast_signed(), length, to);
        } else if kind >= INT - PADDED {
            write_padded(word.cast_signed(), length, to);
        } else {
            copy(word as *const u8, to, length);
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
    // SAFETY: the number has as many digits as there are places before its end.
    unsafe {
        if value < 0 {
            to.write(b'-');
        }
        write_digits(value.unsigned_abs(), to.add(length));
    }
}

/// Writes the `int` in decimal at the end of `length` bytes from `to`, and zeros before it.
///
/// # Safety
///
/// `length` is what [`number_length`] gives, and there is room for as many bytes.
#[inline]
unsafe fn write_padded(value: i64, length: usize, to: *mut u8) {
    // SAFETY: the number has no more digits than there are places before its end.
    unsafe {
        if length == 2 && value >= 0 {
            to.cast::<[u8; 2]>().write(PAIRS[value as usize]);
            return;
        }
        for at in 0..length {
            to.add(at).write(b'0');
        }
        write_digits(value.unsigned_abs(), to.add(length));
        if value < 0 {
            to.add(length - digits_of(value)).write(b'-');
        }
    }
}

/// Writes the number in decimal, so that it ends before `end`.
///
/// # Safety
///
/// There is room before `end` for its digits.
#[inline]
unsafe fn write_digits(value: u64, end: *mut u8) {
    let (mut left, mut end) = (value, end);
    // SAFETY: the caller's contract above.
    unsafe {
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

/// How many bytes a part of the two words takes. A program writes a function of its own for each kind of text that it
/// joins, of this and the next two.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_length_of_part(word: u64, kind: u64) -> usize {
    length_of([word, kind])
}

/// A `string` of `length` bytes, 1000 at most, which the caller writes. `known` says what is known of them.
///
/// # Safety
///
/// The caller writes each of the bytes, which start behind the object, before it reads one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_unwritten(length: usize, known: u64) -> Text {
    // SAFETY: the caller's contract above.
    unsafe { Text::unwritten(length) }.knowing(known)
}

/// Writes the part of the two words in `length` bytes from `to`.
///
/// # Safety
///
/// `length` is what [`sharp_text_length_of_part`] gives, and there is room for as many bytes, which none of the part's is one of.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_write_part(word: u64, kind: u64, length: usize, to: *mut u8) {
    // SAFETY: the caller's contract above.
    unsafe { write_part([word, kind], length, to) };
}

/// The bytes of the part, 16 at most, from the lowest of the number on, with zeros after them. A text whose words are put
/// together so is read again at once, where a processor waits for one it wrote in parts.
///
/// # Safety
///
/// `length` is what [`sharp_text_length_of_part`] gives, and the part's bytes are there to read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_bytes_of_part(word: u64, kind: u64, length: usize) -> u128 {
    let value = word.cast_signed();
    if kind < INT - PADDED {
        // SAFETY: the caller's contract above.
        let bytes = unsafe { std::slice::from_raw_parts(word as *const u8, length) };
        if length <= 8 {
            return u128::from(padded(bytes));
        }
        let [first, last] = [&bytes[..8], &bytes[length - 8..]].map(padded);

        return u128::from(first) | (u128::from(last >> (8 * (16 - length))) << 64);
    }
    let number = value.unsigned_abs();
    let signed = usize::from(value < 0);
    if kind != INT && signed == 1 {
        let mut room = [0; 16];
        // SAFETY: there is room for 16 bytes, and the number takes `length` of them.
        unsafe { write_padded(value, length, room.as_mut_ptr()) };

        return u128::from_le_bytes(room);
    }
    let count = length - signed;
    let digits = if number < EIGHT_DIGITS && count <= 8 {
        u128::from(eight_digits(number) >> (64 - 8 * count as u32))
    } else {
        let [high, low] = [number / EIGHT_DIGITS, number % EIGHT_DIGITS].map(|half| u128::from(eight_digits(half)));

        (high | (low << 64)) >> (128 - 8 * count as u32)
    };

    if signed == 1 { (digits << 8) | u128::from(b'-') } else { digits }
}

/// The first number of nine digits.
const EIGHT_DIGITS: u64 = 100_000_000;

/// The eight digits of a number below [`EIGHT_DIGITS`], with zeros before it, the first in the lowest byte.
///
/// Each step splits every part of the number into two of half as many digits, which stand beside each other, as Paul
/// Khuong's `itoa` does.
#[inline(always)]
const fn eight_digits(number: u64) -> u64 {
    let fours = (number / 10_000) | ((number % 10_000) << 32);
    let hundreds = ((fours * 10_486) >> 20) & 0x0000_007f_0000_007f;
    let twos = hundreds | ((fours - 100 * hundreds) << 16);
    let tens = ((twos * 103) >> 10) & 0x000f_000f_000f_000f;
    let ones = tens | ((twos - 10 * tens) << 8);

    ones | 0x3030_3030_3030_3030
}

/// The `string` of `length` bytes, from 1 to 16, which `low` and `high` hold from the lowest on. `known` says what is
/// known of them.
///
/// # Safety
///
/// The bytes after the `length` ones are zeros.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_of_two_words(low: u64, high: u64, length: usize, known: u64) -> Text {
    // SAFETY: the caller's contract above.
    let text = unsafe {
        if length <= 8 { Text::of_word(low, length) } else { Text::of_words(length, [low.to_le(), high.to_le()]) }
    };

    text.knowing(known)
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
    let (length, known) = whole_of(parts);

    // SAFETY: the parts take as many bytes as this counted.
    unsafe { Text::written(length, |room| write_parts(parts, room)) }.knowing(known)
}

/// `text`, whose holder this takes, and then each of `count` parts at `parts`, which are no parts of it. It is taken to
/// grow no more after this, so only one that has a buffer already grows where it is.
///
/// # Safety
///
/// As [`sharp_text_join`]'s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_join_onto(text: Text, parts: *const Part, count: usize) -> Text {
    if std::ptr::eq(text.0.header().table.get(), &raw const BUFFERED) {
        // SAFETY: the caller's contract above.
        return unsafe { sharp_text_append(text, parts, count) };
    }
    // SAFETY: the caller's contract above.
    let parts = unsafe { std::slice::from_raw_parts(parts, count) };
    let length = text.len();
    let (more, known) = whole_of(parts);

    // SAFETY: the text and the parts take as many bytes as this counted.
    unsafe {
        Text::written(length + more, |room| {
            std::ptr::copy_nonoverlapping(text.as_ptr(), room, length);
            write_parts(parts, room.add(length));
        })
    }
    .knowing(known & text.bytes().known())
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
    let (length, known) = whole_of(parts);
    // SAFETY: nobody else holds the text, and the parts that are bytes of it stand before its room.
    if let Some((held, total)) = unsafe { text.buffer_with_room(length) } {
        let known = known & held.apart.bytes.known();
        let start = held.apart.start;
        // SAFETY: there is room for the parts behind the text's own bytes.
        unsafe { write_parts(parts, start.as_ptr().add(total - length)) };
        held.apart.place(start, total);
        held.apart.bytes.keep(known & UTF8_ASCII);

        return text;
    }
    let own = text.as_ptr_range();
    let within = parts.iter().any(|part| part[1] < INT - PADDED && own.contains(&(part[0] as *const u8)));
    // A text added to itself is read as it grows, so another holder keeps it as it is.
    let _kept = within.then(|| text.clone());

    // SAFETY: the parts take as many bytes as this counted.
    unsafe { text.longer(length, known, |room| write_parts(parts, room)) }
}

/// Where as many bytes more go behind those of the text, or null where it has no room for them, or others hold it too.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_room(text: ManuallyDrop<Text>, more: usize) -> *mut u8 {
    let known = text.bytes().known();
    let before = length_in(known);
    let total = before + more;
    if text.holders() != 1 {
        return null_mut();
    }
    // SAFETY: only a text with a buffer has the table, and nobody else holds it. The room starts behind the text's own
    // bytes.
    unsafe {
        if known & APART != 0 {
            if !std::ptr::eq(text.0.header().table.get(), &raw const BUFFERED) {
                return null_mut();
            }
            let held = &text.0.0.cast::<Object<Buffered>>().as_ref().body;

            return if held.capacity >= total { held.apart.start.as_ptr().add(before) } else { null_mut() };
        }
        let room = if known & GROWN == 0 { before.next_multiple_of(8) } else { room_of(before) };

        if total <= room {
            text.0.0.cast::<Object<Bytes>>().add(1).cast::<u8>().as_ptr().add(before)
        } else {
            null_mut()
        }
    }
}

/// Has the text hold as many bytes more, of which `known` says what is known.
///
/// # Safety
///
/// [`sharp_text_room`] gave the place that they were written to.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_filled(text: ManuallyDrop<Text>, more: usize, known: u64) {
    let before = text.bytes().known();
    let word = word_of(length_in(before) + more) | before & known & UTF8_ASCII | before & (APART | GROWN);
    let bytes = Bytes { word: AtomicU64::new(word) };
    // SAFETY: nobody else holds the text, and the bit says which of the two it is.
    unsafe {
        let object = text.0.0;
        if before & APART != 0 {
            object.cast::<Object<Buffered>>().as_mut().body.apart.bytes = bytes;
        } else {
            object.cast::<Object<Bytes>>().as_mut().body = bytes;
        }
    }
}

/// `text`, whose holder this takes, and then the byte, which is a character of its own.
///
/// This is short, so it stands in the program's loops. A text of no more than half the room it has goes on from there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_append_byte(text: Text, byte: u8) -> Text {
    let known = text.bytes().known();
    let before = length_in(known);
    // Every other bit is one that a longer text has too, but for those of its hash.
    let longer = (known + word_of(1)) & !HASH;
    let object = text.0.0.cast::<Object<Bytes>>();
    if text.holders() == 1 && byte.is_ascii() {
        if known & APART == 0 {
            // One that did not grow has room up to the end of its last word.
            let room = if known & GROWN == 0 { size_of::<u64>() } else { GROWS / 2 };
            // A text of a multiple of its room has just filled it, or is empty.
            if before & (room - 1) != 0 {
                // SAFETY: nobody else holds the text, which has room for the byte behind its own.
                unsafe {
                    object.add(1).cast::<u8>().as_ptr().add(before).write(byte);
                    (*object.as_ptr()).body = Bytes { word: AtomicU64::new(longer) };
                }

                return text;
            }
        } else if std::ptr::eq(text.0.header().table.get(), &raw const BUFFERED) {
            // SAFETY: only a text with a buffer has the table, and nobody else holds it.
            let held = unsafe { &mut text.0.0.cast::<Object<Buffered>>().as_mut().body };
            if held.capacity > before {
                // SAFETY: the buffer has room for the byte behind the text's own.
                unsafe { held.apart.start.as_ptr().add(before).write(byte) };
                held.apart.bytes = Bytes { word: AtomicU64::new(longer) };

                return text;
            }
        }
    }

    append_byte(text, byte)
}

#[inline(never)]
extern "C" fn append_byte(text: Text, byte: u8) -> Text {
    let known = if byte.is_ascii() { UTF8_ASCII } else { 0 };

    // SAFETY: the byte is there until the call returns.
    unsafe { sharp_text_append_one(text, &raw const byte, word_of(1) | known) }
}

/// `text`, whose holder this takes, and then the bytes at `start`, whose length and what is known of them `word` holds as
/// a [`Part`] does.
///
/// # Safety
///
/// The bytes stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_append_one(text: Text, start: *const u8, word: u64) -> Text {
    let known = text.bytes().known();
    let before = length_in(known);
    let length = length_in(word);
    let total = before + length;
    let kept = known & word & UTF8_ASCII;
    if text.holders() != 1 || length > MANY {
        // SAFETY: the caller's contract above.
        return unsafe { append_with_room(text, start, word) };
    }
    // SAFETY: nobody else holds the text that changes. One that ends in its bytes has zeros up to the end of the last
    // word, and only a text with a buffer has the table.
    unsafe {
        // This calls nothing, so it saves no register.
        if known & APART != 0 {
            if std::ptr::eq(text.0.header().table.get(), &raw const BUFFERED) {
                let held = &mut text.0.0.cast::<Object<Buffered>>().as_mut().body;
                if held.capacity >= total {
                    copy(start, held.apart.start.as_ptr().add(before), length);
                    held.apart.bytes = Bytes { word: AtomicU64::new(word_of(total) | APART | kept) };

                    return text;
                }
            }
        } else {
            let room = if known & GROWN == 0 { before.next_multiple_of(8) } else { room_of(before) };
            if total <= room {
                let object = text.0.0.cast::<Object<Bytes>>();
                copy(start, object.add(1).cast::<u8>().as_ptr().add(before), length);
                (*object.as_ptr()).body = Bytes { word: AtomicU64::new(word_of(total) | kept | known & GROWN) };

                return text;
            }
        }
        append_with_room(text, start, word)
    }
}

/// [`sharp_text_append_one`], for a text that has no room for the bytes.
///
/// # Safety
///
/// As there.
#[inline(never)]
unsafe extern "C" fn append_with_room(text: Text, start: *const u8, word: u64) -> Text {
    let length = length_in(word);
    // SAFETY: nobody else holds the text, and the parts that are bytes of it stand before its room.
    if let Some((held, total)) = unsafe { text.buffer_with_room(length) } {
        let known = held.apart.bytes.known() & word;
        // SAFETY: there is room for the bytes behind the text's own.
        unsafe { copy(start, held.apart.start.as_ptr().add(total - length), length) };
        held.apart.place(held.apart.start, total);
        held.apart.bytes.keep(known & UTF8_ASCII);

        return text;
    }
    // A text added to itself is read as it grows, so another holder keeps it as it is.
    let _kept = text.as_ptr_range().contains(&start).then(|| text.clone());

    // SAFETY: the caller's contract above.
    unsafe { text.longer(length, word, |room| copy(start, room, length)) }
}

/// Whether each character of the text is a byte, and `from` and `to` are places in it, one after the other.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_has_range(text: ManuallyDrop<Text>, from: i64, to: i64) -> bool {
    0 <= from && from <= to && to as u64 <= text.len() as u64 && text.has_one_byte_each()
}

/// Asks about the bytes of `of` from `start` to `end`, which it has, what the function asks about a whole text.
macro_rules! of_part {
    ($($symbol:ident $asks:path,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(text: ManuallyDrop<Text>, of: ManuallyDrop<Text>, start: i64, end: i64) -> bool {
            $asks(&text, &of[start as usize..end as usize])
        }
    )* };
}

of_part! {
    sharp_text_contains_part crate::string::str_contains,
    sharp_text_starts_with_part crate::string::str_starts_with,
    sharp_text_ends_with_part crate::string::str_ends_with,
}

/// Has `put` stand in the text in the place of its bytes between `from` and `to`, which it has.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_splice(text: &mut Text, from: i64, to: i64, put: ManuallyDrop<Text>) {
    let (from, to, length) = (from as usize, to as usize, text.len());
    let total = length - (to - from) + put.len();
    let is_plain = text.has_one_byte_each() && put.has_one_byte_each();
    let known = if is_plain { UTF8_ASCII } else { 0 };
    // SAFETY: nobody reads the text while this writes it, and `put` is no part of a text nobody else holds.
    if let Some((held, _)) = unsafe { text.buffer_with_room(total.saturating_sub(length)) } {
        let start = held.apart.start.as_ptr();
        // SAFETY: there is room for as many bytes as the text has after this.
        unsafe {
            std::ptr::copy(start.add(to), start.add(from + put.len()), length - to);
            copy(put.as_ptr(), start.add(from), put.len());
        }
        held.apart.bytes = Bytes { word: AtomicU64::new(word_of(fitting(total)) | APART | known) };

        return;
    }
    let parts = [&text[..from], &put, &text[to..]];
    let changed = if total < GROWS {
        Text::new(parts.concat())
    } else {
        // The next change finds room.
        let mut bytes = Vec::with_capacity(total + total / 2);
        for part in parts {
            bytes.extend_from_slice(part);
        }

        Text::buffered(bytes)
    };
    *text = changed.knowing(known);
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

/// The most bytes that an `int` takes in decimal.
pub(crate) const INT_MOST: usize = 20;

/// `value` in decimal, in the room.
pub(crate) fn digits_in(room: &mut [u8; INT_MOST], value: i64) -> &[u8] {
    let length = digits_of(value);
    // SAFETY: the room has as many bytes as the longest number takes.
    unsafe { write_int(value, length, room.as_mut_ptr()) };

    &room[..length]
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
    match (&*left, &*right) {
        (Some(left), Some(right)) => left.same(right),
        (left, right) => left.is_none() && right.is_none(),
    }
}

/// The order of two `string`s by their bytes: -1, 0 or 1. The caller stays the holder of each.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_compare(left: ManuallyDrop<Text>, right: ManuallyDrop<Text>) -> i64 {
    ordered(&left, &right) as i64
}

/// Where the part of `text` that starts at `start` ends: at the next `delimiter`, or at the end of the text.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_until(text: ManuallyDrop<Text>, delimiter: ManuallyDrop<Text>, start: i64) -> i64 {
    let start = start as usize;
    let end = match &**delimiter {
        &[byte] => find_byte(&text, start, byte),
        delimiter => {
            text.get(start..).and_then(|rest| memmem::find(rest, delimiter)).map_or(text.len(), |at| start + at)
        }
    };

    end as i64
}

/// Where the piece of `text` ends that comes after the one that ends at `before`, or past the end of the text where there is
/// none, as after a piece that is none itself.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_piece_end(text: ManuallyDrop<Text>, delimiter: ManuallyDrop<Text>, before: i64) -> i64 {
    if before as usize >= text.len() {
        return text.len() as i64 + 1;
    }
    let start = before + delimiter.len() as i64;

    sharp_text_until(text, delimiter, start)
}

/// Whether the text has a piece that ends at `end`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_has_piece(text: ManuallyDrop<Text>, end: i64) -> bool {
    end as usize <= text.len()
}

/// How many pieces the delimiters cut the text into.
#[unsafe(no_mangle)]
#[expect(clippy::naive_bytecount, reason = "a text is short, and the compiler counts many bytes at a time")]
pub extern "C" fn sharp_text_pieces(text: ManuallyDrop<Text>, delimiter: ManuallyDrop<Text>) -> i64 {
    let cuts = match &**delimiter {
        &[byte] => text.iter().filter(|&&held| held == byte).count(),
        delimiter => memmem::find_iter(&text, delimiter).count(),
    };

    cuts as i64 + 1
}

/// Where the next part starts after one that ends at `end`, before a delimiter of `length` bytes, or -1 after the last.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_after(text: ManuallyDrop<Text>, end: i64, length: i64) -> i64 {
    if end as usize >= text.len() { -1 } else { end + length }
}

/// The text as characters are read out of it: itself where it is UTF-8, and else one with U+FFFD for what is not.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_readable(text: ManuallyDrop<Text>) -> Text {
    match text.utf8() {
        Some(_) => text.deref().clone(),
        None => Text::new(String::from_utf8_lossy(&text).into_owned().into_bytes()),
    }
}

/// Where the character that ends at `end`, which is not the start of the text, starts in a text that is UTF-8.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_before(text: ManuallyDrop<Text>, end: i64) -> i64 {
    let mut start = end as usize - 1;
    // SAFETY: a character starts at or before each byte of the text.
    while unsafe { *text.as_ptr().add(start) } & 0xc0 == 0x80 {
        start -= 1;
    }

    start as i64
}

/// The characters of the text, which is UTF-8, with the last one first.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_turned(text: ManuallyDrop<Text>) -> Text {
    let write = |to: *mut u8| {
        let bytes: &[u8] = &text;
        // SAFETY: there is room for as many bytes, which none of the text's is one of.
        let turned = unsafe { std::slice::from_raw_parts_mut(to.cast::<MaybeUninit<u8>>(), bytes.len()) };
        for (place, byte) in turned.iter_mut().zip(bytes.iter().rev()) {
            place.write(*byte);
        }
        if text.has_one_byte_each() {
            return;
        }
        // SAFETY: each byte is written.
        let turned = unsafe { std::slice::from_raw_parts_mut(to, bytes.len()) };
        // The bytes of a character stand the wrong way around now, with the one it starts with last.
        for character in turned.split_inclusive_mut(|byte| *byte & 0xc0 != 0x80) {
            character.reverse();
        }
    };

    // SAFETY: each of the bytes is written.
    unsafe { Text::written(text.len(), write) }.knowing(text.bytes().known())
}

/// Where the character that starts at `start` ends in a text that is UTF-8.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_end(text: ManuallyDrop<Text>, start: i64) -> i64 {
    // SAFETY: the character starts inside the text.
    let first = unsafe { *text.as_ptr().add(start as usize) };

    start
        + match first {
            0..0xc0 => 1,
            0xc0..0xe0 => 2,
            0xe0..0xf0 => 3,
            0xf0.. => 4,
        }
}

/// What each character of one byte is: 1 for an uppercase letter, 2 for a lowercase one, 4 for a digit, and 8 for white
/// space.
static KINDS: [u8; 128] = {
    let mut kinds = [0; 128];
    let mut byte = 0;
    while byte < kinds.len() {
        kinds[byte] = match byte as u8 {
            b'A'..=b'Z' => 1,
            b'a'..=b'z' => 2,
            b'0'..=b'9' => 4,
            b'\t'..=b'\r' | 0x1c..=0x1f | b' ' => 8,
            _ => 0,
        };
        byte += 1;
    }

    kinds
};

/// Whether every character of the text is of one of the `kinds`, 1 or 0, or -1 where the text is not UTF-8. An empty text
/// is of none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_kinds(text: ManuallyDrop<Text>, kinds: i64) -> i64 {
    let is_of = |byte: u8| KINDS.get(usize::from(byte)).map_or(-1, |kind| i64::from(kind & kinds as u8 != 0));
    let found = match **text {
        [byte] => is_of(byte),
        _ => text.iter().map(|byte| is_of(*byte)).fold(i64::from(!text.is_empty()), i64::min),
    };

    if found < 0 { wide_kinds(&text, kinds) } else { found }
}

/// [`sharp_text_kinds`] of the character whose bytes the number holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_kinds(number: i64, kinds: i64) -> i64 {
    match KINDS.get(number as usize) {
        Some(kind) => i64::from(kind & kinds as u8 != 0),
        None => wide_kinds(character_bytes(&number.to_le_bytes()), kinds),
    }
}

/// The bytes of a character that a number holds, the first one the lowest. Only that of one zero byte starts with a zero.
fn character_bytes(held: &[u8; 8]) -> &[u8] {
    let zeros = u64::from_le_bytes(*held).leading_zeros() / u8::BITS;

    &held[..(held.len() - zeros as usize).max(1)]
}

/// The bytes of the character at an index the letters have, as a number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_at(letters: ManuallyDrop<Text>, index: i64) -> i64 {
    letters.character(index as usize).into()
}

/// The bytes of the character between the two places of the text, as a number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_of(text: ManuallyDrop<Text>, start: i64, end: i64) -> i64 {
    if end == start + 1 { i64::from(text[start as usize]) } else { number_of(&text[start as usize..end as usize]) }
}

/// The bytes of a character of more than one as a number, which takes no room in the loops over the characters of a text.
#[inline(never)]
fn number_of(character: &[u8]) -> i64 {
    character.iter().rev().fold(0, |number, byte| (number << 8) | i64::from(*byte))
}

/// Whether the text is the character whose bytes the number holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_is_character(text: ManuallyDrop<Text>, number: i64) -> bool {
    match **text {
        [byte] => i64::from(byte) == number,
        _ => is_wide(&text, number),
    }
}

/// Whether the text, which has other than one byte, is the character whose bytes the number holds.
#[inline(never)]
fn is_wide(text: &[u8], number: i64) -> bool {
    *text == *character_bytes(&number.to_le_bytes())
}

/// Whether the text holds the character whose bytes the number holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_has_character(text: ManuallyDrop<Text>, number: i64) -> bool {
    str_contains(&text, character_bytes(&number.to_le_bytes()))
}

/// The text of the character whose bytes the number holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_of_character(number: i64) -> Text {
    Text::of_character(number as u32)
}

/// The bytes of the character of the code point as a number, the first one the lowest, or -1 where no character has it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_numbered(point: i64) -> i64 {
    if (0..0x80).contains(&point) { point } else { wide_number(point) }
}

#[cold]
#[inline(never)]
fn wide_number(point: i64) -> i64 {
    let character = u32::try_from(point).ok().and_then(char::from_u32);

    character.map_or(-1, |character| {
        let mut bytes = [0; 4];
        character.encode_utf8(&mut bytes);

        u32::from_le_bytes(bytes).into()
    })
}

/// The code point of the character whose bytes the number holds.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_character_point(number: i64) -> i64 {
    if (0..0x80).contains(&number) { number } else { wide_point(character_bytes(&number.to_le_bytes()), 0) }
}

/// The code point of the character at the index, or -1 where the text has none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_point_at(text: ManuallyDrop<Text>, index: i64) -> i64 {
    match text.first() {
        Some(&first) if index == 0 && first < 0x80 => first.into(),
        _ => wide_point(&text, index),
    }
}

/// [`sharp_text_point_at`] for characters that may take several bytes, or be none.
#[cold]
#[inline(never)]
fn wide_point(text: &[u8], index: i64) -> i64 {
    String::from_utf8_lossy(text).chars().nth(index as usize).map_or(-1, |character| u32::from(character).into())
}

/// The kinds of the characters of 128 places at a time: the block of each such run, then the blocks, of half a byte a
/// character. No character past the last run is of any.
static LETTERS: &[u8; 14152] = include_bytes!("letters.bin");
const RUNS: usize = 0x648;

/// The bits of the kinds a block numbers: none, a letter in upper case, one in lower case, a digit and a space. The next
/// is any other letter.
const NUMBERED: [u8; 5] = [0, 1, 2, 4, 8];

#[cold]
#[inline(never)]
fn wide_kinds(text: &[u8], kinds: i64) -> i64 {
    let Ok(text) = std::str::from_utf8(text) else {
        return -1;
    };

    i64::from(text.chars().all(|character| is_of_kinds(character, kinds)))
}

fn is_of_kinds(character: char, kinds: i64) -> bool {
    let place = character as usize;
    let (index, blocks) = LETTERS.split_at(RUNS);
    let Some(&block) = index.get(place >> 7) else {
        return false;
    };
    let pair = blocks[usize::from(block) * 64 + (place & 127) / 2];
    let number = (pair >> (place % 2 * 4)) & 15;
    if number == 5 {
        // A letter in neither case is of a text of letters, which asks for both cases.
        return kinds & 3 == 3;
    }

    i64::from(NUMBERED[usize::from(number)]) & kinds != 0
}

/// Whether the text is as many bytes as stand at `start`. Null is none.
///
/// # Safety
///
/// `length` bytes can be read from `start` on.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_text_is(text: ManuallyDrop<Option<Text>>, start: *const u8, length: usize) -> bool {
    let Some(text) = text.as_ref().filter(|text| text.len() == length) else {
        return false;
    };
    if length == 1 {
        // SAFETY: both have one byte.
        return unsafe { *text.as_ptr() == *start };
    }

    // SAFETY: the caller's contract above.
    **text == *unsafe { std::slice::from_raw_parts(start, length) }
}

/// A bit for each of the `bytes`, at most 64 of them, that is the byte.
fn places_of(bytes: &[u8], byte: u8) -> u64 {
    const LOW: u64 = 0x0101_0101_0101_0101;
    const REST: u64 = 0x7F7F_7F7F_7F7F_7F7F;
    /// Moves the low bit of each byte into the highest byte, one beside the other.
    const GATHERED: u64 = 0x0102_0408_1020_4080;
    let in_word = |word: u64| {
        let differs = word ^ (LOW * u64::from(byte));
        let same = !(((differs & REST) + REST) | differs | REST);

        (same >> 7).wrapping_mul(GATHERED) >> 56
    };
    let (words, last) = bytes.as_chunks::<8>();
    let mut places = 0;
    for (at, word) in words.iter().enumerate() {
        places |= in_word(u64::from_le_bytes(*word)) << (at * 8);
    }
    if !last.is_empty() {
        let within = (1 << last.len()) - 1;
        places |= (in_word(padded(last)) & within) << (words.len() * 8);
    }

    places
}

fn line_end(text: &[u8], start: usize) -> usize {
    let end = find_byte(text, start, b'\n');

    // Few texts end a line with a `\r`, which is looked for in the line alone.
    find_byte(&text[..end], start, b'\r')
}

/// Where the line after the one that ends at `end` starts, which `\r\n`, `\n` or `\r` ends.
fn line_after(text: &[u8], end: usize) -> Option<usize> {
    match &text[end..] {
        [] => None,
        [b'\r', b'\n', ..] => Some(end + 2),
        _ => Some(end + 1),
    }
}

/// Where the line of `text` that starts at `start` ends.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_line_end(text: ManuallyDrop<Text>, start: i64) -> i64 {
    line_end(&text, start as usize) as i64
}

/// As [`sharp_text_after`] for a line, which ends in `\r\n`, `\n` or `\r`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_line_after(text: ManuallyDrop<Text>, end: i64) -> i64 {
    line_after(&text, end as usize).map_or(-1, |start| start as i64)
}

/// The lines of the text, each without what ends it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_lines(text: ManuallyDrop<Text>) -> List<Text> {
    lines_of(&text, |_| ())
}

/// [`sharp_text_lines`] of a text that its caller lets go of right after the call.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_lines_last(text: ManuallyDrop<Text>) -> List<Text> {
    if text.holders() > 1 || text.owner().holders() > 1 || text.owner().is_whole() {
        return sharp_text_lines(text);
    }
    // SAFETY: only the caller holds the text, and it reads none of it after the call. A buffer is memory of its own.
    let mut passing = unsafe { Passing::new(&text) };

    lines_of(&text, |next| passing.pass(next))
}

/// The lines, where `passed` hears from where on the text is still read.
fn lines_of(text: &Text, mut passed: impl FnMut(*const u8)) -> List<Text> {
    let mut lines = Vec::with_capacity(memchr::memchr_iter(b'\n', text).count() + 1);
    let mut next = Some(0);
    while let Some(start) = next {
        let end = line_end(text, start);
        lines.push(Text::new_of(&text[start..end]));
        passed(text[end..].as_ptr());
        next = line_after(text, end);
    }

    List::new(lines)
}

/// [`sharp_text_part`], in the memory of `last` where nobody else holds that one and it is as large.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_next_part(
    text: ManuallyDrop<Text>,
    start: i64,
    end: i64,
    last: ManuallyDrop<Option<Text>>,
) -> Text {
    let bytes = text.get(start as usize..end as usize).unwrap_or_default();
    if let Some(last) = &*last
        && last.holders() == 1
        && last.is_whole()
        && bytes.len() <= SHORT
        && bytes.len().div_ceil(8) == last.len().div_ceil(8)
    {
        // SAFETY: the text has one holder, which gives it up, and room for as many words.
        unsafe {
            let object = last.0.0.cast::<Object<Bytes>>().as_ptr();
            write_words(bytes, object.add(1).cast());
            (*object).body.set_length(bytes.len());
        }

        return last.clone();
    }

    sharp_text_part(text, start, end)
}

/// The text of the byte, without a holder, which nothing frees.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_letter_of(byte: u8) -> ManuallyDrop<Text> {
    ManuallyDrop::new(Text::lent_byte(byte))
}

/// The bytes of `text` from `start` to `end`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_part(text: ManuallyDrop<Text>, start: i64, end: i64) -> Text {
    if end - start == 1 {
        return Text::of_byte(text[start as usize]);
    }

    part_of(text, start, end)
}

#[inline(never)]
fn part_of(text: ManuallyDrop<Text>, start: i64, end: i64) -> Text {
    // A copy of a few bytes takes no more memory than a view, and lets go of the whole text.
    const FEW: usize = 64;
    let part = start as usize..end as usize;

    if part.len() <= FEW { Text::of(&text[part]).plain_as(text.bytes().known()) } else { text.view(part) }
}
