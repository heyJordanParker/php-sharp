//! The library every native PHP# executable links. Each of PHP's functions answers here as it does on PHP's engine:
//! a function PHP answers from a C library calls that library, and any other is computed in Rust.
//!
//! A PHP string is bytes, so text goes in and out as `&[u8]`. A function PHP would warn from takes `warn`, which gets
//! the warning's message, and a function PHP would throw from returns [`ValueError`].

use std::ffi::c_int;

mod allocator;
pub mod any;
pub mod array;
pub mod base64;
pub mod bcmath;
#[cfg(feature = "budget")]
pub mod budget;
pub mod builtin;
pub mod child;
pub mod child_process;
mod class_constants;
pub mod class_value;
pub mod classes;
pub mod clock;
pub mod compiled;
pub mod console;
pub mod constants;
pub mod context;
pub mod csv;
pub mod ctype;
mod curl;
pub mod cycles;
pub mod database;
pub mod date;
pub mod decimal;
pub mod defined;
pub mod destructors;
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
pub mod html;
pub mod iconv;
pub mod icu;
pub mod idn;
pub mod ini;
pub mod ini_file;
pub mod json;
pub mod layout;
pub mod library;
mod listed;
pub mod math;
pub mod mbstring;
pub mod memory;
pub mod mixed;
pub mod moment;
pub mod mt;
pub mod names;
pub mod network;
pub mod normalizer;
pub mod number;
pub mod offsets;
pub mod pack;
pub mod parallel;
pub mod parse;
pub mod password;
pub mod pcre;
pub mod process;
pub mod random;
pub mod record;
pub mod runs;
/// The attributes a program declares, which reflection reads.
pub mod reflection {
    pub use crate::classes::reflection_attribute::declare_attribute;
}
pub mod resource;
pub mod routing;
pub mod scan;
pub mod secret;
pub mod shared;
pub mod signal;
pub mod socket;
pub mod sort;
pub mod spread;
pub mod statics;
pub mod stream;
pub mod string;
pub mod syslog;
pub mod terminal;
pub mod tests;
pub mod throw;
pub mod trace;
pub mod tty;
pub mod typed_json;
pub mod upload;
pub mod url;
pub mod value;
pub mod var;
pub mod version;
pub mod waits;

#[cfg(not(feature = "budget"))]
#[global_allocator]
static ALLOCATOR: allocator::Allocator = allocator::Allocator;

#[cfg(feature = "budget")]
#[global_allocator]
static ALLOCATOR: budget::Counted = budget::Counted;

/// mimalloc's `mi_option_arena_eager_commit`.
const ARENA_EAGER_COMMIT: c_int = 4;

unsafe extern "C" {
    fn mi_option_set_enabled(option: c_int, enable: bool);
}

/// Keeps mimalloc from committing its first arena whole, which Linux then backs with a 2 MiB page at the first write,
/// more than a small program holds. It runs before `main`, ahead of the first allocation. A program spawned as a
/// keeper of a terminal runs that here, and never reaches `main`.
extern "C" fn start() {
    // SAFETY: mimalloc takes an option at any time before it reads it, and this one as its first arena is reserved.
    unsafe { mi_option_set_enabled(ARENA_EAGER_COMMIT, false) }
    terminal::keeper::run_if_asked();
}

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
