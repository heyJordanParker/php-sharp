//! `$value[$key]` where the program knows no type of `$value`: an array's entry, or the method of an object that PHP's
//! `ArrayAccess` and `Countable` name.

use std::mem::ManuallyDrop;

use crate::DEPRECATION;
use crate::classes::array_object;
use crate::compiled::key;
use crate::compiled::owned;
use crate::console;
use crate::handlers;
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names;
use crate::names::Words;
use crate::value::Slot;
use crate::value::Text;

/// Calls the object's method, which takes another holder of the object and of each value, or throws PHP's `Error` for
/// an object that has none.
fn call(object: &Mixed, method: &[u8], values: &[&Mixed]) -> Mixed {
    let class = names::class_of(object, b"");
    if !names::has_method(&class, method) {
        let message = format!("Cannot use object of type {} as array", String::from_utf8_lossy(&class));
        assert!(names::raise(b"error", &message), "{message}");

        return Mixed::Null;
    }
    let arguments: Vec<Words> =
        std::iter::once(object).chain(values.iter().copied()).map(|value| Words::new(value.clone())).collect();
    let answer = names::call_method(method, &arguments, b"");

    // SAFETY: a call gives one holder of its result.
    unsafe { answer.take() }
}

/// Throws PHP's `Error` for a value that has no entries.
fn refuse(value: &Mixed) {
    let message = format!("Cannot use a value of type {} as an array", names::type_name(value));
    assert!(names::raise(b"error", &message), "{message}");
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_get(value: &Slot, key_slot: &Slot) -> Words {
    let (held, at) = (borrowed(value), borrowed(key_slot));
    let found = match &*held {
        Mixed::Array(array) => array.get(&key(&at)).unwrap_or(Mixed::Null),
        Mixed::Null => Mixed::Null,
        object @ Mixed::Object(_) => call(object, b"offsetGet", &[&at]),
        Mixed::String(text) => match *at {
            Mixed::Int(index) => match string_offset(text.len(), index) {
                Some(place) => Mixed::String(Text::new(vec![text[place]])),
                None => {
                    names::warn(&format!("Uninitialized string offset {index}"));
                    Mixed::String(Text::new(Vec::new()))
                }
            },
            _ => {
                refuse(&held);
                Mixed::Null
            }
        },
        other => {
            refuse(other);
            Mixed::Null
        }
    };

    Words::new(found)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_isset(value: &Slot, key_slot: &Slot) -> bool {
    let (held, at) = (borrowed(value), borrowed(key_slot));
    match &*held {
        Mixed::Array(array) => array.is_set(&key(&at)),
        // An array object is set where its array is, so a null it holds is not.
        Mixed::Object(object) if array_object::array_of(object).is_some() => {
            array_object::array_of(object).is_some_and(|array| array.is_set(&key(&at)))
        }
        object @ Mixed::Object(_) => call(object, b"offsetExists", &[&at]).to_bool(),
        _ => false,
    }
}

/// One step of the chain `??` reads: the property of the name, where the code of `from` may read it, or the entry of the
/// key, and null where there is none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_look_step(held: &Slot, property: bool, key: &Slot, from: ManuallyDrop<Text>) -> Words {
    let step = [Mixed::Bool(property), (*borrowed(key)).clone()];

    Words::new(names::look((*borrowed(held)).clone(), &step, &from))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_unhandled_match(value: &Slot) -> Words {
    Words::new(names::unhandled_match(&borrowed(value)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_exit(status: &Slot) -> Words {
    handlers::exit(&borrowed(status));

    Words::default()
}

/// PHP's `echo`, which writes a text to standard output, or to the output buffer the program opened.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_echo(text: Text) -> bool {
    console::write(|output| output.write_all(&text));

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_silence() -> Words {
    Words::new(Mixed::Int(ini::silence()))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_unsilence(was: &Slot) -> Words {
    if let Mixed::Int(was) = *borrowed(was) {
        ini::unsilence(was);
    }

    Words::new(Mixed::Null)
}

/// Changes what the slot holds by `change`, and puts it back.
fn changed(slot: &mut Slot, change: impl FnOnce(&mut Mixed)) {
    let [word, tag] = *slot;
    let mut value = owned(word, tag);
    change(&mut value);
    *slot = value.into_slot();
}

/// Writes the value at the key of the array, object or text the slot holds.
///
/// # Panics
///
/// Panics for an empty text written to a text's offset in a program that holds no `Error` to throw.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_set(slot: &mut Slot, key_word: u64, key_tag: u64, value_word: u64, value_tag: u64) {
    let (at, value) = (borrowed(&[key_word, key_tag]), borrowed(&[value_word, value_tag]));
    changed(slot, |held| set(held, &at, &value));
}

/// PHP's `$held[$at] = $value` of a value of any type.
///
/// # Panics
///
/// As [`sharp_offset_set`].
pub fn set(held: &mut Mixed, at: &Mixed, value: &Mixed) {
    match held {
        Mixed::Array(array) => array.insert(key(at), value.clone()),
        Mixed::Null | Mixed::Bool(false) => {
            warn_of_false(held);
            let mut array = Array::new();
            array.insert(key(at), value.clone());
            *held = Mixed::Array(array);
        }
        Mixed::Object(_) => drop(call(held, b"offsetSet", &[at, value])),
        Mixed::String(text) => {
            let Mixed::Int(index) = *at else {
                let message = format!("Cannot access offset of type {} on string", names::type_name(at));
                assert!(names::raise(b"error", &message), "{message}");

                return;
            };
            let Some(byte) = (match value {
                Mixed::String(written) => written.first().copied(),
                _ => None,
            }) else {
                let message = "Cannot assign an empty string to a string offset";
                assert!(names::raise(b"error", message), "{message}");

                return;
            };
            let mut bytes = text.to_vec();
            let place = match (string_offset(bytes.len(), index), usize::try_from(index)) {
                (Some(place), _) => place,
                (None, Ok(place)) => {
                    bytes.resize(place + 1, b' ');
                    place
                }
                (None, Err(_)) => {
                    names::warn(&format!("Illegal string offset {index}"));

                    return;
                }
            };
            bytes[place] = byte;
            *held = Mixed::String(Text::new(bytes));
        }
        _ => refuse_scalar(),
    }
}

/// PHP's `$held[] = $value` of a value of any type.
///
/// # Panics
///
/// As [`sharp_offset_set`].
pub fn push(held: &mut Mixed, value: &Mixed) {
    match held {
        Mixed::Array(array) => array.push(value.clone()),
        Mixed::Null | Mixed::Bool(false) => {
            warn_of_false(held);
            let mut array = Array::new();
            array.push(value.clone());
            *held = Mixed::Array(array);
        }
        Mixed::Object(_) => drop(call(held, b"offsetSet", &[&Mixed::Null, value])),
        Mixed::String(_) => {
            let message = "[] operator not supported for strings";
            assert!(names::raise(b"error", message), "{message}");
        }
        _ => refuse_scalar(),
    }
}

/// PHP's notice that `false` becomes an array when it is written into.
fn warn_of_false(held: &Mixed) {
    if matches!(held, Mixed::Bool(false)) {
        names::warn(&format!("{DEPRECATION}Automatic conversion of false to array is deprecated"));
    }
}

fn refuse_scalar() {
    let message = "Cannot use a scalar value as an array";
    assert!(names::raise(b"error", message), "{message}");
}

/// Where the offset `index` of a text of `length` bytes falls, a negative one counting from the end, or none outside it.
fn string_offset(length: usize, index: i64) -> Option<usize> {
    let place = if index < 0 { i64::try_from(length).ok()?.checked_add(index)? } else { index };

    usize::try_from(place).ok().filter(|place| *place < length)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_object_offset_set(object: &Slot, key_slot: &Slot, value: &Slot) -> Words {
    let (held, at, value) = (borrowed(object), borrowed(key_slot), borrowed(value));
    drop(call(&held, b"offsetSet", &[&at, &value]));

    Words::new(Mixed::Null)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_push(slot: &mut Slot, value_word: u64, value_tag: u64) {
    let value = borrowed(&[value_word, value_tag]);
    changed(slot, |held| push(held, &value));
}

/// `unset` of an entry of what holds an `array` alone.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_unset(array: &mut Array, key_word: u64, key_tag: u64) {
    array.remove(&key(&borrowed(&[key_word, key_tag])));
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_unset(slot: &mut Slot, key_word: u64, key_tag: u64) {
    let at = borrowed(&[key_word, key_tag]);
    changed(slot, |held| match held {
        Mixed::Array(array) => {
            array.remove(&key(&at));
        }
        Mixed::Object(_) => drop(call(held, b"offsetUnset", &[&at])),
        Mixed::Null => {}
        other => refuse(other),
    });
}

/// How many entries the array holds, and those of the arrays in it when the mode is `COUNT_RECURSIVE`.
#[must_use]
pub fn entries(array: &Array, mode: i64) -> i64 {
    let mut count = i64::try_from(array.len()).unwrap_or(i64::MAX);
    if mode == 1 {
        for (_, value) in array.iter() {
            if let Mixed::Array(inner) = value {
                count += entries(&inner, mode);
            }
        }
    }

    count
}

/// `count($value, $mode)` of the value, as [`sharp_offset_count`] counts it.
///
/// # Panics
///
/// As [`sharp_offset_count`].
#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_count_mode(value: &Slot, mode: i64) -> i64 {
    match &*borrowed(value) {
        Mixed::Array(array) => entries(array, mode),
        _ => sharp_offset_count(value),
    }
}

/// How many entries an array or a `Countable` object holds.
///
/// # Panics
///
/// Panics for any other value in a program that holds no `TypeError` to throw.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_count(value: &Slot) -> i64 {
    let held = borrowed(value);
    match &*held {
        Mixed::Array(array) => i64::try_from(array.len()).unwrap_or(i64::MAX),
        object @ Mixed::Object(_) if names::has_method(&names::class_of(object, b""), b"count") => {
            match call(object, b"count", &[]) {
                Mixed::Int(count) => count,
                other => i64::from(other.to_bool()),
            }
        }
        other => {
            let message = format!(
                "count(): Argument #1 ($value) must be of type Countable|array, {} given",
                names::type_name(other)
            );
            assert!(names::raise(b"typeerror", &message), "{message}");

            0
        }
    }
}
