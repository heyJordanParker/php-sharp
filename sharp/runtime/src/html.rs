//! ext/standard/html.c: `htmlspecialchars`, `htmlentities` and their decoders, over PHP's own entity tables.

use std::borrow::Cow;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_uint;
use std::ffi::c_ulong;

use memchr::memchr;

use crate::Warn;

pub const ENT_NOQUOTES: i64 = 0;
pub const ENT_COMPAT: i64 = 2;
pub const ENT_QUOTES: i64 = 3;
pub const ENT_IGNORE: i64 = 4;
pub const ENT_SUBSTITUTE: i64 = 8;
pub const ENT_HTML401: i64 = 0;
pub const ENT_XML1: i64 = 16;
pub const ENT_XHTML: i64 = 32;
pub const ENT_HTML5: i64 = 48;
pub const ENT_DISALLOWED: i64 = 128;

const SINGLE_QUOTE: i64 = 1;
const DOUBLE_QUOTE: i64 = 2;
const DOCUMENT: i64 = 48;

/// The longest name of an entity.
const LONGEST_NAME: usize = 31;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
enum Charset {
    Utf8,
    Latin1,
    Windows1252,
    Latin9,
    Windows1251,
    Cyrillic,
    Dos866,
    MacRoman,
    Koi8r,
    Big5,
    Gb2312,
    Big5Hkscs,
    ShiftJis,
    EucJp,
}

impl Charset {
    fn many_bytes(self) -> bool {
        self >= Charset::Big5
    }

    fn ascii_compatible_unicode(self) -> bool {
        self <= Charset::Latin1
    }

    fn from_name(name: &[u8]) -> Option<Self> {
        const NAMES: [(&str, Charset); 34] = [
            ("ISO-8859-1", Charset::Latin1),
            ("ISO8859-1", Charset::Latin1),
            ("ISO-8859-15", Charset::Latin9),
            ("ISO8859-15", Charset::Latin9),
            ("utf-8", Charset::Utf8),
            ("cp1252", Charset::Windows1252),
            ("Windows-1252", Charset::Windows1252),
            ("1252", Charset::Windows1252),
            ("BIG5", Charset::Big5),
            ("950", Charset::Big5),
            ("GB2312", Charset::Gb2312),
            ("936", Charset::Gb2312),
            ("BIG5-HKSCS", Charset::Big5Hkscs),
            ("Shift_JIS", Charset::ShiftJis),
            ("SJIS", Charset::ShiftJis),
            ("932", Charset::ShiftJis),
            ("SJIS-win", Charset::ShiftJis),
            ("CP932", Charset::ShiftJis),
            ("EUCJP", Charset::EucJp),
            ("EUC-JP", Charset::EucJp),
            ("eucJP-win", Charset::EucJp),
            ("KOI8-R", Charset::Koi8r),
            ("koi8-ru", Charset::Koi8r),
            ("koi8r", Charset::Koi8r),
            ("cp1251", Charset::Windows1251),
            ("Windows-1251", Charset::Windows1251),
            ("win-1251", Charset::Windows1251),
            ("iso8859-5", Charset::Cyrillic),
            ("iso-8859-5", Charset::Cyrillic),
            ("cp866", Charset::Dos866),
            ("866", Charset::Dos866),
            ("ibm866", Charset::Dos866),
            ("MacRoman", Charset::MacRoman),
            ("", Charset::Utf8),
        ];

        NAMES.iter().find(|(known, _)| name.eq_ignore_ascii_case(known.as_bytes())).map(|&(_, charset)| charset)
    }
}

/// The charset an `encoding` argument names. No argument and an empty one are PHP's default, UTF-8.
fn charset_of(encoding: Option<&[u8]>, function: &str, warn: &mut Warn<'_>) -> Charset {
    let name = encoding.unwrap_or(b"");
    let name = &name[..memchr(0, name).unwrap_or(name.len())];

    Charset::from_name(name).unwrap_or_else(|| {
        let name = String::from_utf8_lossy(name);
        warn(&format!("{function}(): Charset \"{name}\" is not supported, assuming UTF-8"));

        Charset::Utf8
    })
}

#[repr(C)]
struct Named {
    name: *const c_char,
    length: u16,
    first: c_uint,
    second: c_uint,
}

#[repr(C)]
struct FromUnicode {
    code: u16,
    byte: u8,
}

unsafe extern "C" {
    fn sharp_html_bucket(all: c_int, flags: c_int, hash: c_ulong) -> *const Named;
    fn sharp_html_basic(flags: c_int, code: c_uint, length: *mut usize) -> *const c_char;
    fn sharp_html_entity(flags: c_int, code: c_uint, length: *mut usize, pairs: *mut c_int) -> *const c_char;
    fn sharp_html_pair(flags: c_int, code: c_uint, second: c_uint, length: *mut usize) -> *const c_char;
    fn sharp_html_to_unicode(charset: c_int, code: c_uint) -> c_uint;
    fn sharp_html_from_unicode(charset: c_int, count: *mut usize) -> *const FromUnicode;
}

/// A name PHP's tables hold, or `None` for their NULL.
fn table_text(text: *const c_char, length: usize) -> Option<&'static [u8]> {
    // SAFETY: a pointer a table holds names `length` bytes of a constant.
    (!text.is_null()).then(|| unsafe { std::slice::from_raw_parts(text.cast(), length) })
}

fn basic_entity(flags: i64, code: u32) -> Option<&'static [u8]> {
    if code >= 64 {
        return None;
    }
    let mut length = 0;
    // SAFETY: the code is below 64.
    let text = unsafe { sharp_html_basic(flags as c_int, code, &raw mut length) };

    table_text(text, length)
}

/// The two code points a named entity is, the second 0 for most.
fn named(all: bool, flags: i64, name: &[u8]) -> Option<(u32, u32)> {
    let hash = name.iter().fold(5381 as c_ulong, |hash, &byte| hash.wrapping_mul(33).wrapping_add(c_ulong::from(byte)));
    // SAFETY: every hash has a bucket.
    let mut entry = unsafe { sharp_html_bucket(c_int::from(all), flags as c_int, hash) };
    loop {
        // SAFETY: a bucket ends with a NULL name, which stops the walk.
        let held = unsafe { &*entry };
        if table_text(held.name, usize::from(held.length))? == name {
            return Some((held.first, held.second));
        }
        // SAFETY: the entry was not the last.
        entry = unsafe { entry.add(1) };
    }
}

/// The code point at `at`, and where the next starts. `None` for bytes the charset does not allow.
#[inline]
fn next_char(charset: Charset, text: &[u8], at: usize) -> (Option<u32>, usize) {
    let byte = text[at];
    if charset == Charset::Utf8 && byte < 0x80 {
        return (Some(u32::from(byte)), at + 1);
    }
    let left = text.len() - at;
    let peek = |ahead: usize| text.get(at + ahead).copied().unwrap_or(0);
    let fail = |advance: usize| (None, at + advance);
    let lead = u32::from(byte);
    let two = |second: u8| (Some((lead << 8) | u32::from(second)), at + 2);
    let one = (Some(lead), at + 1);
    match charset {
        Charset::Utf8 => utf8_char(text, at),
        Charset::Big5 | Charset::Big5Hkscs => {
            if !(0x81..=0xFE).contains(&byte) {
                return one;
            }
            if left < 2 {
                return fail(1);
            }
            match peek(1) {
                second @ (0x40..=0x7E | 0xA1..=0xFE) => two(second),
                0x80 | 0xFF if charset == Charset::Big5Hkscs => fail(2),
                _ => fail(1),
            }
        }
        Charset::Gb2312 => {
            let leads = |byte: u8| !matches!(byte, 0x8E | 0x8F | 0xA0 | 0xFF);
            if (0xA1..=0xFE).contains(&byte) {
                if left < 2 {
                    return fail(1);
                }
                match peek(1) {
                    second @ 0xA1..=0xFE => two(second),
                    second if leads(second) => fail(1),
                    _ => fail(2),
                }
            } else if leads(byte) {
                one
            } else {
                fail(1)
            }
        }
        Charset::ShiftJis => {
            if matches!(byte, 0x81..=0x9F | 0xE0..=0xFC) {
                if left < 2 {
                    return fail(1);
                }
                match peek(1) {
                    second @ (0x40..=0x7E | 0x80..=0xFC) => two(second),
                    0xFD..=0xFF => fail(2),
                    _ => fail(1),
                }
            } else if byte < 0x80 || (0xA1..=0xDF).contains(&byte) {
                one
            } else {
                fail(1)
            }
        }
        Charset::EucJp => {
            let after = |byte: u8| if byte != 0xA0 && byte != 0xFF { 1 } else { 2 };
            match byte {
                0xA1..=0xFE | 0x8E => {
                    if left < 2 {
                        return fail(1);
                    }
                    let second = peek(1);
                    let last = if byte == 0x8E { 0xDF } else { 0xFE };
                    if (0xA1..=last).contains(&second) { two(second) } else { fail(after(second)) }
                }
                0x8F => {
                    let kanji = |byte: u8| (0xA1..=0xFE).contains(&byte);
                    let broken = |byte: u8| byte == 0xA0 || byte == 0xFF;
                    if left >= 3 && kanji(peek(1)) && kanji(peek(2)) {
                        (Some((lead << 16) | (u32::from(peek(1)) << 8) | u32::from(peek(2))), at + 3)
                    } else if left < 2 || !broken(peek(1)) {
                        fail(1)
                    } else if left < 3 || !broken(peek(2)) {
                        fail(2)
                    } else {
                        fail(3)
                    }
                }
                0xA0 | 0xFF => fail(1),
                _ => one,
            }
        }
        _ => one,
    }
}

/// A UTF-8 sequence of more than one byte. A broken one takes no byte that may start the next.
pub(crate) fn utf8_char(text: &[u8], at: usize) -> (Option<u32>, usize) {
    let byte = text[at];
    let size = match byte {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return (None, at + 1),
    };
    let mut code = u32::from(byte) & (0xFF >> (size + 1));
    let mut whole = text.len() - at >= size;
    for ahead in 1..size {
        match text.get(at + ahead) {
            Some(&next @ 0x80..=0xBF) => code = (code << 6) | u32::from(next & 0x3F),
            _ => whole = false,
        }
    }
    if !whole {
        for ahead in 1..size {
            if text.get(at + ahead).is_none_or(|&next| next < 0x80 || (0xC2..=0xF4).contains(&next)) {
                return (None, at + ahead);
            }
        }
        return (None, at + size);
    }
    let shortest = match size {
        2 => 0x80,
        3 => 0x800,
        _ => 0x1_0000,
    };
    let valid = code >= shortest && code <= 0x0010_FFFF && !(0xD800..=0xDFFF).contains(&code);

    (valid.then_some(code), at + size)
}

/// Whether a document of this type may hold the code point as it is.
fn allowed(code: u32, document: i64) -> bool {
    match document {
        ENT_HTML401 => matches!(code, 0x20..=0x7E | 0x09 | 0x0A | 0x0D | 0xA0..=0xD7FF | 0xE000..=0x0010_FFFF),
        ENT_HTML5 => {
            matches!(code, 0x20..=0x7E | 0x09 | 0x0A | 0x0C | 0x0D | 0xA0..=0xD7FF)
                || ((0xE000..=0x0010_FFFF).contains(&code)
                    && code & 0xFFFF < 0xFFFE
                    && !(0xFDD0..=0xFDEF).contains(&code))
        }
        _ => matches!(code, 0x20..=0xD7FF | 0x09 | 0x0A | 0x0D | 0xE000..=0xFFFD | 0x1_0000..=0x0010_FFFF),
    }
}

/// Whether a document of this type may name the code point in a numeric entity.
fn numeric_allowed(code: u32, document: i64) -> bool {
    match document {
        ENT_HTML401 => code <= 0x0010_FFFF,
        ENT_HTML5 => {
            matches!(code, 0x20..=0x7E | 0x09 | 0x0A | 0x0C)
                || ((0xA0..=0x0010_FFFF).contains(&code)
                    && code & 0xFFFF < 0xFFFE
                    && !(0xFDD0..=0xFDEF).contains(&code))
        }
        _ => allowed(code, document),
    }
}

/// The code point of the numeric entity after `&#`, and the bytes it takes before its `;`.
fn numeric(text: &[u8]) -> Option<(u32, usize)> {
    let hex = matches!(text.first(), Some(b'x' | b'X'));
    let radix = if hex { 16 } else { 10 };
    let mut at = usize::from(hex);
    let mut code: u64 = 0;
    let start = at;
    while let Some(digit) = text.get(at).and_then(|&byte| char::from(byte).to_digit(radix)) {
        code = code.saturating_mul(u64::from(radix)).saturating_add(u64::from(digit));
        at += 1;
    }

    (at > start && text.get(at) == Some(&b';') && code <= 0x0010_FFFF).then_some((code as u32, at))
}

/// PHP's `htmlspecialchars`.
#[must_use]
pub fn htmlspecialchars<'text>(
    text: &'text [u8],
    flags: i64,
    encoding: Option<&[u8]>,
    double_encode: bool,
    warn: &mut Warn<'_>,
) -> Cow<'text, [u8]> {
    let charset = charset_of(encoding, "htmlspecialchars", warn);
    // UTF-8 with nothing to replace and nothing to check is its own answer.
    if charset == Charset::Utf8 && flags & ENT_DISALLOWED == 0 && text.iter().all(|&byte| plain(byte)) {
        return Cow::Borrowed(text);
    }

    Cow::Owned(escape(text, false, flags, charset, double_encode))
}

/// How many bytes `text` takes once it is escaped as [`htmlspecialchars`] does by default.
pub(crate) fn escaped_length(text: &[u8]) -> usize {
    let (mut more, mut high) = (0, 0);
    for bytes in text.chunks(32) {
        let mut longer = 0;
        for &byte in bytes {
            longer += u8::from(byte == b'&') * 4;
            longer += u8::from(byte == b'<' || byte == b'>') * 3;
            longer += u8::from(byte == b'"' || byte == b'\'') * 5;
            high |= byte;
        }
        more += usize::from(longer);
    }
    if high >= 0x80 && std::str::from_utf8(text).is_err() {
        return escaped_anew(text).len();
    }

    text.len() + more
}

/// The most bytes that one byte of a text takes once it is escaped.
pub(crate) const LONGEST_ESCAPE: usize = 6;

/// An entity of 4 to 6 bytes: its first four, its last two, and how many they are, or 0 for no entity.
#[derive(Clone, Copy)]
struct Entity {
    first: [u8; 4],
    last: [u8; 2],
    length: u8,
}

/// What stands for each byte.
static ENTITIES: [Entity; 256] = {
    const fn of(text: &[u8]) -> Entity {
        assert!(text.len() >= 4, "an entity has four bytes at least");
        let length = text.len();

        Entity {
            first: [text[0], text[1], text[2], text[3]],
            last: [text[length - 2], text[length - 1]],
            length: length as u8,
        }
    }

    let mut entities = [Entity { first: [0; 4], last: [0; 2], length: 0 }; 256];
    entities[b'&' as usize] = of(b"&amp;");
    entities[b'<' as usize] = of(b"&lt;");
    entities[b'>' as usize] = of(b"&gt;");
    entities[b'"' as usize] = of(b"&quot;");
    entities[b'\'' as usize] = of(b"&#039;");

    entities
};

impl Entity {
    /// Writes the entity at `to`, and gives where it ends.
    ///
    /// # Safety
    ///
    /// It is one, and there is room for it.
    #[inline(always)]
    #[expect(clippy::multiple_unsafe_ops_per_block, reason = "the writes of one entity are safe for one reason")]
    unsafe fn write(self, to: *mut u8) -> *mut u8 {
        // SAFETY: the caller's contract above.
        unsafe {
            to.cast::<[u8; 4]>().write_unaligned(self.first);
            let end = to.add(usize::from(self.length));
            end.sub(2).cast::<[u8; 2]>().write_unaligned(self.last);

            end
        }
    }
}

/// The high bit of each byte of `word` that an entity stands for, and maybe of some after the first of them.
#[inline(always)]
const fn named_in(word: u64) -> u64 {
    const ONES: u64 = u64::MAX / 0xFF;
    // `&` and `'` are one bit apart, and so are `<` and `>`.
    let quote = word ^ (ONES * b'"' as u64);
    let and = (word | ONES) ^ (ONES * b'\'' as u64);
    let angle = (word | (ONES << 1)) ^ (ONES * b'>' as u64);

    (quote.wrapping_sub(ONES) & !quote | and.wrapping_sub(ONES) & !and | angle.wrapping_sub(ONES) & !angle)
        & (ONES << 7)
}

/// The place of the first of the bytes that an entity stands for, or 16 where none does.
#[cfg(target_arch = "x86_64")]
#[inline(always)]
#[expect(clippy::multiple_unsafe_ops_per_block, reason = "every one of them takes SSE2 and no more")]
#[expect(clippy::cast_ptr_alignment, reason = "the read asks for no alignment")]
fn first_named(bytes: &[u8; 16]) -> usize {
    use std::arch::x86_64::__m128i;
    use std::arch::x86_64::_mm_cmpeq_epi8;
    use std::arch::x86_64::_mm_loadu_si128;
    use std::arch::x86_64::_mm_movemask_epi8;
    use std::arch::x86_64::_mm_or_si128;
    use std::arch::x86_64::_mm_set1_epi8;

    // SAFETY: every such processor has SSE2, and there are 16 bytes to read.
    let named = unsafe {
        let bytes = _mm_loadu_si128(bytes.as_ptr().cast::<__m128i>());
        let is = |bytes, byte: u8| _mm_cmpeq_epi8(bytes, _mm_set1_epi8(byte.cast_signed()));
        // `&` and `'` are one bit apart, and so are `<` and `>`.
        let and = is(_mm_or_si128(bytes, _mm_set1_epi8(1)), b'\'');
        let angle = is(_mm_or_si128(bytes, _mm_set1_epi8(2)), b'>');

        _mm_movemask_epi8(_mm_or_si128(is(bytes, b'"'), _mm_or_si128(and, angle)))
    };

    (named | (1 << 16)).trailing_zeros() as usize
}

/// The place of the first of the bytes that an entity stands for, or 16 where none does.
#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
#[expect(clippy::little_endian_bytes, reason = "the first byte is the lowest, whose bit is found first")]
fn first_named(bytes: &[u8; 16]) -> usize {
    let [first, last] = [0, 64].map(|from| named_in((u128::from_le_bytes(*bytes) >> from) as u64));

    (if first == 0 { 64 + last.trailing_zeros() } else { first.trailing_zeros() }) as usize / 8
}

/// Writes `text` escaped as [`htmlspecialchars`] does by default, and gives how many bytes that are. `is_utf8` says that
/// it is known to be UTF-8, and else it is looked at.
///
/// # Safety
///
/// There is room for as many bytes as [`escaped_length`] gives from `to`, and none of them is `text`'s.
#[expect(clippy::multiple_unsafe_ops_per_block, reason = "the writes of one text are safe for one reason")]
#[expect(clippy::little_endian_bytes, reason = "the first byte is the lowest, whose bit is found first")]
pub(crate) unsafe fn write_escaped(text: &[u8], is_utf8: bool, to: *mut u8) -> usize {
    let (mut at, mut end, mut high) = (0, to, 0);
    // SAFETY: what is left of the text takes as many bytes at least as it has, and each entity was counted.
    unsafe {
        while let Some(bytes) = text[at..].first_chunk::<16>() {
            end.cast::<[u8; 16]>().write_unaligned(*bytes);
            high |= u128::from_le_bytes(*bytes);
            let plain = first_named(bytes);
            if plain == 16 {
                (at, end) = (at + 16, end.add(16));
                continue;
            }
            end = ENTITIES[usize::from(bytes[plain])].write(end.add(plain));
            at += plain + 1;
        }
        while let Some(bytes) = text[at..].first_chunk::<8>() {
            end.cast::<[u8; 8]>().write_unaligned(*bytes);
            let word = u64::from_le_bytes(*bytes);
            high |= u128::from(word);
            let named = named_in(word);
            if named == 0 {
                (at, end) = (at + 8, end.add(8));
                continue;
            }
            let plain = named.trailing_zeros() as usize / 8;
            end = ENTITIES[usize::from(bytes[plain])].write(end.add(plain));
            at += plain + 1;
        }
        let rest = &text[at..];
        if let (Some(first), Some(last)) = (rest.first_chunk::<4>(), rest.last_chunk::<4>()) {
            let word = u64::from(u32::from_le_bytes(*first)) | (u64::from(u32::from_le_bytes(*last)) << 32);
            if named_in(word) == 0 {
                high |= u128::from(word);
                end.cast::<[u8; 4]>().write_unaligned(*first);
                end.add(rest.len() - 4).cast::<[u8; 4]>().write_unaligned(*last);
                (at, end) = (text.len(), end.add(rest.len()));
            }
        }
        for &byte in &text[at..] {
            high |= u128::from(byte);
            let entity = ENTITIES[usize::from(byte)];
            if entity.length == 0 {
                end.write(byte);
                end = end.add(1);
            } else {
                end = entity.write(end);
            }
        }
    }
    const HIGH: u128 = u128::MAX / 0xFF * 0x80;
    if high & HIGH != 0 && !is_utf8 && std::str::from_utf8(text).is_err() {
        let escaped = escaped_anew(text);
        // SAFETY: the caller's contract above.
        unsafe { to.copy_from_nonoverlapping(escaped.as_ptr(), escaped.len()) };

        return escaped.len();
    }

    end.addr() - to.addr()
}

/// `text` escaped by default a character at a time, which finds the bytes that are no UTF-8.
#[cold]
fn escaped_anew(text: &[u8]) -> Vec<u8> {
    escape(text, false, ENT_QUOTES | ENT_SUBSTITUTE, Charset::Utf8, true)
}

/// PHP's `htmlentities`.
#[must_use]
pub fn htmlentities<'text>(
    text: &'text [u8],
    flags: i64,
    encoding: Option<&[u8]>,
    double_encode: bool,
    warn: &mut Warn<'_>,
) -> Cow<'text, [u8]> {
    let charset = charset_of(encoding, "htmlentities", warn);
    if charset.many_bytes() {
        warn(
            "htmlentities(): Only basic entities substitution is supported for multi-byte encodings other than \
             UTF-8; functionality is equivalent to htmlspecialchars",
        );
    }
    let all = !charset.many_bytes() && flags & DOCUMENT != ENT_XML1;

    Cow::Owned(escape(text, all, flags, charset, double_encode))
}

/// An ASCII byte no entity stands for.
fn plain(byte: u8) -> bool {
    byte < 0x80 && !matches!(byte, b'&' | b'<' | b'>' | b'"' | b'\'')
}

/// `php_escape_html_entities_ex`.
fn escape(text: &[u8], all: bool, flags: i64, charset: Charset, double_encode: bool) -> Vec<u8> {
    let document = flags & DOCUMENT;
    let replacement: &[u8] = if charset == Charset::Utf8 { "\u{FFFD}".as_bytes() } else { b"&#xFFFD;" };
    let checked = flags & ENT_DISALLOWED != 0;
    let mut escaped = Vec::with_capacity(text.len() + text.len() / 8 + 16);
    let mut at = 0;
    while at < text.len() {
        // A run of bytes that stand for themselves is copied whole.
        // HTML 5 alone names ASCII bytes beyond the five.
        if !checked && (!all || document != ENT_HTML5) {
            let run = text[at..].iter().position(|&byte| !plain(byte)).unwrap_or(text.len() - at);
            escaped.extend_from_slice(&text[at..at + run]);
            at += run;
            if at == text.len() {
                break;
            }
        }
        let before = at;
        let (code, after) = next_char(charset, text, at);
        at = after;
        let Some(mut code) = code else {
            if flags & ENT_IGNORE != 0 {
                continue;
            }
            if flags & ENT_SUBSTITUTE != 0 {
                escaped.extend_from_slice(replacement);
                continue;
            }
            return Vec::new();
        };
        if code == u32::from(b'&') {
            match (!double_encode).then(|| held_entity(&text[at..], flags)).flatten() {
                Some(length) => {
                    escaped.push(b'&');
                    escaped.extend_from_slice(&text[at..at + length]);
                    escaped.push(b';');
                    at += length + 1;
                }
                None => escaped.extend_from_slice(b"&amp;"),
            }
            continue;
        }
        let mut written = &text[before..after];
        let kept_quote = (code == u32::from(b'\'') && flags & SINGLE_QUOTE == 0)
            || (code == u32::from(b'"') && flags & DOUBLE_QUOTE == 0);
        if !kept_quote {
            let mut found = None;
            let mut mapped = true;
            if all {
                if !charset.ascii_compatible_unicode() {
                    // SAFETY: a single-byte charset's table holds every byte.
                    code = unsafe { sharp_html_to_unicode(charset as c_int, code) };
                    mapped = code != 0xFFFF;
                }
                if mapped {
                    found = entity(flags, code, charset, text, &mut at);
                }
            } else {
                found = basic_entity(flags, code);
            }
            if let Some(name) = found {
                escaped.push(b'&');
                escaped.extend_from_slice(name);
                escaped.push(b';');
                continue;
            }
            if checked && mapped {
                // Only a code point, or a byte that may stand for one, can be one the document refuses.
                let known = charset.ascii_compatible_unicode() || (all && !charset.many_bytes()) || code <= 0x7D;
                let refused = known && !allowed(code, document);
                if refused {
                    written = replacement;
                }
            }
        }
        escaped.extend_from_slice(written);
    }

    escaped
}

/// A code point's named entity, which takes the next one into it where the two make one.
fn entity(flags: i64, code: u32, charset: Charset, text: &[u8], at: &mut usize) -> Option<&'static [u8]> {
    let (mut length, mut pairs) = (0, 0);
    // SAFETY: the table answers any code point.
    let single = unsafe { sharp_html_entity(flags as c_int, code, &raw mut length, &raw mut pairs) };
    let single = table_text(single, length);
    if pairs == 0 || *at >= text.len() {
        return single;
    }
    let (Some(second), after) = next_char(charset, text, *at) else {
        return single;
    };
    let mut length = 0;
    // SAFETY: the code point's row holds pairs.
    let pair = unsafe { sharp_html_pair(flags as c_int, code, second, &raw mut length) };

    table_text(pair, length).inspect(|_| *at = after).or(single)
}

/// The length of the entity after a `&` that `double_encode: false` keeps.
fn held_entity(text: &[u8], flags: i64) -> Option<usize> {
    if text.first() == Some(&b'#') {
        let (code, length) = numeric(&text[1..])?;

        return (flags & ENT_DISALLOWED == 0 || numeric_allowed(code, flags & DOCUMENT)).then_some(length + 1);
    }
    let length = text.iter().position(|byte| !byte.is_ascii_alphanumeric())?;
    let name = &text[..length];
    let known = text[length] == b';'
        && length > 0
        && (named(true, flags, name).is_some() || (flags & DOCUMENT == ENT_XHTML && name == b"apos"));

    known.then_some(length)
}

/// PHP's `htmlspecialchars_decode`.
#[must_use]
pub fn htmlspecialchars_decode(text: &[u8], flags: i64) -> Cow<'_, [u8]> {
    unescape(text, false, flags, Charset::Latin1)
}

/// PHP's `html_entity_decode`.
#[must_use]
pub fn html_entity_decode<'text>(
    text: &'text [u8],
    flags: i64,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Cow<'text, [u8]> {
    if memchr(b'&', text).is_none() {
        return Cow::Borrowed(text);
    }
    let charset = charset_of(encoding, "html_entity_decode", warn);

    unescape(text, true, flags, charset)
}

/// `traverse_for_entities`.
fn unescape(text: &[u8], all: bool, flags: i64, charset: Charset) -> Cow<'_, [u8]> {
    let Some(first) = memchr(b'&', text) else {
        return Cow::Borrowed(text);
    };
    let mut decoded = Vec::with_capacity(text.len() + 16);
    decoded.extend_from_slice(&text[..first]);
    let mut at = first;
    while at < text.len() {
        let rest = &text[at..];
        let Some(found) = memchr(b'&', rest) else {
            decoded.extend_from_slice(rest);
            break;
        };
        decoded.extend_from_slice(&rest[..found]);
        at += found;
        if text.len() - at < 4 {
            decoded.extend_from_slice(&text[at..]);
            break;
        }
        match decode_entity(&text[at..], all, flags, charset, &mut decoded) {
            Some(taken) => at += taken,
            None => {
                decoded.push(b'&');
                at += 1;
            }
        }
    }

    Cow::Owned(decoded)
}

/// Writes what the entity `text` starts with stands for, and gives the bytes it took. An entity that must stay is
/// written as it is.
fn decode_entity(text: &[u8], all: bool, flags: i64, charset: Charset, decoded: &mut Vec<u8>) -> Option<usize> {
    let document = flags & DOCUMENT;
    let (code, second, end) = if text[1] == b'#' {
        let (code, length) = numeric(&text[2..])?;
        if !all && basic_entity(ENT_XML1, code).is_none() {
            return None;
        }
        if !allowed(code, document) || (document == ENT_HTML5 && code == 0x0D) {
            return None;
        }
        (code, 0, 2 + length)
    } else {
        let window = &text[1..text.len().min(LONGEST_NAME + 2)];
        let length = memchr(b';', window).filter(|&length| length > 0)?;
        let name = &window[..length];
        let (code, second) = named(all, flags, name)
            .or_else(|| (document == ENT_XHTML && name == b"apos").then_some((u32::from(b'\''), 0)))?;
        (code, second, 1 + length)
    };
    let stays = |decoded: &mut Vec<u8>| {
        decoded.extend_from_slice(&text[..end]);

        Some(end)
    };
    if (code == u32::from(b'\'') && flags & SINGLE_QUOTE == 0) || (code == u32::from(b'"') && flags & DOUBLE_QUOTE == 0)
    {
        return stays(decoded);
    }
    if charset == Charset::Utf8 {
        for code in [code, second].into_iter().filter(|&code| code != 0).chain((code == 0).then_some(0)) {
            let mut bytes = [0; 4];
            let written = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER).encode_utf8(&mut bytes);
            decoded.extend_from_slice(written.as_bytes());
        }
    } else {
        match from_unicode(code, charset) {
            Some(byte) if second == 0 => decoded.push(byte),
            _ => return stays(decoded),
        }
    }

    Some(end + 1)
}

/// The byte a charset other than UTF-8 writes a code point as, `map_from_unicode`.
fn from_unicode(code: u32, charset: Charset) -> Option<u8> {
    let low = |limit: u32| (code <= limit).then_some(code as u8);
    match charset {
        Charset::Utf8 => None,
        Charset::Latin1 => low(0xFF),
        Charset::Cyrillic => match code {
            0..=0xA0 | 0xAD => Some(code as u8),
            0x2116 => Some(0xF0),
            0xA7 => Some(0xFD),
            0x040D | 0x0450 | 0x045D => None,
            0x0401..=0x045F => Some((code - 0x360) as u8),
            _ => None,
        },
        Charset::Latin9 if code < 0xA4 || (0xBF..=0xFF).contains(&code) => Some(code as u8),
        Charset::Windows1252 if code <= 0x7F || (0xA0..=0xFF).contains(&code) => Some(code as u8),
        Charset::MacRoman if code == 0x7F => None,
        Charset::MacRoman | Charset::Windows1251 | Charset::Koi8r | Charset::Dos866 if code <= 0x7F => low(0x7F),
        Charset::Latin9
        | Charset::Windows1252
        | Charset::MacRoman
        | Charset::Windows1251
        | Charset::Koi8r
        | Charset::Dos866 => {
            let mut count = 0;
            // SAFETY: the charset has a table of `count` entries.
            let first = unsafe { sharp_html_from_unicode(charset as c_int, &raw mut count) };
            // SAFETY: the table holds `count` entries.
            let table = unsafe { std::slice::from_raw_parts(first, count) };
            let at = table.binary_search_by_key(&code, |entry| u32::from(entry.code)).ok()?;

            Some(table[at].byte).filter(|&byte| byte != 0)
        }
        Charset::ShiftJis | Charset::EucJp => {
            (0x20..=0x7D).contains(&code).then_some(code as u8).filter(|&b| b != 0x5C)
        }
        Charset::Big5 | Charset::Big5Hkscs | Charset::Gb2312 => (0x20..=0x7D).contains(&code).then_some(code as u8),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn written(text: &[u8], is_utf8: bool) -> Vec<u8> {
        let mut escaped = Vec::with_capacity(escaped_length(text));
        // SAFETY: there is room for as many bytes as the text takes.
        let length = unsafe { write_escaped(text, is_utf8, escaped.as_mut_ptr()) };
        // SAFETY: each of them is written.
        unsafe { escaped.set_len(length) };

        escaped
    }

    #[test]
    fn a_text_is_written_as_htmlspecialchars_gives_it() {
        let by_default =
            |text: &[u8]| htmlspecialchars(text, ENT_QUOTES | ENT_SUBSTITUTE, None, true, &mut |_| {}).into_owned();
        let words: [&[u8]; 9] =
            [b"&", b"<", b">", b"\"", b"'", b"%=?#!", "\u{e9}".as_bytes(), "\u{20ac}".as_bytes(), b""];
        for length in 0..40 {
            for at in 0..=length {
                for word in words {
                    let mut text = vec![b'a'; length];
                    text.splice(at..at, [word, &b"b"[..at % 2], word].concat());

                    assert_eq!(written(&text, true), by_default(&text));
                    assert_eq!(written(&text, false), by_default(&text));
                    assert_eq!(escaped_length(&text), by_default(&text).len());
                }
                let mut text = vec![b'<'; length];
                text.insert(at, 0xC3);
                assert_eq!(written(&text, false), by_default(&text));
            }
        }
    }
}
