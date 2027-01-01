//! ext/reflection's `ReflectionNamedType`, `ReflectionUnionType` and `ReflectionIntersectionType`, each an object that
//! holds the type as PHP writes it.

use std::ffi::c_void;

use super::reflection::answers;
use super::reflection::flag;
use super::reflection::taken;
use super::reflection::text;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;

static TABLE: Table = Table::built_in::<Vec<u8>>();
static UNION_TABLE: Table = Table::built_in::<Vec<u8>>();
static INTERSECTION_TABLE: Table = Table::built_in::<Vec<u8>>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"ReflectionNamedType", table: &TABLE, make: construct, methods: METHODS, statics: &[] };

pub(crate) static UNION_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionUnionType",
    table: &UNION_TABLE,
    make: construct,
    methods: SEVERAL_METHODS,
    statics: &[],
};

pub(crate) static INTERSECTION_CLASS: BuiltIn = BuiltIn {
    name: b"ReflectionIntersectionType",
    table: &INTERSECTION_TABLE,
    make: construct,
    methods: SEVERAL_METHODS,
    statics: &[],
};

/// The types a `|` or a `&` outside parentheses joins.
fn parts(written: &[u8], mark: u8) -> Vec<&[u8]> {
    let mut depth = 0;
    let split = written.split(|byte| {
        match byte {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }

        *byte == mark && depth == 0
    });

    split.collect()
}

/// The object for the type as PHP writes it, or `null` for no type.
pub(super) fn mirror(written: &[u8]) -> Mixed {
    if written.is_empty() {
        return Mixed::Null;
    }
    let written = match written.strip_prefix(b"(").and_then(|written| written.strip_suffix(b")")) {
        Some(inner) if parts(written, b'|').len() == 1 => inner,
        _ => written,
    };
    let table = match (parts(written, b'|').len(), written.contains(&b'&')) {
        (1, false) => &TABLE,
        (1, true) => &INTERSECTION_TABLE,
        _ => &UNION_TABLE,
    };

    Mixed::Object(Reference::built_in(table, written.to_vec()))
}

/// Whether the type is one of PHP's own, which no class is.
fn is_built_in(name: &[u8]) -> bool {
    let words: [&[u8]; 16] = [
        b"array",
        b"callable",
        b"iterable",
        b"object",
        b"string",
        b"int",
        b"float",
        b"bool",
        b"false",
        b"true",
        b"void",
        b"never",
        b"null",
        b"mixed",
        b"resource",
        b"static",
    ];

    words.iter().any(|word| name.eq_ignore_ascii_case(word))
}

fn allows_null(written: &[u8]) -> bool {
    written.starts_with(b"?") || parts(written, b'|').iter().any(|name| [&b"null"[..], b"mixed"].contains(name))
}

fn method(words: &[Words], answer: impl FnOnce(&[u8], Vec<Mixed>) -> Words) -> Words {
    let mut values = taken(words).into_iter();
    let object = values.next();
    let Some(Mixed::Object(object)) = &object else {
        panic!("a method of a reflected type runs on its object");
    };
    let tables = [&TABLE, &UNION_TABLE, &INTERSECTION_TABLE];
    let Some(held) = tables.iter().find_map(|table| object.held_by::<Vec<u8>>(table)) else {
        panic!("a method of a reflected type runs on its object");
    };

    answer(held, values.collect())
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { super::reflection::passed(arguments, count) }));
    let message = "Cannot directly instantiate a reflected type";
    assert!(names::raise(b"error", message), "{message}");

    Words::default()
}

answers! { METHODS:
    b"getName" get_name |written, _| text(written.strip_prefix(b"?").unwrap_or(written));
    b"isBuiltin" is_builtin |written, _| {
        let name = written.strip_prefix(b"?").unwrap_or(written);

        flag(is_built_in(name) && !name.eq_ignore_ascii_case(b"static"))
    };
    b"allowsNull" allows |written, _| flag(allows_null(written));
    b"__toString" to_string |written, _| text(written);
}

answers! { SEVERAL_METHODS:
    b"getTypes" get_types |written, _| {
        let mark = if parts(written, b'|').len() > 1 { b'|' } else { b'&' };

        Words::new(Mixed::Array(Array::list(parts(written, mark).into_iter().map(mirror))))
    };
    b"allowsNull" several_allow |written, _| flag(allows_null(written));
    b"__toString" several_to_string |written, _| text(written);
}
