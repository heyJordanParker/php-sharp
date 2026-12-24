//! PHP's functions as compiled PHP calls them. Each takes the holder of every argument it is given.

#![expect(clippy::needless_pass_by_value, reason = "compiled code gives each argument's holder to the function")]

use std::cmp::Ordering;

use crate::array;
use crate::compiled::order;
use crate::compiled::owned;
use crate::format;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::number;
use crate::string;
use crate::value::Text;

/// A value of any type as a function gives it back to compiled code.
#[repr(C)]
pub struct Words {
    word: u64,
    tag: u64,
}

fn words(value: Mixed) -> Words {
    let [word, tag] = value.into_slot();

    Words { word, tag }
}

fn text(bytes: &[u8]) -> Text {
    Text::new(bytes.to_vec())
}

/// The bytes of each value, as `(string)` reads it.
fn texts(value: &Mixed) -> Vec<Vec<u8>> {
    match value {
        Mixed::Array(values) => values.iter().map(|(_, value)| crate::mixed::text_of(&value, &mut |_| {})).collect(),
        other => vec![crate::mixed::text_of(other, &mut |_| {})],
    }
}

/// PHP's `is_string`, `is_int` and the others: whether the value's type is one of `mask`'s, a bit for each tag.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_type(word: u64, tag: u64, mask: i64) -> bool {
    let bit = match owned(word, tag) {
        Mixed::Null => 1,
        Mixed::Bool(_) => 2,
        Mixed::Int(_) => 4,
        Mixed::Float(_) => 8,
        Mixed::String(_) => 16,
        Mixed::Array(_) => 32,
        Mixed::Object(_) => 64,
    };

    mask & bit != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_numeric(word: u64, tag: u64) -> bool {
    match owned(word, tag) {
        Mixed::Int(_) | Mixed::Float(_) => true,
        Mixed::String(written) => number::is_numeric(&written),
        _ => false,
    }
}

/// PHP's `assert`.
///
/// # Panics
///
/// Panics where PHP throws an `AssertionError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_assert(holds: bool) -> bool {
    assert!(holds, "AssertionError: assert() failed");

    holds
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_strtolower(subject: Text) -> Text {
    Text::new(string::strtolower(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_strtoupper(subject: Text) -> Text {
    Text::new(string::strtoupper(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ucfirst(subject: Text) -> Text {
    Text::new(string::ucfirst(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_trim(subject: Text) -> Text {
    text(string::trim(&subject, None, &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ltrim(subject: Text) -> Text {
    text(string::ltrim(&subject, None, &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_rtrim(subject: Text) -> Text {
    text(string::rtrim(&subject, None, &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_trim_of(subject: Text, characters: Text) -> Text {
    text(string::trim(&subject, Some(&characters), &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ltrim_of(subject: Text, characters: Text) -> Text {
    text(string::ltrim(&subject, Some(&characters), &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_rtrim_of(subject: Text, characters: Text) -> Text {
    text(string::rtrim(&subject, Some(&characters), &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_contains(subject: Text, needle: Text) -> bool {
    string::str_contains(&subject, &needle)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_starts_with(subject: Text, prefix: Text) -> bool {
    string::str_starts_with(&subject, &prefix)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_ends_with(subject: Text, suffix: Text) -> bool {
    string::str_ends_with(&subject, &suffix)
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_repeat(subject: Text, times: i64) -> Text {
    Text::new(string::str_repeat(&subject, times).unwrap_or_else(|error| panic!("{}", error.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_substr(subject: Text, from: i64) -> Text {
    text(string::substr(&subject, from, None))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_substr_of(subject: Text, from: i64, length: i64) -> Text {
    text(string::substr(&subject, from, Some(length)))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_strpos(subject: Text, needle: Text) -> Words {
    let found = string::strpos(&subject, &needle, 0).unwrap_or_else(|error| panic!("{}", error.0));

    words(found.map_or(Mixed::Bool(false), Mixed::Int))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_strrpos(subject: Text, needle: Text) -> Words {
    words(string::strrpos(&subject, &needle).map_or(Mixed::Bool(false), Mixed::Int))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_replace(
    search_word: u64,
    search_tag: u64,
    replace_word: u64,
    replace_tag: u64,
    subject: Text,
) -> Text {
    let search = owned(search_word, search_tag);
    let replace = owned(replace_word, replace_tag);
    let needles = texts(&search);
    // One replacement takes the place of every needle, and a list of them pairs with the needles.
    let replacements = match &replace {
        Mixed::Array(_) => texts(&replace),
        _ => vec![texts(&replace).concat(); needles.len()],
    };
    let needles: Vec<&[u8]> = needles.iter().map(Vec::as_slice).collect();
    let replacements: Vec<&[u8]> = replacements.iter().map(Vec::as_slice).collect();

    Text::new(string::str_replace(&needles, &replacements, &subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_implode(separator: Text, pieces: Array) -> Text {
    Text::new(array::implode(&separator, &pieces, &mut |_| {}))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_explode(separator: Text, subject: Text) -> Array {
    let pieces = string::explode(&separator, &subject, i64::MAX).unwrap_or_else(|error| panic!("{}", error.0));

    Array::list(pieces.into_iter().map(Mixed::text))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_sprintf(written: Text, arguments: Array) -> Text {
    let values: Vec<Mixed> = arguments.iter().map(|(_, value)| value).collect();
    let scalars: Vec<_> =
        values.iter().map(|value| value.scalar().unwrap_or_else(|| panic!("sprintf() takes no such value"))).collect();

    Text::new(format::sprintf(&written, &scalars, &mut |_| {}).unwrap_or_else(|error| panic!("{}", error.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_in_array(word: u64, tag: u64, haystack: Array, strict: bool) -> bool {
    array::in_array(&owned(word, tag), &haystack, strict)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_key_exists(word: u64, tag: u64, array: Array) -> bool {
    let found = crate::compiled::sharp_array_has(&array, word, tag);
    drop(owned(word, tag));

    found
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_keys(array: Array) -> Array {
    array::array_keys(&array, None, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_values(array: Array) -> Array {
    array::array_values(&array)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_flip(array: Array) -> Array {
    array::array_flip(&array, &mut |_| {})
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_reverse(array: Array) -> Array {
    array::array_reverse(&array, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_slice(array: Array, offset: i64) -> Array {
    array::array_slice(&array, offset, None, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_slice_of(array: Array, offset: i64, length: i64) -> Array {
    array::array_slice(&array, offset, Some(length), false)
}

/// # Panics
///
/// Panics for an argument that is no array, as PHP's `TypeError` does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_merge(arrays: Array) -> Array {
    let arrays: Vec<Array> = arrays
        .iter()
        .map(|(_, value)| match value {
            Mixed::Array(array) => array,
            _ => panic!("array_merge(): an argument is no array"),
        })
        .collect();

    array::array_merge(&arrays)
}

/// PHP's `max` and `min` of the arguments, or of the one array they are.
fn extreme(arguments: &Array, wanted: Ordering) -> Words {
    let only = match arguments.first() {
        Some((_, Mixed::Array(values))) if arguments.len() == 1 => Some(values),
        _ => None,
    };
    let mut values = only.as_ref().unwrap_or(arguments).iter().map(|(_, value)| value);
    let mut found = values.next().unwrap_or_else(|| panic!("max() and min() take at least one value"));
    for value in values {
        if order(&value, &found) == Some(wanted) {
            found = value;
        }
    }

    words(found)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_max(arguments: Array) -> Words {
    extreme(&arguments, Ordering::Greater)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_min(arguments: Array) -> Words {
    extreme(&arguments, Ordering::Less)
}
