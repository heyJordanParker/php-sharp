//! What `sharp/bin/spec` reads from a program it compiles to check: each value an example claims, as PHP writes it.

use std::mem::ManuallyDrop;

use crate::console;
use crate::mixed::Mixed;
use crate::number::float_text;
use crate::value::Held;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

/// Writes the value of an example's line to standard output, as a record.
///
/// A record is a NUL, the line, the value's PHP type, the length of what follows and a NUL, then a `string`'s bytes, or
/// what PHP's `var_export` writes for any other value.
///
/// # Safety
///
/// `value` points at a value of the `shape` as compiled code holds it, and `shape` at `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_record(line: i64, value: *const u8, shape: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let shape = unsafe { std::slice::from_raw_parts(shape, length) };
    let mut payload = Vec::new();
    // SAFETY: the caller's contract above.
    let text = unsafe { string(value, shape) };
    let kind = if let Some(text) = text {
        payload.extend_from_slice(&text);
        "string"
    } else {
        // SAFETY: the caller's contract above.
        unsafe { export(value, shape, 0, &mut payload) }
    };
    let mut record = format!("\0{line} {kind} {}\0", payload.len()).into_bytes();
    record.append(&mut payload);
    // No Rust runtime ends a compiled program, so what stays buffered at its end is lost.
    console::write(|output| output.write_all(&record).and_then(|()| output.flush()));
}

/// The `string` the value is, when it is one that is not null.
///
/// # Safety
///
/// As `sharp_record`.
unsafe fn string(value: *const u8, shape: &[u8]) -> Option<Text> {
    let shape = shape.strip_prefix(b"?").unwrap_or(shape);
    if shape == b"a" {
        // SAFETY: a value of any type is its two words.
        return match Mixed::of_slot(&unsafe { read::<Slot>(value) }) {
            Mixed::String(text) => Some(text),
            _ => None,
        };
    }
    if shape != b"s" {
        return None;
    }

    // SAFETY: a `string?` is one pointer, null for none.
    let text = unsafe { read::<Option<ManuallyDrop<Text>>>(value) };

    text.map(|text| Text::clone(&text))
}

/// The `T` at `at`.
///
/// # Safety
///
/// `at` points at a `T`.
pub(crate) unsafe fn read<T>(at: *const u8) -> T {
    // SAFETY: the caller's contract above.
    unsafe { at.cast::<T>().read_unaligned() }
}

/// Writes what `var_export` writes for the value of the shape, `indent` deep in arrays, and gives its PHP type.
///
/// A shape is `i`, `f`, `b` or `s`, `n` for a `null`, `o` for an object, `a` for a value of any type, `L` then the elements' shape, `S` then the elements' shape, `M`
/// then the keys' shape and the values', `T` then the number of a tuple's elements and each one's shape, or `?` then the shape of the `T`.
///
/// # Safety
///
/// As `sharp_record`.
unsafe fn export(value: *const u8, shape: &[u8], indent: usize, out: &mut Vec<u8>) -> &'static str {
    let null = |out: &mut Vec<u8>| {
        out.extend_from_slice(b"NULL");
        "NULL"
    };
    match shape {
        [b'n', ..] => null(out),
        // A `T?` that is not counted holds the value, then whether it is there.
        [b'?', held @ (b'i' | b'f' | b'b')] => {
            let there = if *held == b'b' { 1 } else { 8 };
            // SAFETY: the flag follows the value.
            let flag = unsafe { value.add(there) };
            // SAFETY: the flag is one byte.
            match unsafe { read::<u8>(flag) } {
                0 => null(out),
                // SAFETY: the value starts the `T?`.
                _ => unsafe { export(value, std::slice::from_ref(held), indent, out) },
            }
        }
        // SAFETY: a counted `T?` is the pointer a `T` is, null for none.
        [b'?', held @ ..] => match unsafe { read::<usize>(value) } {
            0 => null(out),
            // SAFETY: the caller's contract.
            _ => unsafe { export(value, held, indent, out) },
        },
        [b'a', ..] => {
            // SAFETY: a value of any type is its two words.
            let held = Mixed::of_slot(&unsafe { read::<Slot>(value) });

            export_mixed(&held, indent, out)
        }
        [b'o', ..] => {
            out.extend_from_slice(b"object");
            "object"
        }
        [b'i', ..] => {
            // SAFETY: an `int` is an `i64`.
            out.extend_from_slice(unsafe { read::<i64>(value) }.to_string().as_bytes());
            "integer"
        }
        [b'f', ..] => {
            // SAFETY: a `float` is an `f64`.
            let mut text = float_text(unsafe { read::<f64>(value) }, None);
            if text.iter().all(|byte| byte.is_ascii_digit() || *byte == b'-') {
                text.extend_from_slice(b".0");
            }
            out.append(&mut text);
            "double"
        }
        [b'b', ..] => {
            // SAFETY: a `bool` is one byte.
            let held = unsafe { read::<u8>(value) } != 0;
            out.extend_from_slice(if held { b"true" } else { b"false" });
            "boolean"
        }
        [b's', ..] => {
            // SAFETY: a `string` is a `Text`.
            let text = unsafe { read::<ManuallyDrop<Text>>(value) };
            out.push(b'\'');
            for &byte in text.iter() {
                match byte {
                    b'\'' | b'\\' => out.extend_from_slice(&[b'\\', byte]),
                    0 => out.extend_from_slice(b"' . \"\\0\" . '"),
                    byte => out.push(byte),
                }
            }
            out.push(b'\'');
            "string"
        }
        [b'L', element @ ..] => {
            out.extend_from_slice(b"array (\n");
            // SAFETY: a `List` holds each element as its shape says.
            let (start, count, size) = unsafe { elements(value, element) };
            for index in 0..count {
                out.resize(out.len() + indent + 2, b' ');
                out.extend_from_slice(format!("{index} => ").as_bytes());
                if matches!(element.first(), Some(b'L' | b'T')) {
                    out.push(b'\n');
                    out.resize(out.len() + indent + 2, b' ');
                }
                // SAFETY: the index is one the list has.
                let at = unsafe { start.add(index * size) };
                // SAFETY: the element has the shape.
                unsafe { export(at, element, indent + 2, out) };
                out.extend_from_slice(b",\n");
            }
            closed(indent, out)
        }
        [b'S', element @ ..] => {
            // SAFETY: a `Set` is a `Keyed`.
            let table = unsafe { read::<ManuallyDrop<Keyed>>(value) };
            out.extend_from_slice(b"array (\n");
            for (index, (key, _)) in table.iter().enumerate() {
                entry(&index.to_string().into_bytes(), indent, out);
                // SAFETY: a key is held as the element's shape says.
                unsafe { export_key(&key, element, indent + 2, out) };
                out.extend_from_slice(b",\n");
            }
            closed(indent, out)
        }
        [b'M', key_shape, held @ ..] => {
            // SAFETY: a `Map` is a `Keyed`.
            let table = unsafe { read::<ManuallyDrop<Keyed>>(value) };
            out.extend_from_slice(b"array (\n");
            for (key, slot) in table.iter() {
                let mut name = Vec::new();
                // SAFETY: a key is held as its shape says.
                unsafe { export_key(&key, std::slice::from_ref(key_shape), 0, &mut name) };
                // PHP's array holds a `string` that is a decimal `int` as that `int`.
                if let Key::Text(text) = &*key
                    && std::str::from_utf8(text)
                        .ok()
                        .and_then(|text| text.parse::<i64>().ok())
                        .is_some_and(|number| number.to_string().as_bytes() == &**text)
                {
                    name = text.to_vec();
                }
                entry(&name, indent, out);
                if matches!(held.first(), Some(b'L' | b'S' | b'M' | b'T')) {
                    out.push(b'\n');
                    out.resize(out.len() + indent + 2, b' ');
                }
                // SAFETY: a slot holds a value of the shape.
                unsafe { export(slot.as_ptr().cast(), held, indent + 2, out) };
                out.extend_from_slice(b",\n");
            }
            closed(indent, out)
        }
        [b'T', count, shapes @ ..] => {
            out.extend_from_slice(b"array (\n");
            // SAFETY: a tuple is the pointer to its object.
            let object = unsafe { read::<*const u8>(value) };
            // The elements follow the object's header of two words, each at its own alignment.
            let mut offset = 16usize;
            let mut shapes = shapes;
            for index in 0..*count {
                let (element, rest) = shapes.split_at(shape_length(shapes));
                shapes = rest;
                let (size, alignment) = match element {
                    [b'b', ..] => (1, 1),
                    [b'?', b'b', ..] => (2, 1),
                    [b'?', b'i' | b'f', ..] | [b'a', ..] => (16, 8),
                    [b'i' | b'f', ..] => (8, 8),
                    _ => (size_of::<Reference>(), align_of::<Reference>()),
                };
                offset = offset.next_multiple_of(alignment);
                entry(&index.to_string().into_bytes(), indent, out);
                if matches!(element.first(), Some(b'L' | b'S' | b'M' | b'T')) {
                    out.push(b'\n');
                    out.resize(out.len() + indent + 2, b' ');
                }
                // SAFETY: the object holds its elements in order.
                let at = unsafe { object.add(offset) };
                // SAFETY: the element has the shape.
                unsafe { export(at, element, indent + 2, out) };
                out.extend_from_slice(b",\n");
                offset += size;
            }
            closed(indent, out)
        }
        _ => null(out),
    }
}

/// Writes what `var_export` writes for a value of any type, and gives its PHP type.
fn export_mixed(held: &Mixed, indent: usize, out: &mut Vec<u8>) -> &'static str {
    match held {
        Mixed::Null => {
            out.extend_from_slice(b"NULL");
            "NULL"
        }
        // SAFETY: the value is the `int` the shape says, and so for each shape below.
        Mixed::Int(value) => unsafe { export((&raw const *value).cast(), b"i", indent, out) },
        // SAFETY: as above.
        Mixed::Float(value) => unsafe { export((&raw const *value).cast(), b"f", indent, out) },
        // SAFETY: as above.
        Mixed::Bool(value) => unsafe { export((&raw const *value).cast(), b"b", indent, out) },
        // SAFETY: as above.
        Mixed::String(value) => unsafe { export((&raw const *value).cast(), b"s", indent, out) },
        Mixed::Array(array) => {
            out.extend_from_slice(b"array (\n");
            for (key, value) in array {
                let mut name = Vec::new();
                match &key {
                    Key::Word(word) => name.extend_from_slice(word.to_string().as_bytes()),
                    Key::Text(text) => {
                        // SAFETY: a key's text is a `Text`.
                        unsafe { export((&raw const *text).cast(), b"s", 0, &mut name) };
                    }
                    Key::Object(_) => name.extend_from_slice(b"object"),
                }
                entry(&name, indent, out);
                if matches!(value, Mixed::Array(_)) {
                    out.push(b'\n');
                    out.resize(out.len() + indent + 2, b' ');
                }
                export_mixed(&value, indent + 2, out);
                out.extend_from_slice(b",\n");
            }
            closed(indent, out)
        }
        _ => {
            out.extend_from_slice(b"object");
            "object"
        }
    }
}

/// How many bytes the shape at the start of `shapes` takes.
fn shape_length(shapes: &[u8]) -> usize {
    match shapes {
        [b'?' | b'L' | b'S', held @ ..] => 1 + shape_length(held),
        [b'M', held @ ..] => {
            let key = shape_length(held);

            1 + key + shape_length(&held[key..])
        }
        [b'T', count, held @ ..] => (0..*count).fold(2, |length, _| length + shape_length(&held[length - 2..])),
        _ => 1,
    }
}

/// Starts an array's entry under the key as PHP writes it.
fn entry(key: &[u8], indent: usize, out: &mut Vec<u8>) {
    out.resize(out.len() + indent + 2, b' ');
    out.extend_from_slice(key);
    out.extend_from_slice(b" => ");
}

fn closed(indent: usize, out: &mut Vec<u8>) -> &'static str {
    out.resize(out.len() + indent, b' ');
    out.push(b')');
    "array"
}

/// Writes a key of a `Map`, or an element of a `Set`, of the shape.
///
/// # Safety
///
/// The key is held as the shape says.
unsafe fn export_key(key: &Key, shape: &[u8], indent: usize, out: &mut Vec<u8>) {
    let held = match key {
        Key::Word(word) => std::ptr::from_ref(word).cast::<u8>(),
        Key::Text(text) => std::ptr::from_ref(text).cast(),
        Key::Object(object) => std::ptr::from_ref(object).cast(),
    };
    // A key of either kind, `a`, is held as the one it is.
    let shape = match key {
        Key::Word(_) if shape == b"a" => b"i",
        Key::Text(_) if shape == b"a" => b"s",
        _ => shape,
    };
    // SAFETY: the caller's contract above.
    unsafe { export(held, shape, indent, out) };
}

/// Where the list at `value` holds its elements, how many it has, and the bytes each takes.
///
/// # Safety
///
/// `value` points at a `List` of elements of the shape.
pub(crate) unsafe fn elements(value: *const u8, element: &[u8]) -> (*const u8, usize, usize) {
    match element.first() {
        Some(b'a') => {
            // SAFETY: the caller's contract above.
            let list = unsafe { read::<ManuallyDrop<List<Held>>>(value) };
            (list.as_ptr().cast(), list.len(), 16)
        }
        Some(b'b') => {
            // SAFETY: the caller's contract above.
            let list = unsafe { read::<ManuallyDrop<List<bool>>>(value) };
            (list.as_ptr().cast(), list.len(), 1)
        }
        Some(b'i' | b'f') => {
            // SAFETY: the caller's contract above.
            let list = unsafe { read::<ManuallyDrop<List<i64>>>(value) };
            (list.as_ptr().cast(), list.len(), 8)
        }
        _ => {
            // SAFETY: the caller's contract above.
            let list = unsafe { read::<ManuallyDrop<List<Reference>>>(value) };
            (list.as_ptr().cast(), list.len(), size_of::<Reference>())
        }
    }
}
