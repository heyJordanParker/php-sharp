//! A page has one thread, so nothing of it runs at once.

use std::ffi::c_void;

pub(crate) const fn running() -> bool {
    false
}

pub(crate) const fn numbers() -> Option<*mut c_void> {
    None
}
