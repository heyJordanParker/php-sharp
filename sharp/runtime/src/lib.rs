//! The library every native PHP# executable links. Each of PHP's functions answers here as it does on PHP's engine:
//! a function PHP answers from a C library calls that library, and any other is computed in Rust.
//!
//! A PHP string is bytes, so text goes in and out as `&[u8]`. A function PHP would warn from takes `warn`, which gets
//! the warning's message, and a function PHP would throw from returns [`ValueError`].

pub mod base64;
pub mod bcmath;
pub mod clock;
pub mod console;
mod ctype;
mod email;
pub mod file;
pub mod filter;
pub mod format;
pub mod hash;
pub mod math;
pub mod network;
pub mod number;
pub mod pack;
pub mod pcre;
pub mod random;
pub mod record;
pub mod string;
pub mod throw;
pub mod url;
pub mod value;

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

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

/// Takes a warning PHP's function raises.
pub type Warn<'sink> = dyn FnMut(&str) + 'sink;
