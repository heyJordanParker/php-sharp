//! ext/reflection's `ReflectionParameter`, whose object holds the function or method that takes it, and its place
//! there.

use std::ffi::c_void;

use super::described;
use super::described::Parameter;
use super::reflection::answers;
use super::reflection::flag;
use super::reflection::missing_class;
use super::reflection::number;
use super::reflection::passed;
use super::reflection::refuse;
use super::reflection::taken;
use super::reflection::text;
use super::reflection_attribute;
use super::reflection_class;
use super::reflection_function;
use super::reflection_function::Routine;
use super::reflection_method;
use super::reflection_type;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

struct Held {
    routine: Routine,
    at: usize,
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionParameter", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

/// The object of each parameter the function or method takes.
pub(super) fn mirrors(routine: &Routine) -> Vec<Mixed> {
    let count = routine.parameters().len();

    (0..count).map(|at| Mixed::Object(Reference::built_in(&TABLE, Held { routine: routine.clone(), at }))).collect()
}

/// The `name` of the object, where it is a parameter.
pub(super) fn named(object: &Reference) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    let held = object.held_by::<Held>(&TABLE)?;

    Some((held.routine.parameters().get(held.at)?.name.clone(), None))
}

fn method(words: &[Words], answer: impl FnOnce(&Parameter, (&Held, &[Mixed])) -> Words) -> Words {
    let values = taken(words);
    let Some(Mixed::Object(object)) = values.first() else {
        panic!("a method of ReflectionParameter runs on its object");
    };
    let held = object.held_by::<Held>(&TABLE);
    let Some((held, parameter)) = held.and_then(|held| Some((held, held.routine.parameters().get(held.at)?))) else {
        panic!("a method of ReflectionParameter runs on its object");
    };

    answer(parameter, (held, &values[1..]))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let (target, wanted) = (values.next().unwrap_or(Mixed::Null), values.next().unwrap_or(Mixed::Null));
    let routine = match &target {
        Mixed::Array(pair) => {
            let mut pair = pair.iter().map(|(_, value)| value);
            let holder = pair.next().unwrap_or(Mixed::Null);
            let name = pair.next().map_or_else(Vec::new, |name| text_of(&name, &mut |_| {}).to_vec());
            let class = match &holder {
                Mixed::Object(_) => names::class_of(&holder, b""),
                holder => text_of(holder, &mut |_| {}).to_vec(),
            };
            let Some(class) = reflection_class::declared(&class) else {
                return missing_class(&class, 0);
            };

            reflection_method::find(&class, &name)
        }
        target => reflection_function::find(target),
    };
    let Some(routine) = routine else {
        return refuse("The function of the parameter does not exist", 0);
    };
    let parameters = routine.parameters();
    let at = match &wanted {
        Mixed::Int(at) => usize::try_from(*at).ok().filter(|at| *at < parameters.len()),
        name => {
            let name = text_of(name, &mut |_| {});

            parameters.iter().position(|parameter| parameter.name == *name)
        }
    };
    let Some(at) = at else {
        return refuse("The parameter specified by its name could not be found", 0);
    };

    Words::new(Mixed::Object(Reference::built_in(&TABLE, Held { routine, at })))
}

fn has(parameter: &Parameter, mark: u8) -> bool {
    parameter.marks.contains(&mark)
}

/// Throws PHP's words for a parameter that has no default.
fn no_default() -> Words {
    refuse("Internal error: Failed to retrieve the default value", 0)
}

answers! { METHODS:
    b"getName" get_name |parameter, _| text(&parameter.name);
    b"getPosition" get_position |_, (held, _)| number(i64::try_from(held.at).unwrap_or(i64::MAX));
    b"getType" get_type |parameter, _| Words::new(reflection_type::mirror(&parameter.kind));
    b"hasType" has_type |parameter, _| flag(!parameter.kind.is_empty());
    b"allowsNull" allows_null |parameter, _| {
        let names = || parameter.kind.split(|byte| *byte == b'|');

        flag(parameter.kind.is_empty() || parameter.kind.starts_with(b"?")
            || names().any(|name| name == b"null" || name == b"mixed"))
    };
    b"isOptional" is_optional |parameter, _| flag(has(parameter, b'o'));
    b"isVariadic" is_variadic |parameter, _| flag(has(parameter, b'v'));
    b"isPassedByReference" is_passed_by_reference |parameter, _| flag(has(parameter, b'r'));
    b"canBePassedByValue" can_be_passed_by_value |parameter, _| flag(!has(parameter, b'r'));
    b"isPromoted" is_promoted |parameter, _| flag(has(parameter, b'P'));
    b"isDefaultValueAvailable" is_default_value_available |parameter, _| flag(has(parameter, b'd'));
    b"getDefaultValue" get_default_value |parameter, _| {
        if has(parameter, b'd') {
            described::value(&parameter.value).map_or_else(Words::default, Words::new)
        } else {
            no_default()
        }
    };
    b"isDefaultValueConstant" is_default_value_constant |parameter, _| {
        if has(parameter, b'd') {
            flag(described::constant_read(&parameter.value).is_some())
        } else {
            no_default()
        }
    };
    b"getDefaultValueConstantName" get_default_value_constant_name |parameter, _| {
        if !has(parameter, b'd') {
            return no_default();
        }

        described::constant_read(&parameter.value).map_or_else(|| Words::new(Mixed::Null), |name| text(&name))
    };
    b"isArray" is_array |parameter, _| flag([&b"array"[..], b"?array"].contains(&parameter.kind.as_slice()));
    b"isCallable" is_callable |parameter, _| {
        flag([&b"callable"[..], b"?callable"].contains(&parameter.kind.as_slice()))
    };
    b"getDeclaringFunction" get_declaring_function |_, (held, _)| {
        Words::new(if held.routine.class.is_empty() {
            reflection_function::mirror(held.routine.clone())
        } else {
            reflection_method::mirror(held.routine.clone())
        })
    };
    b"getDeclaringClass" get_declaring_class |_, (held, _)| {
        Words::new(held.routine.scope().map_or(Mixed::Null, reflection_class::mirror))
    };
    b"getAttributes" get_attributes |parameter, (held, values)| {
        let at = i64::try_from(held.at).unwrap_or(i64::MAX);

        reflection_attribute::listed(
            (&held.routine.class, b"parameter", &held.routine.name, at),
            &parameter.attributes,
            values,
        )
    };
}
