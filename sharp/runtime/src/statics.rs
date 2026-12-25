//! What a request's PHP texts keep between calls.
//!
//! Each `static` declaration has one shared value. Each global has one value, which the frame that runs borrows from
//! the table and gives back before any other code runs.

use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;

use crate::mixed::Mixed;
use crate::shared::Shared;

thread_local! {
    static HELD: RefCell<HashMap<Vec<u8>, Shared>> = RefCell::default();
    /// Each global by its name, with no value while a frame has it.
    static GLOBALS: RefCell<HashMap<Vec<u8>, Option<Mixed>>> = RefCell::default();
    static IN_FUNCTION: Cell<bool> = const { Cell::new(true) };
}

/// Takes the global's value out of the table, or nothing where a frame has it or none gave it one.
#[must_use]
pub fn borrow(name: &[u8]) -> Option<Mixed> {
    GLOBALS.with_borrow_mut(|globals| match globals.get_mut(name) {
        Some(value) => value.take(),
        None => {
            globals.insert(name.to_vec(), None);
            None
        }
    })
}

/// Puts back a global a frame borrowed. It does nothing for one already in the table.
pub fn give_back(name: &[u8], value: impl FnOnce() -> Mixed) {
    GLOBALS.with_borrow_mut(|globals| {
        if let Some(held @ None) = globals.get_mut(name) {
            *held = Some(value());
        }
    });
}

/// Says whether a text now runs with a function's variables, whose top level holds no globals, and gives what was
/// said before. Compiled code runs a text so, unless it says the text is the script.
#[must_use]
pub fn in_function(value: bool) -> bool {
    IN_FUNCTION.replace(value)
}

/// What a program calls before it runs a PHP script, whose top-level variables are then its globals. It gives whether
/// it was said already.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_script_scope() -> bool {
    !IN_FUNCTION.replace(false)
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
    // Each table is empty before its values go, whose destructors may declare one again.
    drop(HELD.take());
    drop(GLOBALS.take());
}
