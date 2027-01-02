//! Zend/zend_builtin_functions.stub.php's `stdClass`, whose objects hold the properties the program gives them, in the
//! order it gave them, each under its name as text.

use crate::value::no_object_key;
use std::mem::ManuallyDrop;
use std::sync::atomic::AtomicUsize;

use crate::classes;
use crate::classes::date_time;
use crate::classes::overloaded;
use crate::compiled::key_value;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::mixed::key_of;
use crate::names;
use crate::names::Visibility;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;
use crate::value::name_key;
use crate::var;

pub const NAME: &[u8] = b"stdClass";

/// A new object with no property.
#[must_use]
pub fn new() -> Mixed {
    Mixed::Object(Reference::dynamic())
}

/// PHP's `(object)`: an object is itself, an array gives its entries as properties, null gives no property, and any
/// other value is the property `scalar`.
#[must_use]
pub fn to_object(value: &Mixed) -> Mixed {
    let object = match value {
        Mixed::Object(_) => return value.clone(),
        _ => new(),
    };
    match value {
        Mixed::Null => {}
        Mixed::Array(array) => {
            for (key, value) in array.iter() {
                let name = match &key {
                    Key::Text(name) => name.clone(),
                    Key::Word(word) => Text::new(word.to_string().into_bytes()),
                    Key::Object(_) => no_object_key(),
                };
                set_property(&object, &name, value);
            }
        }
        scalar => set_property(&object, &Text::new(b"scalar".to_vec()), scalar.clone()),
    }

    object
}

/// What `$object->name` reads, with PHP's warning at the line of the file where nothing holds the name.
///
/// # Panics
///
/// Panics where the property was never written, and no loaded class is PHP's `Error`.
pub fn property(object: &Mixed, name: &Text, kept: &AtomicUsize, file: &[u8], line: impl Fn() -> i64) -> Mixed {
    let warn = |message: String| names::calling_at(file, line(), b"", b"", || names::warn(&message));
    let Mixed::Object(held) = object else {
        warn(format!("Attempt to read property \"{}\" on {}", shown(name), names::type_name(object)));
        return Mixed::Null;
    };

    let found = find(held, name, kept);
    if matches!(found, Some(Mixed::Null))
        && let Some(declared_by) = names::never_written(held, name)
    {
        let class = String::from_utf8_lossy(&declared_by);
        let message = format!("Typed property {class}::${} must not be accessed before initialization", shown(name));
        assert!(names::raise(b"error", &message), "{message}");
    }

    // A property with no type that an `unset` removed is found by nobody, as a property that was never declared.
    let found = if matches!(found, Some(Mixed::Null)) && names::removed(held, name) { None } else { found };

    found.or_else(|| overloaded::call(held, b"__get", name, None)).unwrap_or_else(|| {
        let class = names::class_of(object, b"");
        // The warning can run the program's handler, which may drop the object.
        let _held = held.clone();
        warn(format!("Undefined property: {}::${}", String::from_utf8_lossy(&class), shown(name)));
        Mixed::Null
    })
}

fn find(object: &Reference, name: &Text, kept: &AtomicUsize) -> Option<Mixed> {
    let held = object.with_properties(|properties| properties.get_at(&name_key(name), kept));

    held.unwrap_or_else(|| names::field(object, name))
}

/// The value of the property the object holds, or gives through `__isset` and `__get`, where the code that makes the
/// running call reaches it.
pub(crate) fn held_under(object: &Reference, name: &Text) -> Option<Mixed> {
    let class = names::class_of(&Mixed::Object(object.clone()), b"");
    if let Some(declared) = names::property_declared(&class, Some(object), name) {
        let reached = names::caller(|from, _| names::reaches(declared.visibility, &declared.declared_by, from));
        if reached {
            return names::property_value(object, name).filter(|_| names::never_written(object, name).is_none());
        }
    }
    let set = overloaded::call(object, b"__isset", name, None).is_some_and(|set| set.to_bool());

    set.then(|| overloaded::call(object, b"__get", name, None)).flatten()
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
    if held.with_properties(|_| ()).is_none()
        && !names::has_slot(held, name)
        && overloaded::call(held, b"__set", name, Some(value.clone())).is_some()
    {
        return;
    }
    let Some(value) = names::set_field(held, name, value) else {
        return;
    };
    let written = held.edit_properties(|properties| properties.insert(Key::Text(name.clone()), value));
    assert!(written, "a property of a declared class is written on a value of any type");
}

/// Whether PHP's `isset` of `$object->name` holds.
#[must_use]
pub fn isset(object: &Mixed, name: &Text, kept: &AtomicUsize) -> bool {
    let Mixed::Object(held) = object else {
        return false;
    };

    let set = held.with_properties(|properties| properties.is_set_at(&name_key(name), kept));

    set.unwrap_or_else(|| {
        if names::has_slot(held, name) {
            return names::field(held, name).is_some_and(|value| !matches!(value, Mixed::Null));
        }

        overloaded::call(held, b"__isset", name, None).is_some_and(|held| held.to_bool())
    })
}

/// Runs PHP's `unset` of `$object->name` as code of the class `from` does, or of none.
pub fn unset(object: &Mixed, name: &Text, from: &[u8]) {
    let Mixed::Object(held) = object else {
        return;
    };
    if held.with_properties(|_| ()).is_none()
        && !names::has_slot(held, name)
        && overloaded::call(held, b"__unset", name, None).is_some()
    {
        return;
    }
    if !names::refused_unset(held, name, from) {
        // An object of a declared class holds no property but those it declares.
        held.edit_properties(|properties| {
            properties.remove(&Key::Text(name.clone()));
        });
    }
}

/// The properties of a declared class's object under the names PHP gives them in an array, which say who reads each.
pub(crate) fn mangled(shape: names::Shape) -> Array {
    let mut array = Array::new();
    for property in shape.properties {
        let name = match property.visibility {
            Visibility::Public => property.name,
            Visibility::Protected => [b"\0*\0".as_slice(), &property.name].concat(),
            Visibility::Private => [b"\0", property.declared_by.as_slice(), b"\0", &property.name].concat(),
        };
        array.insert(key_of(&Text::new(name)), property.value);
    }

    array
}

/// PHP's `(array)` cast of a value.
///
#[must_use]
pub fn to_array(value: &Mixed) -> Array {
    match value {
        Mixed::Null => Array::new(),
        Mixed::Array(array) => array.clone(),
        Mixed::Object(held) => {
            if let Some(array) = date_time::array(held).or_else(|| super::array_object::array_of(held)) {
                return array;
            }
            let Some(held) = held.properties() else {
                // A closure has no property to read, so it stands alone, as any other value does.
                return var::shape(held).map_or_else(|| Array::list([value.clone()]), mangled);
            };
            let mut array = Array::new();
            for (key, value) in held.iter() {
                let key = match &key {
                    Key::Text(name) => key_of(name),
                    Key::Word(word) => Key::Word(*word),
                    Key::Object(_) => no_object_key(),
                };
                array.insert(key, value);
            }

            array
        }
        value => Array::list([value.clone()]),
    }
}

/// The first entry of a `foreach` over the value at the place `from` or after it.
///
/// Gives the place past it, its key where the loop names one, and its value. A value that holds no list warns at the
/// line of the file.
///
/// An object's properties are read as they are now, so the loop sees what it adds to them.
///
/// Of an object whose class declares its properties, the loop reads those that code of the class `scope` reaches.
#[must_use]
pub fn walk(
    subject: &Mixed,
    from: usize,
    keyed: bool,
    scope: &[u8],
    (file, line): (&[u8], i64),
) -> Option<(usize, Option<Mixed>, Mixed)> {
    let entry = |array: &Array| {
        if keyed {
            array.entry_from(from).map(|(next, key, value)| (next, Some(key_value(&key)), value))
        } else {
            array.value_from(from).map(|(next, value)| (next, None, value))
        }
    };
    match subject {
        Mixed::Array(array) => entry(array),
        Mixed::Object(object) => object.with_properties(entry).unwrap_or_else(|| {
            classes::walked(object, from)
                .map(|held| held.map(|(next, key, value)| (next, key.map(|key| key_value(&key)), value)))
                .or_else(|| classes::iterator::walked(subject, from, keyed))
                .unwrap_or_else(|| declared(object, from, keyed, scope))
        }),
        _ => {
            warn_not_iterable(subject, file, line);
            None
        }
    }
}

/// The entry of a `foreach` over an object's declared properties, at the place `from` or after it.
fn declared(object: &Reference, from: usize, keyed: bool, scope: &[u8]) -> Option<(usize, Option<Mixed>, Mixed)> {
    let mut properties = names::slots(object)?.properties.into_iter().enumerate().skip(from);
    let (at, property) = properties.find(|(_, property)| {
        property.unwritten.is_none() && names::reaches(property.visibility, &property.declared_by, scope)
    })?;

    Some((at + 1, keyed.then(|| key_value(&key_of(&Text::new(property.name)))), property.value))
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
    kept: &AtomicUsize,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    // SAFETY: as above.
    let line = || crate::compiled::int(&borrowed(unsafe { &*line }));

    names::Words::new(property(&object, &name, kept, &file, line))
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

/// `$object->name = $value` as compiled code writes it, which says what class it stands in.
///
/// # Safety
///
/// `object` and `value` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_write(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    value: *const Slot,
    from: ManuallyDrop<Text>,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    // SAFETY: as above.
    let value = Mixed::clone(&borrowed(unsafe { &*value }));
    write_as(&object, &name, value, &from);

    names::Words::default()
}

/// Writes the property as code of the class `from` does.
pub(crate) fn write_as(object: &Mixed, name: &Text, value: Mixed, from: &[u8]) {
    let value = match object {
        Mixed::Object(held) => names::write_field(held, name, value, from),
        _ => Some(value),
    };
    if let Some(value) = value {
        set_property(object, name, value);
    }
}

/// # Safety
///
/// `object` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_isset(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    kept: &AtomicUsize,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });

    names::Words::new(Mixed::Bool(isset(&object, &name, kept)))
}

/// # Safety
///
/// `object` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_property_remove(
    object: *const Slot,
    name: ManuallyDrop<Text>,
    from: ManuallyDrop<Text>,
) -> names::Words {
    // SAFETY: the caller's contract above.
    let object = borrowed(unsafe { &*object });
    unset(&object, &name, &from);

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

/// Writes the key and the value of the next entry of a `foreach` over the value, as `walk` reads it.
///
/// It moves `position` past the entry and says whether there was one. A loop that names no key gives no place for it.
///
/// # Safety
///
/// `subject` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_iteration_next(
    subject: *const Slot,
    position: &mut usize,
    key_out: Option<&mut Slot>,
    value_out: &mut Slot,
    file: ManuallyDrop<Text>,
    line: i64,
    scope: ManuallyDrop<Text>,
) -> bool {
    // SAFETY: the caller's contract above.
    let subject = borrowed(unsafe { &*subject });
    let Some((next, key, value)) = walk(&subject, *position, key_out.is_some(), &scope, (&file, line)) else {
        return false;
    };
    if let (Some(out), Some(key)) = (key_out, key) {
        *out = key.into_slot();
    }
    *value_out = value.into_slot();
    *position = next;

    true
}

/// PHP's `...` before an argument no parameter takes, which throws for a value that holds no list.
///
/// # Panics
///
/// Panics for such a value in a program that has no compiled `Error`.
pub fn unpack(value: &Mixed) {
    unpack_or(value, b"typeerror");
}

/// As `unpack`, which throws an error of the class.
///
/// # Panics
///
/// As `unpack`.
pub(crate) fn unpack_or(value: &Mixed, thrown: &[u8]) {
    if !matches!(value, Mixed::Array(_)) && !names::is_a(value, b"Traversable") {
        let given = names::type_name(value);
        let message = format!("Only arrays and Traversables can be unpacked, {given} given");
        assert!(names::raise(thrown, &message), "{message}");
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

/// # Safety
///
/// `value` points at a value of any type.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_to_object(value: *const Slot) -> names::Words {
    // SAFETY: the caller's contract above.
    names::Words::new(to_object(&crate::mixed::borrowed(unsafe { &*value })))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_std_class_new() -> names::Words {
    names::Words::new(new())
}
