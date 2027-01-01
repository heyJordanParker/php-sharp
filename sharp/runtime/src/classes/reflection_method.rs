//! ext/reflection's `ReflectionMethod`, whose object holds how the method it describes was declared, as the table of
//! names held it when the object was made.

use std::ffi::c_void;

use super::reflection_attribute;
use super::reflection_class;
use super::reflection_class::passed;
use super::reflection_class::refuse;
use super::reflection_class::taken;
use super::reflection_class::text;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Reflected;
use crate::names::Visibility;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

const NAME: &[u8] = b"ReflectionMethod";

static TABLE: Table = Table::built_in::<Reflected>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: NAME,
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getName", get_name),
        (b"getDeclaringClass", get_declaring_class),
        (b"isPublic", is_public),
        (b"isProtected", is_protected),
        (b"isPrivate", is_private),
        (b"isStatic", is_static),
        (b"getAttributes", get_attributes),
        (b"invoke", invoke),
        (b"invokeArgs", invoke_args),
    ],
    statics: &[],
};

/// The object that describes the method as it was declared.
pub(super) fn mirror(found: Reflected) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, found))
}

/// The object that describes the class's method of the name, or PHP's `ReflectionException` when it has none.
pub(super) fn described(class: &[u8], method: &[u8]) -> Words {
    let Some(found) = names::method_declared(class, method) else {
        let message =
            format!("Method {}::{}() does not exist", String::from_utf8_lossy(class), String::from_utf8_lossy(method));

        return refuse(&message, 0);
    };

    Words::new(Mixed::Object(Reference::built_in(&TABLE, found)))
}

/// Calls `answer` with the method the object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&Reflected, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of ReflectionMethod runs on its object");
    };
    let Some(held) = object.held_by::<Reflected>(&TABLE) else {
        panic!("a method of ReflectionMethod runs on its object");
    };

    answer(held, values.collect())
}

/// Runs the described method on the object, which a static method takes none of, whoever may call it.
fn run(held: &Reflected, object: Option<Mixed>, arguments: Vec<Mixed>) -> Words {
    let class = &held.declared_by;
    let result = if held.instance {
        let Some(object @ Mixed::Object(_)) = object else {
            let class = String::from_utf8_lossy(class);
            let method = String::from_utf8_lossy(&held.name);

            return refuse(&format!("Trying to invoke non static method {class}::{method}() without an object"), 0);
        };
        if !names::is_a(&object, class) {
            return refuse("Given object is not an instance of the class this method was declared in", 0);
        }

        names::invoke_scoped(class, &held.name, object, arguments, class)
    } else {
        names::invoke_static(class, &held.name, arguments, class)
    };

    Words::new(result)
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let (target, name) = (values.next(), values.next());
    let name = name.map(|name| crate::mixed::text_of(&name, &mut |_| {}).to_vec());
    let (class, name) = match (target, name) {
        (Some(object @ Mixed::Object(_)), Some(name)) => (names::class_of(&object, b""), name),
        (target, name) => {
            let written = target.map_or_else(Vec::new, |target| crate::mixed::text_of(&target, &mut |_| {}).to_vec());
            // One argument names both, as `Class::method`.
            let (class, name) = match (name, written.windows(2).position(|pair| pair == b"::")) {
                (Some(name), _) => (written, name),
                (None, Some(at)) => (written[..at].to_vec(), written[at + 2..].to_vec()),
                (None, None) => return refuse("Invalid method name", 0),
            };
            let class = class.strip_prefix(b"\\").unwrap_or(&class).to_vec();
            let Some(found) = names::class_named(&class) else {
                return refuse(&format!("Class \"{}\" does not exist", String::from_utf8_lossy(&class)), 0);
            };

            (found, name)
        }
    };

    described(&class, &name)
}

unsafe extern "C" fn get_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| text(&held.name))
}

unsafe extern "C" fn get_declaring_class(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        Words::new(reflection_class::mirror(held.declared_by.clone()))
    })
}

fn flag(words: &[Words], holds: impl FnOnce(&Reflected) -> bool) -> Words {
    method(words, |held, _| Words::new(Mixed::Bool(holds(held))))
}

unsafe extern "C" fn is_public(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, |held| held.visibility == Visibility::Public)
}

unsafe extern "C" fn is_protected(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, |held| held.visibility == Visibility::Protected)
}

unsafe extern "C" fn is_private(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, |held| held.visibility == Visibility::Private)
}

unsafe extern "C" fn is_static(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, |held| !held.instance)
}

unsafe extern "C" fn invoke(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let mut values = values.into_iter();
        let object = values.next();

        run(held, object, values.collect())
    })
}

unsafe extern "C" fn invoke_args(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let mut values = values.into_iter();
        let object = values.next();
        let passed = match values.next() {
            Some(Mixed::Array(listed)) => listed.iter().map(|(_, value)| value).collect(),
            _ => Vec::new(),
        };

        run(held, object, passed)
    })
}

unsafe extern "C" fn get_attributes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        reflection_attribute::listed(&held.declared_by, b"method", &held.name, &values)
    })
}
