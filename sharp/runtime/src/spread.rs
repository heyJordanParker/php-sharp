//! The arguments of a call that spreads an array, in the order of the parameters, as PHP unpacks them.

use crate::classes::std_class::unpack_or;
use crate::classes::std_class::walk;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::names::Words;
use crate::names::raise;
use crate::throw::throwing;
use crate::value::Key;
use crate::value::Slot;
use crate::value::Text;

/// One line of a signature: a parameter's name, and whether the call may give it nothing.
struct Parameter<'signature> {
    name: &'signature [u8],
    optional: bool,
    variadic: bool,
}

/// The arguments by the position of their parameter, a variadic one's in one array at its own, or none where PHP throws
/// for them, which this then has.
///
/// `signature` holds what is called, then a line for each parameter: its name, anything, and whether it has a default,
/// between tabs.
#[must_use]
pub fn ordered(signature: &[u8], arguments: &Array) -> Option<Array> {
    let mut lines = signature.split(|&byte| byte == b'\n');
    let called = String::from_utf8_lossy(lines.next().unwrap_or_default()).into_owned();
    let parameters: Vec<Parameter<'_>> = lines
        .map(|line| {
            let mut fields = line.split(|&byte| byte == b'\t');
            let written = fields.next().unwrap_or_default();
            let variadic = written.starts_with(b"...");
            let name = written.strip_prefix(b"...").or_else(|| written.strip_prefix(b"&")).unwrap_or(written);
            let name = name.strip_prefix(b"$").unwrap_or(name);

            Parameter { name, optional: fields.next_back() == Some(b"1"), variadic }
        })
        .collect();
    let fixed = parameters.iter().position(|parameter| parameter.variadic).unwrap_or(parameters.len());
    let at = |position: usize| Key::Word(i64::try_from(position).unwrap_or(i64::MAX));
    let mut ordered = Array::new();
    let mut rest = Array::new();
    let (mut positional, mut named) = (0, false);
    for (key, value) in arguments.iter() {
        let Key::Text(name) = key else {
            if named {
                return refused(b"error", "Cannot use positional argument after named argument during unpacking");
            }
            if positional < fixed {
                ordered.insert(at(positional), value);
            } else {
                rest.push(value);
            }
            positional += 1;
            continue;
        };
        named = true;
        match parameters.iter().take(fixed).position(|parameter| *parameter.name == *name) {
            Some(position) if ordered.get(&at(position)).is_some() => {
                let name = String::from_utf8_lossy(&name);
                return refused(b"error", &format!("Named parameter ${name} overwrites previous argument"));
            }
            Some(position) => ordered.insert(at(position), value),
            None if fixed < parameters.len() => rest.insert(Key::Text(name), value),
            None => {
                let name = String::from_utf8_lossy(&name);
                return refused(b"error", &format!("Unknown named parameter ${name}"));
            }
        }
    }
    let required = parameters.iter().rposition(|parameter| !parameter.optional).map_or(0, |last| last + 1);
    for (position, parameter) in parameters.iter().enumerate().take(required) {
        if ordered.get(&at(position)).is_some() {
            continue;
        }
        let why = if named {
            let number = position + 1;
            let name = String::from_utf8_lossy(parameter.name);
            format!("{called}(): Argument #{number} (${name}) not passed")
        } else {
            let many = if required == parameters.len() { "exactly" } else { "at least" };
            format!("Too few arguments to function {called}(), {positional} passed and {many} {required} expected")
        };
        return refused(b"argumentcounterror", &why);
    }
    if fixed < parameters.len() {
        ordered.insert(at(fixed), Mixed::Array(rest));
    }

    Some(ordered)
}

fn refused(class: &[u8], why: &str) -> Option<Array> {
    assert!(raise(class, why), "{why}");

    None
}

/// The arguments a compiled call reads its parameters from.
///
/// # Safety
///
/// `arguments` points at one value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_spread(signature: Text, arguments: *const Words) -> Words {
    let signature = std::mem::ManuallyDrop::new(signature);
    // SAFETY: the caller's contract above.
    let arguments = unsafe { &*arguments };
    let ordered = match &*arguments.lent() {
        Mixed::Array(arguments) => ordered(&signature, arguments),
        _ => None,
    };

    Words::new(Mixed::Array(ordered.unwrap_or_default()))
}

/// The argument at the parameter's position, or `null` where the call gives none.
///
/// # Safety
///
/// `arguments` points at what `sharp_spread` gave.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_spread_get(arguments: *const Words, at: i64) -> Words {
    // SAFETY: the caller's contract above.
    let arguments = unsafe { &*arguments };
    let found = match &*arguments.lent() {
        Mixed::Array(arguments) => arguments.get(&Key::Word(at)),
        _ => None,
    };

    Words::new(found.unwrap_or(Mixed::Null))
}

/// Whether the call gives the parameter at the position an argument.
///
/// # Safety
///
/// `arguments` points at what `sharp_spread` gave.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_spread_has(arguments: *const Words, at: i64) -> bool {
    // SAFETY: the caller's contract above.
    let arguments = unsafe { &*arguments };

    match &*arguments.lent() {
        Mixed::Array(arguments) => arguments.get(&Key::Word(at)).is_some(),
        _ => false,
    }
}

/// What `...$value` adds to an array literal or to the arguments of a call.
///
/// An array is added as it is, and an object as the entries a `foreach` over it gives, each under its key where that is a
/// `string`. It throws PHP's `TypeError` for any other value where it is `called`, and PHP's `Error` where it is not, or
/// for a key no array has.
///
/// # Safety
///
/// `value` points at a value of any type.
///
/// # Panics
///
/// Panics where it throws in a program that has no compiled `Error`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_spread_entries(value: *const Slot, called: bool) -> Words {
    // SAFETY: the caller's contract above.
    let value = borrowed(unsafe { &*value });
    if matches!(*value, Mixed::Array(_)) {
        return Words::new((*value).clone());
    }
    unpack_or(&value, if called { b"typeerror" } else { b"error" });
    if throwing() {
        return Words::default();
    }
    let mut entries = Array::new();
    let mut position = 0;
    while let Some((next, key, entry)) = walk(&value, position, true, b"", (b"", 0)) {
        position = next;
        match key {
            Some(Mixed::String(name)) => entries.insert(Key::Text(name), entry),
            None | Some(Mixed::Int(_)) => entries.push(entry),
            Some(_) => {
                let into = if called { "argument" } else { "array" };
                let message = format!("Keys must be of type int|string during {into} unpacking");
                assert!(raise(b"error", &message), "{message}");

                return Words::default();
            }
        }
    }

    Words::new(Mixed::Array(entries))
}
