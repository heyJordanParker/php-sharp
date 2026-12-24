//! What compiled PHP calls on an array and on a value of any type. A value is its two words, the second of which says
//! what the first one is.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Slot;
use crate::value::Text;

/// The key PHP reads a value as.
///
/// # Panics
///
/// Panics for an array and an object, which are no keys.
fn key(word: u64, tag: u64) -> Key {
    match Mixed::of_slot(&[word, tag]) {
        Mixed::Null => Key::Text(Text::new(Vec::new())),
        Mixed::Bool(value) => Key::Word(i64::from(value)),
        Mixed::Int(value) => Key::Word(value),
        Mixed::Float(value) => Key::Word(value as i64),
        Mixed::String(text) => key_of(&text),
        Mixed::Array(_) | Mixed::Object(_) => panic!("Illegal offset type"),
    }
}

fn key_value(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_new() -> Keyed {
    Array::new().0
}

/// Writes the value of the key to `out`, as another holder of it, or null when the array lacks the key.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_get(array: ManuallyDrop<Keyed>, word: u64, tag: u64, out: &mut Slot) {
    let found = array.find(&key(word, tag));
    *out = found.map_or(Mixed::Null, Mixed::of_slot).into_slot();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_isset(array: ManuallyDrop<Keyed>, word: u64, tag: u64) -> bool {
    array.find(&key(word, tag)).is_some_and(|slot| !matches!(Mixed::of_slot(slot), Mixed::Null))
}

/// Sets a key of the array the slot holds, which takes the value and leaves the key to the caller.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_set(array: &mut Keyed, word: u64, tag: u64, value_word: u64, value_tag: u64) {
    array.put(key(word, tag), [value_word, value_tag]);
}

/// Adds a value to the array the slot holds, which takes it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_push(array: &mut Keyed, word: u64, tag: u64) {
    let next = Key::Word(array.next_key());
    array.put(next, [word, tag]);
}

/// PHP's `$array[$key]++`.
///
/// # Panics
///
/// Panics for a value that is no number and not null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_increment(array: &mut Keyed, word: u64, tag: u64) {
    let key = key(word, tag);
    let Some(slot) = array.find_mut(&key) else {
        array.put(key, Mixed::Int(1).into_slot());
        return;
    };
    // A number and null hold nothing to release.
    *slot = match Mixed::of_slot(slot) {
        Mixed::Null => Mixed::Int(1),
        Mixed::Int(value) => value.checked_add(1).map_or(Mixed::Float(value as f64), Mixed::Int),
        Mixed::Float(value) => Mixed::Float(value + 1.0),
        _ => panic!("Cannot increment this value"),
    }
    .into_slot();
}

/// Writes the key and the value of the first entry at or after `position`, as other holders of them, and moves
/// `position` past it. Says whether there was one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_next(
    array: ManuallyDrop<Keyed>,
    position: &mut usize,
    key_out: &mut Slot,
    value_out: &mut Slot,
) -> bool {
    let Some((found, key, value)) = array.entry_from(*position) else {
        return false;
    };
    *key_out = key_value(key).into_slot();
    *value_out = Mixed::of_slot(value).into_slot();
    *position = found + 1;

    true
}

/// PHP's `(int)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_int(word: u64, tag: u64) -> i64 {
    match Mixed::of_slot(&[word, tag]) {
        Mixed::Null => 0,
        Mixed::Bool(value) => i64::from(value),
        Mixed::Int(value) => value,
        Mixed::Float(value) => value as i64,
        Mixed::String(text) => {
            crate::number::numeric_prefix(&text)
                .and_then(|(written, float)| {
                    if float { written.parse::<f64>().ok().map(|value| value as i64) } else { written.parse().ok() }
                })
                .unwrap_or(0)
        }
        Mixed::Array(array) => i64::from(!array.is_empty()),
        Mixed::Object(_) => 1,
    }
}

/// PHP's `(string)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_text(word: u64, tag: u64) -> Text {
    match Mixed::of_slot(&[word, tag]) {
        Mixed::String(text) => text,
        other => Text::new(text_of(&other, &mut |_| {})),
    }
}
