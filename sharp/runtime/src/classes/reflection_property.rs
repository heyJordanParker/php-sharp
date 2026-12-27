//! ext/reflection's `ReflectionProperty`, whose object holds how the property it describes was declared, as the table
//! of names held it when the object was made.

use std::ffi::c_void;

use super::reflection_attribute;
use super::reflection_class;
use super::reflection_class::passed;
use super::reflection_class::refuse;
use super::reflection_class::taken;
use super::reflection_class::text;
use super::reflection_method;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::ReflectedProperty;
use crate::names::State;
use crate::names::Visibility;
use crate::names::Words;
use crate::var;
use crate::value::Reference;
use crate::value::Table;

const NAME: &[u8] = b"ReflectionProperty";

static TABLE: Table = Table::built_in::<ReflectedProperty>();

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
        (b"getValue", get_value),
        (b"isInitialized", is_initialized),
        (b"hasDefaultValue", has_default_value),
        (b"getDefaultValue", get_default_value),
        (b"hasHook", has_hook),
        (b"getHook", get_hook),
    ],
    statics: &[],
};

/// Calls `answer` with the property the object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&ReflectedProperty, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let Some(Mixed::Object(object)) = values.next() else {
        panic!("a method of ReflectionProperty runs on its object");
    };
    let Some(held) = object.held_by::<ReflectedProperty>(&TABLE) else {
        panic!("a method of ReflectionProperty runs on its object");
    };

    answer(held, values.collect())
}

fn flag(words: &[Words], holds: impl FnOnce(&ReflectedProperty) -> bool) -> Words {
    method(words, |held, _| Words::new(Mixed::Bool(holds(held))))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let target = values.next().unwrap_or(Mixed::Null);
    let name = values.next().map_or_else(Vec::new, |name| crate::mixed::text_of(&name, &mut |_| {}).to_vec());
    let (class, object) = if let Mixed::Object(object) = &target {
        (names::class_of(&target, b""), Some(object))
    } else {
        let written = crate::mixed::text_of(&target, &mut |_| {}).to_vec();
        let written = written.strip_prefix(b"\\").unwrap_or(&written);
        let Some(class) = names::class_named(written) else {
            return refuse(&format!("Class \"{}\" does not exist", String::from_utf8_lossy(written)), -1);
        };

        (class, None)
    };
    let Some(found) = names::property_declared(&class, object, &name) else {
        let (class, name) = (String::from_utf8_lossy(&class), String::from_utf8_lossy(&name));

        return refuse(&format!("Property {class}::${name} does not exist"), 0);
    };

    Words::new(mirror(found))
}

/// The object that describes the property.
pub(super) fn mirror(found: ReflectedProperty) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, found))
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

/// A static property is no field of an object, so none is found.
unsafe extern "C" fn is_static(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, |_| false)
}

unsafe extern "C" fn get_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let Some(value @ Mixed::Object(object)) = values.first() else {
            return refuse("No object provided for getValue() on instance property", 0);
        };
        if !names::is_a(value, &held.declared_by) {
            return refuse("Given object is not an instance of the class this property was declared in", 0);
        }

        Words::new(names::property_value(object, &held.name).unwrap_or(Mixed::Null))
    })
}

unsafe extern "C" fn is_initialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let Some(Mixed::Object(object)) = values.first() else {
            return refuse("No object provided for isInitialized() on instance property", 0);
        };

        Words::new(Mixed::Bool(names::never_written(object, &held.name).is_none()))
    })
}

fn has_default(held: &ReflectedProperty) -> bool {
    names::property_state(&held.declared_by, &held.name) == Some(State::Held)
}

unsafe extern "C" fn has_default_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    flag(unsafe { passed(arguments, count) }, has_default)
}

/// The default is what an object no constructor ran on holds.
unsafe extern "C" fn get_default_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, _| {
        if !has_default(held) {
            names::warn(
                "Deprecated: ReflectionProperty::getDefaultValue() for a property without a default value is \
                 deprecated, use ReflectionProperty::hasDefaultValue() to check if the default value exists",
            );

            return Words::new(Mixed::Null);
        }
        let Some(Mixed::Object(object)) = names::bare(&held.declared_by) else {
            let class = String::from_utf8_lossy(&held.declared_by);

            return refuse(&format!("A default value of a property of {class} is not answered yet"), 0);
        };
        crate::destructors::cancel(&object);

        Words::new(names::property_value(&object, &held.name).unwrap_or(Mixed::Null))
    })
}

/// The class's method of the hook a `PropertyHookType` names, where the property has that hook.
fn hook(held: &ReflectedProperty, values: &[Mixed]) -> Option<Vec<u8>> {
    let Some(Mixed::Object(case)) = values.first() else {
        return None;
    };
    let value = var::shape(case)?.properties.into_iter().find(|property| property.name == b"value")?.value;
    let hook = crate::mixed::text_of(&value, &mut |_| {}).to_vec();
    let method = [b"$".as_slice(), &held.name, b"::", &hook].concat();

    names::has_method(&held.declared_by, &method).then_some(method)
}

unsafe extern "C" fn has_hook(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        Words::new(Mixed::Bool(hook(held, &values).is_some()))
    })
}

unsafe extern "C" fn get_hook(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| match hook(held, &values) {
        Some(name) => reflection_method::described(&held.declared_by, &name),
        None => Words::new(Mixed::Null),
    })
}

unsafe extern "C" fn get_attributes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        reflection_attribute::listed(&held.declared_by, b"property", &held.name, &values)
    })
}
