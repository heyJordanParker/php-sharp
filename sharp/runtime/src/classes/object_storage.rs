//! ext/spl's `SplObjectStorage`, which keeps each object once, with a value, in the order they were first set.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;

use super::reflection_class::taken;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

#[derive(Default)]
struct Held {
    /// Each object, under its number, which no other object takes while it is held.
    objects: RefCell<Array>,
    /// Each object's value, under the same number.
    values: RefCell<Array>,
    /// Where the walk is, among the places of `objects` and among its entries.
    at: Cell<(usize, i64)>,
}

impl Held {
    /// Each object with its number, in the order it was first set.
    fn entries(&self) -> Vec<(Key, Mixed)> {
        let objects = self.objects.borrow();
        let found = |from| objects.entry_from(from);
        let mut entries = Vec::with_capacity(objects.len());
        let mut next = found(0);
        while let Some((after, key, object)) = next {
            entries.push((key, object));
            next = found(after);
        }

        entries
    }

    fn remove(&self, key: &Key) {
        let old = (self.objects.borrow().get(key), self.values.borrow().get(key));
        self.objects.borrow_mut().remove(key);
        self.values.borrow_mut().remove(key);
        drop(old);
    }

    fn count(&self) -> Mixed {
        Mixed::Int(i64::try_from(self.objects.borrow().len()).unwrap_or(i64::MAX))
    }

    /// The object the walk is at, with its number and where the next one is.
    fn entry(&self) -> Option<(usize, Key, Mixed)> {
        self.objects.borrow().entry_from(self.at.get().0)
    }
}

static TABLE: Table = Table::built_in::<Box<Held>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"SplObjectStorage",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"offsetExists", offset_exists),
        (b"offsetGet", offset_get),
        (b"offsetSet", offset_set),
        (b"offsetUnset", offset_unset),
        // PHP 8.5 keeps these names, deprecated.
        (b"attach", offset_set),
        (b"contains", offset_exists),
        (b"detach", offset_unset),
        (b"count", count),
        (b"rewind", rewind),
        (b"valid", valid),
        (b"current", current),
        (b"key", key),
        (b"next", next),
        (b"getInfo", get_info),
        (b"setInfo", set_info),
        (b"addAll", add_all),
        (b"removeAll", remove_all),
        (b"removeAllExcept", remove_all_except),
        (b"__serialize", serialized),
    ],
    statics: &[],
};

/// What a `foreach` of a storage reaches from `from`, which holds the place among the objects and, above it, how many
/// came before.
pub(crate) fn walked(object: &Reference, from: usize) -> Option<Option<(usize, Option<Key>, Mixed)>> {
    let held = object.held_by::<Box<Held>>(&TABLE)?;
    let (at, index) = (from & 0xFFFF_FFFF, from >> 32);
    // PHP's `foreach` moves the storage's own walk, which `getInfo` and `current` read in the loop.
    held.at.set((at, i64::try_from(index).unwrap_or(i64::MAX)));
    let found = held.objects.borrow().entry_from(at);

    Some(found.map(|(next, _, found)| {
        let index_key = Key::Word(i64::try_from(index).unwrap_or(i64::MAX));

        (((index + 1) << 32) | next, Some(index_key), found)
    }))
}

/// Calls `answer` with what the object holds, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of SplObjectStorage runs on its object");
    };
    let Some(held) = object.held_by::<Box<Held>>(&TABLE) else {
        panic!("a method of SplObjectStorage runs on its object");
    };

    Words::new(answer(held, values.collect()))
}

/// The key of the object the method is given, or none once PHP's `TypeError` for any other value is thrown.
fn keyed(value: Option<&Mixed>, method: &str) -> Option<Key> {
    let Some(Mixed::Object(object)) = value else {
        let given = value.map_or_else(|| "null".to_owned(), names::type_name);
        let message =
            format!("SplObjectStorage::{method}(): Argument #1 ($object) must be of type object, {given} given");
        assert!(names::raise(b"typeerror", &message), "{message}");

        return None;
    };

    Some(Key::Word(i64::from(object.number())))
}

/// Writes the object's value, and drops the old one once the storage is no longer borrowed, since that may run code of
/// the program.
fn put(values: &RefCell<Array>, key: Key, value: Mixed) {
    let old = values.borrow().get(&key);
    values.borrow_mut().insert(key, value);
    drop(old);
}

unsafe extern "C" fn construct(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&TABLE, Box::<Held>::default())))
}

unsafe extern "C" fn offset_exists(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let key = keyed(values.first(), "offsetExists");

        Mixed::Bool(key.is_some_and(|key| held.objects.borrow().get(&key).is_some()))
    })
}

unsafe extern "C" fn offset_get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let Some(key) = keyed(values.first(), "offsetGet") else {
            return Mixed::Null;
        };
        let value = held.values.borrow().get(&key);
        value.unwrap_or_else(|| {
            let message = "Object not found";
            assert!(names::raise(b"unexpectedvalueexception", message), "{message}");

            Mixed::Null
        })
    })
}

unsafe extern "C" fn offset_set(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        let mut values = values.into_iter();
        let object = values.next();
        let Some(key) = keyed(object.as_ref(), "offsetSet") else {
            return Mixed::Null;
        };
        put(&held.values, key.clone(), values.next().unwrap_or(Mixed::Null));
        if let Some(object) = object {
            put(&held.objects, key, object);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn offset_unset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        if let Some(key) = keyed(values.first(), "offsetUnset") {
            held.remove(&key);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn count(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    method(arguments, length, |held, _| held.count())
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        held.at.set((0, 0));

        Mixed::Null
    })
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Bool(held.entry().is_some()))
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| held.entry().map_or(Mixed::Null, |found| found.2))
}

unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| Mixed::Int(held.at.get().1))
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let index = held.at.get().1.saturating_add(1);
        let after = held.entry().map_or(held.at.get().0, |found| found.0);
        held.at.set((after, index));

        Mixed::Null
    })
}

unsafe extern "C" fn get_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let value = held.entry().and_then(|found| held.values.borrow().get(&found.1));

        value.unwrap_or(Mixed::Null)
    })
}

unsafe extern "C" fn set_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        if let Some((_, key, _)) = held.entry() {
            put(&held.values, key, values.into_iter().next().unwrap_or(Mixed::Null));
        }

        Mixed::Null
    })
}

/// PHP's `__serialize`: each object before its value, then the properties, which a storage has none of.
unsafe extern "C" fn serialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _| {
        let entries = held.entries().into_iter().flat_map(|(key, object)| {
            let value = held.values.borrow().get(&key).unwrap_or(Mixed::Null);

            [object, value]
        });
        let entries = Mixed::Array(Array::from(entries.collect::<Vec<_>>()));

        Mixed::Array(Array::from(vec![entries, Mixed::Array(Array::new())]))
    })
}

/// Calls `answer` with the storage the method is given, or throws PHP's `TypeError` for any other value.
fn with_other(value: Option<&Mixed>, method: &str, answer: impl FnOnce(&Held)) {
    let other = match value {
        Some(Mixed::Object(object)) => object.held_by::<Box<Held>>(&TABLE),
        _ => None,
    };
    let Some(other) = other else {
        let given = value.map_or_else(|| "null".to_owned(), names::type_name);
        let message = format!(
            "SplObjectStorage::{method}(): Argument #1 ($storage) must be of type SplObjectStorage, {given} given"
        );
        assert!(names::raise(b"typeerror", &message), "{message}");

        return;
    };

    answer(other);
}

unsafe extern "C" fn add_all(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        with_other(values.first(), "addAll", |other| {
            for (key, object) in other.entries() {
                let value = other.values.borrow().get(&key).unwrap_or(Mixed::Null);
                put(&held.values, key.clone(), value);
                put(&held.objects, key, object);
            }
        });

        held.count()
    })
}

unsafe extern "C" fn remove_all(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        with_other(values.first(), "removeAll", |other| {
            for (key, _) in other.entries() {
                held.remove(&key);
            }
            held.at.set((0, 0));
        });

        held.count()
    })
}

unsafe extern "C" fn remove_all_except(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, values| {
        with_other(values.first(), "removeAllExcept", |other| {
            for (key, _) in held.entries() {
                let kept = other.objects.borrow().get(&key).is_some();
                if !kept {
                    held.remove(&key);
                }
            }
            held.at.set((0, 0));
        });

        held.count()
    })
}

pub(super) fn shown(object: &Reference) -> Option<Vec<names::Property>> {
    let held = object.held_by::<Box<Held>>(&TABLE)?;
    let entries = held.entries().into_iter().map(|(key, object)| {
        let mut entry = Array::new();
        entry.insert(Key::Text(crate::value::Text::new(b"obj".to_vec())), object);
        let value = held.values.borrow().get(&key).unwrap_or(Mixed::Null);
        entry.insert(Key::Text(crate::value::Text::new(b"inf".to_vec())), value);

        Mixed::Array(entry)
    });
    let storage = Mixed::Array(Array::from(entries.collect::<Vec<_>>()));

    Some(vec![super::kept(b"storage", b"SplObjectStorage", storage)])
}
