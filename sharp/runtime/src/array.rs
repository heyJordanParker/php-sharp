//! ext/standard/array.c, and `implode` of string.c.

use crate::value::no_object_key;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;

use crate::DEPRECATION;
use crate::ValueError;
use crate::Warn;
use crate::mbstring::ValueError as RangeError;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::mt;
use crate::names;
use crate::number::is_numeric;
use crate::number::numeric_prefix;
use crate::sort;
use crate::string;
use crate::value::Key;
use crate::value::Text;

fn key_value(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
        Key::Object(object) => Mixed::Object(object.clone()),
    }
}

fn owned_key_value(key: Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(word),
        Key::Text(text) => Mixed::String(text),
        Key::Object(object) => Mixed::Object(object),
    }
}

/// PHP's `array_keys`, of every key, or of those whose value is `filter`.
#[must_use]
pub fn array_keys(array: &Array, filter: Option<&Mixed>, strict: bool) -> Array {
    if filter.is_none() && array.as_list().is_some() {
        return Array::of_plain((0..array.len() as i64).map(Mixed::Int).collect());
    }
    let wanted = array.iter().filter(|(_, value)| filter.is_none_or(|filter| matches(filter, value, strict)));

    Array::list(wanted.map(|(key, _)| key_value(&key)))
}

/// PHP's `array_values`.
#[must_use]
pub fn array_values(array: &Array) -> Array {
    if array.as_list().is_some() {
        return array.clone();
    }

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
    if let Some(lists) = arrays.iter().map(Array::as_list).collect::<Option<Vec<_>>>() {
        return Array::joined(&lists);
    }
    let mut merged = Array::new();
    for array in arrays {
        for (key, value) in array.iter() {
            match key {
                Key::Word(_) => merged.push(value),
                Key::Text(_) => merged.insert(key, value),
                Key::Object(_) => merged.insert(key, value),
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
    if !preserve_keys && let Some(values) = array.as_list() {
        return Array::list(values.iter().rev().cloned());
    }
    let entries: Vec<(Key, Mixed)> = array.iter().collect();
    let mut reversed = Array::new();
    for (key, value) in entries.into_iter().rev() {
        append(&mut reversed, key, value, preserve_keys);
    }

    reversed
}

/// The entries `offset` and `length` name in an array of `size` entries, cut to the array.
fn span(size: usize, offset: i64, length: Option<i64>) -> Range<usize> {
    let size = size as i64;
    let start = if offset < 0 { offset.saturating_add(size).max(0) } else { offset.min(size) };
    let rest = size - start;
    let taken = match length {
        Some(length) if length < 0 => length.saturating_add(rest).max(0),
        Some(length) => length.min(rest),
        None => rest,
    };

    start as usize..(start + taken) as usize
}

/// PHP's `array_slice`.
#[must_use]
pub fn array_slice(array: &Array, offset: i64, length: Option<i64>, preserve_keys: bool) -> Array {
    let taken = span(array.len(), offset, length);
    if let Some(values) = array.as_list()
        && (!preserve_keys || taken.start == 0)
    {
        return Array::copy_of(&values[taken]);
    }
    let mut slice = Array::new();
    for (key, value) in array.iter().skip(taken.start).take(taken.len()) {
        append(&mut slice, key, value, preserve_keys);
    }

    slice
}

/// The key `array_flip`, `array_combine` and `array_fill_keys` make of a value.
fn key_from(value: &Mixed, warn: &mut Warn<'_>) -> Key {
    match value {
        Mixed::Int(value) => Key::Word(*value),
        Mixed::String(text) => key_of(text),
        Mixed::Resource(resource) => {
            let id = resource.id();
            warn(&format!("Resource ID#{id} used as offset, casting to integer ({id})"));
            Key::Word(id)
        }
        _ => key_of(&Text::new(text_of(value, warn))),
    }
}

/// PHP's `array_flip`, which takes ints and strings and warns of any other value.
#[must_use]
pub fn array_flip(array: &Array, warn: &mut Warn<'_>) -> Array {
    let mut flipped = Array::with_room(array.len());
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
    let mut filled = Array::with_room(keys.len());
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
    let mut combined = Array::with_room(keys.len());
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
            string::append(&mut joined, separator);
        }
        match &piece {
            Mixed::String(text) => string::append(&mut joined, text),
            Mixed::Int(int) => string::append(&mut joined, itoa::Buffer::new().format(*int).as_bytes()),
            _ => string::append(&mut joined, &text_of(&piece, warn)),
        }
    }

    joined
}

/// PHP's `array_shift`, which numbers the int keys that are left from 0.
pub fn array_shift(array: &mut Array) -> Option<Mixed> {
    let (_, first) = array.first()?;
    let rest = match array.as_list() {
        Some(values) => Array::from(values[1..].to_vec()),
        None => {
            let mut rest = Array::new();
            for (key, value) in array.iter().skip(1) {
                append(&mut rest, key, value, false);
            }
            rest
        }
    };
    drop(std::mem::replace(array, if rest.is_empty() { Array::emptied() } else { rest }));

    Some(first)
}

/// PHP's `array_unshift`, which puts `values` first and numbers the int keys anew.
pub fn array_unshift(array: &mut Array, values: &[Mixed]) {
    if let Some(held) = array.as_list() {
        drop(std::mem::replace(array, Array::list(values.iter().chain(held).cloned())));
        return;
    }
    let mut joined = Array::list(values.iter().cloned());
    for (key, value) in array.iter() {
        append(&mut joined, key, value, false);
    }
    drop(std::mem::replace(array, joined));
}

/// PHP's `array_splice`: takes the range out of `array`, puts `replacement`'s values in its place, and gives what it
/// took.
pub fn array_splice(array: &mut Array, offset: i64, length: Option<i64>, replacement: &Array) -> Array {
    let taken = span(array.len(), offset, length);
    if let Some(values) = array.as_list() {
        let mut kept = values.to_vec();
        let removed: Vec<Mixed> = kept.splice(taken, replacement.iter().map(|(_, value)| value)).collect();
        drop(std::mem::replace(array, Array::from(kept)));

        return Array::from(removed);
    }
    let (mut kept, mut removed) = (Array::new(), Array::new());
    let put = |kept: &mut Array| {
        for (_, value) in replacement.iter() {
            kept.push(value);
        }
    };
    for (at, (key, value)) in array.iter().enumerate() {
        if at == taken.start {
            put(&mut kept);
        }
        append(if taken.contains(&at) { &mut removed } else { &mut kept }, key, value, false);
    }
    if taken.start == array.len() {
        put(&mut kept);
    }
    drop(std::mem::replace(array, kept));

    removed
}

/// A set of values' texts, as the keys [`same_text`] gives.
fn texts(size: usize) -> HashSet<Key, foldhash::fast::RandomState> {
    HashSet::with_capacity_and_hasher(size, foldhash::fast::RandomState::default())
}

/// The key two values share when their texts are the same, which takes no new text of an int or a `string`.
fn same_text(value: &Mixed, warn: &mut Warn<'_>) -> Key {
    match value {
        Mixed::Int(int) => Key::Word(*int),
        Mixed::String(text) => key_of(text),
        _ => key_of(&Text::new(text_of(value, warn))),
    }
}

/// PHP's `array_diff`: the entries of `array` whose text is the text of no value in `others`.
#[must_use]
pub fn array_diff(array: &Array, others: &[Array], warn: &mut Warn<'_>) -> Array {
    let mut unwanted = texts(others.iter().map(Array::len).sum());
    for other in others {
        for (_, value) in other.iter() {
            unwanted.insert(same_text(&value, warn));
        }
    }

    only(array, |_, value| !unwanted.contains(&same_text(value, warn)))
}

/// PHP's `array_diff_key`: the entries of `array` whose key is in none of `others`.
#[must_use]
pub fn array_diff_key(array: &Array, others: &[Array]) -> Array {
    only(array, |key, _| !others.iter().any(|other| other.holds(key)))
}

/// The entries of `array` that `wanted` keeps, under their own keys.
fn only(array: &Array, mut wanted: impl FnMut(&Key, &Mixed) -> bool) -> Array {
    // A short list's answer is built from one bit a value, so it takes no room of its own first.
    if let Some(values) = array.as_list()
        && values.len() <= 64
    {
        let picked =
            (0..).zip(values).fold(0, |picked, (at, value)| picked | (u64::from(wanted(&Key::Word(at), value)) << at));

        return Array::picked(values, picked);
    }
    let mut kept = Vec::with_capacity(array.len());
    // A list is read straight from its values.
    if let Some(values) = array.as_list() {
        for (at, value) in (0..).zip(values) {
            let key = Key::Word(at);
            if wanted(&key, value) {
                kept.push((key, value.clone()));
            }
        }
    } else {
        for (key, value) in array.entries() {
            if wanted(&key, &value) {
                kept.push((Key::clone(&key), Mixed::clone(&value)));
            }
        }
    }

    Array::distinct(kept)
}

/// PHP's `array_unique`: the first entry of each text.
#[must_use]
pub fn array_unique(array: &Array, warn: &mut Warn<'_>) -> Array {
    let mut seen = texts(array.len());

    only(array, |_, value| seen.insert(same_text(value, warn)))
}

/// The most values a PHP array holds.
const MOST: i64 = 0x4000_0000;

/// PHP's `array_pad`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` past the most values an array holds.
pub fn array_pad(array: &Array, length: i64, value: &Mixed) -> Result<Array, ValueError> {
    if !(-MOST..=MOST).contains(&length) {
        return Err(ValueError("array_pad(): Argument #2 ($length) must not exceed the maximum allowed array size"));
    }
    let wanted = length.unsigned_abs() as usize;
    if array.len() >= wanted {
        return Ok(array.clone());
    }
    let pads = std::iter::repeat_n(value, wanted - array.len());
    if let Some(values) = array.as_list() {
        let (pads, values) = (pads.cloned(), values.iter().cloned());

        return Ok(if length < 0 { Array::list(pads.chain(values)) } else { Array::list(values.chain(pads)) });
    }
    let mut padded = Array::new();
    if length < 0 {
        pads.clone().for_each(|value| padded.push(value.clone()));
    }
    for (key, value) in array.iter() {
        append(&mut padded, key, value, false);
    }
    if length > 0 {
        pads.for_each(|value| padded.push(value.clone()));
    }

    Ok(padded)
}

/// PHP's `array_replace`: each later array's values take the places of those under their keys.
#[must_use]
pub fn array_replace(array: &Array, replacements: &[Array]) -> Array {
    let mut replaced = array.clone();
    for replacement in replacements {
        for (key, value) in replacement.iter() {
            replaced.insert(key, value);
        }
    }

    replaced
}

/// PHP's `array_replace_recursive`: [`array_replace`], which goes into two arrays under one key.
#[must_use]
pub fn array_replace_recursive(array: &Array, replacements: &[Array]) -> Array {
    let mut replaced = array.clone();
    for replacement in replacements {
        replace_into(&mut replaced, replacement);
    }

    replaced
}

fn replace_into(array: &mut Array, replacement: &Array) {
    for (key, value) in replacement.iter() {
        match (&value, array.get(&key)) {
            (Mixed::Array(deeper), Some(Mixed::Array(mut held))) => {
                replace_into(&mut held, deeper);
                array.insert(key, Mixed::Array(held));
            }
            _ => array.insert(key, value),
        }
    }
}

/// PHP's `array_merge_recursive`: [`array_merge`], which joins the two values under one string key into an array.
#[must_use]
pub fn array_merge_recursive(arrays: &[Array]) -> Array {
    let mut merged = Array::new();
    for array in arrays {
        merge_into(&mut merged, array);
    }

    merged
}

fn merge_into(merged: &mut Array, array: &Array) {
    for (key, value) in array.iter() {
        if let Key::Word(_) = key {
            merged.push(value);
            continue;
        }
        let Some(held) = merged.get(&key) else {
            merged.insert(key, value);
            continue;
        };
        let mut joined = match held {
            Mixed::Array(held) => held,
            held => Array::list([held]),
        };
        match value {
            Mixed::Array(deeper) => merge_into(&mut joined, &deeper),
            value => joined.push(value),
        }
        merged.insert(key, Mixed::Array(joined));
    }
}

/// PHP's `array_is_list`: whether the keys count from 0 with no gap.
#[must_use]
pub fn array_is_list(array: &Array) -> bool {
    array.as_list().is_some() || array.iter().zip(0..).all(|((key, _), at)| key == Key::Word(at))
}

/// PHP's `array_key_first`, null for an empty array.
#[must_use]
pub fn array_key_first(array: &Array) -> Mixed {
    array.first().map_or(Mixed::Null, |(key, _)| owned_key_value(key))
}

/// PHP's `array_sum`, a `float` once a `float` is added or an int overflows.
#[must_use]
pub fn array_sum(array: &Array, warn: &mut Warn<'_>) -> Mixed {
    reduced(&SUM, 0, array, warn)
}

/// PHP's `array_product`, a `float` once a `float` is multiplied in or an int overflows.
#[must_use]
pub fn array_product(array: &Array, warn: &mut Warn<'_>) -> Mixed {
    reduced(&PRODUCT, 1, array, warn)
}

/// `array` folded with the operator from `start`. A list's ints are folded as ints until one does not fit.
#[inline(always)]
fn reduced(operator: &Operator, start: i64, array: &Array, warn: &mut Warn<'_>) -> Mixed {
    if let Some(values) = array.listed() {
        let mut whole = start;
        let ints = values.iter().take_while(|value| match value {
            Mixed::Int(value) => (operator.ints)(whole, *value).map(|next| whole = next).is_some(),
            _ => false,
        });
        let counted = ints.count();

        return values[counted..].iter().fold(Mixed::Int(whole), |so_far, value| folded(operator, so_far, value, warn));
    }

    array.iter().fold(Mixed::Int(start), |so_far, (_, value)| folded(operator, so_far, &value, warn))
}

/// The operator `array_sum` or `array_product` folds an array with, and what PHP's warnings call both.
struct Operator {
    function: &'static str,
    name: &'static str,
    ints: fn(i64, i64) -> Option<i64>,
    floats: fn(f64, f64) -> f64,
}

#[allow(clippy::float_arithmetic, reason = "PHP's `+` of two numbers")]
const SUM: Operator =
    Operator { function: "array_sum", name: "Addition", ints: i64::checked_add, floats: |one, two| one + two };

#[allow(clippy::float_arithmetic, reason = "PHP's `*` of two numbers")]
const PRODUCT: Operator = Operator {
    function: "array_product",
    name: "Multiplication",
    ints: i64::checked_mul,
    floats: |one, two| one * two,
};

/// `so_far` with `value` folded in, or `so_far` with PHP's warning for a value the operator does not take.
fn folded(operator: &Operator, so_far: Mixed, value: &Mixed, warn: &mut Warn<'_>) -> Mixed {
    let mut refused =
        |kind: &str| warn(&format!("{}(): {} is not supported on type {kind}", operator.function, operator.name));
    let number = match value {
        Mixed::Null => Mixed::Int(0),
        Mixed::Bool(value) => Mixed::Int(i64::from(*value)),
        Mixed::Int(value) => Mixed::Int(*value),
        Mixed::Float(value) => Mixed::Float(*value),
        Mixed::String(text) => {
            if numeric_prefix(text).is_none() {
                refused("string");
                Mixed::Int(0)
            } else {
                read_number(text, warn)
            }
        }
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => {
            refused("array");
            return so_far;
        }
        Mixed::Object(_) => {
            refused(&String::from_utf8_lossy(&names::class_of(value, b"")));
            return so_far;
        }
        Mixed::Resource(resource) => {
            refused("resource");
            Mixed::Int(resource.id())
        }
    };

    applied(operator, &so_far, &number)
}

/// The number arithmetic reads in a `string` that starts with one, with PHP's warning where more follows it.
fn read_number(text: &[u8], warn: &mut Warn<'_>) -> Mixed {
    let Some((number, float)) = numeric_prefix(text) else {
        return Mixed::Int(0);
    };
    if !is_numeric(text) {
        warn("A non-numeric value encountered");
    }
    match number.parse() {
        Ok(whole) if !float => Mixed::Int(whole),
        _ => Mixed::Float(number.parse().unwrap_or(0.0)),
    }
}

fn applied(operator: &Operator, one: &Mixed, two: &Mixed) -> Mixed {
    let float = |value: &Mixed| match value {
        Mixed::Int(value) => *value as f64,
        Mixed::Float(value) => *value,
        _ => 0.0,
    };
    let ints = match (one, two) {
        (Mixed::Int(one), Mixed::Int(two)) => (operator.ints)(*one, *two),
        _ => None,
    };

    ints.map_or_else(|| Mixed::Float((operator.floats)(float(one), float(two))), Mixed::Int)
}

/// PHP's `array_count_values`: how many times each int and string is in `array`, with a warning for any other value.
#[must_use]
pub fn array_count_values(array: &Array, warn: &mut Warn<'_>) -> Array {
    let mut counts = Array::new();
    for (_, value) in array.iter() {
        if !matches!(value, Mixed::Int(_) | Mixed::String(_)) {
            warn("array_count_values(): Can only count string and integer values, entry skipped");
            continue;
        }
        let key = key_from(&value, warn);
        let count = match counts.get(&key) {
            Some(Mixed::Int(count)) => count + 1,
            _ => 1,
        };
        counts.insert(key, Mixed::Int(count));
    }

    counts
}

/// PHP's `array_fill`: `count` times `value`, keyed from `start`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `count` below 0 or past the most values an array holds.
pub fn array_fill(start: i64, count: i64, value: &Mixed) -> Result<Array, ValueError> {
    if count < 0 {
        return Err(ValueError("array_fill(): Argument #2 ($count) must be greater than or equal to 0"));
    }
    if count > MOST {
        return Err(ValueError("array_fill(): Argument #2 ($count) is too large"));
    }
    if start == 0 {
        return Ok(Array::from(vec![value.clone(); count as usize]));
    }
    let mut filled = Array::new();
    for at in 0..count {
        filled.insert(Key::Word(start.wrapping_add(at)), value.clone());
    }

    Ok(filled)
}

/// PHP's `array_chunk`: `array` cut into arrays of `length` entries, the last holding what is left.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a `length` below 1.
pub fn array_chunk(array: &Array, length: i64, preserve_keys: bool) -> Result<Array, ValueError> {
    if length < 1 {
        return Err(ValueError("array_chunk(): Argument #2 ($length) must be greater than 0"));
    }
    if !preserve_keys && let Some(values) = array.as_list() {
        let length = usize::try_from(length).unwrap_or(usize::MAX);

        return Ok(Array::list(values.chunks(length).map(|chunk| Mixed::Array(Array::from(chunk.to_vec())))));
    }
    let mut chunks = Array::new();
    let mut chunk = Array::new();
    for (key, value) in array.iter() {
        if preserve_keys {
            chunk.insert(key, value);
        } else {
            chunk.push(value);
        }
        if chunk.len() as i64 == length {
            chunks.push(Mixed::Array(std::mem::take(&mut chunk)));
        }
    }
    if !chunk.is_empty() {
        chunks.push(Mixed::Array(chunk));
    }

    Ok(chunks)
}

/// A callback PHP calls with its arguments in their order.
pub type Callback<'call> = dyn FnMut(&[Mixed]) -> Mixed + 'call;

/// PHP's `array_map` of one array, which keeps its keys.
#[must_use]
pub fn array_map(callback: &mut Callback<'_>, array: &Array) -> Array {
    if let Some(values) = array.as_list() {
        return Array::list(values.iter().map(|value| callback(std::slice::from_ref(value))));
    }
    let mut mapped = Array::new();
    for (key, value) in array.iter() {
        mapped.insert(key, callback(&[value]));
    }

    mapped
}

/// What `array_filter` gives its callback: the value, the key, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Given {
    Value,
    Key,
    Both,
}

/// PHP's `array_filter`: the entries the callback says `true` of, or those that are `true` with no callback.
#[must_use]
pub fn array_filter(array: &Array, callback: Option<&mut Callback<'_>>, given: Given) -> Array {
    let Some(callback) = callback else {
        return only(array, |_, value| value.to_bool());
    };

    only(array, |key, value| {
        let answer = match given {
            Given::Value => callback(std::slice::from_ref(value)),
            Given::Key => callback(&[key_value(key)]),
            Given::Both => callback(&[value.clone(), key_value(key)]),
        };
        answer.to_bool()
    })
}

/// PHP's `array_reduce`.
#[must_use]
pub fn array_reduce(array: &Array, callback: &mut Callback<'_>, initial: Mixed) -> Mixed {
    array.iter().fold(initial, |carried, (_, value)| callback(&[carried, value]))
}

/// PHP's `array_find`, `array_find_key`, `array_any` and `array_all` ask the callback of each entry in turn: the first
/// entry it says `wanted` of.
pub fn array_find(array: &Array, callback: &mut Callback<'_>, wanted: bool) -> Option<(Mixed, Mixed)> {
    array.iter().find_map(|(key, value)| {
        let key = owned_key_value(key);
        let found = callback(&[value.clone(), key.clone()]).to_bool() == wanted;

        found.then_some((key, value))
    })
}

/// PHP's `array_key_last`, null for an empty array.
#[must_use]
pub fn array_key_last(array: &Array) -> Mixed {
    array.last().map_or(Mixed::Null, |(key, _)| owned_key_value(key))
}

/// PHP's `array_pop`, null for an empty array.
pub fn array_pop(array: &mut Array) -> Mixed {
    array.pop().unwrap_or(Mixed::Null)
}

/// The key PHP reads `value` as between `[` and `]`.
///
/// # Panics
///
/// Panics for an array or an object, which PHP refuses with a `TypeError`.
fn offset_of(value: &Mixed, warn: &mut Warn<'_>) -> Key {
    match value {
        Mixed::Null => {
            warn(&format!("{DEPRECATION}Using null as an array offset is deprecated, use an empty string instead"));
            key_of(&Text::new(Vec::new()))
        }
        Mixed::Bool(flag) => Key::Word(i64::from(*flag)),
        Mixed::Float(float) => {
            let word = *float as i64;
            if word as f64 != *float {
                let written = String::from_utf8_lossy(&crate::number::float_text(*float, None)).into_owned();
                warn(&format!("Implicit conversion from float {written} to int loses precision"));
            }
            Key::Word(word)
        }
        Mixed::Array(_) => panic!("Cannot access offset of type array on array"),
        Mixed::Object(_) => panic!("an object is no offset"),
        _ => key_from(value, warn),
    }
}

/// PHP's `array_any`: whether the callback says `true` of an entry.
#[must_use]
pub fn array_any(array: &Array, callback: &mut Callback<'_>) -> bool {
    array_find(array, callback, true).is_some()
}

/// PHP's `array_all`: whether the callback says `true` of every entry.
#[must_use]
pub fn array_all(array: &Array, callback: &mut Callback<'_>) -> bool {
    array_find(array, callback, false).is_none()
}

/// PHP's `array_intersect`: the entries of `array` whose text is the text of a value in each of `others`.
#[must_use]
pub fn array_intersect(array: &Array, others: &[Array], warn: &mut Warn<'_>) -> Array {
    let wanted: Vec<_> = others
        .iter()
        .map(|other| {
            let mut held = texts(other.len());
            for (_, value) in other.iter() {
                held.insert(same_text(&value, warn));
            }
            held
        })
        .collect();

    only(array, |_, value| {
        let text = same_text(value, warn);
        wanted.iter().all(|held| held.contains(&text))
    })
}

/// PHP's `array_intersect_key`: the entries of `array` whose key is in each of `others`.
#[must_use]
pub fn array_intersect_key(array: &Array, others: &[Array]) -> Array {
    only(array, |key, _| others.iter().all(|other| other.holds(key)))
}

/// PHP's `array_intersect_assoc`: the entries of `array` whose key holds the same text in every one of `others`.
pub fn array_intersect_assoc(array: &Array, others: &[Array], warn: &mut Warn<'_>) -> Array {
    let mut kept = Array::default();
    for (key, value) in array.iter() {
        let text = text_of(&value, warn);
        let everywhere = others.iter().all(|other| other.get(&key).is_some_and(|held| text_of(&held, warn) == text));
        if everywhere {
            kept.insert(key.clone(), value);
        }
    }

    kept
}

/// PHP's `array_diff_assoc`: the entries of `array` that no array of `others` holds under their key, by their text.
#[must_use]
pub fn array_diff_assoc(array: &Array, others: &[Array], warn: &mut Warn<'_>) -> Array {
    let mut same = |held: &Mixed, value: &Mixed| match (held, value) {
        (Mixed::Int(held), Mixed::Int(value)) => held == value,
        (Mixed::String(held), Mixed::String(value)) => **held == **value,
        _ => same_text(held, warn) == same_text(value, warn),
    };

    only(array, |key, value| {
        !others.iter().any(|other| match (other.as_list(), key) {
            // A list's value is compared where it is.
            (Some(held), Key::Word(at)) => held.get(*at as usize).is_some_and(|held| same(held, value)),
            _ => other.get(key).is_some_and(|held| same(&held, value)),
        })
    })
}

/// PHP's `array_column` of rows that are arrays or objects.
///
/// It takes the `column` of each row that has one, or each whole row when `column` is `None`, keyed by the row's `index`
/// where it has one. An object's row gives its properties, and any other value is left out.
#[must_use]
pub fn array_column(rows: &Array, column: Option<&Key>, index: Option<&Key>, warn: &mut Warn<'_>) -> Array {
    // One column of a list of rows, with no index, is what a program asks most, and gets a loop of its own.
    if let (Some(column), None, Some(rows)) = (column, index, rows.as_list()) {
        let mut at = 0;
        let mut values = Vec::with_capacity(rows.len());
        let mut cyclic = false;
        for row in rows {
            let value = match row {
                Mixed::Array(row) => row.get_near(column, &mut at),
                _ => property_of_row(row, column),
            };
            if let Some(value) = value {
                cyclic |= matches!(value, Mixed::Array(_) | Mixed::Object(_));
                values.push(value);
            }
        }

        return Array::of_list(values, cyclic);
    }
    // Without an index the answer counts from 0, so it is collected as a list of its whole size.
    let mut listed = Vec::with_capacity(if index.is_none() { rows.len() } else { 0 });
    // An array takes an allocation, so an answer that is a list makes none for it.
    let mut keyed = index.map(|_| Array::new());
    let (mut column_at, mut index_at) = (0, 0);
    let mut take = |row: &Mixed| {
        let cell = |key: &Key, at: &mut usize| match row {
            Mixed::Array(row) => row.get_near(key, at),
            _ => property_of_row(row, key),
        };
        let value = match (column, row) {
            (Some(column), _) => match cell(column, &mut column_at) {
                Some(value) => value,
                None => return,
            },
            (None, Mixed::Array(_) | Mixed::Object(_)) => row.clone(),
            (None, _) => return,
        };
        match (index, &mut keyed) {
            (Some(index), Some(keyed)) => match cell(index, &mut index_at) {
                Some(key) => keyed.insert(offset_of(&key, warn), value),
                None => keyed.push(value),
            },
            _ => listed.push(value),
        }
    };
    match rows.as_list() {
        Some(rows) => rows.iter().for_each(&mut take),
        None => rows.entries().for_each(|(_, row)| take(&row)),
    }

    keyed.unwrap_or_else(|| Array::from(listed))
}

/// What an object in the rows of `array_column` has under the key, as the code that calls it reads the object.
fn property_of_row(row: &Mixed, key: &Key) -> Option<Mixed> {
    let Mixed::Object(object) = row else {
        return None;
    };
    let name = Text::new(text_of(&key_value(key), &mut names::warn));

    crate::classes::std_class::held_under(object, &name)
}

/// What `range` reads one of its ends as.
#[derive(Clone, Copy)]
enum End {
    Int(i64),
    Float(f64),
    /// A string of one digit, which a range of characters takes as that character.
    Digit(u8, i64),
    /// A string that is no number, and its first byte.
    Byte(u8),
}

impl End {
    fn float(self) -> f64 {
        match self {
            End::Int(int) | End::Digit(_, int) => int as f64,
            End::Float(float) => float,
            End::Byte(_) => 0.0,
        }
    }

    fn int(self) -> i64 {
        match self {
            End::Int(int) | End::Digit(_, int) => int,
            // Only a range that holds no float reads an end as an int.
            End::Float(_) | End::Byte(_) => 0,
        }
    }

    fn byte(self) -> Option<u8> {
        match self {
            End::Digit(byte, _) | End::Byte(byte) => Some(byte),
            End::Int(_) | End::Float(_) => None,
        }
    }
}

/// `php_range_process_input`.
fn end_of(value: &Mixed, argument: usize, name: &str, warn: &mut Warn<'_>) -> Result<End, RangeError> {
    let finite = |float: f64| {
        if float.is_finite() {
            return Ok(End::Float(float));
        }
        let given = if float.is_nan() { "NAN" } else { "INF" };
        Err(RangeError(format!("range(): Argument #{argument} (${name}) must be a finite number, {given} provided")))
    };
    match value {
        Mixed::Int(int) => Ok(End::Int(*int)),
        Mixed::Bool(value) => Ok(End::Int(i64::from(*value))),
        Mixed::Float(float) => finite(*float),
        Mixed::String(text) if text.is_empty() => {
            warn(&format!("range(): Argument #{argument} (${name}) must not be empty, casted to 0"));
            Ok(End::Int(0))
        }
        Mixed::String(text) => {
            let number = is_numeric(text).then(|| numeric_prefix(text)).flatten();
            let Some((number, float)) = number else {
                if text.len() != 1 {
                    warn(&format!(
                        "range(): Argument #{argument} (${name}) must be a single byte, subsequent bytes are ignored"
                    ));
                }
                return Ok(End::Byte(text[0]));
            };
            match number.parse() {
                Ok(int) if !float && text.len() == 1 => Ok(End::Digit(text[0], int)),
                Ok(int) if !float => Ok(End::Int(int)),
                _ => finite(number.parse().unwrap_or(0.0)),
            }
        }
        Mixed::Null => {
            warn(&format!(
                "{DEPRECATION}range(): Passing null to parameter #{argument} (${name}) of type string|int|float is deprecated"
            ));
            Ok(End::Int(0))
        }
        _ => Err(RangeError(format!("range(): Argument #{argument} (${name}) must be of type string|int|float"))),
    }
}

/// The distance between two elements of a range.
struct Step {
    int: u64,
    float: f64,
    negative: bool,
    /// Whether no int is the step, which makes a range of floats.
    fraction: bool,
}

fn step_of(step: Option<&Mixed>) -> Result<Step, RangeError> {
    let refused = |why: &str| RangeError(format!("range(): Argument #3 ($step) {why}"));
    let step = match step {
        None => return Ok(Step { int: 1, float: 1.0, negative: false, fraction: false }),
        Some(Mixed::Float(float)) => {
            if !float.is_finite() {
                let given = if float.is_nan() { "NAN" } else { "INF" };
                return Err(refused(&format!("must be a finite number, {given} provided")));
            }
            let size = float.abs();
            let int = size as u64;
            // 2 to the 63, the first size no int holds.
            let fraction = size >= i64::MAX as f64 || int as f64 != size;
            Step { int, float: size, negative: *float < 0.0, fraction }
        }
        Some(Mixed::Int(i64::MIN)) => return Err(refused(&format!("must be greater than {}", i64::MIN))),
        Some(Mixed::Int(int)) => {
            Step { int: int.unsigned_abs(), float: int.unsigned_abs() as f64, negative: *int < 0, fraction: false }
        }
        Some(_) => return Err(refused("must be of type int or float")),
    };
    if step.float == 0.0 {
        return Err(refused("cannot be 0"));
    }

    Ok(step)
}

/// PHP's `range`: the ints, floats or characters from `start` to `end`, `step` apart.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an end or a step that is not finite, a step of 0 or one the ends do not take, and a
/// range past the most an array holds, and its `TypeError`'s words for an end that is an array or an object.
///
#[expect(clippy::float_arithmetic, reason = "PHP counts a range of floats in float arithmetic")]
pub fn range(start: &Mixed, end: &Mixed, step: Option<&Mixed>, warn: &mut Warn<'_>) -> Result<Array, RangeError> {
    let step = step_of(step)?;
    let mut low = end_of(start, 1, "start", warn)?;
    let mut high = end_of(end, 2, "end", warn)?;
    let ascending = || RangeError("range(): Argument #3 ($step) must be greater than 0 for increasing ranges".into());
    let too_far = || {
        RangeError(
            "range(): Argument #3 ($step) must be less than the range spanned by argument #1 ($start) and argument #2 \
             ($end)"
                .into(),
        )
    };

    if low.byte().is_some() || high.byte().is_some() {
        match (low.byte(), high.byte()) {
            (Some(_), Some(_)) if step.fraction => {
                if matches!(low, End::Byte(_)) || matches!(high, End::Byte(_)) {
                    warn(
                        "range(): Argument #3 ($step) must be of type int when generating an array of characters, \
                         inputs converted to 0",
                    );
                }
                low = End::Int(low.int());
                high = End::Int(high.int());
            }
            (Some(from), Some(to)) => {
                let apart = u64::from(from.abs_diff(to));
                if from < to && step.negative {
                    return Err(ascending());
                }
                if from != to && apart < step.int {
                    return Err(too_far());
                }
                let count = if from == to { 1 } else { apart / step.int + 1 };
                let characters = (0..count).map(|at| {
                    let by = (at * step.int) as u8;

                    if from > to { from - by } else { from + by }
                });

                return Ok(Array::of_plain(characters.map(|byte| Mixed::String(Text::of_byte(byte))).collect()));
            }
            (None, _) => {
                if !matches!(high, End::Digit(..)) {
                    warn(
                        "range(): Argument #1 ($start) must be a single byte string if argument #2 ($end) is a single \
                         byte string, argument #2 ($end) converted to 0",
                    );
                }
                high = End::Int(high.int());
            }
            (_, None) => {
                if !matches!(low, End::Digit(..)) {
                    warn(
                        "range(): Argument #2 ($end) must be a single byte string if argument #1 ($start) is a single \
                         byte string, argument #1 ($start) converted to 0",
                    );
                }
                low = End::Int(low.int());
            }
        }
    }

    if matches!(low, End::Float(_)) || matches!(high, End::Float(_)) || step.fraction {
        let (from, to) = (low.float(), high.float());
        if from == to {
            return Ok(Array::from(vec![Mixed::Float(from)]));
        }
        if from < to && step.negative {
            return Err(ascending());
        }
        let apart = (from - to).abs();
        if apart < step.float {
            return Err(too_far());
        }
        let size = apart / step.float + 1.0;
        if size >= MOST as f64 {
            let (small, large) = if from > to { (to, from) } else { (from, to) };
            return Err(RangeError(format!(
                "The supplied range exceeds the maximum array size by {:.1} elements: start={small:.1}, end={large:.1}, \
                 step={:.1}. Max size: {MOST}",
                size - MOST as f64,
                step.float,
            )));
        }
        let sign = if from > to { -1.0 } else { 1.0 };
        let elements = (0..size.round() as u64).map(|at| from + sign * (at as f64 * step.float));
        let within = elements.take_while(|element| if from > to { *element >= to } else { *element <= to });

        return Ok(Array::from(within.map(Mixed::Float).collect::<Vec<_>>()));
    }

    let (from, to) = (low.int(), high.int());
    if from == to {
        return Ok(Array::from(vec![Mixed::Int(from)]));
    }
    if from < to && step.negative {
        return Err(ascending());
    }
    let apart = from.abs_diff(to);
    if apart < step.int {
        return Err(too_far());
    }
    let size = apart / step.int;
    if size >= MOST.cast_unsigned() - 1 {
        let (small, large) = if from > to { (to, from) } else { (from, to) };
        return Err(RangeError(format!(
            "The supplied range exceeds the maximum array size by {} elements: start={small}, end={large}, step={}. \
             Calculated size: {size}. Maximum size: {MOST}.",
            size - (MOST.cast_unsigned() - 1),
            step.int,
        )));
    }
    let step = step.int.cast_signed();
    let step = if from > to { step.wrapping_neg() } else { step };
    let elements = (0..=size).map(|at| Mixed::Int(from.wrapping_add(step.wrapping_mul(at.cast_signed()))));

    Ok(Array::of_plain(elements.collect()))
}

/// What the sort-and-walk of PHP's `array_udiff` and `array_uintersect` families finds an entry by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matched {
    /// Its value, under any key.
    Value,
    /// Its key, with any value.
    Key,
    /// Its key and its value.
    Entry,
}

/// The comparisons a call takes from the caller. PHP compares a value and a key it has no function for by their text.
pub struct Compared<'call, 'values, 'keys> {
    pub values: Option<&'call mut Callback<'values>>,
    pub keys: Option<&'call mut Callback<'keys>>,
    pub warn: &'call mut dyn FnMut(&str),
}

impl Compared<'_, '_, '_> {
    fn values(&mut self, one: &Mixed, two: &Mixed) -> Ordering {
        match &mut self.values {
            Some(callback) => sort::answered(*callback, one, two),
            None => text_of(one, &mut *self.warn).cmp(&text_of(two, &mut *self.warn)),
        }
    }

    fn keys(&mut self, one: &Key, two: &Key) -> Ordering {
        match &mut self.keys {
            Some(callback) => sort::answered(*callback, &key_value(one), &key_value(two)),
            None => text_of(&key_value(one), &mut *self.warn).cmp(&text_of(&key_value(two), &mut *self.warn)),
        }
    }

    /// The entries of each array, in the order the walk reads them.
    fn sorted(&mut self, matched: Matched, arrays: &[Array]) -> Vec<Vec<(Key, Mixed)>> {
        arrays
            .iter()
            .map(|array| {
                let mut entries: Vec<(Key, Mixed)> = array.iter().collect();
                sort::zend_sort(&mut entries, &mut |one: &(Key, Mixed), two: &(Key, Mixed)| {
                    let order = match matched {
                        Matched::Value => self.values(&one.1, &two.1),
                        Matched::Key | Matched::Entry => self.keys(&one.0, &two.0),
                    };
                    order == Ordering::Greater
                });

                entries
            })
            .collect()
    }
}

/// PHP's `array_udiff`: the entries of the first array that are in no other.
///
/// `array_diff_ukey`, `array_diff_uassoc` and `array_udiff_uassoc` too. It walks the sorted arrays as PHP does, so
/// the callbacks are asked what PHP asks them.
///
/// # Panics
///
/// Panics for no array.
#[must_use]
pub fn array_udiff(matched: Matched, arrays: &[Array], mut compared: Compared<'_, '_, '_>) -> Array {
    let lists = compared.sorted(matched, arrays);
    let mut kept = arrays[0].clone();
    let (first, others) = (&lists[0], &lists[1..]);
    let mut places = vec![0; others.len()];
    let mut at = 0;
    while let Some(entry) = first.get(at) {
        let mut order = Ordering::Greater;
        for (list, place) in others.iter().zip(&mut places) {
            if matched == Matched::Value {
                while let Some(other) = list.get(*place) {
                    order = compared.values(&entry.1, &other.1);
                    if order != Ordering::Greater {
                        break;
                    }
                    *place += 1;
                }
                if order == Ordering::Equal {
                    *place += usize::from(*place < list.len());
                    break;
                }
                continue;
            }
            let mut found = *place;
            while let Some(other) = list.get(found) {
                order = compared.keys(&entry.0, &other.0);
                if order == Ordering::Equal {
                    break;
                }
                found += 1;
            }
            if order != Ordering::Equal {
                continue;
            }
            if matched == Matched::Key {
                break;
            }
            if let Some(other) = list.get(found) {
                if compared.values(&entry.1, &other.1) == Ordering::Equal {
                    break;
                }
                order = Ordering::Less;
            }
        }
        // Those the same as this one go or stay with it. Keys are all different, so only values repeat.
        loop {
            let gone = &first[at];
            if order == Ordering::Equal {
                kept.remove(&gone.0);
            }
            at += 1;
            let Some(next) = first.get(at) else {
                return kept;
            };
            if matched != Matched::Value || compared.values(&first[at - 1].1, &next.1) != Ordering::Equal {
                break;
            }
        }
    }

    kept
}

/// PHP's `array_uintersect`: the entries of the first array that are in every other.
///
/// `array_intersect_ukey`, `array_intersect_uassoc` and `array_uintersect_uassoc` too, by PHP's walk.
///
/// # Panics
///
/// Panics for no array.
#[must_use]
pub fn array_uintersect(matched: Matched, arrays: &[Array], mut compared: Compared<'_, '_, '_>) -> Array {
    let lists = compared.sorted(matched, arrays);
    let mut kept = arrays[0].clone();
    let (first, others) = (&lists[0], &lists[1..]);
    let mut places = vec![0; others.len()];
    let mut at = 0;
    while let Some(entry) = first.get(at) {
        let mut order = Ordering::Equal;
        let mut differs = 0;
        for (number, (list, place)) in others.iter().zip(&mut places).enumerate() {
            while let Some(other) = list.get(*place) {
                order = match matched {
                    Matched::Value => compared.values(&entry.1, &other.1),
                    Matched::Key | Matched::Entry => compared.keys(&entry.0, &other.0),
                };
                if order != Ordering::Greater {
                    break;
                }
                *place += 1;
            }
            if matched == Matched::Entry
                && order == Ordering::Equal
                && let Some(other) = list.get(*place)
                && compared.values(&entry.1, &other.1) != Ordering::Equal
            {
                order = Ordering::Greater;
            }
            if *place == list.len() {
                for (key, _) in &first[at..] {
                    kept.remove(key);
                }
                return kept;
            }
            if order != Ordering::Equal {
                differs = number;
                break;
            }
            *place += 1;
        }
        loop {
            if order != Ordering::Equal {
                kept.remove(&first[at].0);
            }
            at += 1;
            let Some(next) = first.get(at) else {
                return kept;
            };
            if matched != Matched::Value {
                break;
            }
            let ended = if order == Ordering::Equal {
                compared.values(&first[at - 1].1, &next.1) != Ordering::Equal
            } else {
                compared.values(&next.1, &others[differs][places[differs]].1) != Ordering::Less
            };
            if ended {
                break;
            }
        }
    }

    kept
}

/// PHP's `array_udiff_assoc`, and `array_uintersect_assoc` when `everywhere`.
///
/// The entries of the first array whose key holds a value the callback calls the same in none of the others, or in
/// every one of them.
#[must_use]
pub fn array_udiff_assoc(array: &Array, others: &[Array], callback: &mut Callback<'_>, everywhere: bool) -> Array {
    only(array, |key, value| {
        let mut same =
            |other: &Array| other.get(key).is_some_and(|held| sort::long(&callback(&[value.clone(), held])) == 0);
        if everywhere { others.iter().all(same) } else { !others.iter().any(&mut same) }
    })
}

/// PHP's `array_change_key_case`: a key lowered or raised to one already there gives that entry its value.
#[must_use]
pub fn array_change_key_case(array: &Array, upper: bool) -> Array {
    let mut changed = Array::new();
    for (key, value) in array.iter() {
        let key = match &key {
            Key::Word(_) => key,
            Key::Text(text) => {
                let cased = if upper { text.to_ascii_uppercase() } else { text.to_ascii_lowercase() };
                Key::Text(Text::new(cased))
            }
            Key::Object(_) => no_object_key(),
        };
        changed.insert(key, value);
    }

    changed
}

/// PHP's `array_rand`: one key of `array`, or a list of `wanted` of them in the order they are in.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an empty array, and for a `wanted` below 1 or past its entries.
pub fn array_rand(array: &Array, wanted: i64) -> Result<Mixed, ValueError> {
    let count = array.len();
    if count == 0 {
        return Err(ValueError("array_rand(): Argument #1 ($array) must not be empty"));
    }
    let listed = array.is_packed();
    if wanted == 1 {
        let at = mt::below_count(count);
        let key =
            if listed { Some(Mixed::Int(at as i64)) } else { array.iter().nth(at).map(|(key, _)| key_value(&key)) };
        return Ok(key.unwrap_or(Mixed::Null));
    }
    let Some(wanted) = usize::try_from(wanted).ok().filter(|&wanted| wanted > 0 && wanted <= count) else {
        return Err(ValueError(
            "array_rand(): Argument #2 ($num) must be between 1 and the number of elements in argument #1 ($array)",
        ));
    };
    let left_out = wanted > count / 2;
    let mut drawn = vec![0u64; count.div_ceil(64)];
    let mut missing = if left_out { count - wanted } else { wanted };
    while missing > 0 {
        let at = mt::below_count(count);
        if let Some(word) = drawn.get_mut(at / 64)
            && *word & (1 << (at % 64)) == 0
        {
            *word |= 1 << (at % 64);
            missing -= 1;
        }
    }
    let flipped = if left_out { u64::MAX } else { 0 };
    let mut kept = drawn
        .iter()
        .enumerate()
        .flat_map(|(word, &bits)| {
            std::iter::successors(Some(bits ^ flipped), |&bits| Some(bits & bits.wrapping_sub(1)))
                .take_while(|&bits| bits != 0)
                .map(move |bits| word * 64 + bits.trailing_zeros() as usize)
        })
        .take_while(|&at| at < count);
    if listed {
        return Ok(Mixed::Array(Array::list(kept.map(|at| Mixed::Int(at as i64)))));
    }
    let mut next = kept.next();
    let keys = array.iter().enumerate().filter_map(|(at, (key, _))| {
        (next == Some(at)).then(|| {
            next = kept.next();
            key_value(&key)
        })
    });

    Ok(Mixed::Array(Array::list(keys)))
}
