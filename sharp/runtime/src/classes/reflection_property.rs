//! ext/reflection's `ReflectionProperty`, whose object holds how the property it describes was declared, as the table
//! of names held it when the object was made.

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
use crate::names::ReflectedProperty;
use crate::names::Visibility;
use crate::names::Words;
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
        (b"setValue", set_value),
        (b"isInitialized", is_initialized),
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

/// A write through reflection reaches a property whoever may write it, and takes the value as the property's type does.
unsafe extern "C" fn set_value(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let mut values = values.into_iter();
        let target = values.next();
        let Some(target @ Mixed::Object(object)) = &target else {
            return refuse("No object provided for setValue() on instance property", 0);
        };
        if !names::is_a(target, &held.declared_by) {
            return refuse("Given object is not an instance of the class this property was declared in", 0);
        }
        let value = values.next().unwrap_or(Mixed::Null);
        if let Some(value) = names::write_field(object, &held.name, value, &held.declared_by) {
            drop(names::set_field(object, &held.name, value));
        }

        Words::default()
    })
}

/// Whether the object holds a value for the property, which a typed property holds only after its first write.
unsafe extern "C" fn is_initialized(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        let Some(Mixed::Object(object)) = values.first() else {
            return refuse("No object provided for isInitialized() on instance property", 0);
        };

        Words::new(Mixed::Bool(names::initialized(object, &held.name)))
    })
}

unsafe extern "C" fn get_attributes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held, values| {
        reflection_attribute::listed(&held.declared_by, b"property", &held.name, &values)
    })
}
