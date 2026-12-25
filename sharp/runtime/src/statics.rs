//! PHP's `static` variables: one shared value for each declaration, which every call of its function reads and writes
//! until the request ends.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::shared::Shared;

thread_local! {
    static HELD: RefCell<HashMap<Vec<u8>, Shared>> = RefCell::default();
}

/// The value of the declaration the key names, once a call has given it one.
#[must_use]
pub fn found(key: &[u8]) -> Option<Shared> {
    HELD.with_borrow(|held| held.get(key).cloned())
}

pub fn keep(key: Vec<u8>, value: Shared) {
    HELD.with_borrow_mut(|held| held.insert(key, value));
}

/// Lets go of every value, as PHP does when a request ends.
pub fn forget() {
    // The table is empty before the values go, whose destructors may declare one again.
    drop(HELD.take());
}
