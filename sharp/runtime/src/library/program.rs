//! The rows of the functions that ask about the program, its classes and the system it runs on.

use std::cell::Cell;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use super::Function;
use super::Given;
use super::Refusal;
use super::array_of;
use super::at;
use super::bytes;
use super::call;
use super::called;
use super::int;
use super::key;
use super::or_false;
use super::value_error;
use super::written;
use crate::array;
use crate::bcmath;
use crate::clock;
use crate::compiled::key_value;
use crate::constants;
use crate::constants::Constant;
use crate::ending;
use crate::handlers;
use crate::ini;
use crate::mbstring;
use crate::memory;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::network;
use crate::number;
use crate::process;
use crate::value::Key;
use crate::value::Text;

pub(super) const PROGRAM: &[(&str, Function)] = &[
    ("iterator_to_array(array|object $iterator, bool $preserve_keys=)", |a| {
        let preserve = a.get(1).is_none_or(Mixed::to_bool);
        let mut held = Array::default();
        each(a, "iterator_to_array", preserve, |key, value| {
            match key {
                Some(key) => held.insert(offset(&key)?, value),
                None => held.push(value),
            }

            Ok(())
        })?;

        Ok(Mixed::Array(held))
    }),
    ("iterator_count(array|object $iterator)", |a| {
        let mut count = 0;
        each(a, "iterator_count", false, |_, _| {
            count += 1;

            Ok(())
        })?;

        Ok(Mixed::Int(count))
    }),
    ("array_walk(array|object $array, callable $callback, mixed $arg=)", |a| walk(a, "array_walk", false)),
    ("array_walk_recursive(array|object $array, callable $callback, mixed $arg=)", |a| {
        walk(a, "array_walk_recursive", true)
    }),
    ("phpversion(?string $extension=)", |a| {
        let loaded = super::given(a, 0).is_none_or(|name| ini::extension_loaded(&bytes(name)));
        match constants::constant(b"PHP_VERSION") {
            Some(Constant::Text(version)) if loaded => Ok(written(version.to_vec())),
            _ => Ok(Mixed::Bool(false)),
        }
    }),
    // A native program reads no configuration file, so none of its names is set.
    ("get_cfg_var(string $option)", |_| Ok(Mixed::Bool(false))),
    ("mb_encode_numericentity(string $string, array $map, ?string $encoding=, bool $hex=)", |a| {
        let map = ranges(at(a, 1), "mb_encode_numericentity")?;
        let encoding = super::given(a, 2).map(bytes);
        let hex = a.get(3).is_some_and(Mixed::to_bool);
        let text =
            mbstring::mb_encode_numericentity(&bytes(at(a, 0)), &map, encoding.as_deref(), hex, &mut names::warn);

        Ok(written(text.map_err(|error| value_refused(error.0))?))
    }),
    ("mb_decode_numericentity(string $string, array $map, ?string $encoding=)", |a| {
        let map = ranges(at(a, 1), "mb_decode_numericentity")?;
        let encoding = super::given(a, 2).map(bytes);
        let text = mbstring::mb_decode_numericentity(&bytes(at(a, 0)), &map, encoding.as_deref(), &mut names::warn);

        Ok(written(text.map_err(|error| value_refused(error.0))?))
    }),
    ("bcdiv(string $num1, string $num2, ?int $scale=)", |a| divided(a, bcmath::bcdiv)),
    ("bcmod(string $num1, string $num2, ?int $scale=)", |a| divided(a, bcmath::bcmod)),
    ("bccomp(string $num1, string $num2, ?int $scale=)", |a| {
        let answer = bcmath::bccomp(&bytes(at(a, 0)), &bytes(at(a, 1)), scaled(a, 2));

        answer.map(Mixed::Int).map_err(|refused| value_refused(refused.0.to_owned()))
    }),
    ("bcadd(string $num1, string $num2, ?int $scale=)", |a| divided(a, bcmath::bcadd)),
    ("bcsub(string $num1, string $num2, ?int $scale=)", |a| divided(a, bcmath::bcsub)),
    ("bcmul(string $num1, string $num2, ?int $scale=)", |a| divided(a, bcmath::bcmul)),
    ("bcpow(string $num, string $exponent, ?int $scale=)", |a| divided(a, bcmath::bcpow)),
    ("bcpowmod(string $num, string $exponent, string $modulus, ?int $scale=)", |a| {
        let (base, exponent, modulus) = (bytes(at(a, 0)), bytes(at(a, 1)), bytes(at(a, 2)));
        let answer = bcmath::bcpowmod(&base, &exponent, &modulus, scaled(a, 3));

        answer.map(written).map_err(uncounted)
    }),
    ("bcdivmod(string $num1, string $num2, ?int $scale=)", |a| {
        let answer = bcmath::bcdivmod(&bytes(at(a, 0)), &bytes(at(a, 1)), scaled(a, 2));
        let pair = answer.map(|pair| Mixed::Array(Array::list(pair.map(written))));

        pair.map_err(uncounted)
    }),
    ("bcsqrt(string $num, ?int $scale=)", |a| {
        bcmath::bcsqrt(&bytes(at(a, 0)), scaled(a, 1)).map(written).map_err(uncounted)
    }),
    ("bcfloor(string $num)", |a| bcmath::bcfloor_or_ceil(&bytes(at(a, 0)), false).map(written).map_err(uncounted)),
    ("bcceil(string $num)", |a| bcmath::bcfloor_or_ceil(&bytes(at(a, 0)), true).map(written).map_err(uncounted)),
    ("bcround(string $num, int $precision=)", |a| {
        bcmath::bcround(&bytes(at(a, 0)), a.get(1).map_or(0, int)).map(written).map_err(uncounted)
    }),
    ("bcscale(?int $scale=)", |a| {
        let old = set_scale();
        if let Some(scale) = super::given(a, 0).map(int) {
            if i32::try_from(scale).map_or(true, |scale| scale < 0) {
                let why = "bcscale(): Argument #1 ($scale) must be between 0 and 2147483647";

                return Err(value_refused(why.to_owned()));
            }
            let _ = ini::ini_set(b"bcmath.scale", scale.to_string().as_bytes());
        }

        Ok(Mixed::Int(old))
    }),
    ("is_a(mixed $object_or_class, string $class, bool $allow_string=)", |a| instance(a, true, false)),
    ("is_subclass_of(mixed $object_or_class, string $class, bool $allow_string=)", |a| instance(a, false, true)),
    ("class_implements(mixed $object_or_class, bool $autoload=)", |a| {
        above(a, "class_implements", names::interfaces_of)
    }),
    ("class_parents(mixed $object_or_class, bool $autoload=)", |a| above(a, "class_parents", names::parents_of)),
    ("class_uses(mixed $object_or_class, bool $autoload=)", |a| above(a, "class_uses", names::uses_of)),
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
    ("posix_isatty(?int $file_descriptor)", |a| Ok(Mixed::Bool(process::posix_isatty(int(at(a, 0)))))),
    ("inet_pton(string $ip)", |a| {
        let address = network::inet_pton(&bytes(at(a, 0))).map_err(value_error)?;

        Ok(or_false(address.map(written)))
    }),
    ("inet_ntop(string $ip)", |a| Ok(or_false(network::inet_ntop(&bytes(at(a, 0))).map(written)))),
    ("get_declared_classes()", |_| Ok(listed(names::declared_classes()))),
    ("get_declared_interfaces()", |_| Ok(listed(names::declared_interfaces()))),
    ("get_declared_traits()", |_| Ok(listed(names::declared_traits()))),
    ("http_response_code(int $response_code=)", |a| {
        of_a_console("http_response_code")?;
        let code = a.first().map_or(0, int);
        let before = if code == 0 { RESPONSE_CODE.get() } else { RESPONSE_CODE.replace(code) };

        Ok(match before {
            0 => Mixed::Bool(code != 0),
            before => Mixed::Int(before),
        })
    }),
    ("fastcgi_finish_request()", |_| {
        of_a_console("fastcgi_finish_request")?;

        Ok(Mixed::Bool(false))
    }),
];

thread_local! {
    /// The code `http_response_code` was given in a program that answers no request, or 0.
    static RESPONSE_CODE: Cell<i64> = const { Cell::new(0) };
}

/// A server's program answers each request through its `HttpResponseWriter`, which these would pass by.
fn of_a_console(function: &str) -> Result<(), Refusal> {
    if ending::serving() {
        let why = format!("{function}() is not answered in a server's program yet");

        return Err((b"Error", why));
    }

    Ok(())
}

fn listed(names: Vec<Vec<u8>>) -> Mixed {
    let names: Vec<Mixed> = names.into_iter().map(written).collect();

    Mixed::Array(Array::list(names))
}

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
    if !names::knows(&class) && listed(&class).is_empty() {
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

/// Gives `take` each value of an array or of an object that iterates, with its key where `keyed`.
fn each(
    a: &[Mixed],
    function: &str,
    keyed: bool,
    mut take: impl FnMut(Option<Mixed>, Mixed) -> Result<(), Refusal>,
) -> Result<(), Refusal> {
    let mut iterated = at(a, 0).clone();
    // An `IteratorAggregate` gives another, which can give another in turn, and a class of the program that is an
    // `Iterable` gives the array of its elements.
    while !names::has_method(&names::class_of(&iterated, b""), b"valid") {
        if let Mixed::Array(array) = &iterated {
            for (key, value) in array.iter() {
                take(keyed.then(|| key_value(&key)), value)?;
            }

            return Ok(());
        }
        if !names::has_method(&names::class_of(&iterated, b""), b"getIterator") {
            let given = String::from_utf8_lossy(iterated.gettype()).into_owned();
            let why = format!("{function}(): Argument #1 ($iterator) must be of type Traversable|array, {given} given");

            return Err((b"TypeError", why));
        }
        iterated = asked(&iterated, "getIterator")?;
    }
    asked(&iterated, "rewind")?;
    while asked(&iterated, "valid")?.to_bool() {
        let value = asked(&iterated, "current")?;
        let key = if keyed { Some(asked(&iterated, "key")?) } else { None };
        take(key, value)?;
        asked(&iterated, "next")?;
    }

    Ok(())
}

fn asked(object: &Mixed, method: &str) -> Given {
    let callable = Array::list([object.clone(), written(method.as_bytes().to_vec())]);

    call(&Mixed::Array(callable), Vec::new())
}

/// The key a value is as an array's offset.
fn offset(value: &Mixed) -> Result<Key, Refusal> {
    if matches!(value, Mixed::Array(_) | Mixed::Object(_)) {
        let held = String::from_utf8_lossy(value.gettype()).into_owned();

        return Err((b"TypeError", format!("Cannot access offset of type {held} on array")));
    }

    Ok(key(value))
}

/// PHP's `array_walk`, whose callback takes each value, its key, and the argument given.
fn walk(a: &[Mixed], function: &str, deep: bool) -> Given {
    let Mixed::Array(array) = at(a, 0) else {
        return Err((b"Error", format!("{function}() of an object is not answered yet")));
    };
    for (key, value) in array.iter() {
        if deep && matches!(value, Mixed::Array(_)) {
            let mut deeper = a.to_vec();
            if let Some(first) = deeper.first_mut() {
                *first = value;
            }
            walk(&deeper, function, deep)?;
            continue;
        }
        let mut arguments = vec![value, key_value(&key)];
        arguments.extend(a.get(2).cloned());
        call(at(a, 1), arguments)?;
    }

    Ok(Mixed::Bool(true))
}

/// The ranges of a numeric entity map: four numbers each.
fn ranges(map: &Mixed, function: &str) -> Result<Vec<[u32; 4]>, Refusal> {
    let map = array_of(map)?;
    let refused = |why: &str| value_refused(format!("{function}(): Argument #2 ($map) {why}"));
    if map.len() % 4 != 0 {
        return Err(refused("must have a multiple of 4 elements"));
    }
    let mut numbers = Vec::with_capacity(map.len());
    for (_, value) in map.iter() {
        let whole = match &value {
            Mixed::Array(_) | Mixed::Object(_) => false,
            Mixed::String(text) => number::is_numeric(text),
            _ => true,
        };
        if !whole {
            return Err(refused("must only be composed of values of type int"));
        }
        numbers.push(int(&value) as u32);
    }

    Ok(numbers.as_chunks().0.to_vec())
}

fn value_refused(why: String) -> Refusal {
    (b"ValueError", why)
}

type Divided = fn(&[u8], &[u8], i64) -> Result<Vec<u8>, bcmath::Refused>;

fn divided(a: &[Mixed], by: Divided) -> Given {
    by(&bytes(at(a, 0)), &bytes(at(a, 1)), scaled(a, 2)).map(written).map_err(uncounted)
}

/// The `bcmath.scale` in effect.
fn set_scale() -> i64 {
    number::intval(&ini::ini_get(b"bcmath.scale").unwrap_or_default(), 10)
}

/// The scale the call gives at the place, or the one in effect.
fn scaled(a: &[Mixed], place: usize) -> i64 {
    super::given(a, place).map_or_else(set_scale, int)
}

fn uncounted(refused: bcmath::Refused) -> Refusal {
    match refused {
        bcmath::Refused::Value(why) => value_refused(why),
        bcmath::Refused::ByZero(why) => (b"DivisionByZeroError", why.to_owned()),
    }
}
