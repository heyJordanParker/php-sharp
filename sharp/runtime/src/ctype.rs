//! C's byte classes under `C.UTF-8`, the `LC_CTYPE` PHP's engine sets as it starts. A C library can count bytes above
//! 127 there: Apple's reads 0xC3 as a letter.

use std::ffi::c_int;
use std::sync::LazyLock;

const ALPHA: u8 = 1;
const ALNUM: u8 = 2;
const CNTRL: u8 = 4;
const SPACE: u8 = 8;

static CLASSES: LazyLock<[u8; 256]> = LazyLock::new(|| {
    // SAFETY: both names end in NUL. The locale lives as long as the process.
    let locale = unsafe { libc::newlocale(libc::LC_CTYPE_MASK, c"C.UTF-8".as_ptr(), std::ptr::null_mut()) };
    // SAFETY: `uselocale` changes this thread's locale alone, and takes a null one as no change.
    let before = unsafe { libc::uselocale(locale) };
    let classes = std::array::from_fn(|byte| {
        let byte = byte as c_int;
        // SAFETY: each takes any value of a byte.
        let alpha = unsafe { libc::isalpha(byte) };
        // SAFETY: as above.
        let alnum = unsafe { libc::isalnum(byte) };
        // SAFETY: as above.
        let cntrl = unsafe { libc::iscntrl(byte) };
        // SAFETY: as above.
        let space = unsafe { libc::isspace(byte) };

        [(alpha, ALPHA), (alnum, ALNUM), (cntrl, CNTRL), (space, SPACE)]
            .iter()
            .fold(0, |classes, &(is, class)| if is == 0 { classes } else { classes | class })
    });
    // SAFETY: `before` is the locale the thread had.
    unsafe { libc::uselocale(before) };

    classes
});

fn is(byte: u8, class: u8) -> bool {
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
    let classes: &[u8; 256] = &CLASSES;

    move |byte| classes[usize::from(byte)] & ALNUM != 0
}

pub(crate) fn is_space(byte: u8) -> bool {
    is(byte, SPACE)
}
