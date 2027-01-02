//! The library every native PHP# executable links. Each of PHP's functions answers here as it does on PHP's engine:
//! a function PHP answers from a C library calls that library, and any other is computed in Rust.
//!
//! A PHP string is bytes, so text goes in and out as `&[u8]`. A function PHP would warn from takes `warn`, which gets
//! the warning's message, and a function PHP would throw from returns [`ValueError`].

// A module holds none of what code reaches by a name of PHP's, which names much of what stands here.
#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

pub mod any;
pub mod array;
pub mod base64;
pub mod bcmath;
pub mod builtin;
#[cfg_attr(target_arch = "wasm32", path = "wasm/child.rs")]
pub mod child;
mod class_constants;
pub mod class_value;
pub mod classes;
#[cfg_attr(target_arch = "wasm32", path = "wasm/clock.rs")]
pub mod clock;
pub mod compact;
pub mod compiled;
pub mod console;
pub mod constants;
pub mod context;
pub mod csv;
pub mod ctype;
#[cfg(not(target_arch = "wasm32"))]
mod curl;
pub mod cycles;
#[cfg(not(target_arch = "wasm32"))]
pub mod database;
pub mod date;
mod decimal;
pub mod defined;
pub mod destructors;
#[cfg_attr(target_arch = "wasm32", path = "wasm/digits.rs")]
mod digits;
/// What a module has in place of it, which a test compares with it.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "wasm/digits.rs"]
mod digits_of_modules;
pub mod document;
mod email;
pub mod ending;
pub mod file;
pub mod files;
pub mod filter;
pub mod format;
pub mod functions;
pub mod grapheme;
pub mod handlers;
pub mod hash;
#[cfg_attr(target_arch = "wasm32", path = "wasm/heap.rs")]
pub mod heap;
mod hook;
pub mod html;
pub mod iconv;
pub mod icu;
mod icu_dates;
pub mod idn;
pub mod ini;
pub mod ini_file;
pub mod json;
pub mod layout;
pub mod library;
pub mod listed;
pub mod math;
pub mod mbstring;
pub mod memory;
pub mod mixed;
pub mod mt;
pub mod names;
pub mod network;
pub mod normalizer;
pub mod number;
pub mod offsets;
#[cfg(not(target_arch = "wasm32"))]
mod openssl;
pub mod owners;
pub mod pack;
pub mod page;
pub mod parallel;
pub mod parse;
pub mod password;
pub mod pcre;
#[cfg_attr(target_arch = "wasm32", path = "wasm/process.rs")]
pub mod process;
#[cfg_attr(target_arch = "wasm32", path = "wasm/random.rs")]
pub mod random;
pub mod record;
#[cfg(not(target_arch = "wasm32"))]
pub mod runs;
/// The attributes a program declares, which reflection reads.
pub mod reflection {
    pub use crate::classes::reflection_attribute::declare_attribute;
}
pub mod ordered;
pub mod resource;
pub mod routing;
pub mod scan;
#[cfg_attr(target_arch = "wasm32", path = "wasm/search.rs")]
mod search;
/// What a module has in place of it, which a test compares with it.
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "wasm/search.rs"]
mod search_of_modules;
pub mod secret;
#[cfg_attr(target_arch = "wasm32", path = "wasm/seeded.rs")]
mod seeded;
pub mod shared;
#[cfg(not(target_arch = "wasm32"))]
pub mod signal;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;
pub mod sort;
pub mod spread;
pub mod statics;
pub mod stream;
pub mod string;
#[cfg(not(target_arch = "wasm32"))]
pub mod syslog;
#[cfg_attr(target_arch = "wasm32", path = "wasm/system.rs")]
mod system;
#[cfg(not(target_arch = "wasm32"))]
pub mod tests;
pub mod throw;
#[cfg_attr(target_arch = "wasm32", path = "wasm/trace.rs")]
pub mod trace;
#[cfg(not(target_arch = "wasm32"))]
pub mod upload;
pub mod url;
pub mod value;
pub mod var;
pub mod version;
pub mod waits;
#[cfg(target_arch = "wasm32")]
mod wasm;
mod whole;
mod width;

#[global_allocator]
static HEAP: heap::Heap = heap::Heap;

/// PHP's `ValueError`, with its message.
#[derive(Debug, PartialEq, Eq)]
pub struct ValueError(pub &'static str);

/// A PHP value that is no array and no object, which a function takes of any type.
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
