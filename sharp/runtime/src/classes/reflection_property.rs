//! ext/reflection's `ReflectionProperty`, whose object holds how the property it describes was declared.

use std::ffi::c_void;

use super::described;
use super::described::ABSTRACT;
use super::described::FINAL;
use super::described::PRIVATE;
use super::described::PROTECTED;
use super::described::PUBLIC;
use super::described::Property;
use super::described::READONLY;
use super::described::STATIC;
use super::reflection::answers;
use super::reflection::flag;
use super::reflection::missing_class;
use super::reflection::number;
use super::reflection::passed;
use super::reflection::refuse;
use super::reflection::taken;
use super::reflection::text;
use super::reflection::text_at;
use super::reflection::text_or_false;
use super::reflection_attribute;
use super::reflection_class;
use super::reflection_type;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::ReflectedProperty;
use crate::names::Visibility;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

/// PHP's `ReflectionProperty::IS_VIRTUAL`, and who writes one that fewer may write than read.
const VIRTUAL: i64 = 512;
const PROTECTED_SET: i64 = 2048;
const PRIVATE_SET: i64 = 4096;

pub(super) struct Held {
    pub(super) class: Vec<u8>,
    pub(super) property: Property,
    /// Whether a class declares it, which one that only an object holds is not.
    declared: bool,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionProperty", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

/// A property the table of names holds, which no file of the program declares.
fn undeclared(found: ReflectedProperty, declared: bool) -> Held {
    let modifiers = match found.visibility {
        Visibility::Public => PUBLIC,
        Visibility::Protected => PROTECTED,
        Visibility::Private => PRIVATE,
    };
    let property = Property {
        name: found.name,
        modifiers,
        kind: Vec::new(),
        doc: Vec::new(),
        marks: Vec::new(),
        value: Vec::new(),
        attributes: std::sync::Arc::from([]),
    };

    Held { class: found.declared_by, property, declared }
}

/// The properties reflection lists for the class: its own first, then each parent's, none of them a parent's private
/// one.
pub(super) fn all(class: &[u8]) -> Vec<Held> {
    let (held, last) = described::lineage(class);
    let mut found: Vec<Held> = Vec::new();
    for (place, declaration) in held.iter().enumerate() {
        for property in &declaration.properties {
            let hidden = place > 0 && property.modifiers & PRIVATE > 0;
            if !hidden && !found.iter().any(|held| held.property.name == property.name) {
                found.push(Held { class: declaration.name.clone(), property: property.clone(), declared: true });
            }
        }
    }
    for property in last.iter().flat_map(|last| names::properties_declared(last)) {
        let hidden = !held.is_empty() && property.visibility == Visibility::Private;
        if !hidden && !found.iter().any(|held| held.property.name == property.name) {
            found.push(undeclared(property, true));
        }
    }

    found
}

/// The class's property of the name, or the one the object holds.
pub(super) fn find(class: &[u8], object: Option<&Reference>, name: &[u8]) -> Option<Held> {
    let found = all(class).into_iter().find(|held| held.property.name == name);

    found.or_else(|| names::property_declared(class, Some(object?), name).map(|found| undeclared(found, false)))
}

/// The object that describes the property.
pub(super) fn mirror(found: Held) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, found))
}

/// The `name` and the `class` of the object, where it is a property.
pub(super) fn named(object: &Reference) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let held = object.held_by::<Held>(&TABLE)?;

    Some((held.property.name.clone(), Some(held.class.clone())))
}

/// PHP's words for a property no class declares.
pub(super) fn missing(class: &[u8], name: &[u8]) -> Words {
    let (class, name) = (String::from_utf8_lossy(class), String::from_utf8_lossy(name));

    refuse(&format!("Property {class}::${name} does not exist"), 0)
}

/// The value of the static property, which its class's compiled code reads.
pub(super) fn static_value(held: &Held) -> Mixed {
    let reads = [b"static$".as_slice(), &held.property.name].concat();

    names::invoke_static(&held.class, &reads, Vec::new(), &held.class)
}

pub(super) fn write_static(held: &Held, value: Mixed) {
    let writes = [b"static$".as_slice(), &held.property.name, b"="].concat();
    drop(names::invoke_static(&held.class, &writes, vec![value], &held.class));
}

/// Calls `answer` with the property the object describes, and the values the call passes.
fn method(words: &[Words], answer: impl FnOnce(&Held, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let object = values.next();
    let Some(Mixed::Object(object)) = &object else {
        panic!("a method of ReflectionProperty runs on its object");
    };
    let Some(held) = object.held_by::<Held>(&TABLE) else {
        panic!("a method of ReflectionProperty runs on its object");
    };

    answer(held, values.collect())
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let name = text_at(&values, 1);
    let (class, object) = if let Some(target @ Mixed::Object(object)) = values.first() {
        (names::class_of(target, b""), Some(object))
    } else {
        let written = text_at(&values, 0);
        let Some(class) = reflection_class::declared(&written) else {
            return missing_class(written.strip_prefix(b"\\").unwrap_or(&written), -1);
        };

        (class, None)
    };

    find(&class, object, &name).map_or_else(|| missing(&class, &name), |found| Words::new(mirror(found)))
}

/// Calls `answer` with the object the call passes, where it is one the property is of.
fn on_object(held: &Held, method: &str, values: &[Mixed], answer: impl FnOnce(&Reference) -> Words) -> Words {
    let Some(value @ Mixed::Object(object)) = values.first() else {
        let message =
            format!("ReflectionProperty::{method}(): Argument #1 ($object) must be provided for instance properties");
        assert!(names::raise(b"typeerror", &message), "{message}");

        return Words::default();
    };
    if !names::is_a(value, &held.class) {
        return refuse("Given object is not an instance of the class this property was declared in", 0);
    }

    answer(object)
}

fn has_hook(held: &Held) -> bool {
    held.property.marks.iter().any(|mark| b"gs".contains(mark))
}

/// A write through reflection reaches a property whoever may write it, and takes the value as the property's type does.
fn write(held: &Held, object: &Reference, value: Mixed) -> Words {
    if let Some(value) = names::write_field(object, &held.property.name, value, &held.class) {
        drop(names::set_field(object, &held.property.name, value));
    }

    Words::default()
}

fn set_value_of(held: &Held, method: &str, values: Vec<Mixed>) -> Words {
    if held.property.modifiers & STATIC > 0 {
        // One argument is the value, and of two the first is an object PHP does not read.
        write_static(held, values.into_iter().next_back().unwrap_or(Mixed::Null));

        return Words::default();
    }
    let value = values.get(1).cloned().unwrap_or(Mixed::Null);

    on_object(held, method, &values, |object| write(held, object, value))
}

/// The modifiers PHP says of the property, where `readonly` narrows who writes a public one.
fn modifiers(held: &Held) -> i64 {
    let modifiers = held.property.modifiers;
    let narrows = modifiers & READONLY > 0 && modifiers & PUBLIC > 0 && modifiers & (PROTECTED_SET | PRIVATE_SET) == 0;

    if narrows { modifiers | PROTECTED_SET } else { modifiers }
}

answers! { METHODS:
    b"getName" get_name |held, _| text(&held.property.name);
    b"getDeclaringClass" get_declaring_class |held, _| Words::new(reflection_class::mirror(held.class.clone()));
    b"getModifiers" get_modifiers |held, _| number(modifiers(held));
    b"isPublic" is_public |held, _| flag(held.property.modifiers & PUBLIC > 0);
    b"isProtected" is_protected |held, _| flag(held.property.modifiers & PROTECTED > 0);
    b"isPrivate" is_private |held, _| flag(held.property.modifiers & PRIVATE > 0);
    b"isStatic" is_static |held, _| flag(held.property.modifiers & STATIC > 0);
    b"isReadOnly" is_read_only |held, _| flag(held.property.modifiers & READONLY > 0);
    b"isFinal" is_final |held, _| flag(held.property.modifiers & FINAL > 0);
    b"isAbstract" is_abstract |held, _| flag(held.property.modifiers & ABSTRACT > 0);
    b"isVirtual" is_virtual |held, _| flag(held.property.modifiers & VIRTUAL > 0);
    b"isProtectedSet" is_protected_set |held, _| flag(modifiers(held) & PROTECTED_SET > 0);
    b"isPrivateSet" is_private_set |held, _| flag(held.property.modifiers & PRIVATE_SET > 0);
    b"isPromoted" is_promoted |held, _| flag(held.property.marks.contains(&b'P'));
    b"isDefault" is_default |held, _| flag(held.declared);
    b"isDynamic" is_dynamic |held, _| flag(!held.declared);
    b"isLazy" is_lazy |_, _| flag(false);
    b"hasHooks" has_hooks |held, _| flag(has_hook(held));
    b"hasType" has_type |held, _| flag(!held.property.kind.is_empty());
    b"getType" get_type |held, _| Words::new(reflection_type::mirror(&held.property.kind));
    b"getSettableType" get_settable_type |held, _| Words::new(reflection_type::mirror(&held.property.kind));
    b"getDocComment" get_doc_comment |held, _| text_or_false(&held.property.doc);
    b"hasDefaultValue" has_default_value |held, _| flag(held.property.marks.contains(&b'd'));
    b"getDefaultValue" get_default_value |held, _| {
        if !held.property.marks.contains(&b'd') {
            return Words::new(Mixed::Null);
        }

        described::value(&held.property.value).map_or_else(Words::default, Words::new)
    };
    b"getValue" get_value |held, values| {
        if held.property.modifiers & STATIC > 0 {
            return Words::new(static_value(held));
        }

        on_object(held, "getValue", &values, |object| {
            if !names::initialized(object, &held.property.name) && !has_hook(held) && !names::removed(object, &held.property.name) {
                let (class, name) = (String::from_utf8_lossy(&held.class), String::from_utf8_lossy(&held.property.name));
                let message = format!("Typed property {class}::${name} must not be accessed before initialization");
                assert!(names::raise(b"error", &message), "{message}");

                return Words::default();
            }

            Words::new(names::property_value(object, &held.property.name).unwrap_or(Mixed::Null))
        })
    };
    b"getRawValue" get_raw_value |held, values| {
        on_object(held, "getRawValue", &values, |object| {
            Words::new(names::raw_value(object, &held.property.name).unwrap_or(Mixed::Null))
        })
    };
    b"setValue" set_value |held, values| set_value_of(held, "setValue", values);
    b"setRawValue" set_raw_value |held, values| {
        if has_hook(held) {
            let message = "ReflectionProperty::setRawValue() of a property with hooks is not answered yet";
            assert!(names::raise(b"error", message), "{message}");

            return Words::default();
        }

        set_value_of(held, "setRawValue", values)
    };
    b"setRawValueWithoutLazyInitialization" set_raw_value_eagerly |held, values| {
        set_value_of(held, "setRawValueWithoutLazyInitialization", values)
    };
    b"skipLazyInitialization" skip_lazy_initialization |_, _| Words::new(Mixed::Null);
    b"setAccessible" set_accessible |_, _| Words::new(Mixed::Null);
    b"isInitialized" is_initialized |held, values| {
        if held.property.modifiers & STATIC > 0 {
            return flag(true);
        }

        on_object(held, "isInitialized", &values, |object| flag(names::initialized(object, &held.property.name)))
    };
    b"getAttributes" get_attributes |held, values| {
        reflection_attribute::listed(
            (&held.class, b"property", &held.property.name, 0),
            &held.property.attributes,
            &values,
        )
    };
}
