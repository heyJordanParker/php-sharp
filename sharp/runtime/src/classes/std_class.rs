//! Zend/zend_builtin_functions.stub.php's `stdClass`, whose objects hold the properties the program gives them, in the
//! order it gave them, each under its name as text.

use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::mixed::key_of;
use crate::names;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

pub const NAME: &[u8] = b"stdClass";

/// A new object with no property.
#[must_use]
pub fn new() -> Mixed {
    Mixed::Object(Reference::dynamic())
}

/// What `$object->name` reads, with PHP's warning at the line of the file where nothing holds the name.
#[must_use]
pub fn property(object: &Mixed, name: &Text, file: &[u8], line: i64) -> Mixed {
    let warn = |message: String| names::calling_at(file, line, b"", b"", || names::warn(&message));
    let Mixed::Object(held) = object else {
        warn(format!("Attempt to read property \"{}\" on {}", shown(name), names::type_name(object)));
        return Mixed::Null;
    };

    find(held, name).unwrap_or_else(|| {
        let class = names::class_of(object, b"");
        warn(format!("Undefined property: {}::${}", String::from_utf8_lossy(&class), shown(name)));
        Mixed::Null
    })
}

fn find(object: &Reference, name: &Text) -> Option<Mixed> {
    match object.with_properties(|properties| properties.get(&Key::Text(name.clone()))) {
        Some(found) => found,
        None => names::field(object, name),
    }
}

/// Runs `$object->name = value`.
///
/// # Panics
///
/// Panics on an object whose class declares its properties, which is written by its class.
pub fn set_property(object: &Mixed, name: &Text, value: Mixed) {
    let Mixed::Object(held) = object else {
        let message = format!("Attempt to assign property \"{}\" on {}", shown(name), names::type_name(object));
        assert!(names::raise(b"error", &message), "{message}");
        return;
    };
    let Some(value) = names::set_field(held, name, value) else {
        return;
    };
    let written = held.edit_properties(|properties| properties.insert(Key::Text(name.clone()), value));
    assert!(written, "a property of a declared class is written on a value of any type");
}

/// Whether PHP's `isset` of `$object->name` holds.
#[must_use]
pub fn isset(object: &Mixed, name: &Text) -> bool {
    let Mixed::Object(held) = object else {
        return false;
    };

    find(held, name).is_some_and(|value| !matches!(value, Mixed::Null))
}

/// Runs PHP's `unset` of `$object->name`.
///
/// # Panics
///
/// Panics on an object whose class declares its properties.
pub fn unset(object: &Mixed, name: &Text) {
    let Mixed::Object(held) = object else {
        return;
    };
    let removed = held.edit_properties(|properties| {
        properties.remove(&Key::Text(name.clone()));
    });
    assert!(removed, "a property of a declared class is unset on a value of any type");
}

/// PHP's `(array)` cast of a value.
///
/// # Panics
///
/// Panics for an object whose class declares its properties.
#[must_use]
pub fn to_array(value: &Mixed) -> Array {
    match value {
        Mixed::Null => Array::new(),
        Mixed::Array(array) => array.clone(),
        Mixed::Object(held) => {
            let held = held.properties().unwrap_or_else(|| panic!("an array of a declared class's object"));
            let mut array = Array::new();
            for (key, value) in held.iter() {
                let key = match &key {
                    Key::Text(name) => key_of(name),
                    Key::Word(word) => Key::Word(*word),
                };
                array.insert(key, value);
            }

            array
        }
        value => Array::list([value.clone()]),
    }
}

/// Where the entry a `foreach` over the value stands on next is, at the place `from` or after it, or -1 past the last.
///
/// An object's properties are read as they are now, so the loop sees what it adds to them.
#[must_use]
pub fn next(subject: &Mixed, from: i64, file: &[u8], line: i64) -> i64 {
    let found = entry(subject, from).map(|(at, _, _)| at);
    if found.is_none() && from == 0 && !matches!(subject, Mixed::Array(_) | Mixed::Object(_)) {
        warn_not_iterable(subject, file, line);
    }

    found.map_or(-1, |at| i64::try_from(at).unwrap_or(-1))
}

/// What a `foreach` of a text runs over: the value, or an empty array and PHP's warning for one nothing runs over.
#[must_use]
pub fn iterable(subject: &Mixed, file: &[u8], line: i64) -> Mixed {
    if matches!(subject, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_)) {
        return subject.clone();
    }
    warn_not_iterable(subject, file, line);

    Mixed::Array(Array::new())
}

/// PHP's warning for a `foreach` over a value nothing runs over.
fn warn_not_iterable(subject: &Mixed, file: &[u8], line: i64) {
    let given = names::type_name(subject);
    let message = format!("foreach() argument must be of type array|object, {given} given");
    names::calling_at(file, line, b"", b"", || names::warn(&message));
}

/// The key of the entry at the place `next` gave.
#[must_use]
pub fn key(subject: &Mixed, at: i64) -> Mixed {
    entry(subject, at).map_or(Mixed::Null, |(_, key, _)| match key {
        Key::Word(word) => Mixed::Int(word),
        Key::Text(name) => Mixed::String(name),
    })
}

/// The value of the entry at the place `next` gave.
#[must_use]
pub fn value(subject: &Mixed, at: i64) -> Mixed {
    entry(subject, at).map_or(Mixed::Null, |(_, _, value)| value)
}

fn entry(subject: &Mixed, from: i64) -> Option<(usize, Key, Mixed)> {
    let from = usize::try_from(from).ok()?;
    let found = match subject {
        Mixed::Array(array) => array.entry_from(from),
        Mixed::Object(object) => object
            .with_properties(|properties| properties.entry_from(from))
            .unwrap_or_else(|| panic!("a `foreach` over a declared class")),
        _ => None,
    };

    // `entry_from` gives the place after the entry.
    found.map(|(after, key, value)| (after - 1, key, value))
}

fn shown(name: &Text) -> std::borrow::Cow<'_, str> {
    String::from_utf8_lossy(name)
}

/// Whether the value is an object of this class.
#[must_use]
pub fn is_one(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(object) if properties(object).is_some())
}

/// The properties of an object of this class, none for any other object.
pub(crate) fn properties(object: &Reference) -> Option<Array> {
    object.properties()
}

/// # Safety
///
/// `object` and `line` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    file: ManuallyDrop<Text>,
    line: *const Slot,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    // SAFETY: as above.
    let line = borrowed(unsafe { &*line });

    names::Words::new(property(&object, &name, &file, crate::compiled::int(&line)))
}

/// # Safety
///
/// `object` and `value` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_set(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    value: *const Slot,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    // SAFETY: as above.
    let value = borrowed(unsafe { &*value });
    set_property(&object, &name, Mixed::clone(&value));

    names::Words::default()
}

/// # Safety
///
/// `object` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_isset(object: *const Slot, name: ManuallyDrop<Text>) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });

    names::Words::new(Mixed::Bool(isset(&object, &name)))
}

/// # Safety
///
/// `object` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_unset(object: *const Slot, name: ManuallyDrop<Text>) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    unset(&object, &name);

    names::Words::default()
}

/// # Safety
///
/// `value` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_to_array(value: *const Slot) -> names::Words {
    // SAFETY: the caller's contract above.
    let value = borrowed(unsafe { &*value });

    names::Words::new(Mixed::Array(to_array(&value)))
}

/// # Safety
///
/// `subject`, `at` and `line` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_iteration_next(
    subject: *const Slot,
    at: *const Slot,
    file: ManuallyDrop<Text>,
    line: *const Slot,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let subject = borrowed(unsafe { &*subject });
    // SAFETY: as above.
    let at = borrowed(unsafe { &*at });
    // SAFETY: as above.
    let line = borrowed(unsafe { &*line });
    let found = next(&subject, crate::compiled::int(&at), &file, crate::compiled::int(&line));

    names::Words::new(Mixed::Int(found))
}

/// # Safety
///
/// `subject` and `at` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_iteration_key(subject: *const Slot, at: *const Slot) -> names::Words {
    // SAFETY: the caller's contract above.
    let subject = borrowed(unsafe { &*subject });
    // SAFETY: as above.
    let at = borrowed(unsafe { &*at });
    let at = crate::compiled::int(&at);

    names::Words::new(key(&subject, at))
}

/// # Safety
///
/// `subject` and `at` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_iteration_value(subject: *const Slot, at: *const Slot) -> names::Words {
    // SAFETY: the caller's contract above.
    let subject = borrowed(unsafe { &*subject });
    // SAFETY: as above.
    let at = borrowed(unsafe { &*at });
    let at = crate::compiled::int(&at);

    names::Words::new(value(&subject, at))
}

/// PHP's `...` before an argument no parameter takes, which throws for a value that holds no list.
///
/// # Panics
///
/// Panics for such a value in a program that has no compiled `Error`.
pub fn unpack(value: &Mixed) {
    if !matches!(value, Mixed::Array(_)) && !names::is_a(value, b"Traversable") {
        let given = names::type_name(value);
        let message = format!("Only arrays and Traversables can be unpacked, {given} given");
        assert!(names::raise(b"error", &message), "{message}");
    }
}

/// # Safety
///
/// `value` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_unpack(value: *const Slot) -> names::Words {
    // SAFETY: the caller's contract above.
    let value = borrowed(unsafe { &*value });
    unpack(&value);

    names::Words::default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_std_class_new() -> names::Words {
    names::Words::new(new())
}
