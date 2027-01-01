//! The library a PHP# page links in the browser. Its values are sharp/runtime's own files, so a `string`, a `List` and
//! a `Map` behave there as they do on the server, and [`page`] draws the page. Each module beside them stands where
//! sharp/runtime has one that needs an operating system, or the table of every name of PHP.
#![allow(dead_code, reason = "The files it shares with sharp/runtime hold functions only the server calls.")]

#[path = "../../src/any.rs"]
pub mod any;
pub mod base64;
#[path = "../../src/bcmath.rs"]
pub mod bcmath;
#[path = "../../src/builtin.rs"]
pub mod builtin;
#[path = "../../src/class_value.rs"]
pub mod class_value;
pub mod classes;
pub mod clock;
#[path = "../../src/compiled.rs"]
pub mod compiled;
pub mod console;
#[path = "../../src/csv.rs"]
pub mod csv;
pub mod ctype;
#[path = "../../src/cycles.rs"]
pub mod cycles;
pub mod destructors;
#[path = "../../src/format.rs"]
pub mod format;
pub mod handlers;
pub mod handles;
pub mod hashing;
pub mod html;
#[path = "../../src/json.rs"]
pub mod json;
#[path = "../../src/layout.rs"]
pub mod layout;
#[path = "../../src/math.rs"]
pub mod math;
pub mod mbstring;
pub mod memory;
#[path = "../../src/mixed.rs"]
pub mod mixed;
pub mod names;
#[path = "../../src/number.rs"]
pub mod number;
pub mod numerals;
pub mod outside;
#[path = "../../src/pack.rs"]
pub mod pack;
pub mod owners;
pub mod page;
pub mod parallel;
pub mod pcre;
#[path = "../../src/parse.rs"]
pub mod parse;
#[path = "../../src/record.rs"]
pub mod record;
pub mod resource;
pub mod script;
pub mod shared;
pub mod sorted;
#[path = "../../src/string.rs"]
pub mod string;
#[path = "../../src/throw.rs"]
pub mod throw;
#[path = "../../src/url.rs"]
pub mod url;
#[path = "../../src/value.rs"]
pub mod value;
pub mod var;

pub use outside::date;
pub use outside::file;
pub use outside::filter;
pub use outside::hash;
pub use outside::library;
pub use outside::network;
pub use outside::normalizer;
pub use outside::secret;

// What a file of sharp/runtime's takes of C's library and of `crc-fast`, by their names there.
extern crate self as libc;
extern crate self as crc_fast;

/// C's `memcmp`.
///
/// # Safety
///
/// Both point at `length` bytes.
pub unsafe fn memcmp(one: *const u8, two: *const u8, length: usize) -> std::ffi::c_int {
    // SAFETY: the caller's contract above.
    let (one, two) = unsafe { (std::slice::from_raw_parts(one, length), std::slice::from_raw_parts(two, length)) };
    one.iter().zip(two).find(|(one, two)| one != two).map_or(0, |(one, two)| i32::from(*one) - i32::from(*two))
}

pub enum CrcAlgorithm {
    Crc32IsoHdlc,
}

/// CRC-32, a bit at a time, which takes no table.
pub fn checksum(_: CrcAlgorithm, text: &[u8]) -> u64 {
    let fold = |held: u32, &byte: &u8| {
        (0..8).fold(held ^ u32::from(byte), |held, _| held >> 1 ^ 0xEDB8_8320 & (held & 1).wrapping_neg())
    };

    u64::from(!text.iter().fold(u32::MAX, fold))
}

/// PHP's `ValueError`, with its message.
#[derive(Debug, PartialEq, Eq)]
pub struct ValueError(pub &'static str);

/// A value that is no array and no object, which a function takes of any type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scalar<'value> {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(&'value [u8]),
}

/// What a message given to a `Warn` starts with where PHP raises it as a deprecation.
pub(crate) const DEPRECATION: char = '\u{1}';

/// Takes a warning PHP's function raises.
pub type Warn<'sink> = dyn FnMut(&str) + 'sink;
