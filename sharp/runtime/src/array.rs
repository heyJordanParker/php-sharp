//! ext/standard/array.c, and `implode` of string.c.

use crate::ValueError;
use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::value::Key;
use crate::value::Text;

fn key_value(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
    }
}

fn owned_key_value(key: Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(word),
        Key::Text(text) => Mixed::String(text),
    }
}

/// PHP's `array_keys`, of every key, or of those whose value is `filter`.
#[must_use]
pub fn array_keys(array: &Array, filter: Option<&Mixed>, strict: bool) -> Array {
    let wanted = array.iter().filter(|(_, value)| filter.is_none_or(|filter| matches(filter, value, strict)));

    Array::list(wanted.map(|(key, _)| key_value(&key)))
}

/// PHP's `array_values`.
#[must_use]
pub fn array_values(array: &Array) -> Array {
    Array::list(array.iter().map(|(_, value)| value))
}

fn matches(needle: &Mixed, value: &Mixed, strict: bool) -> bool {
    if strict { needle.identical(value) } else { needle.equals(value) }
}

/// PHP's `array_search`: the first key whose value is `needle`.
#[must_use]
pub fn array_search(needle: &Mixed, haystack: &Array, strict: bool) -> Option<Mixed> {
    haystack.position(needle, strict).map(owned_key_value)
}

/// PHP's `in_array`.
#[must_use]
pub fn in_array(needle: &Mixed, haystack: &Array, strict: bool) -> bool {
    haystack.position(needle, strict).is_some()
}

/// PHP's `array_merge`: string keys keep their names, and int keys are numbered anew.
#[must_use]
pub fn array_merge(arrays: &[Array]) -> Array {
    let mut merged = Array::new();
    for array in arrays {
        for (key, value) in array.iter() {
            match key {
                Key::Word(_) => merged.push(value),
                Key::Text(_) => merged.insert(key, value),
            }
        }
    }

    merged
}

/// Puts an entry at the end of an array that keeps string keys, and int keys when `preserve` says so.
fn append(array: &mut Array, key: Key, value: Mixed, preserve: bool) {
    match key {
        Key::Word(_) if !preserve => array.push(value),
        _ => array.insert(key, value),
    }
}

/// PHP's `array_reverse`.
#[must_use]
pub fn array_reverse(array: &Array, preserve_keys: bool) -> Array {
    let entries: Vec<(Key, Mixed)> = array.iter().collect();
    let mut reversed = Array::new();
    for (key, value) in entries.into_iter().rev() {
        append(&mut reversed, key, value, preserve_keys);
    }

    reversed
}

/// PHP's `array_slice`.
#[must_use]
pub fn array_slice(array: &Array, offset: i64, length: Option<i64>, preserve_keys: bool) -> Array {
    let size = array.len() as i64;
    let start = if offset < 0 { offset.saturating_add(size).max(0) } else { offset.min(size) };
    let rest = size - start;
    let taken = match length {
        Some(length) if length < 0 => length.saturating_add(rest).max(0),
        Some(length) => length.min(rest),
        None => rest,
    };
    let mut slice = Array::new();
    for (key, value) in array.iter().skip(start as usize).take(taken as usize) {
        append(&mut slice, key, value, preserve_keys);
    }

    slice
}

/// The key `array_flip`, `array_combine` and `array_fill_keys` make of a value.
fn key_from(value: &Mixed, warn: &mut Warn<'_>) -> Key {
    match value {
        Mixed::Int(value) => Key::Word(*value),
        Mixed::String(text) => key_of(text),
        _ => key_of(&Text::new(text_of(value, warn))),
    }
}

/// PHP's `array_flip`, which takes ints and strings and warns of any other value.
#[must_use]
pub fn array_flip(array: &Array, warn: &mut Warn<'_>) -> Array {
    let mut flipped = Array::new();
    for (key, value) in array.iter() {
        if matches!(value, Mixed::Int(_) | Mixed::String(_)) {
            flipped.insert(key_from(&value, warn), key_value(&key));
        } else {
            warn("array_flip(): Can only flip string and integer values, entry skipped");
        }
    }

    flipped
}

/// PHP's `array_fill_keys`.
#[must_use]
pub fn array_fill_keys(keys: &Array, value: &Mixed, warn: &mut Warn<'_>) -> Array {
    let mut filled = Array::new();
    for (_, key) in keys.iter() {
        filled.insert(key_from(&key, warn), value.clone());
    }

    filled
}

/// PHP's `array_combine`.
///
/// # Errors
///
/// Returns PHP's `ValueError` when the two differ in length.
pub fn array_combine(keys: &Array, values: &Array, warn: &mut Warn<'_>) -> Result<Array, ValueError> {
    if keys.len() != values.len() {
        return Err(ValueError(
            "array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements",
        ));
    }
    let mut combined = Array::new();
    for ((_, key), (_, value)) in keys.iter().zip(values.iter()) {
        combined.insert(key_from(&key, warn), value);
    }

    Ok(combined)
}

/// PHP's `implode`.
#[must_use]
pub fn implode(separator: &[u8], pieces: &Array, warn: &mut Warn<'_>) -> Vec<u8> {
    let mut joined = Vec::new();
    for (at, (_, piece)) in pieces.iter().enumerate() {
        if at > 0 {
            joined.extend_from_slice(separator);
        }
        match &piece {
            Mixed::String(text) => joined.extend_from_slice(text),
            _ => joined.extend_from_slice(&text_of(&piece, warn)),
        }
    }

    joined
}
