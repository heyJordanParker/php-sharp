//! ext/spl's `ArrayObject` and `ArrayIterator`, whose objects hold an array, which an object and its iterators share.

use crate::value::no_object_key;
use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::compiled;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

/// What an object of either class holds.
struct Held {
    array: Rc<RefCell<Array>>,
    /// Where an iterator is, which `rewind` sets back to the start.
    at: Cell<usize>,
}

static OBJECT: Table = Table::built_in::<Held>();
static ITERATOR: Table = Table::built_in::<Held>();
static RECURSIVE: Table = Table::built_in::<Held>();

pub(crate) static OBJECT_CLASS: BuiltIn = BuiltIn {
    name: b"ArrayObject",
    table: &OBJECT,
    make: construct_object,
    methods: &[
        (b"offsetExists", offset_exists),
        (b"offsetGet", offset_get),
        (b"offsetSet", offset_set),
        (b"offsetUnset", offset_unset),
        (b"append", append),
        (b"count", count),
        (b"getArrayCopy", get_array_copy),
        (b"exchangeArray", exchange_array),
        (b"getIterator", get_iterator),
        (b"__serialize", serialized),
    ],
    statics: &[],
};

const ITERATOR_METHODS: &[(&[u8], names::Call)] = &[
    (b"offsetExists", offset_exists),
    (b"offsetGet", offset_get),
    (b"offsetSet", offset_set),
    (b"offsetUnset", offset_unset),
    (b"append", append),
    (b"count", count),
    (b"getArrayCopy", get_array_copy),
    (b"current", current),
    (b"key", key),
    (b"next", next),
    (b"rewind", rewind),
    (b"valid", valid),
    (b"__serialize", serialized),
];

pub(crate) static ITERATOR_CLASS: BuiltIn = BuiltIn {
    name: b"ArrayIterator",
    table: &ITERATOR,
    make: construct_iterator,
    methods: ITERATOR_METHODS,
    statics: &[],
};

/// An `ArrayIterator` whose entries that are arrays or objects have entries of their own. It has every method of an
/// `ArrayIterator`, and two more.
pub(crate) static RECURSIVE_CLASS: BuiltIn = BuiltIn {
    name: b"RecursiveArrayIterator",
    table: &RECURSIVE,
    make: construct_recursive,
    methods: ITERATOR_METHODS,
    statics: &[],
};

pub(crate) const RECURSIVE_METHODS: [(&[u8], names::Call); 2] =
    [(b"hasChildren", has_children), (b"getChildren", get_children)];

fn held_of(object: &Reference) -> Option<&Held> {
    [&OBJECT, &ITERATOR, &RECURSIVE].into_iter().find_map(|table| object.held_by::<Held>(table))
}

/// PHP's `__serialize`: the flags, the array, the properties and the iterator's class, of which an object here has
/// the array alone.
unsafe extern "C" fn serialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        let array = Mixed::Array(held.array.borrow().clone());

        Mixed::Array(Array::from(vec![Mixed::Int(0), array, Mixed::Array(Array::new()), Mixed::Null]))
    })
}

/// What a `foreach` of an object of either class reaches from the position. It moves an iterator's own place, which
/// `current` reads in the loop.
pub(crate) fn walked(object: &Reference, from: usize) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    if let Some(held) = object.held_by::<Held>(&ITERATOR).or_else(|| object.held_by::<Held>(&RECURSIVE)) {
        held.at.set(from);
    }
    let array = array_of(object)?;

    Some(array.entry_from(from).map(|(next, key, value)| (next, Some(key), value)))
}

/// A copy of the object, whose array is its own.
pub(crate) fn cloned(object: &Reference) -> Option<Mixed> {
    let table = [&OBJECT, &ITERATOR, &RECURSIVE].into_iter().find(|table| object.held_by::<Held>(table).is_some())?;
    let held = object.held_by::<Held>(table)?;
    let array = Rc::new(RefCell::new(held.array.borrow().clone()));

    Some(Mixed::Object(Reference::built_in(table, Held { array, at: Cell::new(held.at.get()) })))
}

/// The array the object holds, where it is an object of either class.
pub(crate) fn array_of(object: &Reference) -> Option<Array> {
    held_of(object).map(|held| held.array.borrow().clone())
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of an array object runs on its object");
    };
    let Some(held) = held_of(&object) else {
        panic!("a method of an array object runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

/// The array an object is made with or takes in place of its own: the one given, a copy of a `stdClass`'s
/// properties, or an empty one. Any other value is PHP's `InvalidArgumentException`.
fn array_given(value: Option<Mixed>) -> Option<Array> {
    match value {
        None => Some(Array::new()),
        Some(Mixed::Array(array)) => Some(array),
        Some(Mixed::Object(object)) if object.properties().is_some() => object.properties(),
        Some(_) => {
            let message = "Passed variable is not an array or object";
            assert!(names::raise(b"invalidargumentexception", message), "{message}");

            None
        }
    }
}

/// An object over the array, of the class of the table.
fn made(table: &'static Table, array: Rc<RefCell<Array>>) -> Mixed {
    Mixed::Object(Reference::built_in(table, Held { array, at: Cell::new(0) }))
}

/// # Safety
///
/// As a call by name.
unsafe fn construct(table: &'static Table, arguments: *const Words, count: usize) -> Words {
    // SAFETY: the caller's contract above.
    let value = taken(unsafe { passed(arguments, count) }).into_iter().next();
    let Some(array) = array_given(value) else {
        return Words::default();
    };

    Words::new(made(table, Rc::new(RefCell::new(array))))
}

unsafe extern "C" fn construct_object(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { construct(&OBJECT, arguments, count) }
}

unsafe extern "C" fn construct_iterator(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { construct(&ITERATOR, arguments, count) }
}

fn keyed(values: &[Mixed]) -> Key {
    compiled::key(values.first().unwrap_or(&Mixed::Null))
}

/// Writes the value under the key, or after the last one, and drops what it takes the place of once the array is no
/// longer borrowed, since that may run code of the program.
fn write(held: &Held, key: Option<Key>, value: Mixed) {
    let old = key.as_ref().and_then(|key| held.array.borrow().get(key));
    match key {
        Some(key) => held.array.borrow_mut().insert(key, value),
        None => held.array.borrow_mut().push(value),
    }
    drop(old);
}

unsafe extern "C" fn offset_exists(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, values| {
        Mixed::Bool(held.array.borrow().get(&keyed(&values)).is_some())
    })
}

unsafe extern "C" fn offset_get(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, values| {
        let key = keyed(&values);
        let found = held.array.borrow().get(&key);
        found.unwrap_or_else(|| {
            let shown = match &key {
                Key::Word(word) => word.to_string(),
                Key::Text(text) => format!("\"{}\"", String::from_utf8_lossy(text)),
                Key::Object(_) => no_object_key(),
            };
            names::warn(&format!("Undefined array key {shown}"));

            Mixed::Null
        })
    })
}

unsafe extern "C" fn offset_set(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, mut values| {
        let value = values.pop().unwrap_or(Mixed::Null);
        let key = match values.first() {
            None | Some(Mixed::Null) => None,
            Some(at) => Some(compiled::key(at)),
        };
        write(held, key, value);

        Mixed::Null
    })
}

unsafe extern "C" fn offset_unset(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, values| {
        let key = keyed(&values);
        let old = held.array.borrow().get(&key);
        held.array.borrow_mut().remove(&key);
        drop(old);

        Mixed::Null
    })
}

unsafe extern "C" fn append(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, mut values| {
        write(held, None, values.pop().unwrap_or(Mixed::Null));

        Mixed::Null
    })
}

unsafe extern "C" fn count(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        Mixed::Int(i64::try_from(held.array.borrow().len()).unwrap_or(i64::MAX))
    })
}

unsafe extern "C" fn get_array_copy(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| Mixed::Array(held.array.borrow().clone()))
}

unsafe extern "C" fn exchange_array(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, values| {
        let Some(array) = array_given(values.into_iter().next()) else {
            return Mixed::Null;
        };

        Mixed::Array(held.array.replace(array))
    })
}

unsafe extern "C" fn get_iterator(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| made(&ITERATOR, Rc::clone(&held.array)))
}

unsafe extern "C" fn construct_recursive(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    unsafe { construct(&RECURSIVE, arguments, count) }
}

unsafe extern "C" fn has_children(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        Mixed::Bool(entry(held).is_some_and(|found| matches!(found.2, Mixed::Array(_) | Mixed::Object(_))))
    })
}

unsafe extern "C" fn get_children(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        let array = array_given(entry(held).map(|found| found.2));

        array.map_or(Mixed::Null, |array| made(&RECURSIVE, Rc::new(RefCell::new(array))))
    })
}

/// The entry the iterator is at, with where the next one is.
fn entry(held: &Held) -> Option<(usize, Key, Mixed)> {
    held.array.borrow().entry_from(held.at.get())
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| entry(held).map_or(Mixed::Null, |found| found.2))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        entry(held).map_or(Mixed::Null, |found| compiled::key_value(&found.1))
    })
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        if let Some((after, ..)) = entry(held) {
            held.at.set(after);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| {
        held.at.set(0);

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| Mixed::Bool(entry(held).is_some()))
}
