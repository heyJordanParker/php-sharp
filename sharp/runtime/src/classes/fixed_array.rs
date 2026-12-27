//! ext/spl's `SplFixedArray`, whose object holds a set number of values under the offsets from 0.

use std::cell::RefCell;
use std::ffi::c_void;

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

struct Held {
    values: RefCell<Vec<Mixed>>,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"SplFixedArray",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getSize", size),
        (b"count", size),
        (b"setSize", set_size),
        (b"toArray", to_array),
        (b"jsonSerialize", to_array),
        (b"__serialize", to_array),
        (b"offsetExists", offset_exists),
        (b"offsetGet", offset_get),
        (b"offsetSet", offset_set),
        (b"offsetUnset", offset_unset),
    ],
    statics: &[(b"fromArray", from_array)],
};

/// What a `foreach` reaches at the position, where the object is one.
pub(crate) fn walked(object: &Reference, from: usize) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    let held = object.held_by::<Held>(&TABLE)?;
    let value = held.values.borrow().get(from).cloned();

    Some(value.map(|value| (from + 1, Some(Key::Word(from as i64)), value)))
}

/// Throws the exception, and gives the null the call then has.
fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

fn made(values: Vec<Mixed>) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, Held { values: RefCell::new(values) }))
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of SplFixedArray runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of SplFixedArray runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

/// The size a call passes to the method, 0 where it passes none, and PHP's exception for one it refuses.
fn size_given(value: Option<Mixed>, method: &str) -> Option<usize> {
    let value = value.unwrap_or(Mixed::Int(0));
    let size = match compiled::argument(value, compiled::mask("int")) {
        Ok(Mixed::Int(size)) => size,
        Ok(value) | Err(value) => {
            let given = names::type_name(&value);
            let message = format!("SplFixedArray::{method}(): Argument #1 ($size) must be of type int, {given} given");
            thrown(b"typeerror", &message);

            return None;
        }
    };
    let found = usize::try_from(size).ok();
    if found.is_none() {
        let message = format!("SplFixedArray::{method}(): Argument #1 ($size) must be greater than or equal to 0");
        thrown(b"valueerror", &message);
    }

    found
}

/// The offset the value names, where the array of `length` values has it, and PHP's exception for any other.
fn offset(value: Option<&Mixed>, length: usize) -> Option<usize> {
    let offset = match value {
        Some(Mixed::Int(offset)) => *offset,
        Some(Mixed::Float(offset)) => *offset as i64,
        Some(Mixed::Bool(offset)) => i64::from(*offset),
        Some(Mixed::String(text)) if matches!(compiled::key(&Mixed::String(text.clone())), Key::Word(_)) => {
            std::str::from_utf8(text).ok().and_then(|text| text.parse().ok()).unwrap_or(-1)
        }
        other => {
            let given = names::type_name(other.unwrap_or(&Mixed::Null));
            thrown(b"typeerror", &format!("Cannot access offset of type {given} on SplFixedArray"));

            return None;
        }
    };
    let found = usize::try_from(offset).ok().filter(|offset| *offset < length);
    if found.is_none() {
        thrown(b"outofboundsexception", "Index invalid or out of range");
    }

    found
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let given = taken(unsafe { passed(arguments, count) }).into_iter().next();
    let Some(size) = size_given(given, "__construct") else {
        return Words::default();
    };

    Words::new(made(vec![Mixed::Null; size]))
}

unsafe extern "C" fn from_array(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut given = taken(unsafe { passed(arguments, count) }).into_iter();
    let array = match given.next() {
        Some(Mixed::Array(array)) => array,
        value => {
            let given = names::type_name(value.as_ref().unwrap_or(&Mixed::Null));
            let message =
                format!("SplFixedArray::fromArray(): Argument #1 ($array) must be of type array, {given} given");
            thrown(b"typeerror", &message);

            return Words::default();
        }
    };
    if !given.next().is_none_or(|preserve| preserve.to_bool()) {
        return Words::new(made(array.iter().map(|(_, value)| value).collect()));
    }
    let mut values = Vec::new();
    for (key, value) in array.iter() {
        let Some(at) = (match key {
            Key::Word(word) => usize::try_from(word).ok(),
            Key::Text(_) => None,
        }) else {
            thrown(b"invalidargumentexception", "array must contain only positive integer keys");

            return Words::default();
        };
        if at >= values.len() {
            values.resize(at + 1, Mixed::Null);
        }
        values[at] = value;
    }

    Words::new(made(values))
}

unsafe extern "C" fn size(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.values.borrow().len() as i64))
}

unsafe extern "C" fn set_size(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let Some(size) = size_given(values.into_iter().next(), "setSize") else {
            return Mixed::Null;
        };
        // What it cuts off drops once the array is no longer borrowed, since that may run code of the program.
        let cut = {
            let mut values = held.values.borrow_mut();
            let cut = if size < values.len() { values.split_off(size) } else { Vec::new() };
            values.resize(size, Mixed::Null);
            cut
        };
        drop(cut);

        Mixed::Bool(true)
    })
}

unsafe extern "C" fn to_array(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Array(Array::from(held.values.borrow().clone())))
}

unsafe extern "C" fn offset_exists(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let values_held = held.values.borrow();
        let found = offset(values.first(), usize::MAX).and_then(|at| values_held.get(at));

        Mixed::Bool(found.is_some_and(|value| !matches!(value, Mixed::Null)))
    })
}

unsafe extern "C" fn offset_get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let length = held.values.borrow().len();

        offset(values.first(), length).and_then(|at| held.values.borrow().get(at).cloned()).unwrap_or(Mixed::Null)
    })
}

/// Writes the value at the offset, and drops what it takes the place of once the array is no longer borrowed.
fn write(held: &Held, at: Option<&Mixed>, value: Mixed) {
    let length = held.values.borrow().len();
    if let Some(at) = offset(at, length) {
        let old = std::mem::replace(&mut held.values.borrow_mut()[at], value);
        drop(old);
    }
}

unsafe extern "C" fn offset_set(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, mut values| {
        let value = values.pop().unwrap_or(Mixed::Null);
        match values.first() {
            None | Some(Mixed::Null) => drop(thrown(b"error", "[] operator not supported for SplFixedArray")),
            at => write(held, at, value),
        }

        Mixed::Null
    })
}

unsafe extern "C" fn offset_unset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        write(held, values.first(), Mixed::Null);

        Mixed::Null
    })
}

/// Each element, as a public property under its index.
pub(super) fn shown(object: &Reference) -> Option<Vec<names::Property>> {
    let held = object.held_by::<Held>(&TABLE)?;
    let values = held.values.borrow().clone();
    let entries = values.into_iter().enumerate().map(|(index, value)| names::Property {
        name: index.to_string().into_bytes(),
        visibility: names::Visibility::Public,
        declared_by: super::INDEX.to_vec(),
        value,
        unwritten: None,
    });

    Some(entries.collect())
}
