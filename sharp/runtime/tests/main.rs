//! Each expected value is what PHP's function answers for the same input.

use std::fmt::Write;

mod any;
mod array;
mod ascii;
mod base64;
mod bcmath;
mod builtin;
mod byte_loops;
mod constants;
mod copies;
mod csv;
mod cycles;
mod database;
mod date;
mod file;
mod filter;
mod format;
mod hash;
mod html;
mod ini;
mod ini_file;
#[cfg(sharp_icu)]
mod intl;
mod json;
mod layout;
mod list;
mod math;
mod mbstring;
mod memory;
mod mt;
mod names;
mod normalizer;
mod number;
mod output;
mod pack;
mod parallel;
mod parse;
mod password;
mod pcre;
mod process;
mod random;
mod reflection;
mod resource;
mod rows;
mod scan;
mod scope;
mod shared;
mod stream;
mod string;
mod string_members;
mod system;
mod url;
mod value;
mod var;
mod version;
mod whole;
mod wide;

/// A digest in hex, as PHP's `hash` answers it.
fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().fold(String::new(), |mut hex, byte| {
        let Ok(()) = write!(hex, "{byte:02x}") else {
            panic!("a string takes every write");
        };
        hex
    })
}
