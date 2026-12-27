//! ext/mbstring: PHP's functions of text in an encoding, over PHP's own libmbfl, which converts every encoding.

use std::borrow::Cow;
use std::cell::Cell;
use std::cell::OnceCell;
use std::cell::RefCell;
use std::collections::HashSet;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_uint;
use std::ffi::c_void;

use memchr::memchr_iter;
use memchr::memmem;

use crate::DEPRECATION;
use crate::Warn;
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::value::Chars;
use crate::value::Key;
use crate::value::Text;

mod mime;

pub use mime::mb_decode_mimeheader;
pub use mime::mb_encode_mimeheader;

/// PHP's `ValueError` of this extension, whose message names what it was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueError(pub String);

/// `MB_CASE_UPPER`, the first of PHP's case modes, up to `MB_CASE_FOLD_SIMPLE`, 7.
pub const MB_CASE_UPPER: i64 = 0;
pub const MB_CASE_LOWER: i64 = 1;
pub const MB_CASE_TITLE: i64 = 2;
pub const MB_CASE_FOLD: i64 = 3;
pub const MB_CASE_FOLD_SIMPLE: i64 = 7;
const CASE_MODES: i64 = 8;

const STR_PAD_LEFT: i64 = 0;
const STR_PAD_RIGHT: i64 = 1;
const STR_PAD_BOTH: i64 = 2;

const BAD_INPUT: u32 = u32::MAX;
const FIXED_WIDTH: c_uint = 1 | 2 | 4;

const SUBSTITUTE_NONE: c_uint = 0;
const SUBSTITUTE_CHAR: c_uint = 1;
const SUBSTITUTE_LONG: c_uint = 2;
const SUBSTITUTE_ENTITY: c_uint = 3;
/// Writes a byte UTF-8 never holds where the text was broken, so that a search matches no real character there.
const SUBSTITUTE_BAD_UTF8: c_uint = 4;

const UTF8_FAMILY: c_int = 1;
const UTF8_ITSELF: c_int = 2;
const MAC_JAPANESE: c_int = 4;
const NO_CODE_POINTS: c_int = 8;

/// libmbfl's `mbfl_encoding`.
#[repr(C)]
pub(crate) struct Encoding {
    number: c_int,
    name: *const c_char,
    mime_name: *const c_char,
    aliases: *const *const c_char,
    lengths: *const u8,
    flag: c_uint,
    input_filter: *const c_void,
    output_filter: *const c_void,
    to_wchar: unsafe extern "C" fn(*mut *const u8, *mut usize, *mut u32, usize, *mut c_uint) -> usize,
    from_wchar: unsafe extern "C" fn(*mut u32, usize, *mut c_void, bool),
    check: Option<unsafe extern "C" fn(*const u8, usize) -> bool>,
    cut: Option<unsafe extern "C" fn(*const u8, usize, usize, *const u8) -> *mut ZendString>,
}

#[repr(C)]
struct ZendString {
    refcount: u32,
    type_info: u32,
    hash: u64,
    length: usize,
    bytes: [u8; 0],
}

#[repr(C)]
struct MbflString {
    encoding: &'static Encoding,
    bytes: *const u8,
    length: usize,
}

unsafe extern "C" {
    static mbfl_encoding_utf8: Encoding;
    fn mbfl_name2encoding(name: *const c_char) -> Option<&'static Encoding>;
    fn mbfl_get_supported_encodings() -> *const *const Encoding;
    fn mbfl_strcut(text: *mut MbflString, result: *mut MbflString, from: usize, length: usize) -> *mut MbflString;
    fn mb_fast_convert(
        input: *const u8,
        length: usize,
        from: &Encoding,
        to: &Encoding,
        substitute: u32,
        mode: c_uint,
        errors: *mut c_uint,
    ) -> *mut ZendString;
    fn sharp_mb_ended(to: &Encoding) -> *mut ZendString;
    fn php_unicode_convert_case(
        case_mode: c_int,
        text: *const u8,
        length: usize,
        from: &Encoding,
        to: &Encoding,
        mode: c_int,
        substitute: u32,
    ) -> *mut ZendString;
    fn sharp_mb_kind(encoding: &Encoding) -> c_int;
    fn sharp_mb_case_utf8(mode: c_int, text: *const u8, length: usize, out: *mut u8) -> usize;
    fn sharp_mb_buf_bytes(buffer: *const c_void, length: *mut usize) -> *const u8;
    fn sharp_mb_buf_state(buffer: *const c_void) -> c_uint;
    fn sharp_mb_buf_rewind(buffer: *mut c_void, length: usize, state: c_uint);
    fn sharp_mb_buf_new(size: usize, substitute: u32, mode: c_uint) -> *mut c_void;
    fn sharp_mb_buf_append(buffer: *mut c_void, bytes: *const u8, length: usize);
    fn sharp_mb_buf_finish(buffer: *mut c_void) -> *mut ZendString;
    fn sharp_mb_width(codes: *const u32, count: usize) -> usize;
    fn sharp_mb_demerits(codes: *const u32, count: usize, strict: bool, demerits: *mut u64) -> bool;
}

/// What a program may set, which PHP keeps for each request.
#[derive(Clone, Copy)]
struct Settings {
    internal: Option<&'static Encoding>,
    mode: c_uint,
    substitute: u32,
    output: Option<&'static [u8]>,
    identified: bool,
}

thread_local! {
    static SETTINGS: Cell<Settings> =
        const {
            Cell::new(Settings {
                internal: None,
                mode: SUBSTITUTE_CHAR,
                substitute: '?' as u32,
                output: None,
                identified: false,
            })
        };
}

fn settings() -> Settings {
    SETTINGS.get()
}

pub(crate) fn utf8() -> &'static Encoding {
    // SAFETY: a constant of libmbfl.
    unsafe { &mbfl_encoding_utf8 }
}

/// A name `lookup` was given, with how long it is, and the encoding it names.
type Named = ([u8; 24], usize, Option<&'static Encoding>);

thread_local! {
    static LAST_NAMED: Cell<Named> = const { Cell::new(([0; 24], 0, None)) };
}

/// libmbfl's encoding of a name, which C reads to its first NUL.
pub(crate) fn lookup(name: &[u8]) -> Option<&'static Encoding> {
    if name == b"UTF-8" {
        return Some(utf8());
    }
    // libmbfl reads its names one by one, and a program names the same encoding call after call.
    let (last, length, found) = LAST_NAMED.get();
    if found.is_some() && name == &last[..length] {
        return found;
    }
    let found = searched(name);
    if let Some(named) = last.get(..name.len()).map(|_| name).filter(|_| found.is_some()) {
        let mut last = [0; 24];
        last[..named.len()].copy_from_slice(named);
        LAST_NAMED.set((last, named.len(), found));
    }

    found
}

fn searched(name: &[u8]) -> Option<&'static Encoding> {
    let mut ended = [0; 64];
    let name = &name[..memchr::memchr(0, name).unwrap_or(name.len())];
    // No encoding's name is as long as this.
    ended.get_mut(..name.len().min(63))?.copy_from_slice(&name[..name.len().min(63)]);
    if name.len() > 63 {
        return None;
    }
    // SAFETY: the name ends in NUL.
    unsafe { mbfl_name2encoding(ended.as_ptr().cast()) }
}

/// The text of a C string of libmbfl's tables.
fn constant(text: *const c_char) -> &'static [u8] {
    // SAFETY: the tables' strings end in NUL and live as long as the program.
    unsafe { CStr::from_ptr(text) }.to_bytes()
}

impl Encoding {
    fn kind(&self) -> c_int {
        // SAFETY: the function reads the encoding alone.
        unsafe { sharp_mb_kind(self) }
    }

    /// Whether it encodes characters, which `pass`, `BASE64` and the like do not.
    pub(crate) fn converts(&self) -> bool {
        self.number > 5
    }

    pub(crate) fn is(&self, other: &Encoding) -> bool {
        self.number == other.number
    }

    /// The bytes each character takes where every one takes as many, else 0.
    pub(crate) fn width(&self) -> usize {
        (self.flag & FIXED_WIDTH) as usize
    }

    /// The bytes a character takes by its first byte, for an encoding that says so.
    pub(crate) fn lengths(&self) -> Option<&'static [u8; 256]> {
        // SAFETY: a table of an encoding holds a length for each byte.
        unsafe { self.lengths.cast::<[u8; 256]>().as_ref() }
    }

    /// Reads the text in chunks of code points, as PHP's loops over `to_wchar` do. `each` gets a chunk and whether it
    /// was the last, and says whether to go on.
    pub(crate) fn decode(&self, text: &[u8], mut each: impl FnMut(&mut [u32], bool) -> bool) {
        let mut codes = [0; 128];
        let mut input = text.as_ptr();
        let mut left = text.len();
        let mut state = 0;
        while left != 0 {
            // SAFETY: the converter reads `left` bytes from `input` and writes at most 128 code points.
            let count =
                unsafe { (self.to_wchar)(&raw mut input, &raw mut left, codes.as_mut_ptr(), 128, &raw mut state) };
            if !each(&mut codes[..count], left == 0) {
                return;
            }
        }
    }
}

/// Bytes a converter writes, in libmbfl's buffer.
struct Output {
    buffer: *mut c_void,
}

impl Output {
    /// The bytes written so far.
    fn bytes(&self) -> &[u8] {
        let mut length = 0;
        // SAFETY: the buffer is live, and gives where its bytes are and how many.
        let bytes = unsafe { sharp_mb_buf_bytes(self.buffer, &raw mut length) };
        // SAFETY: the bytes live until the buffer is written to or freed, which needs `&mut self`.
        unsafe { std::slice::from_raw_parts(bytes, length) }
    }

    /// How many bytes are written, and the state the encoder is in, which `rewind` takes back.
    fn mark(&self) -> (usize, c_uint) {
        // SAFETY: the buffer is live.
        let state = unsafe { sharp_mb_buf_state(self.buffer) };

        (self.bytes().len(), state)
    }

    fn rewind(&mut self, (length, state): (usize, c_uint)) {
        // SAFETY: the length is one the buffer has written.
        unsafe { sharp_mb_buf_rewind(self.buffer, length, state) };
    }

    fn new(size: usize) -> Self {
        let settings = settings();
        // SAFETY: the buffer is freed by `finish`.
        Self { buffer: unsafe { sharp_mb_buf_new(size, settings.substitute, settings.mode) } }
    }

    fn write(&mut self, encoding: &Encoding, codes: &mut [u32], end: bool) {
        // SAFETY: the converter reads the codes and writes into the buffer.
        unsafe { (encoding.from_wchar)(codes.as_mut_ptr(), codes.len(), self.buffer, end) };
    }

    fn append(&mut self, bytes: &[u8]) {
        // SAFETY: the function copies the bytes into the buffer.
        unsafe { sharp_mb_buf_append(self.buffer, bytes.as_ptr(), bytes.len()) };
    }

    fn finish(self) -> Vec<u8> {
        // SAFETY: the buffer was not finished yet, and `finish` takes the output.
        taken(unsafe { sharp_mb_buf_finish(self.buffer) })
    }
}

/// The bytes of a `zend_string` of libmbfl, which it frees.
fn taken(string: *mut ZendString) -> Vec<u8> {
    Made(string).to_vec()
}

/// A string libmbfl allocated, which is freed once it is read.
struct Made(*mut ZendString);

impl std::ops::Deref for Made {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: libmbfl gives a string it allocated, holding `length` bytes.
        let string_bytes = unsafe { &raw const (*self.0).bytes };
        // SAFETY: as above.
        let length = unsafe { (*self.0).length };
        // SAFETY: as above.
        unsafe { std::slice::from_raw_parts(string_bytes.cast::<u8>(), length) }
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        // SAFETY: the string came from `malloc`, and nothing else holds it.
        unsafe { libc::free(self.0.cast()) };
    }
}

fn convert(text: &[u8], from: &Encoding, to: &Encoding, mode: c_uint, substitute: u32) -> (Vec<u8>, u32) {
    let mut errors = 0;
    // SAFETY: the converter reads the text and gives a new string.
    let converted = unsafe { mb_fast_convert(text.as_ptr(), text.len(), from, to, substitute, mode, &raw mut errors) };

    (taken(converted), errors)
}

fn change_case(mode: i64, text: &[u8], from: &Encoding, to: &Encoding, substitution: (c_uint, u32)) -> Vec<u8> {
    changed_case(mode, text, from, to, substitution).to_vec()
}

fn changed_case(mode: i64, text: &[u8], from: &Encoding, to: &Encoding, substitution: (c_uint, u32)) -> Made {
    // SAFETY: the converter reads the text and gives a new string.
    let changed = unsafe {
        php_unicode_convert_case(
            mode as c_int,
            text.as_ptr(),
            text.len(),
            from,
            to,
            substitution.0 as c_int,
            substitution.1,
        )
    };

    Made(changed)
}

/// The text in another encoding, where each of its characters is whole and the target holds it.
pub(crate) fn whole(text: &[u8], from: &Encoding, to: &Encoding) -> Option<Vec<u8>> {
    let (converted, errors) = convert(text, from, to, SUBSTITUTE_NONE, 0);

    (errors == 0).then_some(converted)
}

/// The bytes of the code points, without those the encoding can't hold.
pub(crate) fn encoded(codes: &mut [u32], to: &Encoding) -> Vec<u8> {
    let size = codes.len().saturating_mul(to.width().max(1));
    // SAFETY: the buffer is freed by `finish`.
    let mut output = Output { buffer: unsafe { sharp_mb_buf_new(size, 0, SUBSTITUTE_NONE) } };
    output.write(to, codes, true);

    output.finish()
}

/// A name as PHP prints it, which C reads to its first NUL.
fn printed(name: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(&name[..memchr::memchr(0, name).unwrap_or(name.len())])
}

fn unknown(function: &str, argument: u32, parameter: &str, name: &[u8]) -> ValueError {
    ValueError(format!(
        "{function}(): Argument #{argument} (${parameter}) must be a valid encoding, \"{}\" given",
        printed(name)
    ))
}

/// The encoding an `$encoding` argument names, the internal one for null.
#[inline]
fn encoding_of(
    name: Option<&[u8]>,
    function: &str,
    argument: u32,
    warn: &mut Warn<'_>,
) -> Result<&'static Encoding, ValueError> {
    let Some(name) = name else {
        return Ok(settings().internal.unwrap_or_else(utf8));
    };
    // The name every string method passes, which needs no search of libmbfl's table.
    if name == b"UTF-8" {
        WARNED.set(Warned { name: [0; 24], length: 0 });
        return Ok(utf8());
    }

    named(name, function, argument, "encoding", warn)
}

/// The deprecated encoding named last, which PHP does not warn of twice in a row.
#[derive(Clone, Copy)]
struct Warned {
    name: [u8; 24],
    length: usize,
}

thread_local! {
    static WARNED: Cell<Warned> = const { Cell::new(Warned { name: [0; 24], length: 0 }) };
}

fn named(
    name: &[u8],
    function: &str,
    argument: u32,
    parameter: &str,
    warn: &mut Warn<'_>,
) -> Result<&'static Encoding, ValueError> {
    let Some(encoding) = lookup(name) else {
        return Err(unknown(function, argument, parameter, name));
    };
    if encoding.number <= 5 {
        let instead = match constant(encoding.name) {
            b"BASE64" => "Base64 via mbstring is deprecated; use base64_encode/base64_decode",
            b"Quoted-Printable" => {
                "QPrint via mbstring is deprecated; use quoted_printable_encode/quoted_printable_decode"
            }
            b"HTML-ENTITIES" => {
                "HTML entities via mbstring is deprecated; use htmlspecialchars, htmlentities, or \
                 mb_encode_numericentity/mb_decode_numericentity"
            }
            b"UUENCODE" => "Uuencode via mbstring is deprecated; use convert_uuencode/convert_uudecode",
            _ => "",
        };
        if !instead.is_empty() {
            let last = WARNED.get();
            if !last.name[..last.length].eq_ignore_ascii_case(name) {
                warn(&format!("{DEPRECATION}{function}(): Handling {instead} instead"));
            }
            let mut warned = Warned { name: [0; 24], length: name.len().min(24) };
            warned.name[..warned.length].copy_from_slice(&name[..warned.length]);
            WARNED.set(warned);
            return Ok(encoding);
        }
    }
    WARNED.set(Warned { name: [0; 24], length: 0 });

    Ok(encoding)
}

/// The text of a valid UTF-8 string in an encoding of UTF-8's family.
fn as_utf8<'text, T>(text: &'text T, encoding: &Encoding) -> Option<&'text str>
where
    T: Chars + ?Sized,
{
    (encoding.kind() & UTF8_ITSELF != 0).then(|| text.utf8()).flatten()
}

fn length<T>(chars: &T, encoding: &Encoding) -> usize
where
    T: Chars + ?Sized,
{
    let text = chars.chars_bytes();
    if encoding.width() != 0 {
        return text.len() / encoding.width();
    }
    if let Some(valid) = valid_utf8(chars, encoding) {
        return valid.chars().count();
    }
    let mut length = 0;
    encoding.decode(text, |codes, _| {
        length += codes.len();
        true
    });

    length
}

/// The characters of valid UTF-8: the bytes that continue none.
fn code_points(text: &[u8]) -> usize {
    // Counted in bytes of at most 255, which the compiler adds many at a time.
    text.chunks(255)
        .map(|chunk| usize::from(chunk.iter().fold(0, |count, &byte| count + u8::from(byte as i8 >= -64))))
        .sum()
}

/// PHP's `mb_strlen`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_strlen<T>(text: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<i64, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(length(text, encoding_of(encoding, "mb_strlen", 2, warn)?) as i64)
}

/// As much of a UTF-8 text as `characters` of its characters and one more may take, where that much is valid.
fn utf8_head<'text>(text: &'text [u8], characters: usize, encoding: &Encoding) -> Option<&'text str> {
    let end = characters.saturating_add(1).saturating_mul(4);
    if end >= text.len() {
        return as_utf8(text, encoding);
    }
    match std::str::from_utf8(&text[..end]) {
        Ok(head) => as_utf8(head.as_bytes(), encoding),
        // The cut fell within a character.
        Err(error) if error.error_len().is_none() => as_utf8(&text[..error.valid_up_to()], encoding),
        Err(_) => None,
    }
}

/// The text of a valid UTF-8 string, where `encoding` is UTF-8 or one of its family.
#[inline]
fn valid_utf8<'text, T>(text: &'text T, encoding: &Encoding) -> Option<&'text str>
where
    T: Chars + ?Sized,
{
    if std::ptr::eq(encoding, utf8()) { text.utf8() } else { as_utf8(text, encoding) }
}

/// The characters `from..from + count` of valid UTF-8.
fn cut(text: &str, from: usize, count: usize) -> &str {
    let mut starts = text.char_indices().map(|(at, _)| at);
    let Some(start) = starts.nth(from) else {
        return "";
    };
    let end =
        if count == usize::MAX { None } else { count.checked_sub(1).map_or(Some(start), |last| starts.nth(last)) };

    &text[start..end.unwrap_or(text.len())]
}

/// `mb_get_substr`: `count` characters from the `from`th, and all that follow for `usize::MAX`.
fn substring(text: &[u8], from: usize, count: usize, encoding: &Encoding) -> Vec<u8> {
    if count == 0 || (from >= text.len() && encoding.kind() & MAC_JAPANESE == 0) {
        return Vec::new();
    }
    let width = encoding.width();
    if width != 0 {
        let start = from.saturating_mul(width);
        if start >= text.len() {
            return Vec::new();
        }
        let rest = &text[start..];

        return rest[..count.saturating_mul(width).min(rest.len())].to_vec();
    }
    if let Some(text) = utf8_head(text, from.saturating_add(count), encoding) {
        let mut starts = text.char_indices().map(|(at, _)| at);
        let Some(start) = starts.nth(from) else {
            return Vec::new();
        };
        let end = if count == usize::MAX { None } else { starts.nth(count - 1) };

        return text.as_bytes()[start..end.unwrap_or(text.len())].to_vec();
    }

    substring_read(text, from, count, encoding)
}

/// `mb_get_substr_slow`, which writes broken bytes as the substitute character.
fn substring_read(text: &[u8], mut from: usize, mut count: usize, encoding: &Encoding) -> Vec<u8> {
    let mut output = Output::new(count.min(text.len().saturating_sub(from)));
    if count != 0 {
        encoding.decode(text, |codes, last| {
            if from >= codes.len() {
                from -= codes.len();
            } else {
                let needed = (codes.len() - from).min(count);
                let end = last || codes.len() >= count;
                output.write(encoding, &mut codes[from..from + needed], end);
                from = 0;
                count -= needed;
            }
            count != 0
        });
    }

    output.finish()
}

/// PHP's `mb_substr`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know, or a `start` or `length` of the smallest int.
pub fn mb_substr<T>(
    text: &T,
    start: i64,
    count: Option<i64>,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let range = |argument: &str| {
        Err(ValueError(format!("mb_substr(): Argument {argument} must be between {} and {}", i64::MIN + 1, i64::MAX)))
    };
    if start == i64::MIN {
        return range("#2 ($start)");
    }
    if count == Some(i64::MIN) {
        return range("#3 ($length)");
    }
    let encoding = encoding_of(encoding, "mb_substr", 4, warn)?;
    let valid = valid_utf8(text, encoding);
    let total = match valid {
        _ if start >= 0 && count.is_none_or(|count| count >= 0) => 0,
        Some(valid) => valid.chars().count(),
        None => length(text, encoding),
    };
    let from = if start >= 0 { start as usize } else { total.saturating_sub(start.unsigned_abs() as usize) };
    let count = match count {
        None => usize::MAX,
        Some(count) if count >= 0 => count as usize,
        Some(count) => total.saturating_sub(from).saturating_sub(count.unsigned_abs() as usize),
    };

    if let Some(valid) = valid {
        return Ok(cut(valid, from, count).as_bytes().to_vec());
    }

    Ok(substring(text.chars_bytes(), from, count, encoding))
}

/// What a search came to.
enum Found {
    At(usize),
    Nowhere,
    BadOffset,
}

/// `offset_to_pointer_utf8`: the byte where the `offset`th character starts, counted from the end when negative.
fn byte_of(text: &[u8], offset: i64) -> Option<usize> {
    if offset < 0 {
        let mut at = text.len();
        let mut left = offset.unsigned_abs();
        while left != 0 {
            at = at.checked_sub(1)?;
            if text[at] as i8 >= -64 {
                left -= 1;
            }
        }
        return Some(at);
    }
    // SAFETY: UTF-8's table holds a length for each byte.
    let lengths = unsafe { &*utf8().lengths.cast::<[u8; 256]>() };
    let mut at = 0;
    for _ in 0..offset {
        if at >= text.len() {
            return None;
        }
        at += usize::from(lengths[usize::from(text[at])]);
    }

    Some(at.min(text.len()))
}

/// `mb_find_strpos`, over both texts as UTF-8.
fn find(haystack: &[u8], needle: &[u8], encoding: &Encoding, offset: i64, reverse: bool) -> Found {
    let as_search = |text| {
        if encoding.kind() & UTF8_FAMILY != 0 {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(convert(text, encoding, utf8(), SUBSTITUTE_BAD_UTF8, 0).0)
        }
    };
    let (haystack, needle): (Cow<'_, [u8]>, Cow<'_, [u8]>) = (as_search(haystack), as_search(needle));
    let Some(start) = byte_of(&haystack, offset) else {
        return Found::BadOffset;
    };
    if haystack.len() < needle.len() {
        return Found::Nowhere;
    }
    let found = if !reverse {
        crate::string::find(&haystack[start..], &needle).map(|at| start + at)
    } else if offset >= 0 {
        memmem::rfind(&haystack[start..], &needle).map(|at| start + at)
    } else {
        let needle_length = code_points(&needle) as i64;
        let end = byte_of(&haystack[start..], needle_length).map_or(haystack.len(), |at| start + at);
        memmem::rfind(&haystack[..end], &needle)
    };

    found.map_or(Found::Nowhere, |at| Found::At(code_points(&haystack[..at])))
}

/// `php_mb_stripos`: [`find`] over both texts with their case folded.
fn find_folded(haystack: &[u8], needle: &[u8], encoding: &Encoding, offset: i64, reverse: bool) -> Found {
    let fold = |text| changed_case(MB_CASE_FOLD_SIMPLE, text, encoding, utf8(), (SUBSTITUTE_BAD_UTF8, 0));

    find(&fold(haystack), &fold(needle), utf8(), offset, reverse)
}

fn position(found: Found, function: &str) -> Result<Option<i64>, ValueError> {
    match found {
        Found::At(at) => Ok(Some(at as i64)),
        Found::Nowhere => Ok(None),
        Found::BadOffset => {
            Err(ValueError(format!("{function}(): Argument #3 ($offset) must be contained in argument #1 ($haystack)")))
        }
    }
}

macro_rules! position_functions {
    ($($name:ident: $search:ident, $reverse:literal;)+) => {$(
        #[doc = concat!("PHP's `", stringify!($name), "`, `None` where it returns false.")]
        ///
        /// # Errors
        ///
        /// Returns PHP's `ValueError` for an encoding PHP does not know, or an offset outside the haystack.
        pub fn $name<T>(
            haystack: &T,
            needle: &[u8],
            offset: i64,
            encoding: Option<&[u8]>,
            warn: &mut Warn<'_>,
        ) -> Result<Option<i64>, ValueError>
        where
            T: Chars + ?Sized,
        {
            let encoding = encoding_of(encoding, stringify!($name), 4, warn)?;
            let haystack = haystack.chars_bytes();

            position($search(haystack, needle, encoding, offset, $reverse), stringify!($name))
        }
    )+};
}

position_functions! {
    mb_strpos: find, false;
    mb_strrpos: find, true;
    mb_stripos: find_folded, false;
    mb_strripos: find_folded, true;
}

macro_rules! part_functions {
    ($($name:ident: $search:ident, $reverse:literal, $folded:literal;)+) => {$(
        #[doc = concat!("PHP's `", stringify!($name), "`, `None` where it returns false.")]
        ///
        /// # Errors
        ///
        /// Returns PHP's `ValueError` for an encoding PHP does not know.
        pub fn $name<T>(
            chars: &T,
            needle: &[u8],
            before_needle: bool,
            encoding: Option<&[u8]>,
            warn: &mut Warn<'_>,
        ) -> Result<Option<Vec<u8>>, ValueError>
        where
            T: Chars + ?Sized,
        {
            let encoding = encoding_of(encoding, stringify!($name), 4, warn)?;
            let haystack = chars.chars_bytes();
            let valid = as_utf8(chars, encoding);
            // A UTF-8 needle starts a character of a UTF-8 haystack wherever it is in it, so no character is counted.
            if !$folded && valid.is_some() && std::str::from_utf8(needle).is_ok() {
                let found = if $reverse {
                    memmem::rfind(haystack, needle)
                } else {
                    crate::string::find(haystack, needle)
                };

                return Ok(found.map(|at| {
                    if before_needle { haystack[..at].to_vec() } else { haystack[at..].to_vec() }
                }));
            }
            let Found::At(at) = $search(haystack, needle, encoding, 0, $reverse) else {
                return Ok(None);
            };
            // A string keeps whether it is UTF-8, so its part is cut with no second check.
            if let Some(valid) = valid {
                let (from, count) = if before_needle { (0, at) } else { (at, usize::MAX) };

                return Ok(Some(cut(valid, from, count).as_bytes().to_vec()));
            }

            Ok(Some(if before_needle {
                substring(haystack, 0, at, encoding)
            } else {
                substring(haystack, at, usize::MAX, encoding)
            }))
        }
    )+};
}

part_functions! {
    mb_strstr: find, false, false;
    mb_strrchr: find, true, false;
    mb_stristr: find_folded, false, true;
    mb_strrichr: find_folded, true, true;
}

/// PHP's `mb_substr_count`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty needle, or an encoding PHP does not know.
pub fn mb_substr_count<T>(
    chars: &T,
    needle: &[u8],
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<i64, ValueError>
where
    T: Chars + ?Sized,
{
    let empty = || ValueError("mb_substr_count(): Argument #2 ($needle) must not be empty".to_owned());
    let haystack = chars.chars_bytes();
    if needle.is_empty() {
        return Err(empty());
    }
    let encoding = encoding_of(encoding, "mb_substr_count", 3, warn)?;
    let family = encoding.kind() & UTF8_FAMILY != 0;
    let searched = |text, valid: bool| {
        if valid { Cow::Borrowed(text) } else { Cow::Owned(convert(text, encoding, utf8(), SUBSTITUTE_BAD_UTF8, 0).0) }
    };
    let haystack: Cow<'_, [u8]> = searched(haystack, as_utf8(chars, encoding).is_some());
    let needle: Cow<'_, [u8]> = searched(needle, as_utf8(needle, encoding).is_some());
    // Bytes may convert to no code point at all, such as an escape sequence.
    if !family && needle.is_empty() {
        return Err(empty());
    }

    // memchr counts one byte's places many at a time.
    let count = match *needle {
        [byte] => memchr_iter(byte, &haystack).count(),
        _ => memmem::find_iter(&haystack, &needle).count(),
    };

    Ok(count as i64)
}

/// PHP's `mb_str_split`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1 or too large, or an encoding PHP does not know.
pub fn mb_str_split(
    text: &[u8],
    length: i64,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Array, ValueError> {
    let refused = |why: &str| Err(ValueError(format!("mb_str_split(): Argument #2 ($length) {why}")));
    if length <= 0 {
        return refused("must be greater than 0");
    }
    if length > i64::from(u32::MAX / 4) {
        return refused("is too large");
    }
    let size = (length as usize).min(text.len());
    let encoding = encoding_of(encoding, "mb_str_split", 3, warn)?;
    let mut parts = Array::new();
    if text.is_empty() {
        return Ok(parts);
    }
    if encoding.width() != 0 {
        for part in text.chunks(encoding.width() * size) {
            parts.push(Mixed::text(part));
        }
    } else if let Some(lengths) = encoding.lengths() {
        let mut listed = Vec::with_capacity(text.len() / size + 1);
        let mut at = 0;
        while at < text.len() {
            let start = at;
            for _ in 0..size {
                if at >= text.len() {
                    break;
                }
                at += usize::from(lengths[usize::from(text[at])]);
            }
            at = at.min(text.len());
            listed.push(part_of(&text[start..at]));
        }
        parts = Array::list(listed);
    } else {
        let mut held = 0;
        let mut output: Option<Output> = None;
        encoding.decode(text, |codes, last| {
            let mut at = 0;
            if held != 0
                && let Some(open) = &mut output
            {
                if codes.len() >= size - held {
                    open.write(encoding, &mut codes[..size - held], true);
                    at = size - held;
                    held = 0;
                    push_part(&mut parts, output.take());
                } else {
                    held += codes.len();
                    open.write(encoding, codes, last);
                    return true;
                }
            }
            while at < codes.len() {
                let mut open = Output::new(size);
                if codes.len() - at >= size {
                    open.write(encoding, &mut codes[at..at + size], true);
                    at += size;
                    parts.push(Mixed::text(&open.finish()));
                } else {
                    held = codes.len() - at;
                    open.write(encoding, &mut codes[at..], last);
                    output = Some(open);
                    break;
                }
            }
            true
        });
        // A part the text ended within.
        if held != 0 {
            push_part(&mut parts, output.take());
        }
    }

    Ok(parts)
}

thread_local! {
    /// A `string` of each byte, which every part of one byte shares, as PHP interns them.
    static BYTES: [Text; 256] = std::array::from_fn(|byte| Text::new(vec![byte as u8]));
}

fn part_of(bytes: &[u8]) -> Mixed {
    match bytes {
        &[byte] => Mixed::String(BYTES.with(|held| held[usize::from(byte)].clone())),
        bytes => Mixed::text(bytes),
    }
}

fn push_part(parts: &mut Array, part: Option<Output>) {
    if let Some(part) = part {
        parts.push(Mixed::text(&part.finish()));
    }
}

/// PHP's `mb_convert_case`, with `php_unicode_convert_case` itself.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a mode that is no `MB_CASE_*`, or an encoding PHP does not know.
pub fn mb_convert_case<T>(
    text: &T,
    mode: i64,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let encoding = encoding_of(encoding, "mb_convert_case", 3, warn)?;
    if !(0..CASE_MODES).contains(&mode) {
        return Err(ValueError(
            "mb_convert_case(): Argument #2 ($mode) must be one of the MB_CASE_* constants".to_owned(),
        ));
    }

    Ok(cased(mode, text, encoding))
}

fn cased<T>(mode: i64, chars: &T, encoding: &Encoding) -> Vec<u8>
where
    T: Chars + ?Sized,
{
    let text = chars.chars_bytes();
    if let Some(valid) = valid_utf8(chars, encoding) {
        // ASCII changes byte by byte.
        if valid.is_ascii() {
            match mode {
                MB_CASE_UPPER | 4 => return text.to_ascii_uppercase(),
                MB_CASE_LOWER | 5 | MB_CASE_FOLD | MB_CASE_FOLD_SIMPLE => return text.to_ascii_lowercase(),
                _ => {}
            }
        }
        let mut changed = Vec::with_capacity(3 * text.len());
        // SAFETY: the text is valid UTF-8, and the buffer holds 3 bytes for each of it.
        let length = unsafe { sharp_mb_case_utf8(mode as c_int, text.as_ptr(), text.len(), changed.as_mut_ptr()) };
        if length != usize::MAX {
            // SAFETY: the function wrote `length` bytes.
            unsafe { changed.set_len(length) };
            return changed;
        }
    }
    let settings = settings();

    change_case(mode, text, encoding, encoding, (settings.mode, settings.substitute))
}

/// PHP's `mb_strtoupper`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_strtoupper<T>(text: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(MB_CASE_UPPER, text, encoding_of(encoding, "mb_strtoupper", 2, warn)?))
}

/// PHP's `mb_strtolower`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_strtolower<T>(text: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(cased(MB_CASE_LOWER, text, encoding_of(encoding, "mb_strtolower", 2, warn)?))
}

fn first_cased<T>(mode: i64, chars: &T, encoding: &Encoding) -> Vec<u8>
where
    T: Chars + ?Sized,
{
    let text = chars.chars_bytes();
    if let Some(valid) = valid_utf8(chars, encoding) {
        let Some(first) = valid.chars().next() else {
            return Vec::new();
        };
        if first.is_ascii() {
            let mut changed = text.to_vec();
            if let Some(head) = changed.first_mut() {
                *head = if mode == MB_CASE_LOWER { head.to_ascii_lowercase() } else { head.to_ascii_uppercase() };
            }
            return changed;
        }
        let (head, rest) = text.split_at(first.len_utf8());
        let mut changed = cased(mode, head, encoding);
        changed.extend_from_slice(rest);
        return changed;
    }
    let first = substring(text, 0, 1, encoding);
    let head = cased(mode, &first, encoding);
    if first == head {
        return text.to_vec();
    }

    [head, substring(text, 1, usize::MAX, encoding)].concat()
}

/// PHP's `mb_ucfirst`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_ucfirst<T>(text: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(MB_CASE_TITLE, text, encoding_of(encoding, "mb_ucfirst", 2, warn)?))
}

/// PHP's `mb_lcfirst`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_lcfirst<T>(text: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    Ok(first_cased(MB_CASE_LOWER, text, encoding_of(encoding, "mb_lcfirst", 2, warn)?))
}

/// `trim_each_wchar`: cuts the characters `trimmed` says from the start, the end or both.
fn trim_each(text: &[u8], trimmed: impl Fn(u32) -> bool, mut start: bool, end: bool, encoding: &Encoding) -> Vec<u8> {
    let (mut left, mut right, mut total) = (0, 0, 0);
    encoding.decode(text, |codes, _| {
        total += codes.len();
        for &mut code in codes {
            if trimmed(code) {
                left += usize::from(start);
                right += usize::from(end);
            } else {
                start = false;
                right = 0;
            }
        }
        true
    });
    if left == 0 && right == 0 {
        return text.to_vec();
    }

    substring(text, left, total.wrapping_sub(right + left), encoding)
}

/// [`trim_each`] of valid UTF-8, which reads only what it takes off.
#[inline(always)]
fn trim_valid(text: &str, trimmed: impl Fn(char) -> bool, start: bool, end: bool) -> Vec<u8> {
    let text = if start { text.trim_start_matches(&trimmed) } else { text };
    let text = if end { text.trim_end_matches(&trimmed) } else { text };

    text.as_bytes().to_vec()
}

#[inline(always)]
fn trim<T>(chars: &T, characters: Option<&[u8]>, start: bool, end: bool, encoding: &Encoding) -> Vec<u8>
where
    T: Chars + ?Sized,
{
    let text = chars.chars_bytes();
    let Some(characters) = characters else {
        // `TRIMMED`, as one test.
        let default = |code| {
            // Whitespace is below '!' or above '~' alone, so most characters take one test.
            if code < 0x85 {
                code <= 0x20 && matches!(code, 0x20 | 0x09..=0x0D | 0x00)
            } else {
                matches!(
                    code,
                    0x85 | 0xA0 | 0x1680 | 0x180E | 0x2000..=0x200A | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000
                )
            }
        };
        return match valid_utf8(chars, encoding) {
            Some(valid) => trim_valid(valid, |character| default(u32::from(character)), start, end),
            None => trim_each(text, default, start, end, encoding),
        };
    };
    let mut wanted = HashSet::new();
    let mut read = false;
    encoding.decode(characters, |codes, _| {
        // A first chunk of 4 characters or fewer is all PHP takes.
        let only = !read && codes.len() <= 4;
        read = true;
        wanted.extend(codes.iter().copied());
        !only
    });
    if !read {
        return text.to_vec();
    }

    match valid_utf8(chars, encoding) {
        Some(valid) => trim_valid(valid, |character| wanted.contains(&u32::from(character)), start, end),
        None => trim_each(text, |code| wanted.contains(&code), start, end, encoding),
    }
}

macro_rules! trim_functions {
    ($($name:ident: $start:literal, $end:literal;)+) => {$(
        #[doc = concat!("PHP's `", stringify!($name), "`.")]
        ///
        /// # Errors
        ///
        /// Returns PHP's `ValueError` for an encoding PHP does not know.
        #[inline]
        pub fn $name<T>(
            text: &T,
            characters: Option<&[u8]>,
            encoding: Option<&[u8]>,
            warn: &mut Warn<'_>,
        ) -> Result<Vec<u8>, ValueError>
        where
            T: Chars + ?Sized,
        {
            let encoding = encoding_of(encoding, stringify!($name), 3, warn)?;

            Ok(trim(text, characters, $start, $end, encoding))
        }
    )+};
}

trim_functions! {
    mb_trim: true, true;
    mb_ltrim: true, false;
    mb_rtrim: false, true;
}

/// `bytes`, `times` over, at the end of `onto`, copying twice as much each time.
fn repeat_onto(onto: &mut Vec<u8>, bytes: &[u8], times: usize) {
    if times == 0 {
        return;
    }
    let (start, whole) = (onto.len(), bytes.len() * times);
    onto.extend_from_slice(bytes);
    while onto.len() - start < whole {
        let held = onto.len() - start;
        onto.extend_from_within(start..start + held.min(whole - held));
    }
}

/// PHP's `mb_str_pad`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty pad, a pad type that is none of `STR_PAD_*`, or an encoding PHP does not
/// know.
pub fn mb_str_pad<T>(
    chars: &T,
    width: i64,
    pad: &[u8],
    pad_type: i64,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError>
where
    T: Chars + ?Sized,
{
    let encoding = encoding_of(encoding, "mb_str_pad", 5, warn)?;
    let held = length(chars, encoding);
    let text = chars.chars_bytes();
    if width < 0 || width as u64 <= held as u64 {
        return Ok(text.to_vec());
    }
    let empty = || ValueError("mb_str_pad(): Argument #3 ($pad_string) must not be empty".to_owned());
    if pad.is_empty() {
        return Err(empty());
    }
    if !(STR_PAD_LEFT..=STR_PAD_BOTH).contains(&pad_type) {
        return Err(ValueError(
            "mb_str_pad(): Argument #4 ($pad_type) must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH".to_owned(),
        ));
    }
    let pad_length = length(pad, encoding);
    if pad_length == 0 {
        return Err(empty());
    }
    let padding = width as usize - held;
    let (left, right) = match pad_type {
        STR_PAD_RIGHT => (0, padding),
        STR_PAD_LEFT => (padding, 0),
        _ => (padding / 2, padding - padding / 2),
    };
    let rest_left = substring(pad, 0, left % pad_length, encoding);
    let rest_right = substring(pad, 0, right % pad_length, encoding);
    let mut padded = Vec::with_capacity(text.len() + (left / pad_length + right / pad_length + 2) * pad.len());
    repeat_onto(&mut padded, pad, left / pad_length);
    padded.extend_from_slice(&rest_left);
    padded.extend_from_slice(text);
    repeat_onto(&mut padded, pad, right / pad_length);
    padded.extend_from_slice(&rest_right);

    Ok(padded)
}

/// How many columns of a terminal the code points take.
fn columns(codes: &[u32]) -> usize {
    // SAFETY: the function reads the codes and its table.
    unsafe { sharp_mb_width(codes.as_ptr(), codes.len()) }
}

fn display_width(text: &[u8], encoding: &Encoding) -> usize {
    let mut width = 0;
    encoding.decode(text, |codes, _| {
        width += columns(codes);
        true
    });

    width
}

/// PHP's `mb_strwidth`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_strwidth(text: &[u8], encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<i64, ValueError> {
    Ok(display_width(text, encoding_of(encoding, "mb_strwidth", 2, warn)?) as i64)
}

/// `mb_trim_string`: what fits in `width` columns from the `from`th character, and `marker` where not all of it did.
fn fitted(text: &[u8], marker: &[u8], encoding: &Encoding, from: usize, mut width: usize) -> Vec<u8> {
    let (mut left, mut skipped, mut broken, mut over) = (width, from, false, false);
    encoding.decode(text, |codes, _| {
        if codes.len() <= skipped {
            skipped -= codes.len();
            return true;
        }
        let rest = &codes[skipped..];
        let needed = columns(rest);
        broken |= rest.contains(&BAD_INPUT);
        if left < needed {
            over = true;
            return false;
        }
        left -= needed;
        skipped = 0;
        true
    });
    if !over {
        return if broken {
            substring_read(text, from, usize::MAX, encoding)
        } else if from == 0 {
            text.to_vec()
        } else {
            substring(text, from, usize::MAX, encoding)
        };
    }
    let marker_width = display_width(marker, encoding);
    if width <= marker_width {
        return marker.to_vec();
    }
    width -= marker_width;
    let mut output = Output::new(width);
    let mut skipped = from;
    encoding.decode(text, |codes, _| {
        if codes.len() <= skipped {
            skipped -= codes.len();
            return true;
        }
        for at in skipped..codes.len() {
            let needed = columns(&codes[at..=at]);
            if width < needed {
                output.write(encoding, &mut codes[skipped..at], true);
                return false;
            }
            width -= needed;
        }
        output.write(encoding, &mut codes[skipped..], false);
        skipped = 0;
        true
    });
    output.append(marker);

    output.finish()
}

/// PHP's `mb_strimwidth`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `start` or `width` out of range, or an encoding PHP does not know.
pub fn mb_strimwidth(
    text: &[u8],
    start: i64,
    width: i64,
    marker: &[u8],
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError> {
    let encoding = encoding_of(encoding, "mb_strimwidth", 5, warn)?;
    let mut from = start;
    let out_of = |argument: &str| Err(ValueError(format!("mb_strimwidth(): Argument {argument} is out of range")));
    if from != 0 {
        let total = length(text, encoding) as i64;
        if from < 0 {
            from = from.saturating_add(total);
        }
        if from < 0 || from > total {
            return out_of("#2 ($start)");
        }
    }
    let from = from as usize;
    let mut width = width;
    if width < 0 {
        warn(&format!(
            "{DEPRECATION}mb_strimwidth(): passing a negative integer to argument #3 ($width) is deprecated"
        ));
        width = width.saturating_add(display_width(text, encoding) as i64);
        if from > 0 {
            width -= display_width(&substring(text, 0, from, encoding), encoding) as i64;
        }
        if width < 0 {
            return out_of("#3 ($width)");
        }
    }

    Ok(fitted(text, marker, encoding, from, width as usize))
}

/// `mb_cut_utf8`: the whole characters in `count` bytes from the start of the one `from` is within.
fn cut_utf8(text: &[u8], from: usize, count: usize) -> &[u8] {
    let continues = |at: usize| text.get(at).is_some_and(|&byte| (byte as i8) < -64);
    let mut start = from;
    while start > 0 && continues(start) {
        start -= 1;
    }
    if count >= text.len() - start {
        return &text[start..];
    }
    let mut end = start + count;
    while end > start && continues(end) {
        end -= 1;
    }

    &text[start..end]
}

/// PHP's `mb_strcut`: a substring by bytes, which starts and ends between characters.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_strcut(
    text: &[u8],
    start: i64,
    length: Option<i64>,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError> {
    let encoding = encoding_of(encoding, "mb_strcut", 4, warn)?;
    let size = text.len() as i64;
    let mut count = length.unwrap_or(size);
    let from = if start < 0 { size.saturating_add(start).max(0) } else { start };
    if count < 0 {
        count = (size - from).saturating_add(count).max(0);
    }
    if from > size || count == 0 {
        return Ok(Vec::new());
    }
    let (from, mut count) = (from as usize, count as usize);
    if std::ptr::eq(encoding, utf8()) {
        return Ok(cut_utf8(text, from, count).to_vec());
    }
    // A converter may read the NUL that ends a PHP string.
    let ended = [text, b"\0"].concat();
    if let Some(cut) = encoding.cut {
        let end = ended[text.len()..].as_ptr();
        // SAFETY: `from` is within the text, which the converter reads to its end.
        return Ok(taken(unsafe { cut(ended.as_ptr(), from, count, end) }));
    }
    let width = encoding.width();
    if width != 0 {
        let from = from & !(width - 1);
        count = count.min(text.len() - from);

        return Ok(text[from..from + (count & !(width - 1))].to_vec());
    }
    if let Some(lengths) = encoding.lengths() {
        // The start of the character a byte is within.
        let boundary = |from: usize, to: usize| {
            let (mut at, mut last) = (from, 0);
            while at < to {
                last = usize::from(lengths[usize::from(ended[at])]);
                at += last;
            }
            if at > to { at - last } else { at }
        };
        let start = boundary(0, from);
        let end = if count >= text.len() - start { text.len() } else { boundary(start, start + count) };

        return Ok(text[start..end].to_vec());
    }
    let mut whole = MbflString { encoding, bytes: ended.as_ptr(), length: text.len() };
    let mut result = MbflString { encoding, bytes: std::ptr::null(), length: 0 };
    // SAFETY: both strings are as libmbfl lays them out, and `from` is within the text.
    let cut = unsafe { mbfl_strcut(&raw mut whole, &raw mut result, from, count) };
    if cut.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: `mbfl_strcut` wrote `length` bytes it allocated.
    let bytes = unsafe { std::slice::from_raw_parts(result.bytes, result.length) }.to_vec();
    // SAFETY: the bytes came from `malloc`, and nothing else holds them.
    unsafe { libc::free(result.bytes.cast_mut().cast()) };

    Ok(bytes)
}

/// PHP's `mb_ord`, `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty text, an encoding PHP does not know, or one of no code points.
#[inline]
pub fn mb_ord<T>(chars: &T, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Option<i64>, ValueError>
where
    T: Chars + ?Sized,
{
    let text = chars.chars_bytes();
    if text.is_empty() {
        return Err(ValueError("mb_ord(): Argument #1 ($string) must not be empty".to_owned()));
    }
    let encoding = encoding_of(encoding, "mb_ord", 2, warn)?;
    if let Some(first) = valid_utf8(chars, encoding).and_then(|valid| valid.chars().next()) {
        return Ok(Some(i64::from(u32::from(first))));
    }
    if encoding.kind() & NO_CODE_POINTS != 0 {
        return Err(ValueError(format!(
            "mb_ord() does not support the \"{}\" encoding",
            String::from_utf8_lossy(constant(encoding.name))
        )));
    }
    let mut codes = [0; 5];
    let mut input = text.as_ptr();
    let mut left = text.len();
    let mut state = 0;
    // SAFETY: the converter writes at most 5 code points.
    let count = unsafe { (encoding.to_wchar)(&raw mut input, &raw mut left, codes.as_mut_ptr(), 5, &raw mut state) };

    Ok((count != 0 && codes[0] != BAD_INPUT).then_some(i64::from(codes[0])))
}

/// PHP's `mb_chr`, `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know, or one of no code points.
#[allow(clippy::big_endian_bytes, reason = "UCS-4BE writes the largest byte first")]
pub fn mb_chr(code: i64, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<Option<Vec<u8>>, ValueError> {
    let encoding = encoding_of(encoding, "mb_chr", 2, warn)?;
    // UTF-8, which every call but a few names, needs no question to libmbfl.
    if std::ptr::eq(encoding, utf8()) {
        let code = u32::try_from(code).ok().and_then(char::from_u32);

        return Ok(code.map(|character| character.encode_utf8(&mut [0; 4]).as_bytes().to_vec()));
    }
    if encoding.kind() & NO_CODE_POINTS != 0 {
        return Err(ValueError(format!(
            "mb_chr() does not support the \"{}\" encoding",
            String::from_utf8_lossy(constant(encoding.name))
        )));
    }
    let Ok(code @ 0..=0x0010_FFFF) = u32::try_from(code) else {
        return Ok(None);
    };
    if encoding.kind() & UTF8_FAMILY != 0 {
        return Ok(char::from_u32(code).map(|character| character.to_string().into_bytes()));
    }
    let Some(ucs4) = lookup(b"UCS-4BE") else {
        return Ok(None);
    };
    let settings = settings();
    let (converted, errors) = convert(&code.to_be_bytes(), ucs4, encoding, settings.mode, settings.substitute);

    Ok((errors == 0).then_some(converted))
}

/// PHP's `mb_encode_numericentity`: each code point a range of `map` holds becomes `&#...;`. A range is its lowest and
/// highest code point, what is added to one and the mask of the sum.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_encode_numericentity(
    text: &[u8],
    map: &[[u32; 4]],
    encoding: Option<&[u8]>,
    hex: bool,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError> {
    let encoding = encoding_of(encoding, "mb_encode_numericentity", 3, warn)?;
    let mut output = Output::new(text.len());
    let mut held = Vec::with_capacity(128);
    encoding.decode(text, |codes, last| {
        held.clear();
        for &mut code in codes {
            let range = map.iter().find(|&&[low, high, ..]| (low..=high).contains(&code));
            let Some(&[_, _, offset, mask]) = range else {
                held.push(code);
                continue;
            };
            let number = code.wrapping_add(offset) & mask;
            let entity = if hex { format!("&#x{number:X};") } else { format!("&#{number};") };
            held.extend(entity.bytes().map(u32::from));
        }
        output.write(encoding, &mut held, last);
        true
    });

    Ok(output.finish())
}

/// PHP's `mb_decode_numericentity`: each `&#...;` whose number less a range's offset is in the range becomes that code
/// point.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_decode_numericentity(
    text: &[u8],
    map: &[[u32; 4]],
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Vec<u8>, ValueError> {
    let encoding = encoding_of(encoding, "mb_decode_numericentity", 3, warn)?;
    let mut codes = Vec::with_capacity(text.len());
    encoding.decode(text, |chunk, _| {
        codes.extend_from_slice(chunk);
        true
    });
    let mut decoded = Vec::with_capacity(codes.len());
    let mut rest = codes.as_slice();
    while let Some(at) = rest.iter().position(|&code| code == u32::from(b'&')) {
        decoded.extend_from_slice(&rest[..at]);
        rest = &rest[at..];
        let (code, taken) = entity(rest, map);
        match code {
            Some(code) => decoded.push(code),
            None => decoded.extend_from_slice(&rest[..taken]),
        }
        rest = &rest[taken..];
    }
    decoded.extend_from_slice(rest);
    let mut output = Output::new(text.len());
    output.write(encoding, &mut decoded, true);

    Ok(output.finish())
}

/// What the codes that start with `&` stand for, and how many of them that takes. None stays as it is written.
fn entity(codes: &[u32], map: &[[u32; 4]]) -> (Option<u32>, usize) {
    let is = |at: usize, wanted: u8| codes.get(at) == Some(&u32::from(wanted));
    if !is(1, b'#') {
        return (None, 1);
    }
    let (start, radix) = if is(2, b'x') { (3, 16) } else { (2, 10) };
    let digit = |code: &u32| char::from_u32(*code).and_then(|code| code.to_digit(radix));
    let digits = codes.get(start..).unwrap_or_default().iter().map_while(digit);
    let count = digits.clone().count();
    let end = start + count;
    let most = if radix == 16 { 8 } else { 10 };
    if count == 0 || count > most {
        return (None, end);
    }
    let value = digits.clone().try_fold(0u32, |value, digit| {
        // A decimal number past 32 bits is no entity.
        (radix == 16 || value <= 0x1999_9999).then(|| value.wrapping_mul(radix).wrapping_add(digit))
    });
    let code = value.and_then(|value| {
        map.iter().find_map(|&[low, high, offset, _]| {
            let code = value.wrapping_sub(offset);

            (low..=high).contains(&code).then_some(code)
        })
    });
    let ended = usize::from(code.is_some() && is(end, b';'));

    (code, end + ended)
}

/// PHP's `mb_scrub`: the text with each broken byte replaced, and the text itself where it is valid UTF-8, which a
/// `string` keeps once checked.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_scrub<'text, T>(
    chars: &'text T,
    encoding: Option<&[u8]>,
    warn: &mut Warn<'_>,
) -> Result<Cow<'text, [u8]>, ValueError>
where
    T: Chars + ?Sized,
{
    let encoding = encoding_of(encoding, "mb_scrub", 2, warn)?;
    let text = chars.chars_bytes();
    if as_utf8(chars, encoding).is_some() {
        return Ok(Cow::Borrowed(text));
    }
    let settings = settings();

    Ok(Cow::Owned(convert(text, encoding, encoding, settings.mode, settings.substitute).0))
}

fn valid<T>(chars: &T, encoding: &Encoding) -> bool
where
    T: Chars + ?Sized,
{
    if as_utf8(chars, encoding).is_some() {
        return true;
    }
    let text = chars.chars_bytes();
    if let Some(check) = encoding.check {
        let ended = [text, b"\0"].concat();
        // SAFETY: the check reads the text.
        return unsafe { check(ended.as_ptr(), text.len()) };
    }
    let mut valid = true;
    encoding.decode(text, |codes, _| {
        valid = !codes.contains(&BAD_INPUT);
        valid
    });

    valid
}

/// `php_mb_check_encoding_recursive`: every string key and value, in arrays within arrays too.
fn all_valid(array: &Array, encoding: &Encoding) -> bool {
    array.iter().all(|(key, value)| {
        (match &key {
            Key::Text(text) => valid(text, encoding),
            Key::Word(_) => true,
        }) && match &value.received() {
            Mixed::String(text) => valid(text, encoding),
            Mixed::Array(deeper) => all_valid(deeper, encoding),
            Mixed::Object(_) | Mixed::Resource(_) => false,
            Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) => true,
            Mixed::Map(_) | Mixed::Set(_) => unreachable!("the value is as plain PHP receives it"),
        }
    })
}

/// PHP's `mb_check_encoding` of a `string` or an array.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_check_encoding(value: &Mixed, encoding: Option<&[u8]>, warn: &mut Warn<'_>) -> Result<bool, ValueError> {
    let encoding = encoding_of(encoding, "mb_check_encoding", 2, warn)?;

    Ok(match &value.clone().received() {
        Mixed::String(text) => valid(text, encoding),
        Mixed::Array(array) => all_valid(array, encoding),
        _ => false,
    })
}

/// PHP's `mb_internal_encoding` with no argument: the name of the encoding the functions take a text to be in.
#[must_use]
pub fn mb_internal_encoding() -> &'static [u8] {
    constant(settings().internal.unwrap_or_else(utf8).name)
}

/// PHP's `mb_internal_encoding` with a name, which sets it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_set_internal_encoding(name: &[u8]) -> Result<(), ValueError> {
    let Some(encoding) = lookup(name) else {
        return Err(unknown("mb_internal_encoding", 1, "encoding", name));
    };
    SETTINGS.set(Settings { internal: Some(encoding), ..settings() });

    Ok(())
}

/// libmbfl's languages: each one's name, its short name, and its other name.
const LANGUAGES: [(&str, &str, &str); 12] = [
    ("uni", "uni", "universal"),
    ("Japanese", "ja", ""),
    ("Korean", "ko", ""),
    ("Simplified Chinese", "zh-cn", ""),
    ("Traditional Chinese", "zh-tw", ""),
    ("English", "en", ""),
    ("German", "de", "Deutsch"),
    ("Russian", "ru", ""),
    ("Ukrainian", "ua", ""),
    ("Armenian", "hy", ""),
    ("Turkish", "tr", ""),
    ("neutral", "neutral", ""),
];

/// The language of a name, a short name or another name, as libmbfl looks one up.
fn language(name: &[u8]) -> Option<&'static str> {
    let is = |held: &str| !held.is_empty() && name.eq_ignore_ascii_case(held.as_bytes());

    LANGUAGES
        .iter()
        .find(|held| is(held.0))
        .or_else(|| LANGUAGES.iter().find(|held| is(held.1)))
        .or_else(|| LANGUAGES.iter().find(|held| is(held.2)))
        .map(|held| held.0)
}

/// PHP's `mb_language` with no name, which `mbstring.language` holds.
#[must_use]
pub fn mb_language() -> &'static str {
    ini::ini_get(b"mbstring.language").and_then(|name| language(&name)).unwrap_or("neutral")
}

/// PHP's `mb_language` with a name, which sets it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a language PHP does not know.
pub fn mb_set_language(name: &[u8]) -> Result<(), ValueError> {
    let found = language(name);
    // PHP's language is neutral after one it does not know. The setting holds every language, so none is refused here.
    let _held = ini::ini_set(b"mbstring.language", if found.is_some() { name } else { b"neutral" });

    found.map(|_| ()).ok_or_else(|| {
        ValueError(format!(
            "mb_language(): Argument #1 ($language) must be a valid language, \"{}\" given",
            printed(name)
        ))
    })
}

/// The encoding `mb_http_input` with no type names: the one of the input `mb_parse_str` took last.
#[must_use]
pub fn mb_http_input() -> Option<&'static [u8]> {
    settings().identified.then_some(b"UTF-8")
}

/// Keeps that a program's input was taken, which is UTF-8.
pub fn took_input() {
    SETTINGS.set(Settings { identified: true, ..settings() });
}

/// PHP's `mb_http_output` with no name.
#[must_use]
pub fn mb_http_output() -> &'static [u8] {
    settings().output.unwrap_or_else(|| constant(utf8().name))
}

/// PHP's `mb_http_output` with a name, which sets it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_set_http_output(name: &[u8]) -> Result<(), ValueError> {
    let found = if name.eq_ignore_ascii_case(b"pass") {
        b"pass"
    } else {
        let Some(encoding) = lookup(name) else {
            return Err(unknown("mb_http_output", 1, "encoding", name));
        };
        constant(encoding.name)
    };
    SETTINGS.set(Settings { output: Some(found), ..settings() });

    Ok(())
}

/// PHP's `mb_substitute_character` with no argument: `none`, `long`, `entity` or the code point.
#[must_use]
pub fn mb_substitute_character() -> Mixed {
    match settings().mode {
        SUBSTITUTE_NONE => Mixed::text(b"none"),
        SUBSTITUTE_LONG => Mixed::text(b"long"),
        SUBSTITUTE_ENTITY => Mixed::text(b"entity"),
        _ => Mixed::Int(i64::from(settings().substitute)),
    }
}

/// PHP's `mb_substitute_character` with a `string` or an int, which sets it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `string` that names no way to substitute, or an int that is no code point.
pub fn mb_set_substitute_character(substitute: &Mixed) -> Result<(), ValueError> {
    let refused =
        |why: &str| ValueError(format!("mb_substitute_character(): Argument #1 ($substitute_character) {why}"));
    let new = match substitute {
        Mixed::String(name) => {
            let mode = [(&b"none"[..], SUBSTITUTE_NONE), (b"long", SUBSTITUTE_LONG), (b"entity", SUBSTITUTE_ENTITY)]
                .into_iter()
                .find(|(known, _)| name.eq_ignore_ascii_case(known))
                .ok_or_else(|| refused("must be \"none\", \"long\", \"entity\" or a valid codepoint"))?
                .1;

            Settings { mode, ..settings() }
        }
        &Mixed::Int(code @ (0..=0xD7FF | 0xE000..=0x0010_FFFF)) => {
            Settings { mode: SUBSTITUTE_CHAR, substitute: code as u32, ..settings() }
        }
        _ => return Err(refused("is not a valid codepoint")),
    };
    SETTINGS.set(new);

    Ok(())
}

/// PHP's `mb_preferred_mime_name`, `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_preferred_mime_name(name: &[u8], warn: &mut Warn<'_>) -> Result<Option<&'static [u8]>, ValueError> {
    let Some(encoding) = lookup(name) else {
        return Err(unknown("mb_preferred_mime_name", 1, "encoding", name));
    };
    let mime = (!encoding.mime_name.is_null()).then(|| constant(encoding.mime_name)).filter(|mime| !mime.is_empty());
    if mime.is_none() {
        warn(&format!("mb_preferred_mime_name(): No MIME preferred name corresponding to \"{}\"", printed(name)));
    }

    Ok(mime)
}

/// PHP's `mb_list_encodings`, one array for each thread, which `mb_detect_encoding` knows again.
#[must_use]
pub fn mb_list_encodings() -> Array {
    thread_local! {
        static ALL: OnceCell<Array> = const { OnceCell::new() };
    }

    ALL.with(|all| all.get_or_init(supported).clone())
}

fn supported() -> Array {
    let mut names = Array::new();
    // SAFETY: libmbfl's list ends with a null.
    let mut entry = unsafe { mbfl_get_supported_encodings() };
    loop {
        // SAFETY: the entry is within the list, and each but the last names an encoding.
        let encoding = unsafe { *entry };
        // SAFETY: the list's entries name encodings, up to the null that ends it.
        let Some(encoding) = (unsafe { encoding.as_ref() }) else {
            return names;
        };
        names.push(Mixed::text(constant(encoding.name)));
        // SAFETY: the entry was not the last.
        entry = unsafe { entry.add(1) };
    }
}

/// PHP's `mb_encoding_aliases`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an encoding PHP does not know.
pub fn mb_encoding_aliases(name: &[u8], warn: &mut Warn<'_>) -> Result<Array, ValueError> {
    let encoding = encoding_of(Some(name), "mb_encoding_aliases", 1, warn)?;
    let mut aliases = Array::new();
    let mut entry = encoding.aliases;
    while !entry.is_null() {
        // SAFETY: the list of aliases ends with a null.
        let alias = unsafe { *entry };
        if alias.is_null() {
            break;
        }
        aliases.push(Mixed::text(constant(alias)));
        // SAFETY: the entry was not the last.
        entry = unsafe { entry.add(1) };
    }

    Ok(aliases)
}

/// The most bytes of an encoding below which PHP takes it for no text, `8bit` and those before it.
const LAST_OF_BYTES: c_int = 8;

thread_local! {
    static DETECT_ORDER: RefCell<Option<Vec<&'static Encoding>>> = const { RefCell::new(None) };
}

/// What PHP tries for `auto`, and by default, in the neutral language.
fn automatic() -> Vec<&'static Encoding> {
    [&b"ASCII"[..], b"UTF-8"].into_iter().filter_map(lookup).collect()
}

fn detect_order() -> Vec<&'static Encoding> {
    DETECT_ORDER.with_borrow(Clone::clone).unwrap_or_else(automatic)
}

/// `php_mb_parse_encoding_list` and `php_mb_parse_encoding_array`: the encodings an argument names, a `string` with
/// commas or an array.
fn encodings_of(
    list: &Mixed,
    function: &str,
    argument: u32,
    parameter: &str,
    warn: &mut Warn<'_>,
) -> Result<Vec<&'static Encoding>, ValueError> {
    let mut names = Vec::new();
    match list {
        Mixed::Array(array) => {
            for (_, value) in array.iter() {
                names.push(text_of(&value, warn).to_vec());
            }
        }
        value => {
            let text = text_of(value, warn);
            let mut text: &[u8] = &text;
            if text.len() > 2 && text.first() == Some(&b'"') && text.last() == Some(&b'"') {
                text = &text[1..text.len() - 1];
            }
            if !text.is_empty() {
                let blank = |byte: &u8| matches!(byte, b' ' | b'\t');
                for name in text.split(|&byte| byte == b',') {
                    let start = name.iter().position(|byte| !blank(byte)).unwrap_or(name.len());
                    let end = name.iter().rposition(|byte| !blank(byte)).map_or(start, |at| at + 1);
                    names.push(name[start..end].to_vec());
                }
            }
        }
    }
    let spaced = !matches!(list, Mixed::Array(_));
    let mut encodings = Vec::new();
    let mut automatic_taken = false;
    for name in &names {
        if name.eq_ignore_ascii_case(b"auto") {
            if !automatic_taken {
                automatic_taken = true;
                encodings.extend(automatic());
            }
            continue;
        }
        // A `string`'s name is read whole, and an array's to its first NUL.
        let Some(encoding) = lookup(name).filter(|_| !spaced || !name.contains(&0)) else {
            return Err(ValueError(format!(
                "{function}(): Argument #{argument} (${parameter}) contains invalid encoding \"{}\"",
                printed(name)
            )));
        };
        encodings.push(encoding);
    }

    Ok(encodings)
}

/// How unlikely the decoded text is in an encoding, `None` where `strict` rules the encoding out.
fn decoded_demerits(text: &[u8], encoding: &Encoding, strict: bool) -> Option<u64> {
    let marked = match constant(encoding.name) {
        b"UTF-8" => &b"\xEF\xBB\xBF"[..],
        b"UTF-16BE" => b"\xFE\xFF",
        b"UTF-16LE" => b"\xFF\xFE",
        _ => b"",
    };
    let mut demerits = 0;
    let mut possible = true;
    encoding.decode(text.strip_prefix(marked).unwrap_or(text), |codes, _| {
        // SAFETY: the function reads the codes and its table, and adds to the count.
        possible = unsafe { sharp_mb_demerits(codes.as_ptr(), codes.len(), strict, &raw mut demerits) };
        possible
    });

    possible.then_some(demerits)
}

/// Whether the encoding's own check, where it has one, takes the text.
fn checked(text: &[u8], encoding: &Encoding) -> bool {
    encoding.check.is_none_or(|check| {
        let ended = [text, b"\0"].concat();
        // SAFETY: the check reads the text.
        unsafe { check(ended.as_ptr(), text.len()) }
    })
}

/// `mb_guess_encoding_for_strings`: the likeliest of the encodings, the earlier one of two as likely.
#[allow(clippy::float_arithmetic, reason = "PHP weighs each encoding by its place in a `float`")]
fn guess_all(
    texts: &[&[u8]],
    encodings: &[&'static Encoding],
    strict: bool,
    ordered: bool,
) -> Option<&'static Encoding> {
    let &first = encodings.first()?;
    if encodings.len() == 1 {
        return (!strict || texts.iter().all(|text| valid(*text, first))).then_some(first);
    }
    if matches!(texts, [text] if text.is_empty()) {
        return Some(first);
    }
    let mut best: Option<(u64, &'static Encoding)> = None;
    'encodings: for (at, &encoding) in encodings.iter().enumerate() {
        let failed = texts.iter().filter(|text| !checked(text, encoding)).count() as u64;
        if strict && failed > 0 {
            continue;
        }
        let weight = if ordered { f64::from((1.0 + 0.3 * at as f64 / encodings.len() as f64) as f32) } else { 1.0 };
        let mut total = 500 * failed;
        for text in texts {
            let Some(count) = decoded_demerits(text, encoding, strict) else {
                continue 'encodings;
            };
            total = ((total + count) as f64 * weight) as u64;
        }
        if best.is_none_or(|(least, _)| total < least) {
            best = Some((total, encoding));
        }
    }

    best.map(|(_, encoding)| encoding)
}

/// `mb_guess_encoding`.
fn guess(text: &[u8], encodings: &[&'static Encoding], strict: bool, ordered: bool) -> Option<&'static Encoding> {
    guess_all(&[text], encodings, strict, ordered)
}

/// Why `mb_convert_variables` can't walk a variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unwalked {
    /// An object holds itself.
    Recursive,
    /// An object whose class declares its properties.
    Declared,
}

/// Gives `each` every `string` value of the variable, in arrays and objects too, and puts what it answers in its place.
fn each_string(
    value: &mut Mixed,
    open: &mut Vec<usize>,
    each: &mut dyn FnMut(&[u8]) -> Option<Vec<u8>>,
) -> Result<(), Unwalked> {
    match value {
        Mixed::String(text) => {
            if let Some(changed) = each(text) {
                *value = Mixed::String(Text::new(changed));
            }
        }
        Mixed::Array(array) => {
            let held = array.clone();
            for (key, entry) in held.iter() {
                let mut entry = entry.received();
                each_string(&mut entry, open, each)?;
                array.insert(key, entry);
            }
        }
        Mixed::Object(object) => {
            let identity = object.object() as usize;
            if open.contains(&identity) {
                return Err(Unwalked::Recursive);
            }
            let properties = object.properties().ok_or(Unwalked::Declared)?;
            open.push(identity);
            for (key, entry) in properties.iter() {
                let mut entry = entry.received();
                each_string(&mut entry, open, each)?;
                object.edit_properties(|properties| properties.insert(key, entry));
            }
            open.pop();
        }
        _ => {}
    }

    Ok(())
}

/// PHP's `mb_convert_variables`: converts every `string` the variables hold, and names the encoding they were in, or
/// `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for no encoding, or one PHP does not know.
pub fn mb_convert_variables(
    to_encoding: &[u8],
    from_encoding: &Mixed,
    variables: &mut [Mixed],
    warn: &mut Warn<'_>,
) -> Result<Result<Option<&'static [u8]>, Unwalked>, ValueError> {
    let to = named(to_encoding, "mb_convert_variables", 1, "to_encoding", warn)?;
    let list = encodings_of(from_encoding, "mb_convert_variables", 2, "from_encoding", warn)?;
    let Some(&first) = list.first() else {
        return Err(ValueError(
            "mb_convert_variables(): Argument #2 ($from_encoding) must specify at least one encoding".to_owned(),
        ));
    };
    let from = if list.len() == 1 {
        first
    } else {
        let mut texts = Vec::new();
        for variable in variables.iter_mut() {
            let gathered = each_string(variable, &mut Vec::new(), &mut |text| {
                texts.push(text.to_vec());
                None
            });
            if let Err(why) = gathered {
                return Ok(Err(why));
            }
        }
        let texts: Vec<&[u8]> = texts.iter().map(Vec::as_slice).collect();
        let Some(guessed) = guess_all(&texts, &list, false, true) else {
            warn("mb_convert_variables(): Unable to detect encoding");
            return Ok(Ok(None));
        };
        guessed
    };
    for variable in variables {
        let converted = each_string(variable, &mut Vec::new(), &mut |text| converted(text, to, &[from], warn));
        if let Err(why) = converted {
            return Ok(Err(why));
        }
    }

    Ok(Ok(Some(constant(from.name))))
}

/// PHP's `mb_detect_encoding`, `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for no encoding, or one PHP does not know.
pub fn mb_detect_encoding(
    text: &[u8],
    encodings: Option<&Mixed>,
    strict: bool,
    warn: &mut Warn<'_>,
) -> Result<Option<&'static [u8]>, ValueError> {
    let mut list = match encodings {
        None | Some(Mixed::Null) => detect_order(),
        Some(list) => encodings_of(list, "mb_detect_encoding", 2, "encodings", warn)?,
    };
    if list.is_empty() {
        return Err(ValueError(
            "mb_detect_encoding(): Argument #2 ($encodings) must specify at least one encoding".to_owned(),
        ));
    }
    list.retain(|encoding| encoding.number > LAST_OF_BYTES);

    // PHP does not weigh the order of the list of every encoding.
    let ordered = !matches!(encodings, Some(Mixed::Array(given)) if given.same(&mb_list_encodings()));

    Ok(guess(text, &list, strict, ordered).map(|encoding| constant(encoding.name)))
}

/// PHP's `mb_detect_order` with no argument.
#[must_use]
pub fn mb_detect_order() -> Array {
    let mut names = Array::new();
    for encoding in detect_order() {
        names.push(Mixed::text(constant(encoding.name)));
    }

    names
}

/// PHP's `mb_detect_order` with a `string` or an array, which sets it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for no encoding, or one PHP does not know.
pub fn mb_set_detect_order(order: &Mixed, warn: &mut Warn<'_>) -> Result<(), ValueError> {
    let list = encodings_of(order, "mb_detect_order", 1, "encoding", warn)?;
    if list.is_empty() {
        return Err(ValueError(
            "mb_detect_order(): Argument #1 ($encoding) must specify at least one encoding".to_owned(),
        ));
    }
    DETECT_ORDER.set(Some(list));

    Ok(())
}

/// `php_mb_convert_encoding`, `None` where no encoding of several fits.
fn converted(text: &[u8], to: &Encoding, from: &[&'static Encoding], warn: &mut Warn<'_>) -> Option<Vec<u8>> {
    let source = match from {
        &[one] => Some(one),
        several => guess(text, several, false, true),
    };
    let Some(source) = source else {
        warn("mb_convert_encoding(): Unable to detect character encoding");
        return None;
    };
    let settings = settings();

    Some(convert(text, source, to, settings.mode, settings.substitute).0)
}

/// `php_mb_convert_encoding_recursive`: every string key and value, in arrays within arrays too.
fn converted_all(array: &Array, to: &Encoding, from: &[&'static Encoding], warn: &mut Warn<'_>) -> Array {
    let mut all = Array::new();
    for (key, value) in array.iter() {
        let key = match key {
            Key::Text(text) => match converted(&text, to, from, warn) {
                Some(text) => Key::Text(Text::new(text)),
                None => continue,
            },
            word @ Key::Word(_) => word,
        };
        let value = match value.received() {
            Mixed::String(text) => match converted(&text, to, from, warn) {
                Some(text) => Mixed::String(Text::new(text)),
                None => continue,
            },
            Mixed::Array(deeper) => Mixed::Array(converted_all(&deeper, to, from, warn)),
            Mixed::Object(_) | Mixed::Resource(_) => {
                warn("mb_convert_encoding(): Object is not supported");
                continue;
            }
            other => other,
        };
        if all.get(&key).is_none() {
            all.insert(key, value);
        }
    }

    all
}

/// PHP's `mb_convert_encoding` of a `string` or an array, `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for no encoding, or one PHP does not know.
pub fn mb_convert_encoding(
    input: &Mixed,
    to_encoding: &[u8],
    from_encoding: Option<&Mixed>,
    warn: &mut Warn<'_>,
) -> Result<Option<Mixed>, ValueError> {
    let to = named(to_encoding, "mb_convert_encoding", 2, "to_encoding", warn)?;
    // One encoding's name, which nearly every call passes, needs no list made of it.
    let one = match from_encoding {
        None | Some(Mixed::Null) => Some(settings().internal.unwrap_or_else(utf8)),
        Some(Mixed::String(name)) if !name.contains(&0) => lookup(name),
        Some(_) => None,
    };
    let several;
    let from: &[&Encoding] = if let Some(one) = &one {
        std::slice::from_ref(one)
    } else {
        let list = from_encoding.unwrap_or(&Mixed::Null);
        let mut listed = encodings_of(list, "mb_convert_encoding", 3, "from_encoding", warn)?;
        if listed.len() > 1 {
            listed.retain(|encoding| encoding.number > LAST_OF_BYTES);
        }
        if listed.is_empty() {
            return Err(ValueError(
                "mb_convert_encoding(): Argument #3 ($from_encoding) must specify at least one encoding".to_owned(),
            ));
        }
        several = listed;
        &several
    };

    Ok(match input {
        Mixed::Array(array) => Some(Mixed::Array(converted_all(array, to, from, warn))),
        Mixed::String(text) => converted(text, to, from, warn).map(|text| Mixed::String(Text::new(text))),
        value => {
            let text = text_of(value, warn);
            converted(&text, to, from, warn).map(|text| Mixed::String(Text::new(text)))
        }
    })
}
