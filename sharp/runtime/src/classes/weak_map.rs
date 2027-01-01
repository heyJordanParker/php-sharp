//! Zend/zend_weakrefs.c's `WeakMap`, which maps objects to values without holding them: an entry goes when its key is
//! freed. A key's flags say a map holds it, so what frees it tells [`sharp_weak_freed`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::classes::weak_reference;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Slot;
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

#[cfg(target_arch = "wasm32")]
static MAPS: crate::wasm::Part<fn(u32)> = crate::wasm::Part::new();

/// Has every map and the weak reference that name an object that is freed let go of it, by its number.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_freed(number: u32) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        weak_reference::freed(number);
        freed(number);
    }
    #[cfg(target_arch = "wasm32")]
    for part in [&weak_reference::MADE, &MAPS] {
        if let Some(freed) = part.get() {
            freed(number);
        }
    }
}

/// Drops the entries of an object that is freed, by its number, from every map that holds it.
fn freed(number: u32) {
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
        set(entries, object, value);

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
            remove(entries, key);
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

/// A new `WeakMap`, which compiled code holds as any object.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_map() -> Reference {
    Reference::built_in(&TABLE, Box::<Entries>::default())
}

/// The entries of the `WeakMap` compiled code holds.
fn entries(map: &Reference) -> &Entries {
    let Some(entries) = map.held_by::<Box<Entries>>(&TABLE) else {
        panic!("compiled code calls a WeakMap's method on a WeakMap");
    };

    entries
}

/// The value under `key`, or null.
fn found(map: &Reference, key: &Reference) -> Option<Mixed> {
    entries(map).values.borrow().get(&Key::Word(i64::from(key.number())))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_map_get(map: ManuallyDrop<Reference>, key: ManuallyDrop<Reference>) -> Words {
    Words::new(found(&map, &key).unwrap_or(Mixed::Null))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_map_has(map: ManuallyDrop<Reference>, key: ManuallyDrop<Reference>) -> bool {
    found(&map, &key).is_some_and(|value| !matches!(value, Mixed::Null))
}

/// # Safety
///
/// `value` points at a value of any type compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_weak_map_set(
    map: ManuallyDrop<Reference>,
    key: ManuallyDrop<Reference>,
    value: *const Slot,
) -> bool {
    // SAFETY: the caller's contract above.
    set(entries(&map), &key, Mixed::of_slot(unsafe { &*value }));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_map_remove(map: ManuallyDrop<Reference>, key: ManuallyDrop<Reference>) -> bool {
    remove(entries(&map), key.number());

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_weak_map_count(map: ManuallyDrop<Reference>) -> i64 {
    entries(&map).values.borrow().len() as i64
}

/// Puts `value` under `key`, whose free then takes it out.
fn set(entries: &Entries, key: &Reference, value: Mixed) {
    let number = key.watch();
    #[cfg(target_arch = "wasm32")]
    MAPS.take_up(freed);
    let old = entries.values.borrow().get(&Key::Word(i64::from(number)));
    if old.is_none() {
        HELD.with(|held| held.borrow_mut().entry(number).or_default().push(std::ptr::from_ref(entries)));
    }
    entries.values.borrow_mut().insert(Key::Word(i64::from(number)), value);
    // The value before it goes once no map is read, since what it frees may be a key or a map itself.
    drop(old);
}

fn remove(entries: &Entries, key: u32) {
    let old = entries.values.borrow().get(&Key::Word(i64::from(key)));
    entries.values.borrow_mut().remove(&Key::Word(i64::from(key)));
    HELD.with(|held| {
        if let Some(maps) = held.borrow_mut().get_mut(&key) {
            maps.retain(|&map| map != std::ptr::from_ref(entries));
        }
    });
    drop(old);
}
