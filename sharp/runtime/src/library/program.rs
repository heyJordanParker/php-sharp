//! The rows of the functions that ask about the program, its classes and the system it runs on.

use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use super::Function;
use super::Given;
use super::array_of;
use super::at;
use super::bytes;
use super::called;
use super::int;
use super::or_false;
use super::value_error;
use super::written;
use crate::array;
use crate::clock;
use crate::handlers;
use crate::ini;
use crate::memory;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::network;
use crate::process;
use crate::value::Key;
use crate::value::Text;

pub(super) const PROGRAM: &[(&str, Function)] = &[
    ("is_a(mixed $object_or_class, string $class, bool $allow_string=)", |a| instance(a, true, false)),
    ("is_subclass_of(mixed $object_or_class, string $class, bool $allow_string=)", |a| instance(a, false, true)),
    ("class_implements(mixed $object_or_class, bool $autoload=)", |a| {
        above(a, "class_implements", names::interfaces_of)
    }),
    ("class_parents(mixed $object_or_class, bool $autoload=)", |a| above(a, "class_parents", names::parents_of)),
    ("extension_loaded(string $extension)", |a| Ok(Mixed::Bool(ini::extension_loaded(&bytes(at(a, 0)))))),
    ("ini_get_all(?string $extension=, bool $details=)", |a| {
        let extension = super::given(a, 0).map(bytes);
        let details = a.get(1).is_none_or(Mixed::to_bool);
        let all = ini::ini_get_all(extension.as_deref(), details, &mut names::warn);

        Ok(or_false(all.map(Mixed::Array)))
    }),
    ("array_find(array $array, callable $callback)", |a| found(a, false)),
    ("array_find_key(array $array, callable $callback)", |a| found(a, true)),
    ("microtime(bool $as_float=)", |a| Ok(microtime(a.first().is_some_and(Mixed::to_bool)))),
    ("getrusage(int $mode=)", |a| Ok(or_false(clock::getrusage(a.first().map_or(0, int)).map(Mixed::Array)))),
    ("memory_reset_peak_usage()", |_| {
        memory::memory_reset_peak_usage();

        Ok(Mixed::Null)
    }),
    ("posix_isatty(int $file_descriptor)", |a| Ok(Mixed::Bool(process::posix_isatty(int(at(a, 0)))))),
    ("inet_pton(string $ip)", |a| {
        let address = network::inet_pton(&bytes(at(a, 0))).map_err(value_error)?;

        Ok(or_false(address.map(written)))
    }),
    ("inet_ntop(string $ip)", |a| Ok(or_false(network::inet_ntop(&bytes(at(a, 0))).map(written)))),
];

/// PHP's `microtime`: the seconds since 1970 as a float, or as their fraction and then their whole.
fn microtime(as_float: bool) -> Mixed {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let (seconds, microseconds) = (since.as_secs(), since.subsec_micros());
    if as_float {
        return Mixed::Float(Duration::new(seconds, microseconds * 1000).as_secs_f64());
    }

    written(format!("0.{microseconds:06}00 {seconds}").into_bytes())
}

fn found(a: &[Mixed], key: bool) -> Given {
    let held = array_of(at(a, 0))?;
    called(at(a, 1), |callback| {
        array::array_find(&held, callback, true).map_or(Mixed::Null, |(found, value)| if key { found } else { value })
    })
}

/// The class an argument names: an object's own, or a string's where `strings` are taken, which is loaded first.
fn named(value: &Mixed, strings: bool, load: bool) -> Result<Option<Vec<u8>>, (&'static [u8], String)> {
    let class = match value {
        Mixed::Object(_) => Some(names::class_of(value, b"")),
        Mixed::String(name) if strings => {
            let name = name.strip_prefix(b"\\").unwrap_or(name);
            if load {
                handlers::load_class(name);
            }

            Some(name.to_vec())
        }
        _ => None,
    };
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(class)
}

/// `is_a`, which a class answers of itself, and `is_subclass_of`, which it doesn't.
fn instance(a: &[Mixed], itself: bool, strings: bool) -> Given {
    let strings = a.get(2).map_or(strings, Mixed::to_bool);
    let Some(class) = named(at(a, 0), strings, true)? else {
        return Ok(Mixed::Bool(false));
    };
    let of = bytes(at(a, 1));

    Ok(Mixed::Bool(names::extends(&class, of.strip_prefix(b"\\").unwrap_or(&of), itself)))
}

/// `class_implements` and `class_parents`: the names `listed` gives of the class, each under itself.
fn above(a: &[Mixed], function: &str, listed: fn(&[u8]) -> Vec<Vec<u8>>) -> Given {
    let load = a.get(1).is_none_or(Mixed::to_bool);
    let value = at(a, 0);
    let Some(class) = named(value, true, load)? else {
        let given = names::type_name(value);
        let why = format!("{function}(): Argument #1 ($object_or_class) must be of type object|string, {given} given");

        return Err((b"TypeError", why));
    };
    if !names::knows(&class) {
        let loaded = if load { " and could not be loaded" } else { "" };
        names::warn(&format!("{function}(): Class {} does not exist{loaded}", String::from_utf8_lossy(&class)));

        return Ok(Mixed::Bool(false));
    }
    let mut names_above = Array::new();
    for name in listed(&class) {
        names_above.insert(Key::Text(Text::new(name.clone())), written(name));
    }

    Ok(Mixed::Array(names_above))
}
