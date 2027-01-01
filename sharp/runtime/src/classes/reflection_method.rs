//! ext/reflection's `ReflectionMethod`, whose object holds how the method it describes was declared.

use std::ffi::c_void;
use std::sync::Arc;

use super::described;
use super::described::ABSTRACT;
use super::described::ACCESS;
use super::described::Declaration;
use super::described::FINAL;
use super::described::PRIVATE;
use super::described::PROTECTED;
use super::described::PUBLIC;
use super::described::STATIC;
use super::reflection::answers;
use super::reflection::flag;
use super::reflection::missing_class;
use super::reflection::number;
use super::reflection::passed;
use super::reflection::refuse;
use super::reflection::taken;
use super::reflection_class;
use super::reflection_function::Routine;
use super::reflection_function::listed;
use super::reflection_function::method;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Reflected;
use crate::names::Visibility;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;

static TABLE: Table = Table::built_in::<Routine>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionMethod", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

pub(super) fn table() -> &'static Table {
    &TABLE
}

/// The object that describes the method.
pub(super) fn mirror(routine: Routine) -> Mixed {
    Mixed::Object(Reference::built_in(&TABLE, routine))
}

/// A method the table of names holds, which no file of the program declares.
fn undeclared(found: Reflected) -> Routine {
    let access = match found.visibility {
        Visibility::Public => PUBLIC,
        Visibility::Protected => PROTECTED,
        Visibility::Private => PRIVATE,
    };
    let modifiers = access | if found.instance { 0 } else { STATIC };
    let signature = names::signature(&found.declared_by, &found.name);

    Routine::signed(found.name, found.declared_by, modifiers, signature)
}

/// The class's method of the name: its own, one of a class above it, or one only an interface declares.
pub(super) fn find(class: &[u8], name: &[u8]) -> Option<Routine> {
    let (held, last) = described::lineage(class);
    let own = |declaration: Arc<Declaration>| {
        let at = declaration.method(name)?;

        Routine::declared(declaration, at)
    };
    held.into_iter()
        .find_map(own)
        .or_else(|| names::method_declared(&last?, name).map(undeclared))
        .or_else(|| described::interfaces(class).iter().find_map(|above| own(described::of(above)?)))
        .or_else(|| names::method_declared(class, name).map(undeclared))
}

/// The methods reflection lists for the class: its own first, then those it takes from above it, none of them a
/// parent's private one.
pub(super) fn all(class: &[u8]) -> Vec<Routine> {
    let (held, last) = described::lineage(class);
    let own = |declaration: Arc<Declaration>| {
        let count = declaration.called.len();

        (0..count).filter_map(move |at| Routine::declared(Arc::clone(&declaration), at))
    };
    let mut found: Vec<Routine> = Vec::new();
    let mut add = |routine: Routine, inherited: bool| {
        let hidden = inherited && routine.modifiers & PRIVATE > 0;
        if !hidden && !found.iter().any(|held| held.name.eq_ignore_ascii_case(&routine.name)) {
            found.push(routine);
        }
    };
    for (place, declaration) in held.into_iter().enumerate() {
        own(declaration).for_each(|routine| add(routine, place > 0));
    }
    if let Some(last) = last {
        names::methods_declared(&last).into_iter().map(undeclared).for_each(|routine| add(routine, true));
    }
    for above in described::interfaces(class) {
        match described::of(&above) {
            Some(declaration) => own(declaration).for_each(|routine| add(routine, true)),
            None => names::methods_declared(&above).into_iter().map(undeclared).for_each(|one| add(one, true)),
        }
    }

    found
}

/// The object that describes the class's method of the name, or PHP's `ReflectionException` when it has none.
pub(super) fn described(class: &[u8], name: &[u8]) -> Words {
    let Some(found) = find(class, name) else {
        let message =
            format!("Method {}::{}() does not exist", String::from_utf8_lossy(class), String::from_utf8_lossy(name));

        return refuse(&message, 0);
    };

    Words::new(mirror(found))
}

/// Runs the described method on the object, which a static method takes none of, whoever may call it.
fn run(held: &Routine, object: Option<Mixed>, arguments: &Array) -> Words {
    let class = &held.class;
    let shown = || format!("{}::{}()", String::from_utf8_lossy(class), String::from_utf8_lossy(&held.name));
    if held.modifiers & ABSTRACT > 0 {
        return refuse(&format!("Trying to invoke abstract method {}", shown()), 0);
    }
    let positional = arguments.iter().all(|(key, _)| matches!(key, Key::Word(_)));
    let target = if held.modifiers & STATIC > 0 {
        Mixed::text(class)
    } else {
        let Some(object @ Mixed::Object(_)) = object else {
            return refuse(&format!("Trying to invoke non static method {} without an object", shown()), 0);
        };
        if !names::is_a(&object, class) {
            return refuse("Given object is not an instance of the class this method was declared in", 0);
        }
        if positional {
            let passed = arguments.iter().map(|(_, value)| value).collect();

            return Words::new(names::invoke_scoped(class, &held.name, object, passed, class));
        }

        object
    };
    let callee = Mixed::Array(Array::list([target, Mixed::text(&held.name)]));

    Words::new(names::call_with(&callee, arguments, class, class).unwrap_or(Mixed::Null))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let mut values = taken(unsafe { passed(arguments, count) }).into_iter();
    let (target, name) = (values.next(), values.next());
    let name = name.map(|name| text_of(&name, &mut |_| {}).to_vec());
    let (class, name) = match (target, name) {
        (Some(object @ Mixed::Object(_)), Some(name)) => (names::class_of(&object, b""), name),
        (target, name) => {
            let written = target.map_or_else(Vec::new, |target| text_of(&target, &mut |_| {}).to_vec());
            // One argument names both, as `Class::method`.
            let (class, name) = match (name, written.windows(2).position(|pair| pair == b"::")) {
                (Some(name), _) => (written, name),
                (None, Some(at)) => (written[..at].to_vec(), written[at + 2..].to_vec()),
                (None, None) => {
                    let message =
                        "ReflectionMethod::__construct(): Argument #1 ($objectOrMethod) must be a valid method name";

                    return refuse(message, 0);
                }
            };
            let Some(found) = reflection_class::declared(&class) else {
                return missing_class(class.strip_prefix(b"\\").unwrap_or(&class), -1);
            };

            (found, name)
        }
    };

    described(&class, &name)
}

/// The method of the class above that the described one takes its signature from.
fn prototype(held: &Routine) -> Option<Routine> {
    if held.name.eq_ignore_ascii_case(b"__construct") || held.modifiers & PRIVATE > 0 {
        return None;
    }
    let interfaces = described::interfaces(&held.class);
    let declared = interfaces.iter().find_map(|above| find(above, &held.name));
    let parent = held.declared.as_ref().map(|(declaration, _)| declaration.parent.clone());

    declared
        .or_else(|| find(&parent.filter(|parent| !parent.is_empty())?, &held.name))
        .filter(|found| found.modifiers & PRIVATE == 0 && !found.class.eq_ignore_ascii_case(&held.class))
}

answers! { METHODS:
    b"getDeclaringClass" get_declaring_class |held, _| Words::new(reflection_class::mirror(held.class.clone()));
    b"getModifiers" get_modifiers |held, _| number(held.modifiers & (ACCESS | STATIC | FINAL | ABSTRACT));
    b"isPublic" is_public |held, _| flag(held.modifiers & PUBLIC > 0);
    b"isProtected" is_protected |held, _| flag(held.modifiers & PROTECTED > 0);
    b"isPrivate" is_private |held, _| flag(held.modifiers & PRIVATE > 0);
    b"isFinal" is_final |held, _| flag(held.modifiers & FINAL > 0);
    b"isAbstract" is_abstract |held, _| flag(held.modifiers & ABSTRACT > 0);
    b"isConstructor" is_constructor |held, _| flag(held.name.eq_ignore_ascii_case(b"__construct"));
    b"isDestructor" is_destructor |held, _| flag(held.name.eq_ignore_ascii_case(b"__destruct"));
    b"hasPrototype" has_prototype |held, _| flag(prototype(held).is_some());
    b"getPrototype" get_prototype |held, _| match prototype(held) {
        Some(found) => Words::new(mirror(found)),
        None => {
            let (class, name) = (String::from_utf8_lossy(&held.class), String::from_utf8_lossy(&held.name));

            refuse(&format!("Method {class}::{name} does not have a prototype"), 0)
        }
    };
    b"setAccessible" set_accessible |_, _| Words::new(Mixed::Null);
    b"invoke" invoke |held, values| {
        let mut values = values.into_iter();
        let object = values.next();

        run(held, object, &Array::list(values))
    };
    b"invokeArgs" invoke_args |held, values| {
        let mut values = values.into_iter();
        let object = values.next();

        run(held, object, &listed(values.next()))
    };
}
