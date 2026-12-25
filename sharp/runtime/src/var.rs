//! ext/standard/var.c.

use std::num::IntErrorKind;

use crate::Warn;
use crate::console;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::names;
use crate::names::Property;
use crate::names::Shape;
use crate::names::Visibility;
use crate::number::float_text;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Text;

/// PHP's `serialize`. An object with no stored form throws.
#[must_use]
pub fn serialize(value: &Mixed) -> Vec<u8> {
    let mut written = Vec::with_capacity(match value {
        Mixed::Array(array) => array.len() * 24 + 16,
        Mixed::String(text) => text.len() + 24,
        _ => 32,
    });
    store(value, &mut Stored::default(), &mut written);

    written
}

/// The values written so far, which PHP numbers from 1, and the number each object got.
#[derive(Default)]
struct Stored {
    values: usize,
    objects: Vec<(Reference, usize)>,
}

fn store(value: &Mixed, stored: &mut Stored, written: &mut Vec<u8>) {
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
        Mixed::Array(array) => store_array(array, stored, written),
        Mixed::Map(table) => store_array(&Array::of_map(table), stored, written),
        Mixed::Set(table) => store_array(&Array::of_set(table), stored, written),
        Mixed::Object(object) => store_object(value, object, stored, written),
        Mixed::Resource(_) => written.extend_from_slice(b"i:0;"),
    }
}

/// An object the first time it is written, and after that the number it got. Its class's `__serialize` or `__sleep`
/// says what of it is written.
fn store_object(value: &Mixed, object: &Reference, stored: &mut Stored, written: &mut Vec<u8>) {
    if let Some((_, number)) = stored.objects.iter().find(|(held, _)| held.same(object)) {
        written.extend_from_slice(b"r:");
        written.extend_from_slice(itoa::Buffer::new().format(*number).as_bytes());
        written.push(b';');
        return;
    }
    let Some(shape) = shape(object) else {
        let mut class = names::class_of(value, b"Closure");
        if class.starts_with(b"Closure@") {
            class.truncate(b"Closure".len());
        }
        let why = format!("Serialization of '{}' is not allowed", String::from_utf8_lossy(&class));
        let _ = names::raise(b"Exception", &why);
        return;
    };
    stored.objects.push((object.clone(), stored.values));
    let class = &shape.class;
    let has = |method: &[u8]| names::has_method(class, method);
    let call = |method: &[u8]| names::invoke_method(method, vec![value.clone()], class);
    let entries: Vec<(Key, Mixed)> = if has(b"__serialize") {
        let Mixed::Array(held) = call(b"__serialize") else {
            let why = format!("{}::__serialize() must return an array", String::from_utf8_lossy(class));
            let _ = names::raise(b"TypeError", &why);
            return;
        };
        held.iter().collect()
    } else if has(b"__sleep") {
        let Mixed::Array(wanted) = call(b"__sleep") else {
            let _ = names::raise(b"Error", "serialize() of what __sleep() gave is not answered yet");
            return;
        };
        wanted
            .iter()
            .filter_map(|(_, name)| {
                let name = text_of(&name, &mut names::warn);
                let property = shape.properties.iter().find(|property| property.name == name)?;

                Some((Key::Text(Text::new(mangled(property))), property.value.clone()))
            })
            .collect()
    } else {
        shape
            .properties
            .iter()
            .map(|property| (Key::Text(Text::new(mangled(property))), property.value.clone()))
            .collect()
    };
    written.extend_from_slice(b"O:");
    written.extend_from_slice(itoa::Buffer::new().format(class.len()).as_bytes());
    written.extend_from_slice(b":\"");
    written.extend_from_slice(class);
    written.extend_from_slice(b"\":");
    written.extend_from_slice(itoa::Buffer::new().format(entries.len()).as_bytes());
    written.extend_from_slice(b":{");
    for (key, value) in entries {
        match key {
            Key::Word(key) => store_int(key, written),
            Key::Text(key) => store_text(&key, written),
        }
        store(&value, stored, written);
    }
    written.push(b'}');
}

/// The name PHP stores a property by, which says who reaches it.
fn mangled(property: &Property) -> Vec<u8> {
    let holder: &[u8] = match property.visibility {
        Visibility::Public => return property.name.clone(),
        Visibility::Protected => b"*",
        Visibility::Private => &property.declared_by,
    };

    [b"\0", holder, b"\0", &property.name].concat()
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

fn store_array(array: &Array, stored: &mut Stored, written: &mut Vec<u8>) {
    written.extend_from_slice(b"a:");
    written.extend_from_slice(itoa::Buffer::new().format(array.len()).as_bytes());
    written.extend_from_slice(b":{");
    if let Some(values) = array.listed() {
        for (value, key) in values.iter().zip(0..) {
            store_int(key, written);
            store(value, stored, written);
        }
    } else {
        for (key, value) in array.iter() {
            match key {
                Key::Word(key) => store_int(key, written),
                Key::Text(key) => store_text(&key, written),
            }
            store(&value, stored, written);
        }
    }
    written.push(b'}');
}

/// The object's class and properties, none for one PHP writes in a form of its own, which this has no more of.
fn shape(object: &Reference) -> Option<Shape> {
    // A text's closure has a class of its own, named `Closure@` and its number.
    names::shape(object).filter(|shape| !shape.class.starts_with(b"Closure") && shape.class != b"Generator")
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
    let (Some(shape), Some(handle)) = (shape(object), object.handle()) else {
        let _ = names::raise(b"Error", "var_dump() of this object is not answered yet");
        return;
    };
    let debugged = debug_info(value, &shape);
    written.extend_from_slice(b"object(");
    written.extend_from_slice(&shape.class);
    written.extend_from_slice(b")#");
    number(written, handle.into());
    written.extend_from_slice(b" (");
    number(written, debugged.as_ref().map_or(shape.properties.len(), Array::len) as i64);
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
            dump(&property.value, indent + 2, open, written);
        }
    }
    open.pop();
    spaces(written, indent);
    written.push(b'}');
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
        }
        written.extend_from_slice(b"]=>\n");
        dump(&value, indent + 2, open, written);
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
    written.extend_from_slice(b" Object\n");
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
    /// It holds an object or a reference, which this can't make.
    Object,
}

/// PHP's `unserialize`: the value `text` holds, or `false` with PHP's warning.
///
/// # Errors
///
/// Returns why for an object or a reference, which are not answered yet.
pub fn unserialize(text: &[u8], warn: &mut Warn<'_>) -> Result<Mixed, &'static str> {
    let mut reader = Reader { text, at: 0, depth: 0, overflowed: 0 };
    let length = text.len();
    let value = reader.value();
    for _ in 0..reader.overflowed {
        warn("unserialize(): Numerical result out of range");
    }
    match value {
        Ok(value) => {
            if reader.at < length {
                warn(&format!("unserialize(): Extra data starting at offset {} of {length} bytes", reader.at));
            }

            Ok(value)
        }
        Err(Refused::Object) => Err("unserialize() of an object or a reference is not answered yet"),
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
                Refused::Object => 0,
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
}

impl<'text> Reader<'text> {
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
        if matches!(kind, b'O' | b'C' | b'r' | b'R' | b'E') && self.text.get(start + 1) == Some(&b':') {
            return Err(Refused::Object);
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
            b'a' => self.array(start),
            _ => Err(refused()),
        }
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

    fn array(&mut self, start: usize) -> Result<Mixed, Refused> {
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
            let key = match self.value()? {
                Mixed::Int(int) => Key::Word(int),
                Mixed::String(text) => key_of(&text),
                // PHP has read the key, and refuses where it ends.
                _ => return Err(Refused::At(self.at)),
            };
            array.insert(key, self.value()?);
        }
        self.depth -= 1;
        self.expect(b"}").ok_or(Refused::At(self.at))?;

        Ok(Mixed::Array(array))
    }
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
