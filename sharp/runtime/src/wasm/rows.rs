//! Each of PHP's functions as compiled code calls it in a module: by a function of its own, so the module holds those its
//! program calls and no table. One that no module answers calls what nothing defines, `sharp_php_` and its name, so a
//! program that calls it doesn't link, and the error names it.

use std::mem::ManuallyDrop;
use std::sync::LazyLock;

use super::Function;
use super::Row;
use super::Run;
use super::Text;
use super::Words;
use super::Writer;
use super::ran;

const READING: [&[(&str, Function)]; 9] = [
    super::FUNCTIONS,
    super::multibyte::MULTIBYTE,
    super::program::PROGRAM,
    super::filtering::FILTERING,
    super::hashing::HASHING,
    super::standard::STANDARD,
    super::traces::TRACES,
    super::dates::DATES,
    super::system::SYSTEM,
];
const WRITING: [&[(&str, Writer)]; 1] = [super::writers::WRITERS];

/// Whether the signature is of the function of the name.
const fn names(signature: &str, name: &str) -> bool {
    let (signature, name) = (signature.as_bytes(), name.as_bytes());
    if signature.len() <= name.len() || signature[name.len()] != b'(' {
        return false;
    }
    let mut at = 0;
    while at < name.len() {
        if signature[at] != name[at] {
            return false;
        }
        at += 1;
    }

    true
}

/// The signature of the function of the name and what runs it, or none for one that no module answers.
const fn found(name: &str) -> Option<(&'static str, Run)> {
    let mut list = 0;
    while list < READING.len() {
        let mut at = 0;
        while at < READING[list].len() {
            if names(READING[list][at].0, name) {
                return Some((READING[list][at].0, Run::Reads(READING[list][at].1)));
            }
            at += 1;
        }
        list += 1;
    }
    let mut at = 0;
    while at < WRITING[0].len() {
        if names(WRITING[0][at].0, name) {
            return Some((WRITING[0][at].0, Run::Writes(WRITING[0][at].1)));
        }
        at += 1;
    }

    None
}

/// Runs the row, or calls what nothing defines where no module answers it.
macro_rules! answer {
    ($missing:literal $arguments:ident $count:ident $writing:literal) => {{
        if FOUND.is_some() {
            // SAFETY: the caller's contract.
            return unsafe { ran(&ROW, $arguments, $count, $writing) };
        }
        unsafe extern "C" {
            #[link_name = $missing]
            safe fn missing() -> !;
        }

        missing()
    }};
}

/// The row of the name, and the function that gives it to a program that names it in a text, or null where no module
/// answers it.
macro_rules! named {
    ($name:literal $named:ident) => {
        const FOUND: Option<(&str, Run)> = found($name);
        static ROW: LazyLock<Row> = LazyLock::new(|| {
            const ANSWERS: (&str, Run) = match FOUND {
                Some(answers) => answers,
                None => ("", Run::Reads(super::json_validate)),
            };

            Row::read(ANSWERS.0, ANSWERS.1)
        });

        #[unsafe(no_mangle)]
        extern "C" fn $named() -> *const Row {
            if FOUND.is_some() { &raw const *ROW } else { std::ptr::null() }
        }
    };
}

macro_rules! row {
    ($name:literal $symbol:ident $writes:ident $named:ident $missing:literal) => {
        const _: () = {
            named! { $name $named }

            /// # Safety
            ///
            /// As [`super::sharp_library_row`] says.
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $symbol(arguments: *const Words, count: usize) -> Words {
                answer! { $missing arguments count false }
            }

            /// # Safety
            ///
            /// As [`super::sharp_library_row`] says of an odd number.
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $writes(arguments: *const Words, count: usize) -> Words {
                answer! { $missing arguments count true }
            }
        };
    };
}

/// A function that `library/alone.rs` gives a symbol of its own.
macro_rules! alone {
    ($name:literal $named:ident) => {
        const _: () = {
            named! { $name $named }
        };
    };
}

/// A function whose answer depends on the class that calls it, as [`super::sharp_library_row_from`] says.
macro_rules! caller {
    ($name:literal $symbol:ident $writes:ident $named:ident $missing:literal) => {
        const _: () = {
            named! { $name $named }

            /// # Safety
            ///
            /// As [`super::sharp_library_row`] says.
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $symbol(
                arguments: *const Words,
                count: usize,
                class: ManuallyDrop<Text>,
                called: ManuallyDrop<Text>,
            ) -> Words {
                crate::names::calling_from(&class, &called, || answer! { $missing arguments count false })
            }

            /// # Safety
            ///
            /// As [`super::sharp_library_row`] says of an odd number.
            #[unsafe(no_mangle)]
            unsafe extern "C" fn $writes(
                arguments: *const Words,
                count: usize,
                class: ManuallyDrop<Text>,
                called: ManuallyDrop<Text>,
            ) -> Words {
                crate::names::calling_from(&class, &called, || answer! { $missing arguments count true })
            }
        };
    };
}

include!(concat!(env!("OUT_DIR"), "/rows.rs"));
