//! PHP's `__get`, `__set`, `__isset` and `__unset`, which answer for a property an object does not have.

use std::cell::RefCell;

use crate::mixed::Mixed;
use crate::names;
use crate::value::Reference;
use crate::value::Text;

/// A method running: its object's place, its own name, and the property's.
type Running = (usize, &'static [u8], Vec<u8>);

thread_local! {
    /// The methods running. PHP calls none again for the same object and name.
    static RUNNING: RefCell<Vec<Running>> = const { RefCell::new(Vec::new()) };
}

/// What the method gives for the name, or nothing where the object's class has none or already runs it for them.
pub(crate) fn call(object: &Reference, method: &'static [u8], name: &Text, value: Option<Mixed>) -> Option<Mixed> {
    let held = Mixed::Object(object.clone());
    if !names::has_method(&names::class_of(&held, b""), method) {
        return None;
    }
    let running = (object.object() as usize, method, name.to_vec());
    if RUNNING.with_borrow(|all| all.contains(&running)) {
        return None;
    }
    RUNNING.with_borrow_mut(|all| all.push(running));
    let passed = [Some(held), Some(Mixed::String(name.clone())), value].into_iter().flatten().collect();
    let given = names::invoke_method(method, passed, b"");
    RUNNING.with_borrow_mut(Vec::pop);

    Some(given)
}
