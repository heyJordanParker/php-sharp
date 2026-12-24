//! ext/standard/var.c.

use crate::console;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::number::float_text;
use crate::value::Key;

/// PHP's `serialize`.
///
/// # Panics
///
/// Panics for an object, whose stored form its class gives.
#[must_use]
pub fn serialize(value: &Mixed) -> Vec<u8> {
    let mut written = Vec::with_capacity(match value {
        Mixed::Array(array) => array.len() * 24 + 16,
        Mixed::String(text) => text.len() + 24,
        _ => 32,
    });
    store(value, &mut written);

    written
}

fn store(value: &Mixed, written: &mut Vec<u8>) {
    match value {
        Mixed::Null => written.extend_from_slice(b"N;"),
        Mixed::Bool(value) => written.extend_from_slice(if *value { b"b:1;" } else { b"b:0;" }),
        Mixed::Int(value) => store_int(*value, written),
        Mixed::Float(value) => {
            written.extend_from_slice(b"d:");
            written.extend_from_slice(&float_text(*value, None));
            written.push(b';');
        }
        Mixed::String(text) => store_text(text, written),
        Mixed::Array(array) => store_array(array, written),
        Mixed::Object(_) => panic!("an object's stored form needs its class"),
        Mixed::Resource(_) => written.extend_from_slice(b"i:0;"),
    }
}

fn store_int(value: i64, written: &mut Vec<u8>) {
    written.extend_from_slice(b"i:");
    written.extend_from_slice(itoa::Buffer::new().format(value).as_bytes());
    written.push(b';');
}

fn store_text(text: &[u8], written: &mut Vec<u8>) {
    written.extend_from_slice(b"s:");
    written.extend_from_slice(itoa::Buffer::new().format(text.len()).as_bytes());
    written.extend_from_slice(b":\"");
    written.extend_from_slice(text);
    written.extend_from_slice(b"\";");
}

fn store_array(array: &Array, written: &mut Vec<u8>) {
    written.extend_from_slice(b"a:");
    written.extend_from_slice(itoa::Buffer::new().format(array.len()).as_bytes());
    written.extend_from_slice(b":{");
    if let Some(values) = array.listed() {
        for (value, key) in values.iter().zip(0..) {
            store_int(key, written);
            store(value, written);
        }
    } else {
        for (key, value) in array.iter() {
            match key {
                Key::Word(key) => store_int(key, written),
                Key::Text(key) => store_text(&key, written),
            }
            store(&value, written);
        }
    }
    written.push(b'}');
}

/// PHP's `var_dump` of one value, written to the output.
///
/// # Panics
///
/// Panics for an object, whose form its class gives.
pub fn var_dump(value: &Mixed) {
    let mut written = Vec::new();
    dump(value, 0, &mut written);
    console::write(|output| output.write_all(&written));
}

fn dump(value: &Mixed, indent: usize, written: &mut Vec<u8>) {
    let spaces = |written: &mut Vec<u8>, count: usize| written.resize(written.len() + count, b' ');
    let number = |written: &mut Vec<u8>, value: i64| {
        written.extend_from_slice(itoa::Buffer::new().format(value).as_bytes());
    };
    spaces(written, indent);
    match value {
        Mixed::Null => written.extend_from_slice(b"NULL"),
        Mixed::Bool(value) => written.extend_from_slice(if *value { b"bool(true)" } else { b"bool(false)" }),
        Mixed::Int(value) => {
            written.extend_from_slice(b"int(");
            number(written, *value);
            written.push(b')');
        }
        Mixed::Float(value) => {
            written.extend_from_slice(b"float(");
            written.extend_from_slice(&float_text(*value, None));
            written.push(b')');
        }
        Mixed::String(text) => {
            written.extend_from_slice(b"string(");
            number(written, text.len() as i64);
            written.extend_from_slice(b") \"");
            written.extend_from_slice(text);
            written.push(b'"');
        }
        Mixed::Array(array) => {
            written.extend_from_slice(b"array(");
            number(written, array.len() as i64);
            written.extend_from_slice(b") {\n");
            for (key, value) in array.entries() {
                spaces(written, indent + 2);
                written.push(b'[');
                match &*key {
                    Key::Word(key) => number(written, *key),
                    Key::Text(key) => {
                        written.push(b'"');
                        written.extend_from_slice(key);
                        written.push(b'"');
                    }
                }
                written.extend_from_slice(b"]=>\n");
                dump(&value, indent + 2, written);
            }
            spaces(written, indent);
            written.push(b'}');
        }
        Mixed::Object(_) => panic!("an object's form needs its class"),
        Mixed::Resource(resource) => {
            written.extend_from_slice(b"resource(");
            number(written, resource.id());
            written.extend_from_slice(if resource.is_open() { b") of type (stream)" } else { b") of type (Unknown)" });
        }
    }
    written.push(b'\n');
}

/// PHP's `var_export`: the text when `returned`, and otherwise `None` with the text written to the output.
///
/// # Panics
///
/// Panics for an object, whose form its class gives.
#[must_use]
pub fn var_export(value: &Mixed, returned: bool) -> Option<Vec<u8>> {
    let mut written = Vec::new();
    export(value, 1, &mut written);
    if returned {
        return Some(written);
    }
    console::write(|output| output.write_all(&written));

    None
}

fn export(value: &Mixed, level: usize, written: &mut Vec<u8>) {
    match value {
        Mixed::Null => written.extend_from_slice(b"NULL"),
        Mixed::Bool(value) => written.extend_from_slice(if *value { b"true" } else { b"false" }),
        Mixed::Int(i64::MIN) => written.extend_from_slice(b"-9223372036854775807-1"),
        Mixed::Int(value) => written.extend_from_slice(itoa::Buffer::new().format(*value).as_bytes()),
        Mixed::Float(value) => {
            let text = float_text(*value, None);
            written.extend_from_slice(&text);
            if value.is_finite() && !text.contains(&b'.') {
                written.extend_from_slice(b".0");
            }
        }
        Mixed::String(text) => export_text(text, written),
        Mixed::Array(array) => export_array(array, level, written),
        Mixed::Object(_) => panic!("an object's form needs its class"),
        Mixed::Resource(_) => written.extend_from_slice(b"NULL"),
    }
}

fn export_text(text: &[u8], written: &mut Vec<u8>) {
    written.push(b'\'');
    for &byte in text {
        match byte {
            b'\'' | b'\\' => written.extend_from_slice(&[b'\\', byte]),
            0 => written.extend_from_slice(b"' . \"\\0\" . '"),
            byte => written.push(byte),
        }
    }
    written.push(b'\'');
}

fn export_array(array: &Array, level: usize, written: &mut Vec<u8>) {
    let indent = |written: &mut Vec<u8>, spaces: usize| written.resize(written.len() + spaces, b' ');
    if level > 1 {
        written.push(b'\n');
        indent(written, level - 1);
    }
    written.extend_from_slice(b"array (\n");
    for (key, value) in array.iter() {
        indent(written, level + 1);
        match key {
            Key::Word(key) => written.extend_from_slice(itoa::Buffer::new().format(key).as_bytes()),
            Key::Text(key) => export_text(&key, written),
        }
        written.extend_from_slice(b" => ");
        export(&value, level + 2, written);
        written.extend_from_slice(b",\n");
    }
    if level > 1 {
        indent(written, level - 1);
    }
    written.push(b')');
}

/// PHP's `is_bool`.
#[must_use]
pub fn is_bool(value: &Mixed) -> bool {
    matches!(value, Mixed::Bool(_))
}

/// PHP's `is_int`.
#[must_use]
pub fn is_int(value: &Mixed) -> bool {
    matches!(value, Mixed::Int(_))
}

/// PHP's `is_float`.
#[must_use]
pub fn is_float(value: &Mixed) -> bool {
    matches!(value, Mixed::Float(_))
}

/// PHP's `is_string`.
#[must_use]
pub fn is_string(value: &Mixed) -> bool {
    matches!(value, Mixed::String(_))
}

/// PHP's `is_array`.
#[must_use]
pub fn is_array(value: &Mixed) -> bool {
    matches!(value, Mixed::Array(_))
}

/// PHP's `is_object`.
#[must_use]
pub fn is_object(value: &Mixed) -> bool {
    matches!(value, Mixed::Object(_))
}

/// PHP's `is_scalar`, which null is not.
#[must_use]
pub fn is_scalar(value: &Mixed) -> bool {
    matches!(value, Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_))
}
