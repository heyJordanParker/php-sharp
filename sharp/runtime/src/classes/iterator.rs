//! `foreach` over an object of a program's class that is PHP's `Iterator` or `IteratorAggregate`, which calls the
//! methods those interfaces name.

use crate::classes::array_object;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names;
use crate::names::Words;
use crate::value::Key;
use crate::value::Slot;

fn has(value: &Mixed, method: &[u8]) -> bool {
    names::has_method(&names::class_of(value, b""), method)
}

fn call(value: &Mixed, method: &[u8]) -> Mixed {
    names::invoke_method(method, vec![value.clone()], &names::class_of(value, b""))
}

/// What a `foreach` walks in place of the value: what `getIterator` gives, down to one that has none. The objects
/// the runtime walks itself stay as they are.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_iterator(value: &Slot) -> Words {
    let mut walked = Mixed::clone(&borrowed(value));
    if let Some(elements) = elements(&walked) {
        walked = elements;
    }
    while let Mixed::Object(object) = &walked
        && object.properties().is_none()
        && array_object::array_of(object).is_none()
        && has(&walked, b"getIterator")
    {
        walked = call(&walked, b"getIterator");
    }

    Words::new(walked)
}

/// What an object of a class that is an `Iterable` gives for a `foreach`: its `elements`.
pub(crate) fn elements(value: &Mixed) -> Option<Mixed> {
    let Mixed::Object(object) = value else {
        return None;
    };
    (object.properties().is_none() && !has(value, b"getIterator") && has(value, b"elements"))
        .then(|| call(value, b"elements").received())
}

/// The entry an `Iterator` of the program gives after `from` turns, where the object is one.
pub(crate) fn walked(value: &Mixed, from: usize, keyed: bool) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    if !has(value, b"valid") {
        return None;
    }
    let _ = call(value, if from == 0 { b"rewind" } else { b"next" });
    if !call(value, b"valid").to_bool() {
        return Some(None);
    }
    let current = call(value, b"current");
    let key = keyed.then(|| crate::compiled::key(&call(value, b"key")));

    Some(Some((from + 1, key, current)))
}
