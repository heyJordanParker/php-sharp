//! Each expected value is what PHP's function answers for the same input.

use std::fmt::Write;

/// Runs before the tests, as what the `main` of a program that needs all of the runtime calls first. A test's keeper of
/// a terminal is this program again, and becomes the keeper here.
extern "C" fn start() {
    sharp_runtime::terminal::keeper::sharp_keeper();
    sharp_runtime::names::with_built_in();
}

#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(not(target_vendor = "apple"), unsafe(link_section = ".init_array"))]
static START: extern "C" fn() = start;

mod any;
mod array;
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
mod decimal;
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
mod terminal;
mod tty;
mod url;
mod value;
mod var;
mod version;

/// A digest in hex, as PHP's `hash` answers it.
fn hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().fold(String::new(), |mut hex, byte| {
        let Ok(()) = write!(hex, "{byte:02x}") else {
            panic!("a string takes every write");
        };
        hex
    })
}
