//! PHP's functions as a text calls them: by name, with values of any type.

use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

use crate::array;
use crate::compiled;
use crate::console;
use crate::format;
use crate::hash;
use crate::html;
use crate::json;
use crate::math;
use crate::mbstring;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::names;
use crate::names::Words;
use crate::number;
use crate::string;
use crate::url;
use crate::value::Key;
use crate::value::Text;
use crate::var;

/// What a function gives: its value, or the class PHP throws and why.
type Given = Result<Mixed, (&'static [u8], String)>;

type Function = fn(&[Mixed]) -> Given;

/// Each function a text calls, by the parameters PHP's stubs declare it with, a `=` after each one a call may leave
/// out.
const FUNCTIONS: &[(&str, Function)] = &[
    ("var_dump(mixed $value, mixed ...$values)", var_dump),
    ("var_export(mixed $value, bool $return=)", var_export),
    ("print_r(mixed $value, bool $return=)", print_r),
    ("printf(string $format, mixed ...$values)", printf),
    ("sprintf(string $format, mixed ...$values)", |a| Ok(written(sprintf(a)?))),
    ("json_encode(mixed $value, int $flags=, int $depth=)", json_encode),
    ("serialize(mixed $value)", |a| Ok(written(var::serialize(at(a, 0))))),
    ("gettype(mixed $value)", |a| Ok(Mixed::text(at(a, 0).gettype()))),
    ("get_debug_type(mixed $value)", get_debug_type),
    ("get_class(object $object=)", get_class),
    ("function_exists(string $function)", |a| Ok(Mixed::Bool(names::has_function(&bytes(at(a, 0)))))),
    ("call_user_func(callable $callback, mixed ...$args)", |a| call(at(a, 0), a[1..].to_vec())),
    ("call_user_func_array(callable $callback, array $args)", |a| call(at(a, 0), values(at(a, 1))?)),
    ("array_map(?callable $callback, array $array, array ...$arrays)", array_map),
    ("is_null(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Null)))),
    ("is_bool(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Bool(_))))),
    ("is_int(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Int(_))))),
    ("is_integer(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Int(_))))),
    ("is_float(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Float(_))))),
    ("is_string(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::String(_))))),
    ("is_array(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Array(_))))),
    ("is_object(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Object(_))))),
    ("is_scalar(mixed $value)", |a| {
        let scalar = matches!(at(a, 0), Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_));
        Ok(Mixed::Bool(scalar))
    }),
    ("is_numeric(mixed $value)", |a| {
        Ok(Mixed::Bool(match at(a, 0) {
            Mixed::Int(_) | Mixed::Float(_) => true,
            Mixed::String(text) => number::is_numeric(text),
            _ => false,
        }))
    }),
    ("intval(mixed $value, int $base=)", |a| Ok(Mixed::Int(int(at(a, 0))))),
    ("floatval(mixed $value)", |a| Ok(Mixed::Float(float(at(a, 0))))),
    ("boolval(mixed $value)", |a| Ok(Mixed::Bool(at(a, 0).to_bool()))),
    ("strval(mixed $value)", |a| Ok(written(bytes(at(a, 0))))),
    ("strlen(string $string)", |a| Ok(Mixed::Int(string::strlen(&bytes(at(a, 0)))))),
    ("count(Countable|array $value, int $mode=)", |a| Ok(Mixed::Int(array_of(at(a, 0))?.len() as i64))),
    ("sizeof(Countable|array $value, int $mode=)", |a| Ok(Mixed::Int(array_of(at(a, 0))?.len() as i64))),
    ("str_repeat(string $string, int $times)", |a| {
        string::str_repeat(&bytes(at(a, 0)), int(at(a, 1))).map(written).map_err(value_error)
    }),
    ("str_replace(array|string $search, array|string $replace, string|array $subject, &$count=)", str_replace),
    ("implode(string|array $separator, ?array $array=)", implode),
    ("join(string|array $separator, ?array $array=)", implode),
    ("explode(string $separator, string $string, int $limit=)", |a| {
        let (separator, text) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let limit = a.get(2).map_or(i64::MAX, int);
        let parts = string::explode(&separator, &text, limit).map_err(value_error)?;
        Ok(Mixed::Array(Array::list(parts.into_iter().map(Mixed::text))))
    }),
    ("strtolower(string $string)", |a| Ok(written(string::strtolower(&bytes(at(a, 0)))))),
    ("strtoupper(string $string)", |a| Ok(written(string::strtoupper(&bytes(at(a, 0)))))),
    ("ucfirst(string $string)", |a| Ok(written(string::ucfirst(&bytes(at(a, 0)))))),
    ("ucwords(string $string, string $separators=)", |a| {
        Ok(written(string::ucwords(&bytes(at(a, 0)), None, &mut |_| {})))
    }),
    ("trim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::trim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut |_| {})))
    }),
    ("ltrim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::ltrim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut |_| {})))
    }),
    ("rtrim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::rtrim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut |_| {})))
    }),
    ("str_contains(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_contains(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("str_starts_with(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_starts_with(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("str_ends_with(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_ends_with(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("substr(string $string, int $offset, ?int $length=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        Ok(Mixed::text(string::substr(&bytes(at(a, 0)), int(at(a, 1)), length)))
    }),
    ("mb_substr(string $string, int $start, ?int $length=, ?string $encoding=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        mbstring::mb_substr(&bytes(at(a, 0)), int(at(a, 1)), length, None, &mut |_| {})
            .map(written)
            .map_err(|error| (b"ValueError".as_slice(), error.0))
    }),
    ("strpos(string $haystack, string $needle, int $offset=)", |a| {
        let found = string::strpos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(found.map_or(Mixed::Bool(false), Mixed::Int))
    }),
    ("strrpos(string $haystack, string $needle, int $offset=)", |a| {
        Ok(string::strrpos(&bytes(at(a, 0)), &bytes(at(a, 1))).map_or(Mixed::Bool(false), Mixed::Int))
    }),
    ("strcmp(string $string1, string $string2)", |a| Ok(Mixed::Int(bytes(at(a, 0)).cmp(&bytes(at(a, 1))) as i64))),
    ("strcasecmp(string $string1, string $string2)", |a| {
        Ok(Mixed::Int(string::strcasecmp(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("ord(string $character)", |a| Ok(Mixed::Int(string::ord(&bytes(at(a, 0)))))),
    ("chr(int $codepoint)", |a| Ok(written(vec![string::chr(int(at(a, 0)), &mut |_| {})]))),
    ("bin2hex(string $string)", |a| Ok(written(string::bin2hex(&bytes(at(a, 0)))))),
    ("dechex(int $num)", |a| Ok(written(math::dechex(int(at(a, 0)))))),
    ("crc32(string $string)", |a| Ok(Mixed::Int(string::crc32(&bytes(at(a, 0)))))),
    ("md5(string $string, bool $binary=)", |a| {
        Ok(written(hash::md5(&bytes(at(a, 0)), a.get(1).is_some_and(Mixed::to_bool))))
    }),
    ("urlencode(string $string)", |a| Ok(written(url::urlencode(&bytes(at(a, 0)))))),
    ("rawurlencode(string $string)", |a| Ok(written(url::rawurlencode(&bytes(at(a, 0)))))),
    ("htmlspecialchars(string $string, int $flags=, ?string $encoding=, bool $double_encode=)", htmlspecialchars),
    ("array_keys(array $array, mixed $filter_value=, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_keys(&array_of(at(a, 0))?, a.get(1), strict)))
    }),
    ("array_values(array $array)", |a| Ok(Mixed::Array(array::array_values(&array_of(at(a, 0))?)))),
    ("array_reverse(array $array, bool $preserve_keys=)", |a| {
        let preserved = a.get(1).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_reverse(&array_of(at(a, 0))?, preserved)))
    }),
    ("array_slice(array $array, int $offset, ?int $length=, bool $preserve_keys=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        let preserved = a.get(3).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_slice(&array_of(at(a, 0))?, int(at(a, 1)), length, preserved)))
    }),
    ("array_flip(array $array)", |a| Ok(Mixed::Array(array::array_flip(&array_of(at(a, 0))?, &mut |_| {})))),
    ("array_unique(array $array, int $flags=)", |a| {
        Ok(Mixed::Array(array::array_unique(&array_of(at(a, 0))?, &mut |_| {})))
    }),
    ("array_sum(array $array)", |a| Ok(array::array_sum(&array_of(at(a, 0))?, &mut |_| {}))),
    ("array_merge(array ...$arrays)", |a| {
        let arrays = a.iter().map(array_of).collect::<Result<Vec<_>, _>>()?;
        Ok(Mixed::Array(array::array_merge(&arrays)))
    }),
    ("array_combine(array $keys, array $values)", |a| {
        let combined = array::array_combine(&array_of(at(a, 0))?, &array_of(at(a, 1))?, &mut |_| {});
        combined.map(Mixed::Array).map_err(value_error)
    }),
    ("array_fill(int $start_index, int $count, mixed $value)", |a| {
        array::array_fill(int(at(a, 0)), int(at(a, 1)), at(a, 2)).map(Mixed::Array).map_err(value_error)
    }),
    ("array_is_list(array $array)", |a| Ok(Mixed::Bool(array::array_is_list(&array_of(at(a, 0))?)))),
    ("array_key_first(array $array)", |a| Ok(array::array_key_first(&array_of(at(a, 0))?))),
    ("array_key_exists($key, array $array)", |a| Ok(Mixed::Bool(array_of(at(a, 1))?.get(&key(at(a, 0))).is_some()))),
    ("in_array(mixed $needle, array $haystack, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(Mixed::Bool(array::in_array(at(a, 0), &array_of(at(a, 1))?, strict)))
    }),
    ("array_search(mixed $needle, array $haystack, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(array::array_search(at(a, 0), &array_of(at(a, 1))?, strict).unwrap_or(Mixed::Bool(false)))
    }),
    ("range(string|int|float $start, string|int|float $end, int|float $step=)", range),
    ("max(mixed $value, mixed ...$values)", |a| extreme(a, std::cmp::Ordering::Greater)),
    ("min(mixed $value, mixed ...$values)", |a| extreme(a, std::cmp::Ordering::Less)),
    ("abs(int|float $num)", |a| {
        Ok(match at(a, 0) {
            Mixed::Float(value) => Mixed::Float(value.abs()),
            other => int(other).checked_abs().map_or_else(|| Mixed::Float(float(other).abs()), Mixed::Int),
        })
    }),
    ("floor(int|float $num)", |a| Ok(Mixed::Float(float(at(a, 0)).floor()))),
    ("ceil(int|float $num)", |a| Ok(Mixed::Float(float(at(a, 0)).ceil()))),
    ("intdiv(int $num1, int $num2)", |a| {
        let divided = math::intdiv(int(at(a, 0)), int(at(a, 1)));
        divided.map(Mixed::Int).map_err(|error| match error {
            math::DivisionError::ByZero => (b"DivisionByZeroError".as_slice(), "Division by zero".to_owned()),
            _ => (b"ArithmeticError".as_slice(), "Division of PHP_INT_MIN by -1 is not an integer".to_owned()),
        })
    }),
    ("fdiv(float $num1, float $num2)", |a| Ok(Mixed::Float(float(at(a, 0)) / float(at(a, 1))))),
    ("pow(mixed $num, mixed $exponent)", |a| {
        let whole = match (at(a, 0), at(a, 1)) {
            (Mixed::Int(base), Mixed::Int(exponent)) => {
                u32::try_from(*exponent).ok().and_then(|exponent| base.checked_pow(exponent))
            }
            _ => None,
        };
        Ok(whole.map_or_else(|| Mixed::Float(float(at(a, 0)).powf(float(at(a, 1)))), Mixed::Int))
    }),
];

/// The argument at the place, which a function reads only where the table says it is given.
fn at(arguments: &[Mixed], place: usize) -> &Mixed {
    arguments.get(place).unwrap_or(&Mixed::Null)
}

/// A function of the table, with its parameters as a call is checked against them.
struct Row {
    name: &'static str,
    parameters: Vec<Parameter>,
    required: usize,
    most: usize,
    function: Function,
}

struct Parameter {
    name: &'static str,
    /// Its type as PHP's messages write it.
    written: &'static str,
    mask: u64,
}

impl Row {
    fn read(signature: &'static str, function: Function) -> Self {
        let (name, listed) = signature.split_once('(').unwrap_or((signature, ""));
        let listed = listed.strip_suffix(')').unwrap_or(listed);
        let (mut parameters, mut required, mut most) = (Vec::new(), 0, 0);
        for parameter in listed.split(", ").filter(|parameter| !parameter.is_empty()) {
            let declared = parameter.trim_end_matches('=');
            let (written, name) = declared.split_once(' ').unwrap_or(("mixed", declared));
            most += 1;
            if name.contains("...") {
                most = usize::MAX;
            } else if !parameter.ends_with('=') {
                required = most;
            }
            let name = name.trim_start_matches(['&', '.']);
            parameters.push(Parameter { name, written, mask: compiled::mask(written) });
        }

        Self { name, parameters, required, most, function }
    }

    /// Reads each argument as its parameter's type takes it, and refuses a call as PHP does.
    fn check(&self, arguments: &mut [Mixed]) -> Result<(), (&'static [u8], String)> {
        let (name, passed) = (self.name, arguments.len());
        if passed < self.required || passed > self.most {
            let (bound, count) =
                if passed < self.required { ("at least", self.required) } else { ("at most", self.most) };
            let bound = if self.required == self.most { "exactly" } else { bound };
            let plural = if count == 1 { "" } else { "s" };
            let why = format!("{name}() expects {bound} {count} argument{plural}, {passed} given");

            return Err((b"ArgumentCountError", why));
        }
        for (place, argument) in arguments.iter_mut().enumerate() {
            // Those past the last parameter are more of a variadic one.
            let Some(parameter) = self.parameters.get(place).or_else(|| self.parameters.last()) else {
                break;
            };
            let value = std::mem::replace(argument, Mixed::Null);
            *argument = compiled::argument(value, parameter.mask).map_err(|value| {
                let (position, held, written) = (place + 1, parameter.name, parameter.written);
                let given = names::type_name(&value);
                let why = format!("{name}(): Argument #{position} ({held}) must be of type {written}, {given} given");

                (b"TypeError".as_slice(), why)
            })?;
        }

        Ok(())
    }
}

/// Puts each function in the table of names, where a call by name finds it.
pub fn declare() {
    for (signature, function) in FUNCTIONS {
        let row: &'static Row = Box::leak(Box::new(Row::read(signature, *function)));
        names::declare_function(row.name.as_bytes(), run, std::ptr::from_ref(row).cast());
    }
}

unsafe extern "C" fn run(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `declare` gave the context, a row that lives as long as the program.
    let row = unsafe { &*context.cast::<Row>() };
    let mut given: Vec<Mixed> = (0..count)
        .map(|at| {
            // SAFETY: the caller gives `count` values.
            let argument = unsafe { arguments.add(at) };
            // SAFETY: each is initialized.
            let words = unsafe { argument.read() };
            // SAFETY: the caller gives one holder of each.
            unsafe { words.take() }
        })
        .collect();
    let returned = row.check(&mut given).and_then(|()| {
        catch_unwind(AssertUnwindSafe(|| (row.function)(&given))).unwrap_or_else(|payload| {
            let name = row.name;
            let why = payload.downcast_ref::<String>().cloned().unwrap_or_else(|| format!("{name}() stopped"));

            Err((b"Error".as_slice(), why))
        })
    });
    match returned {
        Ok(value) => Words::new(value),
        Err((class, why)) => {
            // A function a call of this one threw is thrown already.
            assert!(!why.is_empty() || crate::throw::throwing(), "{}() failed", row.name);
            assert!(why.is_empty() || names::raise(class, &why), "{why}");

            Words::default()
        }
    }
}

fn value_error(error: crate::ValueError) -> (&'static [u8], String) {
    (b"ValueError", error.0.to_owned())
}

fn written(bytes: Vec<u8>) -> Mixed {
    Mixed::String(Text::new(bytes))
}

fn bytes(value: &Mixed) -> Vec<u8> {
    text_of(value, &mut |_| {})
}

fn optional(arguments: &[Mixed], at: usize) -> Option<Vec<u8>> {
    arguments.get(at).map(bytes)
}

fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Int(value) => *value,
        Mixed::Float(value) => *value as i64,
        Mixed::String(text) => number::intval(text, 10),
        other => i64::from(other.to_bool()),
    }
}

fn float(value: &Mixed) -> f64 {
    match value {
        Mixed::Float(value) => *value,
        Mixed::String(text) => {
            let text = String::from_utf8_lossy(text);
            text.trim().parse().unwrap_or_else(|_| int(value) as f64)
        }
        other => int(other) as f64,
    }
}

fn key(value: &Mixed) -> Key {
    match value {
        Mixed::String(text) => key_of(text),
        Mixed::Null => key_of(&Text::new(Vec::new())),
        other => Key::Word(int(other)),
    }
}

fn array_of(value: &Mixed) -> Result<Array, (&'static [u8], String)> {
    match value {
        Mixed::Array(array) => Ok(array.clone()),
        other => {
            let why = format!("An argument must be of type array, {} given", String::from_utf8_lossy(other.gettype()));

            Err((b"TypeError", why))
        }
    }
}

fn values(value: &Mixed) -> Result<Vec<Mixed>, (&'static [u8], String)> {
    Ok(array_of(value)?.iter().map(|(_, value)| value).collect())
}

/// Calls what PHP takes as a callable: a function's name, `Class::method`, or a class or object and a method's name.
fn call(callable: &Mixed, arguments: Vec<Mixed>) -> Given {
    let returned = match callable {
        Mixed::String(name) => match name.windows(2).position(|pair| pair == b"::") {
            Some(at) => names::invoke_static(&name[..at], &name[at + 2..], arguments, b""),
            None => names::invoke_function(name, arguments),
        },
        Mixed::Array(pair) => {
            let (Some(holder), Some(method)) = (pair.get(&Key::Word(0)), pair.get(&Key::Word(1))) else {
                return Err((b"TypeError", "A callable array holds a class and a method".to_owned()));
            };
            let method = bytes(&method);
            match holder {
                object @ Mixed::Object(_) => {
                    let arguments = std::iter::once(object).chain(arguments).collect();
                    names::invoke_method(&method, arguments, b"")
                }
                class => names::invoke_static(&bytes(&class), &method, arguments, b""),
            }
        }
        _ => return Err((b"TypeError", "A value of this type is not callable yet".to_owned())),
    };
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(returned)
}

fn array_map(arguments: &[Mixed]) -> Given {
    let mut held = array_of(at(arguments, 1))?;
    if matches!(at(arguments, 0), Mixed::Null) {
        return Ok(Mixed::Array(held));
    }
    let entries: Vec<_> = held.iter().collect();
    for (key, value) in entries {
        held.insert(key, call(at(arguments, 0), vec![value])?);
    }

    Ok(Mixed::Array(held))
}

fn var_dump(arguments: &[Mixed]) -> Given {
    for value in arguments {
        var::var_dump(value);
    }

    Ok(Mixed::Null)
}

fn var_export(arguments: &[Mixed]) -> Given {
    let returned = var::var_export(at(arguments, 0), arguments.get(1).is_some_and(Mixed::to_bool));

    Ok(returned.map_or(Mixed::Null, written))
}

fn print_r(arguments: &[Mixed]) -> Given {
    let printed = var::print_r(at(arguments, 0), arguments.get(1).is_some_and(Mixed::to_bool));

    Ok(printed.map_or(Mixed::Bool(true), written))
}

fn sprintf(arguments: &[Mixed]) -> Result<Vec<u8>, (&'static [u8], String)> {
    let format = bytes(at(arguments, 0));
    let scalars = arguments[1..].iter().map(|value| {
        value.scalar().ok_or_else(|| (b"TypeError".as_slice(), "sprintf() takes no such value".to_owned()))
    });
    let scalars = scalars.collect::<Result<Vec<_>, _>>()?;

    format::sprintf(&format, &scalars, &mut |_| {}).map_err(value_error)
}

fn printf(arguments: &[Mixed]) -> Given {
    let text = sprintf(arguments)?;
    console::write(|output| output.write_all(&text));

    Ok(Mixed::Int(text.len() as i64))
}

fn json_encode(arguments: &[Mixed]) -> Given {
    let flags = arguments.get(1).map_or(0, int);
    let flags = u32::try_from(flags).unwrap_or(0);
    let depth = arguments.get(2).map_or(512, int);
    let depth = usize::try_from(depth).unwrap_or(512);

    Ok(json::json_encode(at(arguments, 0), flags, depth).map_or(Mixed::Bool(false), written))
}

fn get_debug_type(arguments: &[Mixed]) -> Given {
    let name: &[u8] = match at(arguments, 0) {
        Mixed::Null => b"null",
        Mixed::Bool(_) => b"bool",
        Mixed::Int(_) => b"int",
        Mixed::Float(_) => b"float",
        Mixed::String(_) => b"string",
        Mixed::Object(_) => return get_class(arguments),
        other => other.gettype(),
    };

    Ok(Mixed::text(name))
}

fn get_class(arguments: &[Mixed]) -> Given {
    let class = names::class_of(at(arguments, 0), b"");
    if class.is_empty() {
        return Err((b"TypeError", "get_class(): Argument #1 ($object) must be of type object".to_owned()));
    }

    Ok(written(names::written(&class)))
}

fn str_replace(arguments: &[Mixed]) -> Given {
    let list = |value: &Mixed| match value {
        Mixed::Array(array) => array.iter().map(|(_, value)| bytes(&value)).collect(),
        other => vec![bytes(other)],
    };
    let search: Vec<Vec<u8>> = list(at(arguments, 0));
    // One replacement replaces every search string.
    let replace: Vec<Vec<u8>> = match at(arguments, 1) {
        Mixed::Array(_) => list(at(arguments, 1)),
        one => vec![bytes(one); search.len()],
    };
    let search: Vec<&[u8]> = search.iter().map(Vec::as_slice).collect();
    let replace: Vec<&[u8]> = replace.iter().map(Vec::as_slice).collect();
    let replaced = |subject: &Mixed| written(string::str_replace(&search, &replace, &bytes(subject)));

    Ok(match at(arguments, 2) {
        Mixed::Array(subjects) => {
            let mut held = subjects.clone();
            for (key, value) in subjects.iter() {
                held.insert(key, replaced(&value));
            }
            Mixed::Array(held)
        }
        subject => replaced(subject),
    })
}

fn implode(arguments: &[Mixed]) -> Given {
    let (separator, pieces) = match arguments {
        [pieces @ Mixed::Array(_)] => (Vec::new(), array_of(pieces)?),
        [separator, pieces, ..] => (bytes(separator), array_of(pieces)?),
        _ => (Vec::new(), array_of(at(arguments, 0))?),
    };

    Ok(written(array::implode(&separator, &pieces, &mut |_| {})))
}

fn htmlspecialchars(arguments: &[Mixed]) -> Given {
    let text = bytes(at(arguments, 0));
    // `ENT_QUOTES | ENT_SUBSTITUTE | ENT_HTML401`, PHP's own default.
    let flags = arguments.get(1).map_or(11, int);
    let twice = arguments.get(3).is_none_or(Mixed::to_bool);

    Ok(written(html::htmlspecialchars(&text, flags, None, twice, &mut |_| {}).into_owned()))
}

fn range(arguments: &[Mixed]) -> Given {
    array::range(at(arguments, 0), at(arguments, 1), arguments.get(2), &mut |_| {})
        .map(Mixed::Array)
        .map_err(|error| (b"ValueError".as_slice(), error.0))
}

fn extreme(arguments: &[Mixed], wanted: std::cmp::Ordering) -> Given {
    let held = match arguments {
        [only] => values(only)?,
        several => several.to_vec(),
    };
    let mut held = held.into_iter();
    let Some(mut best) = held.next() else {
        return Err((b"ValueError", "An array with no values has no largest or smallest one".to_owned()));
    };
    for value in held {
        if value.compare(&best) == wanted {
            best = value;
        }
    }

    Ok(best)
}
