//! ext/reflection's `ReflectionAttribute`, and the rows it reads: each attribute a program writes, declared when the
//! program declares its classes, with a function that builds its arguments when they are asked for.

use std::ffi::c_void;
use std::sync::PoisonError;
use std::sync::RwLock;

use super::described;
use super::reflection::passed;
use super::reflection::taken;
use super::reflection::text;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::throw::throwing;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const NAME: &[u8] = b"ReflectionAttribute";

/// `Attribute::TARGET_ALL` and `Attribute::IS_REPEATABLE`.
const TARGET_ALL: i64 = 127;
const IS_REPEATABLE: i64 = 128;
/// `ReflectionAttribute::IS_INSTANCEOF`.
const IS_INSTANCEOF: i64 = 2;

/// What an attribute is written on, as its row names it, with its `Attribute::TARGET_` flag and PHP's word for it.
const TARGETS: [(&[u8], i64, &str); 7] = [
    (b"class", 1, "class"),
    (b"function", 2, "function"),
    (b"method", 4, "method"),
    (b"property", 8, "property"),
    (b"constant", 16, "class constant"),
    (b"parameter", 32, "parameter"),
    (b"global", 64, "constant"),
];

/// What gives an attribute's arguments.
#[derive(Clone)]
enum Arguments {
    /// A declared function of the name builds them.
    Built(Vec<u8>),
    /// The words a description of the attribute holds.
    Told(Vec<u8>),
}

/// The arguments of the attribute, or none where PHP throws for one, which this then has.
fn built(arguments: &Arguments) -> Option<Array> {
    let built = match arguments {
        // SAFETY: the function gives one holder.
        Arguments::Built(function) => unsafe { names::call_function(function, &[]).take() },
        Arguments::Told(words) => described::value(words)?,
    };

    Some(match built {
        Mixed::Array(array) => array,
        _ => Array::list([]),
    })
}

/// One attribute, as one declaration writes it.
struct Row {
    place: Place,
    attribute: Vec<u8>,
    arguments: Vec<u8>,
}

/// The declaration an attribute is on. PHP reads a class's and a function's name in any case.
#[derive(PartialEq, Eq)]
struct Place {
    class: Vec<u8>,
    kind: Vec<u8>,
    member: Vec<u8>,
    index: i64,
}

impl Place {
    fn new(class: &[u8], kind: &[u8], member: &[u8], index: i64) -> Self {
        let called = matches!(kind, b"function" | b"method" | b"parameter");
        let member = if called { member.to_ascii_lowercase() } else { member.to_vec() };

        Self { class: class.to_ascii_lowercase(), kind: kind.to_vec(), member, index }
    }
}

static ROWS: RwLock<Vec<Row>> = RwLock::new(Vec::new());

/// Declares one attribute, in the order its declaration writes them. `class` is empty for a free function, `member`
/// for a class. `arguments` names the declared function that builds them.
pub fn declare_attribute(class: &[u8], kind: &[u8], member: &[u8], index: i64, attribute: &[u8], arguments: &[u8]) {
    let place = Place::new(class, kind, member, index);
    let row = Row { place, attribute: attribute.to_vec(), arguments: arguments.to_vec() };
    ROWS.write().unwrap_or_else(PoisonError::into_inner).push(row);
}

/// The attributes written on the place, each with what gives its arguments: those a text declares, or else `told`, which
/// a description holds.
fn written(place: &Place, told: &[described::Attribute]) -> Vec<(Vec<u8>, Arguments)> {
    let rows = ROWS.read().unwrap_or_else(PoisonError::into_inner);
    let found = rows.iter().filter(|row| row.place == *place);
    let found: Vec<_> = found.map(|row| (row.attribute.clone(), Arguments::Built(row.arguments.clone()))).collect();
    if !found.is_empty() {
        return found;
    }

    told.iter().map(|held| (held.name.clone(), Arguments::Told(held.arguments.clone()))).collect()
}

/// Whether one of the attributes is PHP's `Deprecated`.
pub(super) fn deprecates(attributes: &[described::Attribute]) -> bool {
    attributes.iter().any(|held| held.name.eq_ignore_ascii_case(b"Deprecated"))
}

struct Described {
    name: Vec<u8>,
    target: usize,
    repeated: bool,
    arguments: Arguments,
}

static TABLE: Table = Table::built_in::<Described>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: NAME,
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getName", get_name),
        (b"getArguments", get_arguments),
        (b"getTarget", get_target),
        (b"isRepeated", is_repeated),
        (b"newInstance", new_instance),
    ],
    statics: &[],
};

/// What `getAttributes` answers for a declaration, with the name and the flags the call passes. The place is its class,
/// its kind, its name, and its position where it is a parameter.
pub(super) fn listed(
    (class, kind, member, index): (&[u8], &[u8], &[u8], i64),
    told: &[described::Attribute],
    values: &[Mixed],
) -> Words {
    let wanted = match values.first() {
        None | Some(Mixed::Null) => None,
        Some(name) => Some(crate::mixed::text_of(name, &mut |_| {}).to_vec()),
    };
    let flags = match values.get(1) {
        Some(Mixed::Int(flags)) => *flags,
        _ => 0,
    };
    if flags & !IS_INSTANCEOF != 0 {
        let message = "getAttributes(): Argument #2 ($flags) must be a valid attribute filter flag";

        return refused(b"valueerror", message);
    }
    let above = match &wanted {
        Some(name) if flags == IS_INSTANCEOF => match names::class_named(name) {
            Some(above) => Some(above),
            None => return refused(b"error", &format!("Class \"{}\" not found", String::from_utf8_lossy(name))),
        },
        _ => None,
    };

    let target = TARGETS.iter().position(|(held, ..)| *held == kind).unwrap_or(0);
    let all = written(&Place::new(class, kind, member, index), told);
    let kept = all.iter().filter(|(name, _)| match (&above, &wanted) {
        (Some(above), _) => name.eq_ignore_ascii_case(above) || names::is_below(name, above),
        (None, Some(wanted)) => name.eq_ignore_ascii_case(wanted),
        (None, None) => true,
    });
    let described = kept.map(|(name, arguments)| {
        let repeated = all.iter().filter(|(other, _)| other.eq_ignore_ascii_case(name)).count() > 1;
        let held = Described { name: name.clone(), target, repeated, arguments: arguments.clone() };

        Mixed::Object(Reference::built_in(&TABLE, held))
    });

    Words::new(Mixed::Array(Array::list(described)))
}

fn refused(class: &[u8], message: &str) -> Words {
    assert!(names::raise(class, message), "{message}");

    Words::default()
}

fn method(words: &[Words], answer: impl FnOnce(&Described) -> Words) -> Words {
    let Some(Mixed::Object(object)) = taken(words).into_iter().next() else {
        panic!("a method of ReflectionAttribute runs on its object");
    };
    let Some(held) = object.held_by::<Described>(&TABLE) else {
        panic!("a method of ReflectionAttribute runs on its object");
    };

    answer(held)
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));

    refused(b"error", "Cannot directly instantiate ReflectionAttribute")
}

unsafe extern "C" fn get_name(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held| text(&held.name))
}

unsafe extern "C" fn get_arguments(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held| {
        built(&held.arguments).map_or_else(Words::default, |built| Words::new(Mixed::Array(built)))
    })
}

unsafe extern "C" fn get_target(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held| Words::new(Mixed::Int(TARGETS[held.target].1)))
}

unsafe extern "C" fn is_repeated(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held| Words::new(Mixed::Bool(held.repeated)))
}

/// The flags the attribute class's own `#[Attribute]` takes, or none where it has none.
fn flags_of(class: &[u8]) -> Option<i64> {
    let described = described::of(class);
    let told = described.as_ref().map_or(&[][..], |held| &held.attributes);
    let all = written(&Place::new(class, b"class", b"", 0), told);
    let (_, arguments) = all.iter().find(|(name, _)| name.eq_ignore_ascii_case(b"Attribute"))?;
    let built = built(arguments)?;
    let first = built.get(&Key::Word(0)).or_else(|| built.get(&Key::Text(Text::new(b"flags".to_vec()))));

    Some(match first {
        Some(Mixed::Int(flags)) => flags,
        _ => TARGET_ALL,
    })
}

/// The names of the targets the flags take, as PHP lists them.
fn allowed(flags: i64) -> String {
    let taken = TARGETS.iter().filter(|(_, flag, _)| flags & flag != 0);

    taken.map(|(.., word)| *word).collect::<Vec<_>>().join(", ")
}

unsafe extern "C" fn new_instance(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a method's call passes its arguments so.
    method(unsafe { passed(arguments, count) }, |held| {
        let name = String::from_utf8_lossy(&held.name).into_owned();
        let Some(class) = names::class_named(&held.name) else {
            return refused(b"error", &format!("Attribute class \"{name}\" not found"));
        };
        let Some(flags) = flags_of(&class) else {
            if throwing() {
                return Words::default();
            }
            return refused(b"error", &format!("Attempting to use non-attribute class \"{name}\" as attribute"));
        };
        let (_, flag, word) = TARGETS[held.target];
        if flags & flag == 0 {
            let allowed = allowed(flags);
            let message = format!("Attribute \"{name}\" cannot target {word} (allowed targets: {allowed})");

            return refused(b"error", &message);
        }
        if held.repeated && flags & IS_REPEATABLE == 0 {
            return refused(b"error", &format!("Attribute \"{name}\" must not be repeated"));
        }
        let Some(built) = built(&held.arguments) else {
            return Words::default();
        };

        Words::new(names::invoke_new_spread(&class, &built))
    })
}
