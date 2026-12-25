//! ext/standard/var.c.

use crate::classes::std_class;
use crate::classes::std_class;
use crate::console;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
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
        Mixed::Map(table) => store_array(&Array::of_map(table), written),
        Mixed::Set(table) => store_array(&Array::of_set(table), written),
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
        Mixed::Array(array) => dump_array(array, indent, written),
        Mixed::Map(table) => dump_array(&Array::of_map(table), indent, written),
        Mixed::Set(table) => dump_array(&Array::of_set(table), indent, written),
        Mixed::Object(_) => panic!("an object's form needs its class"),
        Mixed::Resource(resource) => {
            written.extend_from_slice(b"resource(");
            number(written, resource.id());
            written.extend_from_slice(if resource.is_open() { b") of type (stream)" } else { b") of type (Unknown)" });
        }
    }
    written.push(b'\n');
}

fn number(written: &mut Vec<u8>, value: i64) {
    written.extend_from_slice(itoa::Buffer::new().format(value).as_bytes());
}

fn dump_array(array: &Array, indent: usize, written: &mut Vec<u8>) {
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

/// PHP's `print_r`: the text when `returned`, and otherwise `None` with the text written to the output.
///
/// # Panics
///
/// Panics for an object, whose form its class gives.
#[must_use]
pub fn print_r(value: &Mixed, returned: bool) -> Option<Vec<u8>> {
    let mut written = Vec::new();
    print(value, 0, &mut written);
    if returned {
        return Some(written);
    }
    console::write(|output| output.write_all(&written));

    None
}

/// `zend_print_zval_r_to_buf`: an array's entries stand between brackets, `indent` spaces in.
fn print(value: &Mixed, indent: usize, written: &mut Vec<u8>) {
    let properties = match value {
        Mixed::Object(object) => std_class::properties(object),
        _ => None,
    };
    let mut header: &[u8] = b"Array\n";
    let array = match value {
        Mixed::Array(array) => array,
        Mixed::Object(_) if let Some(properties) = &properties => {
            header = b"stdClass Object\n";
            properties
        }
        // The two commonest are written where they are, with no text made of them first.
        Mixed::String(text) => return written.extend_from_slice(text),
        Mixed::Int(int) => return written.extend_from_slice(itoa::Buffer::new().format(*int).as_bytes()),
        // No value but an array warns as it is cast.
        value => return written.extend_from_slice(&text_of(value, &mut |_| {})),
    };
    // Room for a short key and value an entry, asked before the first write, so a short array's text is allocated once.
    written.reserve(16 + array.len() * (indent + 24));
    written.extend_from_slice(header);
    spaces(written, indent);
    written.extend_from_slice(b"(\n");
    for (key, value) in array.entries() {
        spaces(written, indent + 4);
        written.push(b'[');
        match &*key {
            Key::Word(key) => written.extend_from_slice(itoa::Buffer::new().format(*key).as_bytes()),
            Key::Text(key) => written.extend_from_slice(key),
        }
        written.extend_from_slice(b"] => ");
        print(&value, indent + 8, written);
        written.push(b'\n');
    }
    spaces(written, indent);
    written.extend_from_slice(b")\n");
}

/// Adds `count` spaces, the few an entry starts with in one copy of 16 bytes.
#[inline]
fn spaces(written: &mut Vec<u8>, count: usize) {
    const SOME: [u8; 16] = [b' '; 16];
    if count <= SOME.len() {
        let end = written.len() + count;
        written.extend_from_slice(&SOME);
        written.truncate(end);
    } else {
        written.resize(written.len() + count, b' ');
    }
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
        Mixed::Map(table) => export_array(&Array::of_map(table), level, written),
        Mixed::Set(table) => export_array(&Array::of_set(table), level, written),
        Mixed::Object(object) => match std_class::properties(object) {
            Some(properties) => export_std_class(&properties, level, written),
            None => panic!("an object's form needs its class"),
        },
        Mixed::Resource(_) => written.extend_from_slice(b"NULL"),
    }
}

fn export_std_class(properties: &Array, level: usize, written: &mut Vec<u8>) {
    let indent = |written: &mut Vec<u8>, spaces: usize| written.resize(written.len() + spaces, b' ');
    if level > 1 {
        written.push(b'\n');
        indent(written, level - 1);
    }
    written.extend_from_slice(b"(object) array(\n");
    for (key, value) in properties.iter() {
        indent(written, level + 2);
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
