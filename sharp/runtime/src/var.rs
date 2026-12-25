//! ext/standard/var.c.

use std::num::IntErrorKind;

use crate::Warn;
use crate::classes::std_class;
use crate::console;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::number::float_text;
use crate::value::Key;
use crate::value::Text;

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
