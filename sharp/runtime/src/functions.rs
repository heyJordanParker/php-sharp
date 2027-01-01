//! PHP's functions as compiled PHP calls them. Each takes the holder of every argument it is given.

use std::cmp::Ordering;

use crate::array;
use crate::compiled::order;
use crate::compiled::owned;
use crate::console;
use crate::ctype;
#[cfg(not(target_arch = "wasm32"))]
use crate::file;
use crate::format;
use crate::hash;
use crate::ini;
use crate::math;
use crate::mbstring;
use crate::memory;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mt;
#[cfg(not(target_arch = "wasm32"))]
use crate::network;
use crate::number;
use crate::pcre;
use crate::string;
use crate::value::Key;
use crate::value::Text;
use crate::var;
use crate::version;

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
    Text::of(bytes)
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
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => 32,
        Mixed::Object(_) => 64,
        Mixed::Resource(_) => 0,
    };

    mask & bit != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_is_numeric(word: u64, tag: u64) -> bool {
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
pub extern "C" fn sharp_php_strtolower(subject: Text) -> Text {
    Text::new(string::strtolower(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_strtoupper(subject: Text) -> Text {
    Text::new(string::strtoupper(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_ucfirst(subject: Text) -> Text {
    Text::new(string::ucfirst(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_lcfirst(subject: Text) -> Text {
    Text::new(string::lcfirst(&subject))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_stripcslashes(subject: Text) -> Text {
    Text::new(string::stripcslashes(&subject))
}

#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_ip2long(address: Text) -> Words {
    words(network::ip2long(&address).map_or(Mixed::Bool(false), Mixed::Int))
}

#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_inet_ntop(address: Text) -> Words {
    words(network::inet_ntop(&address).map_or(Mixed::Bool(false), |written| Mixed::text(&written)))
}

/// PHP's `ctype_` functions of a `string`.
macro_rules! class_of_a_string {
    ($($symbol:ident $function:path,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(subject: Text) -> bool {
            $function(&Mixed::String(subject))
        }
    )* };
}

class_of_a_string! {
    sharp_php_ctype_alnum ctype::ctype_alnum,
    sharp_php_ctype_alpha ctype::ctype_alpha,
    sharp_php_ctype_cntrl ctype::ctype_cntrl,
    sharp_php_ctype_digit ctype::ctype_digit,
    sharp_php_ctype_lower ctype::ctype_lower,
    sharp_php_ctype_graph ctype::ctype_graph,
    sharp_php_ctype_print ctype::ctype_print,
    sharp_php_ctype_punct ctype::ctype_punct,
    sharp_php_ctype_space ctype::ctype_space,
    sharp_php_ctype_upper ctype::ctype_upper,
    sharp_php_ctype_xdigit ctype::ctype_xdigit,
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
pub extern "C" fn sharp_php_rtrim(subject: Text) -> Text {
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
pub extern "C" fn sharp_php_str_contains(subject: Text, needle: Text) -> bool {
    string::str_contains(&subject, &needle)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_str_starts_with(subject: Text, prefix: Text) -> bool {
    string::str_starts_with(&subject, &prefix)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_str_ends_with(subject: Text, suffix: Text) -> bool {
    string::str_ends_with(&subject, &suffix)
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_str_repeat(subject: Text, times: i64) -> Text {
    Text::new(string::str_repeat(&subject, times).unwrap_or_else(|error| panic!("{}", error.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_substr(subject: Text, from: i64) -> Text {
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
    // Every offset of 0 is inside the text.
    let found = string::strrpos(&subject, &needle, 0).ok().flatten();

    words(found.map_or(Mixed::Bool(false), Mixed::Int))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_str_replace(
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
pub extern "C" fn sharp_php_implode(separator: Text, pieces: Array) -> Text {
    Text::new(array::implode(&separator, &pieces, &mut |_| {}))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_explode(separator: Text, subject: Text) -> Array {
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

    Text::new(format::sprintf(&written, &scalars, &mut |_| {}).unwrap_or_else(|error| panic!("{error:?}")))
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

/// The array of a method's scope with a variable that not every path has set, which holds null where none set it. A null
/// goes in only where the array has the name already.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_scope_put(mut held: Array, name: Text, word: u64, tag: u64) -> Array {
    let value = owned(word, tag);
    let key = crate::mixed::key_of(&name);
    if !matches!(value, Mixed::Null) || held.get(&key).is_some() {
        held.insert(key, value);
    }

    held
}

/// The entries of `data` that PHP's `extract` writes as variables: each whose key a variable can have, other than
/// `this`, and with `skip` only each that `held` has no entry for.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_extracted(data: Array, held: Array, skip: bool) -> Array {
    let letter = |byte: u8| byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80;
    let mut written = Array::new();
    for (key, value) in data.iter() {
        let Key::Text(name) = &key else {
            continue;
        };
        let named = name.first().copied().is_some_and(letter)
            && name.iter().all(|&byte| letter(byte) || byte.is_ascii_digit())
            && &**name != b"this";
        if named && !(skip && held.get(&key).is_some()) {
            written.insert(key, value);
        }
    }

    written
}

/// # Panics
///
/// Panics for an argument that is no array, as PHP's `TypeError` does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_merge(arrays: Array) -> Array {
    let arrays: Vec<Array> = arrays
        .iter()
        .map(|(_, value)| match value.received() {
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
pub extern "C" fn sharp_php_max(arguments: Array) -> Words {
    extreme(&arguments, Ordering::Greater)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_min(arguments: Array) -> Words {
    extreme(&arguments, Ordering::Less)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_preg_match(pattern: Text, subject: Text) -> Words {
    let found = pcre::preg_match(&pattern, &subject, &mut |_| {});

    words(found.map_or(Mixed::Bool(false), |found| Mixed::Int(i64::from(found.is_some()))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_preg_split(pattern: Text, subject: Text) -> Words {
    let pieces = pcre::preg_split(&pattern, &subject, &mut |_| {});

    words(pieces.map_or(Mixed::Bool(false), |pieces| Mixed::Array(Array::list(pieces.into_iter().map(Mixed::text)))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_preg_replace(pattern: Text, replacement: Text, subject: Text) -> Words {
    let replaced = pcre::preg_replace(&pattern, &replacement, &subject, -1, &mut |_| {});

    words(replaced.map_or(Mixed::Null, |(replaced, _)| Mixed::text(&replaced)))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_explode_of(separator: Text, subject: Text, limit: i64) -> Array {
    let pieces = string::explode(&separator, &subject, limit).unwrap_or_else(|error| panic!("{}", error.0));

    Array::list(pieces.into_iter().map(Mixed::text))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_strpos_from(subject: Text, needle: Text, offset: i64) -> Words {
    let found = string::strpos(&subject, &needle, offset).unwrap_or_else(|error| panic!("{}", error.0));

    words(found.map_or(Mixed::Bool(false), Mixed::Int))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_strtr(subject: Text, from: Text, to: Text) -> Text {
    Text::new(string::strtr(&subject, &from, &to))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_dirname(path: Text) -> Text {
    text(string::dirname(&path, 1).unwrap_or_else(|error| panic!("{}", error.0)))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_dirname_of(path: Text, levels: i64) -> Text {
    text(string::dirname(&path, levels).unwrap_or_else(|error| panic!("{}", error.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_basename(path: Text) -> Text {
    text(string::basename(&path, b""))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_basename_of(path: Text, suffix: Text) -> Text {
    text(string::basename(&path, &suffix))
}

#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_file(path: Text) -> bool {
    file::is_file(&path)
}

#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_getcwd() -> Words {
    words(file::getcwd().map_or(Mixed::Bool(false), |path| Mixed::text(&path)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_infinite(value: f64) -> bool {
    math::is_infinite(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_sum(array: Array) -> Words {
    words(array::array_sum(&array, &mut |_| {}))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_key_first(array: Array) -> Words {
    words(array::array_key_first(&array))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_is_list(array: Array) -> bool {
    array::array_is_list(&array)
}

/// # Panics
///
/// Panics where the program has no compiled `TypeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_spl_object_id(word: u64, tag: u64) -> i64 {
    let value = owned(word, tag);
    if let Mixed::Object(object) = &value
        && let Some(handle) = object.handle()
    {
        return handle.into();
    }
    let given = crate::names::type_name(&value);
    let message = format!("spl_object_id(): Argument #1 ($object) must be of type object, {given} given");
    assert!(crate::names::raise(b"typeerror", &message), "{message}");

    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_gc_collect_cycles() -> i64 {
    crate::cycles::gc_collect_cycles()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_unique(array: Array) -> Array {
    array::array_unique(&array, &mut |_| {})
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_combine(keys: Array, values: Array) -> Array {
    array::array_combine(&keys, &values, &mut |_| {}).unwrap_or_else(|error| panic!("{}", error.0))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_fill(start: i64, count: i64, word: u64, tag: u64) -> Array {
    array::array_fill(start, count, &owned(word, tag)).unwrap_or_else(|error| panic!("{}", error.0))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_gettype(word: u64, tag: u64) -> Text {
    text(owned(word, tag).gettype())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_md5(data: Text) -> Text {
    Text::new(hash::md5(&data, false))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_version_compare(first: Text, second: Text) -> i64 {
    version::version_compare(&first, &second)
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_mb_strlen(subject: Text) -> i64 {
    mbstring::mb_strlen(&subject, None, &mut |_| {}).unwrap_or_else(|error| panic!("{}", error.0))
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_php_mb_strtolower(subject: Text) -> Text {
    Text::new(mbstring::mb_strtolower(&subject, None, &mut |_| {}).unwrap_or_else(|error| panic!("{}", error.0)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_mt_rand() -> i64 {
    mt::mt_rand()
}

/// # Panics
///
/// Panics where PHP throws a `ValueError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mt_rand_between(least: i64, most: i64) -> i64 {
    mt::mt_rand_between(least, most).unwrap_or_else(|error| panic!("{}", error.0))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_serialize(word: u64, tag: u64) -> Text {
    Text::new(var::serialize(&owned(word, tag)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_var_export(word: u64, tag: u64, returned: bool) -> Words {
    let written = var::var_export(&owned(word, tag), returned);

    words(written.map_or(Mixed::Null, |written| Mixed::text(&written)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_start() -> bool {
    console::ob_start();

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_get_level() -> i64 {
    console::ob_get_level()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_get_contents() -> Words {
    words(console::ob_get_contents().map_or(Mixed::Bool(false), |written| Mixed::text(&written)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_get_clean() -> Words {
    words(console::ob_get_clean().map_or(Mixed::Bool(false), |written| Mixed::text(&written)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_end_clean() -> bool {
    console::ob_end_clean(&mut |_| {})
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ob_end_flush() -> bool {
    console::ob_end_flush(&mut |_| {})
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ini_get(name: Text) -> Words {
    words(ini::ini_get(&name).map_or(Mixed::Bool(false), |value| Mixed::text(&value)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_ini_set(name: Text, value: Text) -> Words {
    words(ini::ini_set(&name, &value).map_or(Mixed::Bool(false), |was| Mixed::text(&was)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_error_reporting() -> i64 {
    ini::error_reporting(None)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_error_reporting_set(level: i64) -> i64 {
    ini::error_reporting(Some(level))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_extension_loaded(name: Text) -> bool {
    ini::extension_loaded(&name)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_memory_get_usage() -> i64 {
    memory::memory_get_usage()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_memory_get_peak_usage() -> i64 {
    memory::memory_get_peak_usage()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_memory_reset_peak_usage() -> bool {
    memory::memory_reset_peak_usage();

    true
}
