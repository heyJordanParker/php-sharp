//! ext/reflection's `ReflectionFunction`, whose object holds what it calls and how that declared its parameters, as
//! the table of names held it when the object was made.

use std::ffi::c_void;

use super::reflection_attribute;
use super::reflection_class::passed;
use super::reflection_class::refuse;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::library;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Parameters;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

const NAME: &[u8] = b"ReflectionFunction";

/// The function an object describes.
struct Described {
    /// The closure it runs, or its name as it declares it.
    runs: Result<Mixed, Vec<u8>>,
    parameters: Parameters,
}

static TABLE: Table = Table::built_in::<Described>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: NAME,
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getName", get_name),
        (b"getShortName", get_short_name),
        (b"getNamespaceName", get_namespace_name),
        (b"inNamespace", in_namespace),
        (b"getNumberOfParameters", get_number_of_parameters),
        (b"getNumberOfRequiredParameters", get_number_of_required_parameters),
        (b"isVariadic", is_variadic),
        (b"isClosure", is_closure),
        (b"getAttributes", get_attributes),
        (b"invoke", invoke),
        (b"invokeArgs", invoke_args),
    ],
    statics: &[],
};

/// Calls `answer` with the function the object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&Described, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of ReflectionFunction runs on its object");
    };
    let Some(held) = object.held_by::<Described>(&TABLE) else {
        panic!("a method of ReflectionFunction runs on its object");
    };

    answer(held, values.collect())
}

/// The name a declared function has, which a closure has none of.
fn named(held: &Described, answer: impl FnOnce(&[u8]) -> Words) -> Words {
    match &held.runs {
        Ok(_) => {
            let message = "The name of a closure is not recorded";
            assert!(names::raise(b"error", message), "{message}");

            Words::default()
        }
        Err(name) => answer(name),
    }
}

/// Where the namespace of the name ends.
fn namespace_end(name: &[u8]) -> Option<usize> {
    name.iter().rposition(|&byte| byte == b'\\')
}

fn count(number: usize) -> Words {
    Words::new(Mixed::Int(i64::try_from(number).unwrap_or(i64::MAX)))
}

fn run(held: &Described, arguments: Vec<Mixed>) -> Words {
    let result = match &held.runs {
        Ok(closure) => names::call_value(closure, arguments).unwrap_or(Mixed::Null),
        Err(name) => names::invoke_function(name, arguments),
    };

    Words::new(result)
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let value = taken(unsafe { passed(arguments, count) }).into_iter().next().unwrap_or(Mixed::Null);
    let (runs, found) = if matches!(value, Mixed::Object(_)) {
        let parameters = names::method_parameters(&names::class_of(&value, b""), b"__invoke");

        (Ok(value), parameters)
    } else {
        let written = crate::mixed::text_of(&value, &mut |_| {}).to_vec();
        let written = written.strip_prefix(b"\\").unwrap_or(&written);
        match names::function_parameters(written).or_else(|| library::parameters(written)) {
            Some((name, parameters)) => (Err(name), Some(parameters)),
            None => (Err(written.to_vec()), None),
        }
    };
    let Some(parameters) = found else {
        let name = match &runs {
            Ok(_) => "{closure}".to_owned(),
            Err(name) => String::from_utf8_lossy(name).into_owned(),
        };

        return refuse(&format!("Function {name}() does not exist"), 0);
    };

    Words::new(Mixed::Object(Reference::built_in(&TABLE, Described { runs, parameters })))
}

unsafe extern "C" fn get_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| named(held, text))
}

unsafe extern "C" fn get_short_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        named(held, |name| text(&name[namespace_end(name).map_or(0, |end| end + 1)..]))
    })
}

unsafe extern "C" fn get_namespace_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        named(held, |name| text(&name[..namespace_end(name).unwrap_or(0)]))
    })
}

unsafe extern "C" fn in_namespace(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        named(held, |name| Words::new(Mixed::Bool(namespace_end(name).is_some())))
    })
}

unsafe extern "C" fn get_number_of_parameters(_: *const c_void, arguments: *const Words, length: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| count(held.parameters.count))
}

unsafe extern "C" fn get_number_of_required_parameters(
    _: *const c_void,
    arguments: *const Words,
    length: usize,
) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, length) }, |held, _| count(held.parameters.required))
}

unsafe extern "C" fn is_variadic(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Bool(held.parameters.variadic)))
}

unsafe extern "C" fn is_closure(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| Words::new(Mixed::Bool(held.runs.is_ok())))
}

unsafe extern "C" fn invoke(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, run)
}

unsafe extern "C" fn invoke_args(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let passed = match values.into_iter().next() {
            Some(Mixed::Array(listed)) => listed.iter().map(|(_, value)| value).collect(),
            _ => Vec::new(),
        };

        run(held, passed)
    })
}

unsafe extern "C" fn get_attributes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        // A closure records no attributes.
        let name = held.runs.as_ref().err().map_or(&b""[..], Vec::as_slice);

        reflection_attribute::listed(b"", b"function", name, &values)
    })
}
