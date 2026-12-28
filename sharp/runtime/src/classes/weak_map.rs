//! Zend/zend_weakrefs.c's `WeakMap`, which maps objects to values without holding them: an entry goes when its key is
//! freed. A key's flags say a map holds it, so what frees it tells [`sharp_weak_freed`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;

use crate::classes::weak_reference;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

/// The values of a map, each under its key's object number, in the order the keys were added.
#[derive(Default)]
struct Entries {
    values: RefCell<Array>,
}

thread_local! {
    /// The maps that hold each key, by the key's object number.
    static HELD: RefCell<HashMap<u32, Vec<*const Entries>>> = RefCell::default();
}

static TABLE: Table = Table::built_in::<Box<Entries>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"WeakMap",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"offsetGet", offset_get),
        (b"offsetSet", offset_set),
        (b"offsetExists", offset_exists),
        (b"offsetUnset", offset_unset),
        (b"count", count),
    ],
    statics: &[],
};

impl Drop for Entries {
    fn drop(&mut self) {
        let numbers: Vec<u32> = self.values.borrow().iter().filter_map(|(key, _)| number(&key)).collect();
        let this = std::ptr::from_ref(self);
        // A thread that ends drops its maps after its list of them.
        let _ = HELD.try_with(|held| {
            let mut held = held.borrow_mut();
            for number in numbers {
                if let Some(maps) = held.get_mut(&number) {
                    maps.retain(|&map| map != this);
                }
            }
        });
    }
}

fn number(key: &Key) -> Option<u32> {
    match key {
        Key::Word(word) => u32::try_from(*word).ok(),
        Key::Text(_) => None,
        Key::Object(_) => None,
    }
}

/// Drops the entries of an object that is freed, by its number, from every map that holds it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_freed(number: u32) {
    weak_reference::freed(number);
    let maps = HELD.try_with(|held| held.borrow_mut().remove(&number)).ok().flatten().unwrap_or_default();
    let key = Key::Word(i64::from(number));
    let values: Vec<Option<Mixed>> = maps
        .into_iter()
        .map(|map| {
            // SAFETY: a map takes itself off the list before it goes.
            let mut entries = unsafe { &*map }.values.borrow_mut();
            let value = entries.get(&key);
            entries.remove(&key);

            value
        })
        .collect();
    // Each value goes once no map is read, since what it frees may be a key or a map itself.
    drop(values);
}

/// What a method of `WeakMap` does with its object's entries and the other values its call passes.
///
/// # Safety
///
/// `arguments` points at `count` values, the first a `WeakMap`, and the call gives one holder of each.
unsafe fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Entries, Vec<Mixed>) -> Mixed) -> Words {
    // SAFETY: the caller's contract above.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: a call gives one holder of each argument.
    let mut values: Vec<Mixed> = words.iter().map(|words| unsafe { words.take() }).collect();
    assert!(!values.is_empty(), "a method of WeakMap runs on its object");
    let object = values.remove(0);
    let Mixed::Object(held) = &object else {
        panic!("a method of WeakMap runs on its object");
    };
    let Some(entries) = held.held_by::<Box<Entries>>(&TABLE) else {
        panic!("a method of WeakMap runs on its object");
    };

    Words::new(answer(entries, values))
}

/// The number of the object a map is given as a key, or none once PHP's error for any other value is thrown.
fn key_of(value: Option<&Mixed>) -> Option<u32> {
    let thrown = match value {
        None | Some(Mixed::Null) => names::raise(b"error", "Cannot append to WeakMap"),
        Some(Mixed::Object(object)) => return Some(object.number()),
        Some(_) => names::raise(b"typeerror", "WeakMap key must be an object"),
    };
    assert!(thrown, "a WeakMap's key must be an object");

    None
}

unsafe extern "C" fn construct(_: *const c_void, _: *const Words, _: usize) -> Words {
    Words::new(Mixed::Object(Reference::built_in(&TABLE, Box::<Entries>::default())))
}

unsafe extern "C" fn offset_get(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |entries: &Entries, values: Vec<Mixed>| {
        let Some(key) = key_of(values.first()) else {
            return Mixed::Null;
        };
        let found = entries.values.borrow().get(&Key::Word(i64::from(key)));
        found.unwrap_or_else(|| {
            let class = values.first().map_or_else(Vec::new, |object| names::class_of(object, b""));
            let class = String::from_utf8_lossy(&class);
            let message = format!("Object {class}#{key} not contained in WeakMap");
            assert!(names::raise(b"error", &message), "{message}");

            Mixed::Null
        })
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn offset_set(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |entries: &Entries, mut values: Vec<Mixed>| {
        let value = values.pop().unwrap_or(Mixed::Null);
        let Some(Mixed::Object(object)) = values.first() else {
            key_of(values.first());

            return Mixed::Null;
        };
        let key = object.watch();
        let new = entries.values.borrow().get(&Key::Word(i64::from(key))).is_none();
        if new {
            HELD.with(|held| held.borrow_mut().entry(key).or_default().push(std::ptr::from_ref(entries)));
        }
        let old = entries.values.borrow().get(&Key::Word(i64::from(key)));
        entries.values.borrow_mut().insert(Key::Word(i64::from(key)), value);
        drop(old);

        Mixed::Null
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn offset_exists(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |entries: &Entries, values: Vec<Mixed>| {
        let found = key_of(values.first()).and_then(|key| entries.values.borrow().get(&Key::Word(i64::from(key))));

        Mixed::Bool(found.is_some_and(|value| !matches!(value, Mixed::Null)))
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn offset_unset(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |entries: &Entries, values: Vec<Mixed>| {
        if let Some(key) = key_of(values.first()) {
            let old = entries.values.borrow().get(&Key::Word(i64::from(key)));
            entries.values.borrow_mut().remove(&Key::Word(i64::from(key)));
            HELD.with(|held| {
                if let Some(maps) = held.borrow_mut().get_mut(&key) {
                    maps.retain(|&map| map != std::ptr::from_ref(entries));
                }
            });
            drop(old);
        }

        Mixed::Null
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn count(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer =
        |entries: &Entries, _: Vec<Mixed>| Mixed::Int(i64::try_from(entries.values.borrow().len()).unwrap_or(i64::MAX));

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}
