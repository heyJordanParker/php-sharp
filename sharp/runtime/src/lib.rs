//! The library every native PHP# executable links. Each of PHP's functions answers here as it does on PHP's engine:
//! a function PHP answers from a C library calls that library, and any other is PHP's algorithm in Rust.
//!
//! A PHP string is bytes, so text goes in and out as `&[u8]`. A function PHP would warn from takes `warn`, which gets
//! the warning's message, and a function PHP would throw from returns [`ValueError`].

pub mod console;
pub mod number;
pub mod pcre;
pub mod string;
pub mod throw;

/// PHP's `ValueError`, with its message.
#[derive(Debug, PartialEq, Eq)]
pub struct ValueError(pub &'static str);

/// Takes a warning PHP's function raises.
pub type Warn<'sink> = dyn FnMut(&str) + 'sink;
