//! The library every native PHP# executable links. Each of PHP's functions answers here as it does on PHP's engine:
//! a function PHP answers from a C library calls that library, and any other is computed in Rust.
//!
//! A PHP string is bytes, so text goes in and out as `&[u8]`. A function PHP would warn from takes `warn`, which gets
//! the warning's message, and a function PHP would throw from returns [`ValueError`].

// What only a native program reaches stays where it is, and no page's download holds it.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

#[cfg(not(target_arch = "wasm32"))]
use std::ffi::c_int;

#[cfg(target_arch = "wasm32")]
extern crate sharp_memchr as memchr;

pub mod any;
pub mod array;
pub mod base64;
pub mod bcmath;
#[cfg(feature = "budget")]
#[cfg(not(target_arch = "wasm32"))]
pub mod budget;
pub mod builtin;
#[cfg(not(target_arch = "wasm32"))]
pub mod child;
#[cfg(not(target_arch = "wasm32"))]
mod class_constants;
pub mod class_value;
#[cfg(not(target_arch = "wasm32"))]
pub mod classes;
#[cfg(not(target_arch = "wasm32"))]
pub mod clock;
pub mod compiled;
#[cfg(not(target_arch = "wasm32"))]
pub mod console;
#[cfg(not(target_arch = "wasm32"))]
pub mod constants;
#[cfg(not(target_arch = "wasm32"))]
pub mod context;
#[cfg(not(target_arch = "wasm32"))]
pub mod csv;
pub mod ctype;
#[cfg(not(target_arch = "wasm32"))]
mod curl;
#[cfg(not(target_arch = "wasm32"))]
pub mod cycles;
#[cfg(not(target_arch = "wasm32"))]
pub mod database;
#[cfg(not(target_arch = "wasm32"))]
pub mod date;
#[cfg(not(target_arch = "wasm32"))]
pub mod defined;
#[cfg(not(target_arch = "wasm32"))]
pub mod destructors;
#[cfg(not(target_arch = "wasm32"))]
pub mod document;
#[cfg(not(target_arch = "wasm32"))]
mod email;
#[cfg(not(target_arch = "wasm32"))]
pub mod ending;
#[cfg(not(target_arch = "wasm32"))]
pub mod file;
#[cfg(not(target_arch = "wasm32"))]
pub mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod filter;
pub mod format;
#[cfg(not(target_arch = "wasm32"))]
pub mod functions;
#[cfg(not(target_arch = "wasm32"))]
pub mod grapheme;
#[cfg(not(target_arch = "wasm32"))]
pub mod handlers;
#[cfg(not(target_arch = "wasm32"))]
pub mod hash;
pub mod html;
#[cfg(not(target_arch = "wasm32"))]
pub mod iconv;
#[cfg(not(target_arch = "wasm32"))]
pub mod icu;
#[cfg(not(target_arch = "wasm32"))]
mod icu_dates;
#[cfg(not(target_arch = "wasm32"))]
pub mod idn;
#[cfg(not(target_arch = "wasm32"))]
pub mod ini;
#[cfg(not(target_arch = "wasm32"))]
pub mod ini_file;
pub mod json;
pub mod layout;
#[cfg(not(target_arch = "wasm32"))]
pub mod library;
#[cfg(not(target_arch = "wasm32"))]
pub mod listed;
pub mod math;
#[cfg(not(target_arch = "wasm32"))]
pub mod mbstring;
#[cfg(not(target_arch = "wasm32"))]
pub mod memory;
pub mod mixed;
#[cfg(not(target_arch = "wasm32"))]
pub mod mt;
#[cfg(not(target_arch = "wasm32"))]
pub mod names;
#[cfg(not(target_arch = "wasm32"))]
pub mod network;
#[cfg(not(target_arch = "wasm32"))]
pub mod normalizer;
pub mod number;
#[cfg(not(target_arch = "wasm32"))]
pub mod offsets;
#[cfg(not(target_arch = "wasm32"))]
mod openssl;
#[cfg(not(target_arch = "wasm32"))]
pub mod owners;
#[cfg(not(target_arch = "wasm32"))]
pub mod pack;
#[cfg(not(target_arch = "wasm32"))]
pub mod parallel;
pub mod parse;
#[cfg(not(target_arch = "wasm32"))]
pub mod password;
#[cfg(not(target_arch = "wasm32"))]
pub mod pcre;
#[cfg(not(target_arch = "wasm32"))]
pub mod process;
#[cfg(not(target_arch = "wasm32"))]
pub mod random;
pub mod record;
#[cfg(not(target_arch = "wasm32"))]
pub mod runs;
/// The attributes a program declares, which reflection reads.
#[cfg(not(target_arch = "wasm32"))]
pub mod reflection {
    pub use crate::classes::reflection_attribute::declare_attribute;
}
#[cfg(not(target_arch = "wasm32"))]
pub mod resource;
#[cfg(not(target_arch = "wasm32"))]
pub mod routing;
#[cfg(not(target_arch = "wasm32"))]
pub mod scan;
#[cfg(not(target_arch = "wasm32"))]
pub mod secret;
pub mod shared;
#[cfg(not(target_arch = "wasm32"))]
pub mod signal;
#[cfg(not(target_arch = "wasm32"))]
pub mod socket;
pub mod sort;
#[cfg(not(target_arch = "wasm32"))]
pub mod spread;
#[cfg(not(target_arch = "wasm32"))]
pub mod statics;
#[cfg(not(target_arch = "wasm32"))]
pub mod stream;
pub mod string;
#[cfg(not(target_arch = "wasm32"))]
pub mod syslog;
#[cfg(not(target_arch = "wasm32"))]
pub mod tests;
pub mod throw;
#[cfg(not(target_arch = "wasm32"))]
pub mod trace;
#[cfg(not(target_arch = "wasm32"))]
pub mod upload;
pub mod url;
pub mod value;
#[cfg(not(target_arch = "wasm32"))]
pub mod var;
#[cfg(not(target_arch = "wasm32"))]
pub mod version;
#[cfg(not(target_arch = "wasm32"))]
pub mod waits;
pub mod words;

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use browser::tasks::clock;
#[cfg(target_arch = "wasm32")]
pub use browser::{classes, destructors, mt, parallel, resource, secret, var};
#[cfg(target_arch = "wasm32")]
#[path = "browser/console.rs"]
pub mod console;
#[cfg(target_arch = "wasm32")]
#[path = "browser/cycles.rs"]
pub mod cycles;
#[cfg(target_arch = "wasm32")]
#[path = "browser/mbstring.rs"]
pub mod mbstring;
#[cfg(target_arch = "wasm32")]
#[path = "browser/names.rs"]
pub mod names;

#[cfg(not(any(feature = "budget", target_arch = "wasm32")))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "budget")]
#[global_allocator]
static ALLOCATOR: budget::Counted = budget::Counted;

/// mimalloc's `mi_option_arena_eager_commit`.
#[cfg(not(target_arch = "wasm32"))]
const ARENA_EAGER_COMMIT: c_int = 4;

#[cfg(not(target_arch = "wasm32"))]
unsafe extern "C" {
    fn mi_option_set_enabled(option: c_int, enable: bool);
}

/// Keeps mimalloc from committing its first arena whole, which Linux then backs with a 2 MiB page at the first write,
/// more than a small program holds. It runs before `main`, ahead of the first allocation.
#[cfg(not(target_arch = "wasm32"))]
extern "C" fn start() {
    // SAFETY: mimalloc takes an option at any time before it reads it, and this one as its first arena is reserved.
    unsafe { mi_option_set_enabled(ARENA_EAGER_COMMIT, false) }
}

#[cfg(not(target_arch = "wasm32"))]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = ".init_array"))]
static START: extern "C" fn() = start;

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
