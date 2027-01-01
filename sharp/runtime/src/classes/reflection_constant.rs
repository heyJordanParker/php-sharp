//! ext/reflection's `ReflectionClassConstant`, and the two classes it has below it for an enum's cases, whose objects
//! hold the class that declares the constant, and its name.

use std::ffi::c_void;
use std::sync::Arc;

use super::described;
use super::described::Declaration;
use super::described::FINAL;
use super::described::PRIVATE;
use super::described::PROTECTED;
use super::described::PUBLIC;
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
use crate::names::Visibility;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Held {
    class: Vec<u8>,
    name: Vec<u8>,
    modifiers: i64,
    case: bool,
    /// Where a file of the program declares it.
    declared: Option<(Arc<Declaration>, usize)>,
}

static TABLE: Table = Table::built_in::<Held>();
static UNIT_TABLE: Table = Table::built_in::<Held>();
static BACKED_TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionClassConstant", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

pub(crate) static UNIT_CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionEnumUnitCase", table: &UNIT_TABLE, make: construct, methods: METHODS, statics: &[] };

pub(crate) static BACKED_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionEnumBackedCase",
    table: &BACKED_TABLE,
    make: construct,
    methods: METHODS,
    statics: &[],
};

fn held_by(object: &Reference) -> Option<&Held> {
    [&TABLE, &UNIT_TABLE, &BACKED_TABLE].iter().find_map(|table| object.held_by::<Held>(table))
}

/// The `name` and the `class` of the object, where it is a class constant.
pub(super) fn named(object: &Reference) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let held = held_by(object)?;

    Some((held.name.clone(), Some(held.class.clone())))
}

/// How the class has the constant of the name.
fn find(class: &[u8], name: &[u8]) -> Option<Held> {
    if let Some((declaration, at)) = described::constant(class, name) {
        let constant = &declaration.constants[at];

        return Some(Held {
            class: declaration.name.clone(),
            name: name.to_vec(),
            modifiers: constant.modifiers,
            case: constant.case,
            declared: Some((declaration, at)),
        });
    }
    let found = names::class_constant(class, name)?;
    let modifiers = match found.visibility {
        Visibility::Public => PUBLIC,
        Visibility::Protected => PROTECTED,
        Visibility::Private => PRIVATE,
    };

    Some(Held { class: found.declared_by, name: name.to_vec(), modifiers, case: found.case, declared: None })
}

/// The object for the class's constant of the name, or none where it has none.
pub(super) fn mirror(class: &[u8], name: &[u8]) -> Option<Mixed> {
    find(class, name).map(|held| Mixed::Object(Reference::built_in(&TABLE, held)))
}

/// The object for the enum's case of the name, or none where it has none.
pub(super) fn case(class: &[u8], name: &[u8]) -> Option<Mixed> {
    let held = find(class, name).filter(|held| held.case)?;
    let backed = held.declared.as_ref().is_some_and(|(declaration, _)| !declaration.backing.is_empty());

    Some(Mixed::Object(Reference::built_in(if backed { &BACKED_TABLE } else { &UNIT_TABLE }, held)))
}

/// The modifiers of the class's constant of the name.
pub(super) fn modifiers(class: &[u8], name: &[u8]) -> i64 {
    find(class, name).map_or(0, |held| held.modifiers)
}

fn method(words: &[Words], answer: impl FnOnce(&Held, Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let object = values.next();
    let Some(Mixed::Object(object)) = &object else {
        panic!("a method of ReflectionClassConstant runs on its object");
    };
    let Some(held) = held_by(object) else {
        panic!("a method of ReflectionClassConstant runs on its object");
    };

    answer(held, values.collect())
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let written = match values.first() {
        Some(object @ Mixed::Object(_)) => names::class_of(object, b""),
        _ => text_at(&values, 0),
    };
    let Some(class) = reflection_class::declared(&written) else {
        return missing_class(&written, -1);
    };
    let name = text_at(&values, 1);
    match mirror(&class, &name) {
        Some(mirror) => Words::new(mirror),
        None => {
            let (class, name) = (String::from_utf8_lossy(&class), String::from_utf8_lossy(&name));

            refuse(&format!("Constant {class}::{name} does not exist"), 0)
        }
    }
}

fn constant(held: &Held) -> Option<&described::Constant> {
    held.declared.as_ref().map(|(declaration, at)| &declaration.constants[*at])
}

answers! { METHODS:
    b"getName" get_name |held, _| text(&held.name);
    b"getValue" get_value |held, _| {
        described::constant_value(&held.class, &held.name).map_or_else(Words::default, Words::new)
    };
    b"getDeclaringClass" get_declaring_class |held, _| Words::new(reflection_class::mirror(held.class.clone()));
    b"getEnum" get_enum |held, _| Words::new(reflection_class::enumeration(held.class.clone()));
    b"getCase" get_case |held, _| {
        described::constant_value(&held.class, &held.name).map_or_else(Words::default, Words::new)
    };
    b"getBackingValue" get_backing_value |held, _| {
        constant(held).and_then(|held| described::value(&held.value)).map_or_else(Words::default, Words::new)
    };
    b"getModifiers" get_modifiers |held, _| number(held.modifiers);
    b"isPublic" is_public |held, _| flag(held.modifiers & PUBLIC > 0);
    b"isProtected" is_protected |held, _| flag(held.modifiers & PROTECTED > 0);
    b"isPrivate" is_private |held, _| flag(held.modifiers & PRIVATE > 0);
    b"isFinal" is_final |held, _| flag(held.modifiers & FINAL > 0);
    b"isEnumCase" is_enum_case |held, _| flag(held.case);
    b"isDeprecated" is_deprecated |held, _| {
        flag(constant(held).is_some_and(|held| reflection_attribute::deprecates(&held.attributes)))
    };
    b"getDocComment" get_doc_comment |held, _| text_or_false(constant(held).map_or(&[], |held| &held.doc));
    b"hasType" has_type |held, _| flag(constant(held).is_some_and(|held| !held.kind.is_empty()));
    b"getType" get_type |held, _| Words::new(reflection_type::mirror(constant(held).map_or(&[], |held| &held.kind)));
    b"getAttributes" get_attributes |held, values| {
        reflection_attribute::listed(
            (&held.class, b"constant", &held.name, 0),
            constant(held).map_or(&[], |held| &held.attributes),
            &values,
        )
    };
}
