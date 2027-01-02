//! The constants a program reads by name: those it defines while it runs, and those of PHP and its extensions.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::compiled;
use crate::constants;
use crate::constants::Constant;
use crate::handlers;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names;
use crate::names::ClassConstant;
use crate::names::Visibility;
use crate::names::Words;
use crate::resource::Resource;
use crate::stream;
use crate::value::Slot;
use crate::value::Text;

thread_local! {
    /// What the program defined, and the standard streams it has read.
    static DEFINED: RefCell<HashMap<Vec<u8>, Mixed>> = RefCell::default();
}

/// `define` as compiled PHP calls it.
///
/// # Safety
///
/// `name` and `value` each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_define(name: *const Slot, value: *const Slot) -> Words {
    // SAFETY: the caller's contract above.
    let (name, value) = (borrowed(unsafe { &*name }), borrowed(unsafe { &*value }));

    Words::new(Mixed::Bool(define(&compiled::text(&name), (*value).clone())))
}

/// `constant`, and what a bare name reads, as compiled PHP calls it.
///
/// # Safety
///
/// `name` and `from`, the class whose code reads, each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_constant(name: *const Slot, from: *const Slot) -> Words {
    // SAFETY: the caller's contract above, for both.
    let [name, from] = [name, from].map(|held| compiled::text(&borrowed(unsafe { &*held })));
    if let Some((class, constant)) = of_class(&name) {
        return Words::new(read_of_class(class, constant, |found| reached_from(found, &from)));
    }

    Words::new(read(&name))
}

/// `$class::NAME` as compiled PHP reads it, where `class` holds a class's name or an object of it.
///
/// # Safety
///
/// `class`, `name` and `from`, the class whose code reads, each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_constant_of(class: *const Slot, name: *const Slot, from: *const Slot) -> Words {
    // SAFETY: the caller's contract above, for each of the three.
    let [class, name, from] = [class, name, from].map(|held| borrowed(unsafe { &*held }));
    let class = match &*class {
        Mixed::String(class) => class.to_vec(),
        value => names::class_of(value, b""),
    };
    if class.is_empty() {
        thrown(b"Error", "Class name must be a valid object or a string");

        return Words::new(Mixed::Null);
    }

    let from = compiled::text(&from);

    Words::new(read_of_class(&class, &compiled::text(&name), |found| reached_from(found, &from)))
}

/// `defined` as compiled PHP calls it.
///
/// # Safety
///
/// `name` and `from`, the class whose code asks, each point at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_constant_defined(name: *const Slot, from: *const Slot) -> Words {
    // SAFETY: the caller's contract above, for both.
    let [name, from] = [name, from].map(|held| compiled::text(&borrowed(unsafe { &*held })));
    let found = match of_class(&name) {
        Some((class, constant)) => find_of_class(class, constant, |found| reached_from(found, &from)),
        None => find(&name),
    };

    Words::new(Mixed::Bool(found.is_some()))
}

/// PHP's `define`: whether the name was free, which a warning says it was not. It throws PHP's `ValueError` for the
/// name of a class constant, and then gives false.
#[expect(clippy::must_use_candidate, reason = "a program defines a name without asking whether it was free")]
pub fn define(name: &[u8], value: Mixed) -> bool {
    if name.windows(2).any(|pair| pair == b"::") {
        thrown(b"ValueError", "define(): Argument #1 ($constant_name) cannot be a class constant");

        return false;
    }
    if find(name).is_some() {
        let name = String::from_utf8_lossy(name);
        names::warn(&format!("Constant {name} already defined, this will be an error in PHP 9"));

        return false;
    }
    DEFINED.with_borrow_mut(|defined| defined.insert(key(name), value));

    true
}

/// PHP's `constant` of a name that is no class constant, and what a bare name reads. It throws PHP's `Error` where
/// nothing has the name, and then gives null.
#[must_use]
pub fn read(name: &[u8]) -> Mixed {
    if let Some((class, constant)) = of_class(name) {
        return read_of_class(class, constant, reached);
    }

    find(name).unwrap_or_else(|| {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        thrown(b"Error", &format!("Undefined constant \"{}\"", String::from_utf8_lossy(name)));

        Mixed::Null
    })
}

/// The value of the constant of the name, or none where nothing has it, as PHP's `defined` asks.
#[must_use]
pub fn find(name: &[u8]) -> Option<Mixed> {
    if let Some((class, constant)) = of_class(name) {
        return find_of_class(class, constant, reached);
    }
    let key = key(name);
    // PHP reads these three in any case.
    for (word, value) in [("true", Mixed::Bool(true)), ("false", Mixed::Bool(false)), ("null", Mixed::Null)] {
        if key.eq_ignore_ascii_case(word.as_bytes()) {
            return Some(value);
        }
    }

    DEFINED
        .with_borrow(|defined| defined.get(&key).cloned())
        .or_else(|| constants::constant(&key).map(value))
        .or_else(|| standard_stream(&key))
        .or_else(|| (key == b"PHP_BINARY").then(|| Mixed::String(Text::new(crate::builtin::binary()))))
}

/// The value of a class's constant, or none where the class has none that `reached` takes.
fn find_of_class(class: &[u8], constant: &[u8], reached: impl Fn(&ClassConstant) -> bool) -> Option<Mixed> {
    let class = names::scoped(class);
    handlers::load_class(&class);
    let found = names::class_constant(&class, constant)?;

    reached(&found).then_some(found.value)
}

/// Whether code of the class `from`, or of none, reads the constant.
fn reached_from(constant: &ClassConstant, from: &[u8]) -> bool {
    names::reaches(constant.visibility, &constant.declared_by, from)
}

/// The class and the constant `Class::NAME` says.
fn of_class(name: &[u8]) -> Option<(&[u8], &[u8])> {
    let name = name.strip_prefix(b"\\").unwrap_or(name);
    let place = name.windows(2).rposition(|pair| pair == b"::")?;

    Some((&name[..place], &name[place + 2..]))
}

/// Whether the code that makes the running call reads the constant.
fn reached(constant: &ClassConstant) -> bool {
    names::caller(|from, _| names::reaches(constant.visibility, &constant.declared_by, from))
}

/// The value of a class's constant as the running call reads it.
fn read_of_class(class: &[u8], name: &[u8], reached: impl Fn(&ClassConstant) -> bool) -> Mixed {
    let class = &names::scoped(class);
    handlers::load_class(class);
    if crate::throw::throwing() {
        return Mixed::Null;
    }
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let why = match names::class_constant(class, name) {
        Some(found) if reached(&found) => return found.value,
        Some(found) => {
            let kept = if found.visibility == Visibility::Private { "private" } else { "protected" };

            format!("Cannot access {kept} constant {}::{}", said(class), said(name))
        }
        None if names::knows(class) => format!("Undefined constant {}::{}", said(class), said(name)),
        None => format!("Class \"{}\" not found", said(class)),
    };
    thrown(b"Error", &why);

    Mixed::Null
}

/// The name as the table holds it: with no leading `\`, and its namespace, which PHP reads in any case, in lower case.
fn key(name: &[u8]) -> Vec<u8> {
    let name = name.strip_prefix(b"\\").unwrap_or(name);
    let mut key = name.to_vec();
    if let Some(end) = key.iter().rposition(|&byte| byte == b'\\') {
        key[..end].make_ascii_lowercase();
    }

    key
}

fn value(constant: Constant) -> Mixed {
    match constant {
        Constant::Null => Mixed::Null,
        Constant::Bool(value) => Mixed::Bool(value),
        Constant::Int(value) => Mixed::Int(value),
        Constant::Float(value) => Mixed::Float(value),
        Constant::Text(value) => Mixed::String(Text::new(value.to_vec())),
    }
}

/// `STDIN`, `STDOUT` or `STDERR`, one resource each, opened when the program first reads it.
fn standard_stream(name: &[u8]) -> Option<Mixed> {
    let (path, mode): (&[u8], &[u8]) = match name {
        b"STDIN" => (b"php://stdin", b"r"),
        b"STDOUT" => (b"php://stdout", b"w"),
        b"STDERR" => (b"php://stderr", b"w"),
        _ => return None,
    };
    let opened = Mixed::Resource(Resource::new(stream::fopen(path, mode, &mut names::warn)?));
    DEFINED.with_borrow_mut(|defined| defined.insert(name.to_vec(), opened.clone()));

    Some(opened)
}

/// # Panics
///
/// Panics where the program has no such class of PHP compiled.
fn thrown(class: &[u8], message: &str) {
    assert!(names::raise(class, message), "{message}");
}
