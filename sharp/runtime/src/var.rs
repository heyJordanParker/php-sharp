//! ext/standard/var.c.

use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::c_void;
use std::num::IntErrorKind;
use std::rc::Rc;

use crate::Warn;
use crate::classes::date_time;
use crate::console;
use crate::handlers;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::names;
use crate::names::Form;
use crate::names::Shape;
use crate::names::Visibility;
use crate::number::float_text;
use crate::shared::Shared;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Text;
use crate::value::no_object_key;

/// PHP's `serialize`. An object with no stored form throws.
#[must_use]
pub fn serialize(value: &Mixed) -> Vec<u8> {
    let mut written = Vec::with_capacity(match value {
        Mixed::Array(array) => array.len() * 24 + 16,
        Mixed::String(text) => text.len() + 24,
        _ => 32,
    });
    // PHP records an object it is given, and records none of an array's that only the array holds.
    store(value, !matches!(value, Mixed::Object(_)), &mut Stored::default(), &mut written);

    written
}

/// The values written so far, which PHP numbers from 1.
#[derive(Default)]
struct Stored {
    values: usize,
    /// The number each object and each referenced value got, by its address, as `php_add_var_hash` keeps them.
    objects: HashMap<*const c_void, usize, foldhash::fast::RandomState>,
    /// Each object written, held so that no later one takes its address.
    held: Vec<Reference>,
    /// Each array written that holds a reference, so that no later value takes a shared value's address.
    referencing: Vec<Array>,
    /// What objects are written by, for each class the table of names knows.
    classes: HashMap<u32, Rc<Class>, foldhash::fast::RandomState>,
}

/// What objects of a class are written by.
struct Class {
    form: Form,
    /// Each property's name as the stored text writes it.
    keys: Vec<Vec<u8>>,
    /// What an object with every property starts with, so most are written with one copy.
    header: Vec<u8>,
}

impl Class {
    fn new(form: Form) -> Self {
        let keys = form.properties.iter().map(|(name, visibility, declared_by)| {
            let mut key = Vec::new();
            store_text(&mangled(name, *visibility, declared_by), &mut key);

            key
        });
        let keys: Vec<Vec<u8>> = keys.collect();
        let mut header = Vec::new();
        store_header(&form.class, keys.len(), &mut header);

        Self { form, keys, header }
    }
}

/// Whether one holder has the array or object, besides the `reads` that reading it added.
fn sole(value: &Mixed, reads: i64) -> bool {
    match value {
        Mixed::Object(object) => object.holders() == 1 + reads,
        Mixed::Array(array) => array.holders() == 1 + reads,
        Mixed::Map(_) | Mixed::Set(_) => false,
        _ => true,
    }
}

/// Writes the value. `once` says that nothing else reaches it, so no later value can be the same one.
fn store(value: &Mixed, once: bool, stored: &mut Stored, written: &mut Vec<u8>) {
    stored.values += 1;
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
        Mixed::Array(array) => store_array(array, once, stored, written),
        Mixed::Map(table) => store_array(&Array::of_map(table), false, stored, written),
        Mixed::Set(table) => store_array(&Array::of_set(table), false, stored, written),
        Mixed::Object(object) => store_object(value, object, once, stored, written),
        Mixed::Resource(_) => written.extend_from_slice(b"i:0;"),
    }
}

/// An object the first time it is written, and after that the number it got. Its class's `__serialize` or `__sleep`
/// says what of it is written. An object that is reached `once` is not recorded, as PHP's `php_add_var_hash` has it.
fn store_object(value: &Mixed, object: &Reference, once: bool, stored: &mut Stored, written: &mut Vec<u8>) {
    if let Some(number) = stored.objects.get(&object.object()) {
        written.extend_from_slice(b"r:");
        written.extend_from_slice(itoa::Buffer::new().format(*number).as_bytes());
        written.push(b';');
        return;
    }
    // The values of an object whose class the interpreter doesn't run, read all at once. The interpreter's are read
    // where they are.
    let mut read = None;
    // One that holds nothing in a property is read as compiled ones are, which leaves that property out.
    let whole = object
        .declared()
        .and_then(|declared| stored.class(declared))
        .filter(|class| (0..class.keys.len()).all(|at| object.field_is_written(at) != Some(false)));
    let class = match whole {
        Some(class) => Some(class),
        None => names::shape(object).map(|shape| {
            let properties = shape.properties.into_iter();
            let (properties, values): (Vec<_>, Vec<_>) = properties
                .map(|property| ((property.name, property.visibility, property.declared_by), property.value))
                .unzip();
            read = Some(values);
            let has = |method: &[u8]| names::has_method(&shape.class, method);
            let (serializes, sleeps) = (has(b"__serialize"), has(b"__sleep"));

            Rc::new(Class::new(Form { class: shape.class, properties, serializes, sleeps }))
        }),
    };
    let Some(class) = class.filter(|class| !has_form_of_its_own(&class.form.class)) else {
        let mut class = names::class_of(value, b"Closure");
        if class.starts_with(b"Closure@") {
            class.truncate(b"Closure".len());
        }
        let why = format!("Serialization of '{}' is not allowed", String::from_utf8_lossy(&class));
        let _ = names::raise(b"Exception", &why);
        return;
    };
    if !once || read.is_some() || class.form.serializes || class.form.sleeps {
        stored.objects.insert(object.object(), stored.values);
        stored.held.push(object.clone());
    }
    let name = &class.form.class;
    let field = |at: usize| match &read {
        Some(values) => values.get(at).cloned(),
        None => object.field(at),
    };
    let call = |method: &[u8]| names::invoke_method(method, vec![value.clone()], name);
    if names::is_enum(name)
        && let Some(at) = class.form.properties.iter().position(|(property, ..)| property == b"name")
    {
        let case = field(at).map(|case| text_of(&case, &mut names::warn)).unwrap_or_default();
        let held = [name.as_slice(), b":", &case].concat();
        written.extend_from_slice(b"E:");
        written.extend_from_slice(itoa::Buffer::new().format(held.len()).as_bytes());
        written.extend_from_slice(b":\"");
        written.extend_from_slice(&held);
        written.extend_from_slice(b"\";");
        return;
    }
    if class.form.serializes {
        let Mixed::Array(held) = call(b"__serialize") else {
            let why = format!("{}::__serialize() must return an array", String::from_utf8_lossy(name));
            let _ = names::raise(b"TypeError", &why);
            return;
        };
        store_header(name, held.len(), written);
        store_entries(&held, true, stored, written);
    } else if let Some(held) = class.form.properties.iter().position(|(name, ..)| name == b"sharpHeld") {
        let Some(mut data) = extended(value, &class.form.properties[held].2) else {
            return;
        };
        let others = class.form.properties.iter().enumerate().filter(|(at, _)| *at != held);
        let members = others.map(|(at, (name, visibility, declared_by))| {
            let key = key_of(&Text::new(mangled(name, *visibility, declared_by)));

            (key, field(at).unwrap_or(Mixed::Null))
        });
        // A date, a zone and an interval write an object's own properties beside theirs.
        let dated = data.iter().any(|(key, _)| matches!(&key, Key::Text(name) if name.to_vec() == b"timezone_type" || name.to_vec() == b"from_string"));
        if dated {
            for (key, value) in members {
                data.insert(key, value);
            }
            store_header(name, data.len(), written);
            store_entries(&data, true, stored, written);
            written.push(b'}');
            return;
        }
        let mut array = Array::new();
        for (key, value) in members {
            array.insert(key, value);
        }
        // A storage writes its properties second, and a list or an array third.
        let place = if data.len() == 2 { 1 } else { 2 };
        data.insert(Key::Word(place), Mixed::Array(array));
        store_header(name, data.len(), written);
        store_entries(&data, true, stored, written);
    } else if class.form.sleeps {
        let Mixed::Array(wanted) = call(b"__sleep") else {
            let _ = names::raise(b"Error", "serialize() of what __sleep() gave is not answered yet");
            return;
        };
        let found: Vec<usize> = wanted
            .iter()
            .filter_map(|(_, wanted)| {
                let wanted = text_of(&wanted, &mut names::warn);
                let at = class.form.properties.iter().position(|(name, ..)| *name == wanted);
                if at.is_none() {
                    let wanted = String::from_utf8_lossy(&wanted);
                    names::warn(&format!(
                        "serialize(): \"{wanted}\" returned as member variable from __sleep() but does not exist"
                    ));
                }

                at
            })
            .collect();
        store_header(name, found.len(), written);
        for at in found {
            written.extend_from_slice(&class.keys[at]);
            let value = field(at).unwrap_or(Mixed::Null);
            store(&value, false, stored, written);
        }
    } else {
        written.extend_from_slice(&class.header);
        for (at, key) in class.keys.iter().enumerate() {
            written.extend_from_slice(key);
            let value = field(at).unwrap_or(Mixed::Null);
            store(&value, read.is_none() && sole(&value, 1), stored, written);
        }
    }
    written.push(b'}');
}

/// What the built-in object writes that an object of a class extending a built-in class keeps, read in the scope of
/// the class written in the built-in's place.
fn extended(value: &Mixed, scope: &[u8]) -> Option<Array> {
    let held = names::invoke_method(b"sharpHeld", vec![value.clone()], scope);
    let Mixed::Object(_) = &held else {
        return None;
    };
    let held_class = names::class_of(&held, b"");
    match names::invoke_method(b"__serialize", vec![held], &held_class) {
        Mixed::Array(data) => Some(data),
        _ => None,
    }
}

impl Stored {
    /// What objects of the class the table of names knows by `declared` are written by.
    fn class(&mut self, declared: u32) -> Option<Rc<Class>> {
        if let Some(class) = self.classes.get(&declared) {
            return Some(Rc::clone(class));
        }
        let class = Rc::new(Class::new(names::form(declared)?));
        self.classes.insert(declared, Rc::clone(&class));

        Some(class)
    }
}

/// The name PHP stores a property by, which says who reaches it.
fn mangled(name: &[u8], visibility: Visibility, declared_by: &[u8]) -> Vec<u8> {
    let holder = match visibility {
        Visibility::Public => return name.to_vec(),
        Visibility::Protected => b"*",
        Visibility::Private => declared_by,
    };

    [b"\0", holder, b"\0", name].concat()
}

fn store_header(class: &[u8], count: usize, written: &mut Vec<u8>) {
    written.extend_from_slice(b"O:");
    written.extend_from_slice(itoa::Buffer::new().format(class.len()).as_bytes());
    written.extend_from_slice(b":\"");
    written.extend_from_slice(class);
    written.extend_from_slice(b"\":");
    written.extend_from_slice(itoa::Buffer::new().format(count).as_bytes());
    written.extend_from_slice(b":{");
}

/// Writes `i:`, the int and `;` as one copy, since a list's every entry writes its key so. An int under 1,000 makes
/// a copy of a fixed size, written with no call.
fn store_int(value: i64, written: &mut Vec<u8>) {
    let digit = |of: u16| b'0' + (of % 10) as u8;
    match u16::try_from(value) {
        Ok(value @ ..10) => return written.extend_from_slice(&[b'i', b':', digit(value), b';']),
        Ok(value @ 10..100) => {
            return written.extend_from_slice(&[b'i', b':', digit(value / 10), digit(value), b';']);
        }
        Ok(value @ 100..1000) => {
            let text = [b'i', b':', digit(value / 100), digit(value / 10), digit(value), b';'];

            return written.extend_from_slice(&text);
        }
        _ => {}
    }
    let mut digits = itoa::Buffer::new();
    let digits = digits.format(value).as_bytes();
    let mut text = [0; 24];
    let end = digits.len() + 2;
    text[..2].copy_from_slice(b"i:");
    text[2..end].copy_from_slice(digits);
    text[end] = b';';
    written.extend_from_slice(&text[..=end]);
}

fn store_text(text: &[u8], written: &mut Vec<u8>) {
    // A length under 100 makes a head of a fixed size, written with no call to copy it.
    match u8::try_from(text.len()) {
        Ok(length @ ..10) => written.extend_from_slice(&[b's', b':', b'0' + length, b':', b'"']),
        Ok(length @ 10..100) => {
            written.extend_from_slice(&[b's', b':', b'0' + length / 10, b'0' + length % 10, b':', b'"']);
        }
        _ => {
            written.extend_from_slice(b"s:");
            written.extend_from_slice(itoa::Buffer::new().format(text.len()).as_bytes());
            written.extend_from_slice(b":\"");
        }
    }
    written.extend_from_slice(text);
    written.extend_from_slice(b"\";");
}

fn store_array(array: &Array, once: bool, stored: &mut Stored, written: &mut Vec<u8>) {
    written.extend_from_slice(b"a:");
    written.extend_from_slice(itoa::Buffer::new().format(array.len()).as_bytes());
    written.extend_from_slice(b":{");
    store_entries(array, once, stored, written);
    written.push(b'}');
}

/// Each key and value of an array that is reached `once` or more often.
fn store_entries(array: &Array, once: bool, stored: &mut Stored, written: &mut Vec<u8>) {
    if let Some(values) = array.listed() {
        for (value, key) in values.iter().zip(0..) {
            store_int(key, written);
            if let Mixed::String(text) = value {
                stored.values += 1;
                store_text(text, written);
            } else {
                store(value, once && sole(value, 0), stored, written);
            }
        }
    } else {
        let mut kept = false;
        for (key, value, reference) in array.table_entries() {
            match key {
                Key::Word(key) => store_int(key, written),
                Key::Text(key) => store_text(&key, written),
                Key::Object(_) => no_object_key(),
            }
            let Some(shared) = reference else {
                store(&value, once && sole(&value, 1), stored, written);
                continue;
            };
            // A reference to an object is the object, and one written again is `R:` and counts as no value.
            let address = match &value {
                Mixed::Object(object) => object.object(),
                _ => shared,
            };
            if let Some(number) = stored.objects.get(&address) {
                written.extend_from_slice(b"R:");
                written.extend_from_slice(itoa::Buffer::new().format(*number).as_bytes());
                written.push(b';');
                continue;
            }
            if !kept {
                kept = true;
                stored.referencing.push(array.clone());
            }
            if !matches!(value, Mixed::Object(_)) {
                stored.objects.insert(address, stored.values + 1);
            }
            store(&value, false, stored, written);
        }
    }
}

/// The object's class and properties, none for one PHP writes in a form of its own, which this has no more of.
pub(crate) fn shape(object: &Reference) -> Option<Shape> {
    let mut shape = slots(object)?;
    shape.properties.retain(|property| property.unwritten.is_none());

    Some(shape)
}

/// As `shape`, with each property that holds nothing yet, which `var_dump` names.
fn slots(object: &Reference) -> Option<Shape> {
    let mut shape = names::slots(object).filter(|shape| !has_form_of_its_own(&shape.class))?;
    // An object of a class that extends a date class keeps the date, whose properties are written as the object's own.
    let kept = shape.properties.iter().position(|property| property.name == b"sharpHeld");
    if let Some(at) = kept
        && let Mixed::Object(held) = &shape.properties[at].value
        && let Some(held) = names::shape(held)
        && date_time::properties_of(&held.class)
    {
        shape.properties.remove(at);
        for property in held.properties {
            if !shape.properties.iter().any(|own| own.name == property.name) {
                shape.properties.push(property);
            }
        }
    }

    Some(shape)
}

/// Whether PHP writes objects of the class in a form of its own. A text's closure has a class of its own, named
/// `Closure@` and its number.
fn has_form_of_its_own(class: &[u8]) -> bool {
    class.starts_with(b"Closure") || class == b"Generator"
}

/// PHP's `var_dump` of one value, written to the output.
pub fn var_dump(value: &Mixed) {
    let mut written = Vec::new();
    dump(value, 0, &mut Vec::new(), &mut written);
    console::write(|output| output.write_all(&written));
}

/// `open` holds the objects being written, which PHP writes no second time inside themselves.
fn dump(value: &Mixed, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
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
        Mixed::Array(array) => dump_array(array, indent, open, written),
        Mixed::Map(table) => dump_array(&Array::of_map(table), indent, open, written),
        Mixed::Set(table) => dump_array(&Array::of_set(table), indent, open, written),
        Mixed::Object(object) => dump_object(value, object, indent, open, written),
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

fn dump_object(value: &Mixed, object: &Reference, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    if open.iter().any(|held| held.same(object)) {
        written.extend_from_slice(b"*RECURSION*");
        return;
    }
    let (Some(shape), Some(handle)) = (slots(object), object.handle()) else {
        let _ = names::raise(b"Error", "var_dump() of this object is not answered yet");
        return;
    };
    if let Some(case) = case_name(value, &shape) {
        written.extend_from_slice(b"enum(");
        written.extend_from_slice(&shape.class);
        written.extend_from_slice(b"::");
        written.extend_from_slice(&text_of(&case, &mut |_| {}));
        written.push(b')');
        return;
    }
    let debugged = debug_info(value, &shape);
    written.extend_from_slice(b"object(");
    written.extend_from_slice(&shape.class);
    written.extend_from_slice(b")#");
    number(written, handle.into());
    written.extend_from_slice(b" (");
    let held = shape.properties.iter().filter(|property| property.unwritten.is_none()).count();
    number(written, debugged.as_ref().map_or(held, Array::len) as i64);
    written.extend_from_slice(b") {\n");
    open.push(object.clone());
    if let Some(debugged) = debugged {
        dump_entries(&debugged, indent, open, written);
    } else {
        for property in &shape.properties {
            spaces(written, indent + 2);
            written.extend_from_slice(b"[\"");
            written.extend_from_slice(&property.name);
            written.push(b'"');
            match property.visibility {
                Visibility::Public => {}
                Visibility::Protected => written.extend_from_slice(b":protected"),
                Visibility::Private => {
                    written.extend_from_slice(b":\"");
                    written.extend_from_slice(&property.declared_by);
                    written.extend_from_slice(b"\":private");
                }
            }
            written.extend_from_slice(b"]=>\n");
            if let Some(kind) = &property.unwritten {
                spaces(written, indent + 2);
                written.extend_from_slice(b"uninitialized(");
                written.extend_from_slice(kind);
                written.extend_from_slice(b")\n");
                continue;
            }
            dump(&property.value, indent + 2, open, written);
        }
    }
    open.pop();
    spaces(written, indent);
    written.push(b'}');
}

/// The name of the case the object is, where it is an enum's.
fn case_name(value: &Mixed, shape: &Shape) -> Option<Mixed> {
    let name = shape.properties.iter().find(|property| property.name == b"name")?;

    names::is_a(value, b"UnitEnum").then(|| name.value.clone())
}

/// What the class's `__debugInfo` gives to be written in place of its properties.
fn debug_info(value: &Mixed, shape: &Shape) -> Option<Array> {
    if !names::has_method(&shape.class, b"__debugInfo") {
        return None;
    }
    match names::invoke_method(b"__debugInfo", vec![value.clone()], &shape.class) {
        Mixed::Array(held) => Some(held),
        _ => Some(Array::new()),
    }
}

fn dump_array(array: &Array, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    written.extend_from_slice(b"array(");
    number(written, array.len() as i64);
    written.extend_from_slice(b") {\n");
    dump_entries(array, indent, open, written);
    spaces(written, indent);
    written.push(b'}');
}

fn dump_entries(array: &Array, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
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
            Key::Object(_) => no_object_key(),
        }
        written.extend_from_slice(b"]=>\n");
        let line = written.len();
        dump(&value, indent + 2, open, written);
        if array.referenced(&key) {
            written.insert(line + indent + 2, b'&');
        }
    }
}

/// PHP's `print_r`: the text when `returned`, and otherwise `None` with the text written to the output.
#[must_use]
pub fn print_r(value: &Mixed, returned: bool) -> Option<Vec<u8>> {
    let mut written = Vec::new();
    print(value, 0, &mut Vec::new(), &mut written);
    if returned {
        return Some(written);
    }
    console::write(|output| output.write_all(&written));

    None
}

/// `zend_print_zval_r_to_buf`: an array's entries stand between brackets, `indent` spaces in.
fn print(value: &Mixed, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    let array = match value {
        Mixed::Array(array) => array,
        Mixed::Object(object) => return print_object(value, object, indent, open, written),
        // The two commonest are written where they are, with no text made of them first.
        Mixed::String(text) => return written.extend_from_slice(text),
        Mixed::Int(int) => return written.extend_from_slice(itoa::Buffer::new().format(*int).as_bytes()),
        // No value but an array warns as it is cast.
        value => return written.extend_from_slice(&text_of(value, &mut |_| {})),
    };
    // Room for a short key and value an entry, asked before the first write, so a short array's text is allocated once.
    written.reserve(16 + array.len() * (indent + 24));
    written.extend_from_slice(b"Array\n");
    spaces(written, indent);
    written.extend_from_slice(b"(\n");
    print_entries(array, indent, open, written);
    spaces(written, indent);
    written.extend_from_slice(b")\n");
}

fn print_entries(array: &Array, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    for (key, value) in array.entries() {
        spaces(written, indent + 4);
        written.push(b'[');
        match &*key {
            Key::Word(key) => written.extend_from_slice(itoa::Buffer::new().format(*key).as_bytes()),
            Key::Text(key) => written.extend_from_slice(key),
            Key::Object(_) => no_object_key(),
        }
        written.extend_from_slice(b"] => ");
        print(&value, indent + 8, open, written);
        written.push(b'\n');
    }
}

fn print_object(value: &Mixed, object: &Reference, indent: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    let Some(shape) = shape(object) else {
        let _ = names::raise(b"Error", "print_r() of this object is not answered yet");
        return;
    };
    written.extend_from_slice(&shape.class);
    if case_name(value, &shape).is_some() {
        written.extend_from_slice(b" Enum");
        match shape.properties.iter().find(|property| property.name == b"value").map(|property| &property.value) {
            Some(Mixed::Int(_)) => written.extend_from_slice(b":int"),
            Some(_) => written.extend_from_slice(b":string"),
            None => {}
        }
        written.push(b'\n');
    } else {
        written.extend_from_slice(b" Object\n");
    }
    if open.iter().any(|held| held.same(object)) {
        written.extend_from_slice(b" *RECURSION*");
        return;
    }
    spaces(written, indent);
    written.extend_from_slice(b"(\n");
    open.push(object.clone());
    if let Some(debugged) = debug_info(value, &shape) {
        print_entries(&debugged, indent, open, written);
    } else {
        for property in &shape.properties {
            spaces(written, indent + 4);
            written.push(b'[');
            written.extend_from_slice(&property.name);
            match property.visibility {
                Visibility::Public => {}
                Visibility::Protected => written.extend_from_slice(b":protected"),
                Visibility::Private => {
                    written.push(b':');
                    written.extend_from_slice(&property.declared_by);
                    written.extend_from_slice(b":private");
                }
            }
            written.extend_from_slice(b"] => ");
            print(&property.value, indent + 8, open, written);
            written.push(b'\n');
        }
    }
    open.pop();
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
#[must_use]
pub fn var_export(value: &Mixed, returned: bool) -> Option<Vec<u8>> {
    let mut written = Vec::new();
    export(value, 1, &mut Vec::new(), &mut written);
    if returned {
        return Some(written);
    }
    console::write(|output| output.write_all(&written));

    None
}

fn export(value: &Mixed, level: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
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
        Mixed::Array(array) => export_array(array, level, open, written),
        Mixed::Map(table) => export_array(&Array::of_map(table), level, open, written),
        Mixed::Set(table) => export_array(&Array::of_set(table), level, open, written),
        Mixed::Object(object) => export_object(object, level, open, written),
        Mixed::Resource(_) => written.extend_from_slice(b"NULL"),
    }
}

fn export_object(object: &Reference, level: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
    if open.iter().any(|held| held.same(object)) {
        names::warn("var_export does not handle circular references");
        written.extend_from_slice(b"NULL");
        return;
    }
    let Some(shape) = shape(object) else {
        let _ = names::raise(b"Error", "var_export() of this object is not answered yet");
        return;
    };
    let indent = |written: &mut Vec<u8>, spaces: usize| written.resize(written.len() + spaces, b' ');
    if level > 1 {
        written.push(b'\n');
        indent(written, level - 1);
    }
    if let Some(case) = case_name(&Mixed::Object(object.clone()), &shape) {
        written.push(b'\\');
        written.extend_from_slice(&shape.class);
        written.extend_from_slice(b"::");
        written.extend_from_slice(&text_of(&case, &mut |_| {}));
        return;
    }
    // A `stdClass` is written as the cast that makes it, and any other object as its class's `__set_state`.
    let dynamic = shape.class == b"stdClass";
    if dynamic {
        written.extend_from_slice(b"(object) array(\n");
    } else {
        written.push(b'\\');
        written.extend_from_slice(&shape.class);
        written.extend_from_slice(b"::__set_state(array(\n");
    }
    open.push(object.clone());
    for property in &shape.properties {
        indent(written, level + 2);
        match key_of(&Text::new(property.name.clone())) {
            Key::Word(key) => written.extend_from_slice(itoa::Buffer::new().format(key).as_bytes()),
            Key::Text(key) => export_text(&key, written),
            Key::Object(_) => no_object_key(),
        }
        written.extend_from_slice(b" => ");
        export(&property.value, level + 2, open, written);
        written.extend_from_slice(b",\n");
    }
    open.pop();
    if level > 1 {
        indent(written, level - 1);
    }
    written.extend_from_slice(if dynamic { b")" } else { b"))" });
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

fn export_array(array: &Array, level: usize, open: &mut Vec<Reference>, written: &mut Vec<u8>) {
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
            Key::Object(_) => no_object_key(),
        }
        written.extend_from_slice(b" => ");
        export(&value, level + 2, open, written);
        written.extend_from_slice(b",\n");
    }
    if level > 1 {
        indent(written, level - 1);
    }
    written.push(b')');
}

/// The nesting PHP unserializes by default, its `unserialize_max_depth`.
const DEPTH: usize = 4096;

/// Why a serialized text is read no further.
enum Refused {
    /// PHP refuses it at this byte.
    At(usize),
    /// It holds more arrays inside arrays than PHP reads, the innermost at this byte.
    Deep(usize),
    /// An array closes at this byte before it holds as many entries as it says.
    Short(usize),
    /// It holds what this can't make yet, which these words name.
    Unanswered(String),
    /// An object's data says no object of its class, which PHP throws as an `Error` of these words.
    Invalid(&'static str),
    /// It holds an object of a class PHP refuses to unserialize, which PHP throws as an `Exception` of these words.
    Forbidden(String),
}

/// PHP's `unserialize`: the value `text` holds, or `false` with PHP's warning.
///
/// # Errors
///
/// Returns why for what it holds that is not answered yet: a reference to a property, or an object of some classes.
pub fn unserialize(text: &[u8], warn: &mut Warn<'_>) -> Result<Mixed, (&'static [u8], String)> {
    read(Reader::new(text, false, targets(text)), warn)
}

/// [`unserialize`] with `allowed_classes` false, for a text that holds no object.
///
/// # Errors
///
/// As [`unserialize`], and for a text that holds an object, which is not answered yet.
pub fn unserialize_without_classes(text: &[u8], warn: &mut Warn<'_>) -> Result<Mixed, (&'static [u8], String)> {
    let mut reader = Reader::new(text, false, targets(text));
    reader.classless = true;

    read(reader, warn)
}

fn read(mut reader: Reader<'_>, warn: &mut Warn<'_>) -> Result<Mixed, (&'static [u8], String)> {
    let text = reader.text;
    let length = text.len();
    let value = reader.value();
    for _ in 0..reader.overflowed {
        warn("unserialize(): Numerical result out of range");
    }
    for warning in &reader.warnings {
        warn(warning);
    }
    match value {
        Ok(value) => {
            if reader.at < length {
                warn(&format!("unserialize(): Extra data starting at offset {} of {length} bytes", reader.at));
            }

            Ok(value)
        }
        Err(Refused::Unanswered(what)) => Err((b"Error", format!("unserialize() of {what} is not answered yet"))),
        Err(Refused::Invalid(why)) => Err((b"Error", why.to_owned())),
        Err(Refused::Forbidden(why)) => Err((b"Exception", why)),
        Err(refused) => {
            let at = match refused {
                Refused::Deep(at) => {
                    warn(&format!(
                        "unserialize(): Maximum depth of {DEPTH} exceeded. The depth limit can be changed using the \
                         max_depth unserialize() option or the unserialize_max_depth ini setting"
                    ));
                    at
                }
                Refused::Short(at) => {
                    warn("unserialize(): Unexpected end of serialized data");
                    at
                }
                Refused::At(at) => at,
                Refused::Unanswered(_) | Refused::Invalid(_) | Refused::Forbidden(_) => 0,
            };
            warn(&format!("unserialize(): Error at offset {at} of {length} bytes"));

            Ok(Mixed::Bool(false))
        }
    }
}

struct Reader<'text> {
    text: &'text [u8],
    at: usize,
    depth: usize,
    /// How many ints past what an int holds were read, each as the int closest to it.
    overflowed: usize,
    /// What PHP warns as it reads, before it says where it stopped.
    warnings: Vec<String>,
    /// How many values were read. PHP numbers each from 1, and no key and no `R:`.
    count: usize,
    /// Whether it only looks for the numbers the `R:` entries name, and makes no object.
    dry: bool,
    /// Whether it makes an object of no class.
    classless: bool,
    /// The numbers the text's `R:` entries name, whose values are shared from the start.
    targets: HashSet<usize>,
    shared: HashMap<usize, Shared>,
    objects: HashMap<usize, Mixed>,
}

/// The numbers the `R:` entries of the text name, found by reading it once before anything is made.
fn targets(text: &[u8]) -> HashSet<usize> {
    if !text.windows(2).any(|held| held == b"R:") {
        return HashSet::new();
    }
    let mut reader = Reader::new(text, true, HashSet::new());
    // What this reading refuses, the next one says.
    drop(reader.value());

    reader.targets
}

impl<'text> Reader<'text> {
    fn new(text: &'text [u8], dry: bool, targets: HashSet<usize>) -> Self {
        Self {
            classless: false,
            text,
            at: 0,
            depth: 0,
            overflowed: 0,
            warnings: Vec::new(),
            count: 0,
            dry,
            targets,
            shared: HashMap::new(),
            objects: HashMap::new(),
        }
    }

    /// The number of `R:number;` or `r:number;`, which starts here.
    fn number(&mut self) -> Option<usize> {
        self.at += 2;

        self.until(b';').and_then(count)
    }

    /// The bytes before the next `end`, which is read too.
    fn until(&mut self, end: u8) -> Option<&'text [u8]> {
        let rest = self.text.get(self.at..)?;
        let length = rest.iter().position(|&byte| byte == end)?;
        self.at += length + 1;

        Some(&rest[..length])
    }

    fn expect(&mut self, wanted: &[u8]) -> Option<()> {
        self.text.get(self.at..)?.starts_with(wanted).then(|| self.at += wanted.len())
    }

    /// The value the text holds from here. Where it is refused, the place is where its innermost value starts.
    fn value(&mut self) -> Result<Mixed, Refused> {
        let start = self.at;
        let refused = || Refused::At(start);
        let kind = *self.text.get(start).ok_or_else(refused)?;
        if self.classless && matches!(kind, b'O' | b'C') && self.text.get(start + 1) == Some(&b':') {
            return Err(Refused::Unanswered("an object with `allowed_classes` false".to_owned()));
        }
        if kind == b'O' && self.text.get(start + 1) == Some(&b':') {
            return self.object(start);
        }
        // An `R:` is read where it is an entry of an array, which can hold a reference.
        if kind == b'R' {
            return Err(refused());
        }
        self.count += 1;
        if kind == b'r' && self.text.get(start + 1) == Some(&b':') {
            let number = self.number().ok_or_else(refused)?;
            if self.dry {
                return Ok(Mixed::Null);
            }
            let object = self.objects.get(&number).cloned();
            let object = object.or_else(|| self.shared.get(&number).map(Shared::get));

            return match object {
                Some(object @ Mixed::Object(_)) => Ok(object),
                _ => Err(refused()),
            };
        }
        if kind == b'C' && self.text.get(start + 1) == Some(&b':') {
            let class = self.text[start..].split(|&byte| byte == b'"').nth(1).unwrap_or_default();
            if class == b"Generator" {
                return Err(forbidden(class));
            }
            let class = String::from_utf8_lossy(class);

            return Err(Refused::Unanswered(format!("{class}, a Serializable object,")));
        }
        if kind == b'N' {
            self.expect(b"N;").ok_or_else(refused)?;

            return Ok(Mixed::Null);
        }
        self.at += 1;
        self.expect(b":").ok_or_else(refused)?;
        match kind {
            b'b' => match self.until(b';') {
                Some(b"0") => Ok(Mixed::Bool(false)),
                Some(b"1") => Ok(Mixed::Bool(true)),
                _ => Err(refused()),
            },
            b'i' => {
                let (int, over) = self.until(b';').and_then(integer).ok_or_else(refused)?;
                self.overflowed += usize::from(over);

                Ok(Mixed::Int(int))
            }
            b'd' => self.until(b';').and_then(double).map(Mixed::Float).ok_or_else(refused),
            b's' => self.string(start).map(|bytes| Mixed::String(Text::new(bytes.to_vec()))).map_err(Refused::At),
            b'a' => self.array(start, false),
            b'E' => self.case(start),
            _ => Err(refused()),
        }
    }

    /// The enum case `E:length:"Class:Case";` that starts at `start` names.
    fn case(&mut self, start: usize) -> Result<Mixed, Refused> {
        let number = self.count;
        let held = self.string(start).map_err(Refused::At)?;
        if self.dry {
            return Ok(Mixed::Null);
        }
        let shown = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        let Some(colon) = held.iter().position(|&byte| byte == b':') else {
            self.warnings.push(format!("unserialize(): Invalid enum name '{}' (missing colon)", shown(held)));

            return Err(Refused::At(start));
        };
        let (class, case) = (&held[..colon], &held[colon + 1..]);
        handlers::load_class(class);
        if !names::knows(class) || !names::is_enum(class) {
            let why = if names::knows(class) { "is not an enum" } else { "not found" };
            self.warnings.push(format!("unserialize(): Class '{}' {why}", shown(class)));

            return Err(Refused::At(start));
        }
        let found = names::class_constant(class, case);
        match found {
            Some(found) if found.case => {
                self.objects.insert(number, found.value.clone());

                Ok(found.value)
            }
            found => {
                let (class, case) = (shown(class), shown(case));
                self.warnings.push(match found {
                    Some(_) => format!("unserialize(): {class}::{case} is not an enum case"),
                    None => format!("unserialize(): Undefined constant {class}::{case}"),
                });

                Err(Refused::At(self.at))
            }
        }
    }

    /// The object that starts at `start`, of a date class or of one the program compiled.
    fn object(&mut self, start: usize) -> Result<Mixed, Refused> {
        self.count += 1;
        let number = self.count;
        self.at = start + 2;
        let length = self.until(b':').and_then(count).ok_or(Refused::At(start))?;
        self.expect(b"\"").ok_or(Refused::At(start))?;
        let end = self.at.checked_add(length).filter(|&end| end <= self.text.len()).ok_or(Refused::At(start))?;
        let class = &self.text[self.at..end];
        self.at = end;
        self.expect(b"\":").ok_or(Refused::At(start))?;
        if class == b"Generator" {
            return Err(forbidden(class));
        }
        if self.dry {
            return self.array(start, true);
        }
        // A compiled class's object is there before its data, which may name it.
        let dated = date_time::properties_of(class);
        let bare = if dated { None } else { Some(names::bare_of(class).ok_or_else(|| unmade(class))?) };
        if let Some(object) = &bare {
            self.objects.insert(number, object.clone());
        }
        let Mixed::Array(data) = self.array(start, true)? else {
            return Err(Refused::At(start));
        };
        if let Some(object) = bare {
            names::restore(&object, &data);

            return Ok(object);
        }
        let object = date_time::restored(class, &data).ok_or_else(|| unmade(class))?.map_err(Refused::Invalid)?;
        self.objects.insert(number, object.clone());

        Ok(object)
    }

    /// The bytes of `length:"bytes";` of the string that starts at `start`, or where PHP refuses them.
    fn string(&mut self, start: usize) -> Result<&'text [u8], usize> {
        let length = self.until(b':').and_then(count).ok_or(start)?;
        self.expect(b"\"").ok_or(start)?;
        // PHP says a length past the text where the length starts.
        let end = self.at.checked_add(length).filter(|&end| end <= self.text.len()).ok_or(start + 2)?;
        let bytes = &self.text[self.at..end];
        self.at = end;
        self.expect(b"\"").ok_or(end)?;
        self.expect(b";").ok_or(end + 1)?;

        Ok(bytes)
    }

    /// The array, or the `properties` of an object, which hold no reference.
    fn array(&mut self, start: usize, properties: bool) -> Result<Mixed, Refused> {
        let held = self.until(b':').and_then(count).ok_or(Refused::At(start))?;
        self.expect(b"{").ok_or(Refused::At(start))?;
        // Each entry takes bytes of its own, so PHP refuses a count of more than half of those left.
        if held > (self.text.len() - self.at) / 2 {
            return Err(Refused::At(self.at));
        }
        if self.depth == DEPTH {
            return Err(Refused::Deep(self.at));
        }
        self.depth += 1;
        let mut array = Array::new();
        for _ in 0..held {
            let place = self.at;
            if self.text.get(place) == Some(&b'}') {
                return Err(Refused::Short(place));
            }
            let values = self.count;
            let key = self.value()?;
            self.count = values;
            let key = match key {
                Mixed::Int(int) => Key::Word(int),
                Mixed::String(text) => key_of(&text),
                // PHP has read the key, and refuses where it ends.
                _ => return Err(Refused::At(self.at)),
            };
            let reference = self.text.get(self.at..).is_some_and(|rest| rest.starts_with(b"R:"));
            if properties && !self.dry && (reference || self.targets.contains(&(self.count + 1))) {
                return Err(Refused::Unanswered("a reference to a property".to_owned()));
            }
            if reference {
                let place = self.at;
                let number = self.number().ok_or(Refused::At(place))?;
                if self.dry {
                    self.targets.insert(number);
                    continue;
                }
                let shared = self.shared.get(&number).ok_or(Refused::At(place))?;
                array.bind(key, shared.clone());
            } else if self.targets.contains(&(self.count + 1)) && !self.dry {
                let shared = array.share(&key);
                self.shared.insert(self.count + 1, shared.clone());
                shared.set(self.value()?);
            } else {
                array.insert(key, self.value()?);
            }
        }
        self.depth -= 1;
        self.expect(b"}").ok_or(Refused::At(self.at))?;

        Ok(Mixed::Array(array))
    }
}

fn forbidden(class: &[u8]) -> Refused {
    Refused::Forbidden(format!("Unserialization of '{}' is not allowed", String::from_utf8_lossy(class)))
}

fn unmade(class: &[u8]) -> Refused {
    Refused::Unanswered(format!("an object of {}", String::from_utf8_lossy(class)))
}

/// The digits of a count or a length.
fn count(digits: &[u8]) -> Option<usize> {
    digits.iter().all(u8::is_ascii_digit).then(|| std::str::from_utf8(digits).ok()?.parse().ok()).flatten()
}

/// The int of `i:`, which PHP takes with a sign, and whether it is past what an int holds.
fn integer(digits: &[u8]) -> Option<(i64, bool)> {
    let text = std::str::from_utf8(digits).ok()?;
    match text.parse() {
        Ok(int) => Some((int, false)),
        Err(error) => match error.kind() {
            IntErrorKind::PosOverflow => Some((i64::MAX, true)),
            IntErrorKind::NegOverflow => Some((i64::MIN, true)),
            _ => None,
        },
    }
}

/// The float of `d:`.
fn double(digits: &[u8]) -> Option<f64> {
    match digits {
        b"INF" => Some(f64::INFINITY),
        b"-INF" => Some(f64::NEG_INFINITY),
        b"NAN" => Some(f64::NAN),
        _ => {
            // Rust reads words such as `inf` too, which PHP refuses.
            let numeric = digits.iter().all(|byte| matches!(byte, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E'));

            numeric.then(|| std::str::from_utf8(digits).ok()?.parse().ok()).flatten()
        }
    }
}
