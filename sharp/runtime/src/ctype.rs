//! ext/ctype, over C's byte classes under `C.UTF-8`, the `LC_CTYPE` PHP's engine sets as it starts. A C library can count bytes above
//! 127 there: Apple's reads 0xC3 as a letter.

#[cfg(not(target_arch = "wasm32"))]
use std::ffi::c_int;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::LazyLock;

use crate::mixed::Mixed;

const ALPHA: u16 = 1 << 0;
const ALNUM: u16 = 1 << 1;
const CNTRL: u16 = 1 << 2;
const SPACE: u16 = 1 << 3;
const LOWER: u16 = 1 << 4;
const UPPER: u16 = 1 << 5;
const DIGIT: u16 = 1 << 6;
const XDIGIT: u16 = 1 << 7;
const PUNCT: u16 = 1 << 8;
const PRINT: u16 = 1 << 9;
const GRAPH: u16 = 1 << 10;

#[cfg(not(target_arch = "wasm32"))]
type Test = unsafe extern "C" fn(c_int) -> c_int;

#[cfg(not(target_arch = "wasm32"))]
static CLASSES: LazyLock<[u16; 256]> = LazyLock::new(|| {
    const TESTS: [(Test, u16); 11] = [
        (libc::isalpha, ALPHA),
        (libc::isalnum, ALNUM),
        (libc::iscntrl, CNTRL),
        (libc::isspace, SPACE),
        (libc::islower, LOWER),
        (libc::isupper, UPPER),
        (libc::isdigit, DIGIT),
        (libc::isxdigit, XDIGIT),
        (libc::ispunct, PUNCT),
        (libc::isprint, PRINT),
        (libc::isgraph, GRAPH),
    ];
    // SAFETY: both names end in NUL. The locale lives as long as the process.
    let locale = unsafe { libc::newlocale(libc::LC_CTYPE_MASK, c"C.UTF-8".as_ptr(), std::ptr::null_mut()) };
    // SAFETY: `uselocale` changes this thread's locale alone, and takes a null one as no change.
    let before = unsafe { libc::uselocale(locale) };
    let classes = std::array::from_fn(|byte| {
        TESTS.iter().fold(0, |classes, &(test, class)| {
            // SAFETY: each takes any value of a byte.
            let is = unsafe { test(byte as c_int) };

            if is == 0 { classes } else { classes | class }
        })
    });
    // SAFETY: `before` is the locale the thread had.
    unsafe { libc::uselocale(before) };

    classes
});

/// What C says of each byte there, which a module has no C library to ask.
#[cfg(target_arch = "wasm32")]
static CLASSES: [u16; 256] = {
    let mut classes = [0; 256];
    let mut at = 0;
    while at < 128 {
        let byte = at as u8;
        let tests = [
            (byte.is_ascii_alphabetic(), ALPHA),
            (byte.is_ascii_alphanumeric(), ALNUM),
            (byte.is_ascii_control(), CNTRL),
            (matches!(byte, b' ' | b'\t'..=b'\r'), SPACE),
            (byte.is_ascii_lowercase(), LOWER),
            (byte.is_ascii_uppercase(), UPPER),
            (byte.is_ascii_digit(), DIGIT),
            (byte.is_ascii_hexdigit(), XDIGIT),
            (byte.is_ascii_punctuation(), PUNCT),
            (matches!(byte, b' '..=b'~'), PRINT),
            (byte.is_ascii_graphic(), GRAPH),
        ];
        let mut test = 0;
        while test < tests.len() {
            if tests[test].0 {
                classes[at] |= tests[test].1;
            }
            test += 1;
        }
        at += 1;
    }

    classes
};

fn is(byte: u8, class: u16) -> bool {
    CLASSES[usize::from(byte)] & class != 0
}

pub(crate) fn is_alpha(byte: u8) -> bool {
    is(byte, ALPHA)
}

pub(crate) fn is_alnum(byte: u8) -> bool {
    is(byte, ALNUM)
}

pub(crate) fn is_cntrl(byte: u8) -> bool {
    is(byte, CNTRL)
}

/// The test [`is_alnum`] runs, for a loop that reads the table once.
pub(crate) fn alnum() -> impl Fn(u8) -> bool + Copy {
    let classes: &[u16; 256] = &CLASSES;

    move |byte| classes[usize::from(byte)] & ALNUM != 0
}

pub(crate) fn is_space(byte: u8) -> bool {
    is(byte, SPACE)
}

/// `ctype_impl`: whether every byte of a `string` is of the class, and it has one. An int from -128 to 255 is one
/// byte, and any other int is what its digits or its sign would be. A value of another type is not of any class.
fn all(value: &Mixed, class: u16, digits: bool, minus: bool) -> bool {
    let classes: &[u16; 256] = &CLASSES;
    let is = |byte: u8| classes[usize::from(byte)] & class != 0;
    match value {
        Mixed::String(text) => !text.is_empty() && text.iter().all(|&byte| is(byte)),
        &Mixed::Int(value @ -128..=255) => is(value as u8),
        &Mixed::Int(value) => {
            if value >= 0 {
                digits
            } else {
                minus
            }
        }
        _ => false,
    }
}

/// PHP's `ctype_alnum`.
#[must_use]
pub fn ctype_alnum(value: &Mixed) -> bool {
    all(value, ALNUM, true, false)
}

/// PHP's `ctype_alpha`.
#[must_use]
pub fn ctype_alpha(value: &Mixed) -> bool {
    all(value, ALPHA, false, false)
}

/// PHP's `ctype_cntrl`.
#[must_use]
pub fn ctype_cntrl(value: &Mixed) -> bool {
    all(value, CNTRL, false, false)
}

/// PHP's `ctype_digit`.
#[must_use]
pub fn ctype_digit(value: &Mixed) -> bool {
    all(value, DIGIT, true, false)
}

/// PHP's `ctype_lower`.
#[must_use]
pub fn ctype_lower(value: &Mixed) -> bool {
    all(value, LOWER, false, false)
}

/// PHP's `ctype_graph`.
#[must_use]
pub fn ctype_graph(value: &Mixed) -> bool {
    all(value, GRAPH, true, true)
}

/// PHP's `ctype_print`.
#[must_use]
pub fn ctype_print(value: &Mixed) -> bool {
    all(value, PRINT, true, true)
}

/// PHP's `ctype_punct`.
#[must_use]
pub fn ctype_punct(value: &Mixed) -> bool {
    all(value, PUNCT, false, false)
}

/// PHP's `ctype_space`.
#[must_use]
pub fn ctype_space(value: &Mixed) -> bool {
    all(value, SPACE, false, false)
}

/// PHP's `ctype_upper`.
#[must_use]
pub fn ctype_upper(value: &Mixed) -> bool {
    all(value, UPPER, false, false)
}

/// PHP's `ctype_xdigit`.
#[must_use]
pub fn ctype_xdigit(value: &Mixed) -> bool {
    all(value, XDIGIT, true, false)
}
