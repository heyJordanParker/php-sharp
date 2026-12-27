//! `$value[$key]` where the program knows no type of `$value`: an array's entry, or the method of an object that PHP's
//! `ArrayAccess` and `Countable` name.

use std::mem::ManuallyDrop;

use crate::classes::array_object;
use crate::compiled::key;
use crate::compiled::owned;
use crate::console;
use crate::handlers;
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::classes::pdo;
use crate::mixed::borrowed;
use crate::names;
use crate::names::Words;
use crate::value::Slot;
use crate::value::Text;

/// Calls the object's method, which takes another holder of the object and of each value, or throws PHP's `Error` for
/// an object that has none.
fn call(object: &Mixed, method: &[u8], values: &[&Mixed]) -> Mixed {
    if let Some(answer) = pdo::offset(object, method, values) {
        return answer;
    }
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

#[unsafe(no_mangle)]
pub extern "C" fn sharp_offset_set(slot: &mut Slot, key_word: u64, key_tag: u64, value_word: u64, value_tag: u64) {
    let (at, value) = (borrowed(&[key_word, key_tag]), borrowed(&[value_word, value_tag]));
    changed(slot, |held| match held {
        Mixed::Array(array) => array.insert(key(&at), Mixed::clone(&value)),
        Mixed::Null => {
            let mut array = Array::new();
            array.insert(key(&at), Mixed::clone(&value));
            *held = Mixed::Array(array);
        }
        Mixed::Object(_) => drop(call(held, b"offsetSet", &[&at, &value])),
        other => refuse(other),
    });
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
    changed(slot, |held| match held {
        Mixed::Array(array) => array.push(Mixed::clone(&value)),
        Mixed::Null => {
            let mut array = Array::new();
            array.push(Mixed::clone(&value));
            *held = Mixed::Array(array);
        }
        Mixed::Object(_) => drop(call(held, b"offsetSet", &[&Mixed::Null, &value])),
        other => refuse(other),
    });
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
