//! `__destruct`, which no class of PHP# has.

use std::ptr::NonNull;

use crate::value::Header;

/// Runs the object's `__destruct`, and says whether something holds the object after it.
///
/// # Safety
///
/// `object` is live.
pub unsafe extern "C" fn sharp_destruct(_: NonNull<Header>) -> bool {
    false
}

pub fn forget() {}
