//! ext/json's `json_encode` and `json_decode`, with objects decoded as arrays.

use crate::value::no_object_key;
use std::borrow::Borrow;
use std::cell::Cell;
use std::mem::ManuallyDrop;

use crate::any::boxed;
use crate::classes::date_time;
use crate::classes::std_class;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::borrowed;
use crate::mixed::key_of;
use crate::names;
use crate::names::Visibility;
use crate::number;
use crate::parallel;
use crate::record::elements;
use crate::record::read;
use crate::secret;
use crate::secret::Refusal;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;
use crate::value::give_up;
use crate::var;

pub const HEX_TAG: u32 = 1;
pub const HEX_AMP: u32 = 2;
pub const HEX_APOS: u32 = 4;
pub const HEX_QUOT: u32 = 8;
pub const FORCE_OBJECT: u32 = 16;
pub const UNESCAPED_SLASHES: u32 = 64;
pub const PRETTY_PRINT: u32 = 128;
pub const UNESCAPED_UNICODE: u32 = 256;
pub const PRESERVE_ZERO_FRACTION: u32 = 1024;
pub const UNESCAPED_LINE_TERMINATORS: u32 = 2048;

/// PHP's default depth.
pub const DEPTH: usize = 512;

/// PHP's `json_last_error` codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonError {
    Depth,
    ControlCharacter,
    Syntax,
    Utf8,
    InfOrNan,
    UnsupportedType,
    Recursion,
    NonBackedEnum,
    Utf16,
    /// A `Secret` that was not encrypted.
    Secret(Refusal),
    /// What `Yaml.encode` or `Toml.encode` can't write, which says why.
    Document(&'static str),
}

impl JsonError {
    /// PHP's `json_last_error` code.
    #[must_use]
    pub fn code(self) -> i64 {
        match self {
            JsonError::Depth => 1,
            JsonError::ControlCharacter => 3,
            JsonError::Syntax => 4,
            JsonError::Utf8 => 5,
            JsonError::InfOrNan => 7,
            JsonError::UnsupportedType | JsonError::Secret(_) | JsonError::Document(_) => 8,
            JsonError::Utf16 => 10,
            JsonError::Recursion => 6,
            JsonError::NonBackedEnum => 11,
        }
    }

    /// PHP's `json_last_error_msg`.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            JsonError::Depth => "Maximum stack depth exceeded",
            JsonError::Document(why) => why,
            JsonError::UnsupportedType | JsonError::Secret(_) => "Type is not supported",
            JsonError::Recursion => "Recursion detected",
            JsonError::NonBackedEnum => "Non-backed enums have no default serialization",
            JsonError::ControlCharacter => "Control character error, possibly incorrectly encoded",
            JsonError::Syntax => "Syntax error",
            JsonError::Utf8 => "Malformed UTF-8 characters, possibly incorrectly encoded",
            JsonError::InfOrNan => "Inf and NaN cannot be JSON encoded",
            JsonError::Utf16 => "Single unpaired UTF-16 surrogate in unicode escape",
        }
    }
}

/// PHP's `json_encode` of `value` with `flags`, `PRETTY_PRINT` indenting by 4 spaces.
///
/// # Errors
///
/// Returns the error where PHP returns false, and for an object of a class compiled code describes none of.
pub fn json_encode(value: &Mixed, flags: u32, depth: usize) -> Result<Vec<u8>, JsonError> {
    let indent = if flags & PRETTY_PRINT == 0 { 0 } else { 4 };
    let out = Vec::with_capacity(128);
    let mut encoder =
        Encoder { out, flags, indent, depth, level: 0, nonfinite_null: false, seal: None, open: Vec::new() };
    encoder.value(value)?;

    Ok(encoder.out)
}

/// What `Sharp.Encoding.Json.encode` writes: `json_encode` with `flags`, a NaN or infinite float as null, and each
/// nested value on its own line, `indent` spaces deeper than its parent, when `indent` is above 0.
pub(crate) fn json_written(value: &Mixed, flags: u32, indent: usize) -> Result<Vec<u8>, JsonError> {
    let out = Vec::with_capacity(128);
    let mut encoder =
        Encoder { out, flags, indent, depth: DEPTH, level: 0, nonfinite_null: true, seal: None, open: Vec::new() };
    encoder.value(value)?;

    Ok(encoder.out)
}

/// The stored form of `value`, spec section 10: what [`json_written`] writes, as a value, each JSON object a `Map`, each
/// JSON array a `List`, and each scalar itself.
///
/// # Errors
///
/// As [`json_encode`].
pub fn json_stored(value: &Mixed) -> Result<Mixed, JsonError> {
    let flags = UNESCAPED_SLASHES | UNESCAPED_UNICODE | PRESERVE_ZERO_FRACTION;
    let mut encoder = Encoder {
        out: Vec::new(),
        flags,
        indent: 0,
        depth: DEPTH,
        level: 0,
        nonfinite_null: true,
        seal: None,
        open: Vec::new(),
    };

    encoder.stored(value)
}

/// The first part of `value` JSON can't hold: null, a bool, an int, a finite float, a string, and a `List` or `Map`
/// of them are what it holds. The part is given by its path from `value`, `[1]` in a list and `["key"]` in a map, and
/// by `NAN`, `INF`, `-INF` or its type's name in dots.
pub(crate) fn json_problem(value: &Mixed) -> Option<(Vec<u8>, Vec<u8>)> {
    let held = match value {
        Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::String(_) => return None,
        Mixed::Float(float) if float.is_finite() => return None,
        Mixed::Float(float) if float.is_nan() => b"NAN".to_vec(),
        Mixed::Float(float) if *float > 0.0 => b"INF".to_vec(),
        Mixed::Float(_) => b"-INF".to_vec(),
        Mixed::Array(array) => return part_problem(|| array.iter()),
        Mixed::Map(table) => {
            return part_problem(|| table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot))));
        }
        Mixed::Set(_) => b"Sharp.Set".to_vec(),
        Mixed::Object(object) => {
            let mut name = object.class_value().map_or_else(Vec::new, |name| name.to_vec());
            for byte in &mut name {
                if *byte == b'\\' {
                    *byte = b'.';
                }
            }
            name
        }
        Mixed::Resource(_) => b"resource (stream)".to_vec(),
    };

    Some((Vec::new(), held))
}

/// The first of the entries JSON can't hold, under its key.
fn part_problem<Entries>(entries: impl Fn() -> Entries) -> Option<(Vec<u8>, Vec<u8>)>
where
    Entries: Iterator<Item = (Key, Mixed)>,
{
    entries().find_map(|(key, value)| {
        let (path, held) = json_problem(&value)?;
        let key = match key {
            Key::Word(word) => word.to_string().into_bytes(),
            Key::Text(text) => text.to_vec(),
            Key::Object(_) => no_object_key(),
        };
        // Read only once a part is found, so a value JSON holds costs one walk.
        let list = entries().enumerate().all(|(position, (key, _))| key == Key::Word(position as i64));
        let (open, close): (&[u8], &[u8]) = if list { (b"[", b"]") } else { (b"[\"", b"\"]") };

        Some(([open, &key, close, &path].concat(), held))
    })
}

/// The text `JsonValue` compares and hashes `value` by, spec section 24: each object's keys sorted by their UTF-16
/// units, and each number as RFC 8785 writes it, so 1 and 1.0 write alike. What JSON can't hold writes as `null`.
pub(crate) fn json_text(value: &Mixed) -> Vec<u8> {
    let mut encoder = Encoder {
        out: Vec::with_capacity(128),
        flags: UNESCAPED_SLASHES | UNESCAPED_UNICODE | UNESCAPED_LINE_TERMINATORS,
        indent: 0,
        depth: DEPTH,
        level: 0,
        nonfinite_null: true,
        seal: None,
        open: Vec::new(),
    };
    encoder.canonical(value);

    encoder.out
}

impl Encoder {
    fn canonical(&mut self, value: &Mixed) {
        match value {
            Mixed::Bool(flag) => self.out.extend_from_slice(if *flag { b"true" } else { b"false" }),
            Mixed::Int(whole) => self.out.extend_from_slice(whole.to_string().as_bytes()),
            Mixed::Float(float) => self.canonical_float(*float),
            Mixed::String(text) => self.canonical_string(text),
            Mixed::Array(array) => {
                let list = array.iter().enumerate().all(|(position, (key, _))| key == Key::Word(position as i64));
                if list {
                    self.out.push(b'[');
                    for (position, (_, held)) in array.iter().enumerate() {
                        if position > 0 {
                            self.out.push(b',');
                        }
                        self.canonical(&held);
                    }
                    self.out.push(b']');

                    return;
                }
                let fields = array.iter().map(|(key, held)| match key {
                    Key::Word(word) => (word.to_string().into_bytes(), held),
                    Key::Text(text) => (text.to_vec(), held),
                    Key::Object(_) => no_object_key(),
                });
                self.canonical_object(fields.collect());
            }
            Mixed::Map(table) => {
                let fields: Option<Vec<_>> = table
                    .iter()
                    .map(|(key, slot)| match &*key {
                        Key::Text(text) => Some((text.to_vec(), Mixed::of_slot(slot))),
                        Key::Word(_) => None,
                        Key::Object(_) => no_object_key(),
                    })
                    .collect();
                match fields {
                    Some(fields) => self.canonical_object(fields),
                    None => self.out.extend_from_slice(b"null"),
                }
            }
            _ => self.out.extend_from_slice(b"null"),
        }
    }

    fn canonical_object(&mut self, mut fields: Vec<(Vec<u8>, Mixed)>) {
        fields.sort_by_cached_key(|(key, _)| String::from_utf8_lossy(key).encode_utf16().collect::<Vec<u16>>());
        self.out.push(b'{');
        for (position, (key, held)) in fields.iter().enumerate() {
            if position > 0 {
                self.out.push(b',');
            }
            self.canonical_string(key);
            self.out.push(b':');
            self.canonical(held);
        }
        self.out.push(b'}');
    }

    fn canonical_string(&mut self, text: &[u8]) {
        let start = self.out.len();
        if self.string(text).is_err() {
            self.out.truncate(start);
            self.out.extend_from_slice(b"null");
        }
    }

    /// ECMAScript's `Number::toString`, from the shortest digits that read back as `float`.
    fn canonical_float(&mut self, float: f64) {
        if !float.is_finite() {
            self.out.extend_from_slice(b"null");

            return;
        }
        if float == 0.0 {
            self.out.push(b'0');

            return;
        }
        let scientific = format!("{:e}", float.abs());
        let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
        let digits: String = mantissa.chars().filter(|&digit| digit != '.').collect();
        let count = i32::try_from(digits.len()).unwrap_or(i32::MAX);
        let point = exponent.parse::<i32>().unwrap_or_default() + 1;
        let zeros = |length: i32| "0".repeat(usize::try_from(length).unwrap_or_default());
        let written = if count <= point && point <= 21 {
            format!("{digits}{}", zeros(point - count))
        } else if 0 < point && point <= 21 {
            let (whole, fraction) = digits.split_at(usize::try_from(point).unwrap_or_default());
            format!("{whole}.{fraction}")
        } else if -6 < point && point <= 0 {
            format!("0.{}{digits}", zeros(-point))
        } else {
            let (first, rest) = digits.split_at(1);
            let dot = if rest.is_empty() { "" } else { "." };
            format!("{first}{dot}{rest}e{:+}", point - 1)
        };
        if float < 0.0 {
            self.out.push(b'-');
        }
        self.out.extend_from_slice(written.as_bytes());
    }
}

/// What `Json.encode` writes for the objects of a class, as compiled code lays it out.
#[repr(C)]
pub(crate) struct Described {
    /// 1 when the object writes as its one field's value, 2 when it is a `Secret`, which writes its one field's value
    /// encrypted, and 0 when it writes as a JSON object.
    value: u64,
    /// The family's key and the variant's name, both empty for a class that is no variant.
    tag_key: Words,
    tag: Words,
    count: usize,
    fields: *const DescribedField,
    /// The `jsonSerialize` of a class that implements `JsonSerializable`, or none.
    writes: Option<Read>,
    /// The description whose functions count atomically, which is read while a `parallel()` runs.
    shared: *const Described,
}

/// A field of [`Described`]: its key, its shape, as [`crate::any::boxed`] reads it, and where the object holds it.
#[repr(C)]
struct DescribedField {
    key: Words,
    shape: Words,
    offset: usize,
    omits_null: u64,
    /// The function that gives the field's value, or none for one the object holds at `offset`.
    read: Option<Read>,
    /// The name a `Secret` the field holds is encrypted for, as `App.SmtpAccount.password`, or empty when the field's
    /// type holds none.
    path: Words,
}

/// A function of the program that takes a holder of an object, writes a value of any type, and gives what it threw.
type Read = unsafe extern "C" fn(Reference, *mut Slot) -> Option<Reference>;

thread_local! {
    /// What a function of the program threw while the thread's last `Json.encode` called it.
    static THROWN: Cell<Option<Reference>> = const { Cell::new(None) };
}

/// What a method that writes an object threw, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_json_thrown() -> Option<Reference> {
    THROWN.take()
}

/// What `read` gives for the object.
fn run(read: Read, object: &Reference) -> Result<Mixed, JsonError> {
    let mut slot = Slot::default();
    // SAFETY: compiled code writes each such function for the objects of the class its description is of.
    if let Some(thrown) = unsafe { read(object.clone(), &raw mut slot) } {
        THROWN.set(Some(thrown));

        return Err(JsonError::UnsupportedType);
    }
    let value = Mixed::of_slot(&slot);
    give_up(slot);

    Ok(value)
}

// SAFETY: each is a constant of the program, which every thread only reads.
unsafe impl Sync for Described {}

/// Bytes compiled code holds for as long as the program.
#[repr(C)]
struct Words {
    at: *const u8,
    length: usize,
}

impl Words {
    fn get(&self) -> &'static [u8] {
        // SAFETY: compiled code writes each with the count of the bytes it points at, which are constants.
        unsafe { std::slice::from_raw_parts(self.at, self.length) }
    }
}

/// A key or a value an array holds, read where it is, with no holder of its own.
struct InPlace<T>(ManuallyDrop<T>);

impl<T> Borrow<T> for InPlace<T> {
    fn borrow(&self) -> &T {
        &self.0
    }
}

/// What the field `field` of `object` holds.
fn field_of(object: &Reference, field: &DescribedField) -> Result<Mixed, JsonError> {
    if let Some(read) = field.read {
        return run(read, object);
    }
    // SAFETY: the offset is of a slot the object has.
    let at = unsafe { object.object().cast::<u8>().add(field.offset) };

    // SAFETY: the slot holds a value of the field's shape.
    Ok(unsafe { boxed(at, field.shape.get()) })
}

/// Whether the value of the shape at `value` is null.
///
/// # Safety
///
/// As [`boxed`].
unsafe fn is_null(value: *const u8, shape: &[u8]) -> bool {
    match shape {
        [b'?', held @ (b'i' | b'f' | b'b')] => {
            // SAFETY: the flag that says whether the value is there follows the value.
            let there = unsafe { value.add(if *held == b'b' { 1 } else { 8 }) };
            // SAFETY: the flag is one byte.
            unsafe { read::<u8>(there) == 0 }
        }
        // SAFETY: an `Any?` is a value of any type.
        [b'?', b'a'] | [b'a'] => matches!(*borrowed(&unsafe { read::<Slot>(value) }), Mixed::Null),
        // SAFETY: any other `T?` is a pointer, null for none.
        [b'?', ..] => unsafe { read::<usize>(value) == 0 },
        _ => false,
    }
}

/// Whether writing a value of the shape runs no function of the program.
fn is_plain_shape(shape: &[u8]) -> bool {
    matches!(shape, [b'i' | b'f' | b'b' | b's'])
}

struct Encoder {
    out: Vec<u8>,
    flags: u32,
    indent: usize,
    depth: usize,
    level: usize,
    nonfinite_null: bool,
    /// The name of the field a `Secret` is encrypted for, while one that holds it is written.
    seal: Option<&'static [u8]>,
    /// The objects of PHP classes being written, which none of them is written inside again.
    open: Vec<Reference>,
}

impl Encoder {
    fn stored(&mut self, value: &Mixed) -> Result<Mixed, JsonError> {
        match value {
            Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) => Ok(value.clone()),
            Mixed::Array(array) => {
                if array.entries().enumerate().all(|(position, (key, _))| *key == Key::Word(position as i64)) {
                    self.stored_list(array.entries().map(|(_, held)| InPlace(held)))
                } else {
                    self.stored_map(array.entries().map(|(key, held)| (InPlace(key), InPlace(held))), false)
                }
            }
            Mixed::Map(table) => {
                self.stored_map(table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot))), true)
            }
            Mixed::Set(table) => self.stored_list(table.iter().map(|(_, slot)| Mixed::of_slot(slot))),
            Mixed::Object(held) => match std_class::properties(held) {
                Some(properties) => self.stored_map(properties.iter(), false),
                None => self.stored_object(held),
            },
            Mixed::Resource(_) => Err(JsonError::UnsupportedType),
        }
    }

    fn stored_list<V>(&mut self, values: impl Iterator<Item = V>) -> Result<Mixed, JsonError>
    where
        V: Borrow<Mixed>,
    {
        self.deeper()?;
        let mut list = Array::new();
        for value in values {
            list.push(self.stored(value.borrow())?);
        }
        self.level -= 1;

        Ok(Mixed::Array(list))
    }

    /// A `Map` keeps its `int` keys, which a read back into a `Map` of `int` keys needs, where an array's become text.
    fn stored_map<K, V>(&mut self, entries: impl Iterator<Item = (K, V)>, keeps: bool) -> Result<Mixed, JsonError>
    where
        K: Borrow<Key>,
        V: Borrow<Mixed>,
    {
        self.deeper()?;
        let mut map = Keyed::of_mixed();
        for (key, value) in entries {
            let key = match key.borrow() {
                Key::Word(word) if !keeps => {
                    Key::Text(Text::new(itoa::Buffer::new().format(*word).as_bytes().to_vec()))
                }
                text => text.clone(),
            };
            map.put(key, self.stored(value.borrow())?.into_slot());
        }
        self.level -= 1;

        Ok(Mixed::Map(map))
    }

    fn deeper(&mut self) -> Result<(), JsonError> {
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.level += 1;

        Ok(())
    }

    fn stored_object(&mut self, object: &Reference) -> Result<Mixed, JsonError> {
        let Some(class) = object.described() else { return Err(JsonError::UnsupportedType) };
        // SAFETY: compiled code writes `count` fields at `fields`, which are constants.
        let fields = unsafe { std::slice::from_raw_parts(class.fields, class.count) };
        if let Some(writes) = class.writes {
            let given = run(writes, object)?;
            // An object that gives itself writes its own fields.
            if !matches!(&given, Mixed::Object(same) if same.object() == object.object()) {
                return self.stored(&given);
            }
        }
        if class.value == 2 {
            let Some(field) = fields.first() else { return Err(JsonError::UnsupportedType) };
            let sealed = self.sealed(&field_of(object, field)?)?;

            return self.stored_map(std::iter::once(sealed), false);
        }
        if class.value != 0 {
            return match fields.first() {
                Some(field) => self.stored(&field_of(object, field)?),
                None => Err(JsonError::UnsupportedType),
            };
        }
        self.deeper()?;
        let mut map = Keyed::of_mixed();
        if !class.tag_key.get().is_empty() {
            let tag = Mixed::String(Text::new(class.tag.get().to_vec()));
            map.put(Key::Text(Text::new(class.tag_key.get().to_vec())), tag.into_slot());
        }
        for field in fields {
            let value = field_of(object, field)?;
            if field.omits_null != 0 && matches!(value, Mixed::Null) {
                continue;
            }
            let outer = self.seal;
            if !field.path.get().is_empty() {
                self.seal = Some(field.path.get());
            }
            let done = self.stored(&value);
            self.seal = outer;
            map.put(Key::Text(Text::new(field.key.get().to_vec())), done?.into_slot());
        }
        self.level -= 1;

        Ok(Mixed::Map(map))
    }

    fn value(&mut self, value: &Mixed) -> Result<(), JsonError> {
        match value {
            Mixed::Null => self.out.extend_from_slice(b"null"),
            Mixed::Bool(true) => self.out.extend_from_slice(b"true"),
            Mixed::Bool(false) => self.out.extend_from_slice(b"false"),
            Mixed::Int(int) => self.out.extend_from_slice(itoa::Buffer::new().format(*int).as_bytes()),
            Mixed::Float(float) => self.float(*float)?,
            Mixed::String(text) => self.string(text)?,
            Mixed::Array(array) => {
                let listed = self.flags & FORCE_OBJECT == 0;
                // A list's values are read where they are, with no holder of their own.
                if let Some(values) = array.listed() {
                    let entries = values.iter().zip(0..).map(|(value, at)| (Key::Word(at), value));
                    self.entries(listed, values.len(), entries)?;
                } else {
                    let list = listed
                        && array.entries().enumerate().all(|(position, (key, _))| *key == Key::Word(position as i64));
                    let entries = array.entries().map(|(key, value)| (InPlace(key), InPlace(value)));
                    self.entries(list, array.len(), entries)?;
                }
            }
            // A `Map` is an object, and a `Set` an array, whatever they hold.
            Mixed::Map(table) => {
                let entries = table.iter().map(|(key, slot)| (InPlace(key.held()), InPlace(borrowed(slot))));
                self.entries(false, table.len(), entries)?;
            }
            Mixed::Set(table) => {
                let entries = table.iter().map(|(key, slot)| (InPlace(key.held()), InPlace(borrowed(slot))));
                self.entries(self.flags & FORCE_OBJECT == 0, table.len(), entries)?;
            }
            Mixed::Object(held) => self.object(held)?,
            Mixed::Resource(_) => return Err(JsonError::UnsupportedType),
        }

        Ok(())
    }

    fn object(&mut self, held: &Reference) -> Result<(), JsonError> {
        // An object of a class of the program is neither of the two PHP writes by its own rules.
        if held.described().is_some() {
            return self.object_of(held);
        }
        match std_class::properties(held).or_else(|| date_time::array(held)) {
            Some(properties) => self.entries(false, properties.len(), properties.iter()),
            None => self.object_of(held),
        }
    }

    /// Writes the value of the shape at `value` where it is, as [`Encoder::value`] writes what [`boxed`] makes of it.
    ///
    /// # Safety
    ///
    /// As [`boxed`].
    unsafe fn shaped(&mut self, value: *const u8, shape: &[u8]) -> Result<(), JsonError> {
        match shape {
            // SAFETY: the caller's contract above.
            [b'?', ..] if unsafe { is_null(value, shape) } => self.out.extend_from_slice(b"null"),
            // SAFETY: a `T?` that is there starts with its `T`.
            [b'?', held @ ..] => return unsafe { self.shaped(value, held) },
            [b'i', ..] => {
                // SAFETY: an `int` is an `i64`.
                let int = unsafe { read::<i64>(value) };
                self.out.extend_from_slice(itoa::Buffer::new().format(int).as_bytes());
            }
            // SAFETY: a `float` is an `f64`.
            [b'f', ..] => return self.float(unsafe { read::<f64>(value) }),
            // SAFETY: a `string` is a `Text`.
            [b's', ..] => return self.string(&unsafe { read::<ManuallyDrop<Text>>(value) }),
            // A function of the program that an object's writing runs may write the field this is read from, so what holds
            // objects is held until it is written.
            // SAFETY: a value of any type is its two words.
            [b'a', ..] => return self.value(&Mixed::of_slot(&unsafe { read::<Slot>(value) })),
            [b'o', ..] => {
                // SAFETY: an object is a `Reference`.
                let object = unsafe { read::<ManuallyDrop<Reference>>(value) };

                return self.object(&object.hold_for_now());
            }
            [b'L', element @ ..] if self.flags & FORCE_OBJECT == 0 => {
                // SAFETY: a `List` is a `Reference` to its elements.
                let list = unsafe { read::<ManuallyDrop<Reference>>(value) };
                let _held = (!is_plain_shape(element)).then(|| list.hold_for_now());
                // SAFETY: a `List` holds each element as its shape says.
                let (start, count, size) = unsafe { elements(value, element) };
                self.open(b'[')?;
                for index in 0..count {
                    self.next(index);
                    // SAFETY: each index is one the list has.
                    let at = unsafe { start.add(index * size) };
                    // SAFETY: each element has the shape.
                    unsafe { self.shaped(at, element) }?;
                }
                self.close(b']', count);
            }
            [b'M', _, held @ ..] => {
                // SAFETY: a `Map` is a `Keyed`.
                let table = unsafe { read::<ManuallyDrop<Keyed>>(value) };
                // SAFETY: a `Map` is a `Reference` to its entries.
                let object = unsafe { read::<ManuallyDrop<Reference>>(value) };
                let _held = (!is_plain_shape(held)).then(|| object.hold_for_now());
                self.open(b'{')?;
                for (index, (key, slot)) in table.iter().enumerate() {
                    self.next(index);
                    self.name(&key)?;
                    // SAFETY: a slot holds a value of the shape.
                    unsafe { self.shaped(slot.as_ptr().cast(), held) }?;
                }
                self.close(b'}', table.len());
            }
            // SAFETY: the caller's contract above.
            _ => return self.value(&unsafe { boxed(value, shape) }),
        }

        Ok(())
    }

    fn object_of(&mut self, object: &Reference) -> Result<(), JsonError> {
        let Some(class) = object.described() else { return self.declared(object) };
        // A thread of a run reads the description whose functions count atomically.
        let class = if parallel::running() {
            // SAFETY: compiled code writes `shared` as a description of the same class, which is a constant.
            unsafe { &*class.shared }
        } else {
            class
        };
        // SAFETY: compiled code writes `count` fields at `fields`, which are constants.
        let fields = unsafe { std::slice::from_raw_parts(class.fields, class.count) };
        if let Some(writes) = class.writes {
            let given = run(writes, object)?;
            // An object that gives itself writes its own fields.
            if !matches!(&given, Mixed::Object(same) if same.object() == object.object()) {
                return self.value(&given);
            }
        }
        if class.value == 2 {
            let Some(field) = fields.first() else { return Err(JsonError::UnsupportedType) };

            return self.secret(&field_of(object, field)?);
        }
        if class.value != 0 {
            return match fields.first() {
                Some(field) => self.value(&field_of(object, field)?),
                None => Err(JsonError::UnsupportedType),
            };
        }
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.out.push(b'{');
        self.level += 1;
        let mut written = false;
        if !class.tag_key.get().is_empty() {
            self.key(&mut written, class.tag_key.get())?;
            self.string(class.tag.get())?;
        }
        for field in fields {
            // What a function of the program gives is made before anything of it is written.
            let given = field.read.map(|read| run(read, object)).transpose()?;
            let shape = field.shape.get();
            // SAFETY: the offset is of a slot the object has, where no function gives the value.
            let at = unsafe { object.object().cast::<u8>().add(if given.is_some() { 0 } else { field.offset }) };
            let null = || match &given {
                Some(given) => matches!(given, Mixed::Null),
                // SAFETY: the slot holds a value of the field's shape.
                None => unsafe { is_null(at, shape) },
            };
            if field.omits_null != 0 && null() {
                continue;
            }
            self.key(&mut written, field.key.get())?;
            let outer = self.seal;
            if !field.path.get().is_empty() {
                self.seal = Some(field.path.get());
            }
            let done = match &given {
                Some(given) => self.value(given),
                // SAFETY: as above.
                None => unsafe { self.shaped(at, shape) },
            };
            self.seal = outer;
            done?;
        }
        self.level -= 1;
        if written {
            self.line();
        }
        self.out.push(b'}');

        Ok(())
    }

    /// Writes `{"encrypted": …}` for a `Secret` of `value`, encrypted for the field being written.
    fn secret(&mut self, value: &Mixed) -> Result<(), JsonError> {
        let entry = self.sealed(value)?;

        self.entries(false, 1, std::iter::once(entry))
    }

    /// The one entry a `Secret` of `value` stores.
    fn sealed(&self, value: &Mixed) -> Result<(Key, Mixed), JsonError> {
        let field = self.seal.ok_or(JsonError::Secret(Refusal::Outside))?;
        let flags = UNESCAPED_SLASHES | UNESCAPED_UNICODE | PRESERVE_ZERO_FRACTION;
        let out = Vec::with_capacity(128);
        let seal = self.seal;
        let mut stored =
            Encoder { out, flags, indent: 0, depth: DEPTH, level: 0, nonfinite_null: true, seal, open: Vec::new() };
        stored.value(value)?;
        let sealed = secret::encrypt(&stored.out, field).map_err(JsonError::Secret)?;

        Ok((Key::Text(Text::new(b"encrypted".to_vec())), Mixed::String(Text::new(sealed))))
    }

    /// PHP's `json_encode` of an object of a PHP class: what its `jsonSerialize` gives, the value of a backed enum's
    /// case, or its public properties.
    fn declared(&mut self, object: &Reference) -> Result<(), JsonError> {
        if self.open.iter().any(|held| held.same(object)) {
            return Err(JsonError::Recursion);
        }
        self.open.push(object.clone());
        let value = Mixed::Object(object.clone());
        let written = self.open_object(object, &value);
        self.open.pop();

        written
    }

    fn open_object(&mut self, object: &Reference, value: &Mixed) -> Result<(), JsonError> {
        if names::is_a(value, b"JsonSerializable") {
            let class = names::class_of(value, b"");
            let given = names::invoke_method(b"jsonSerialize", vec![value.clone()], &class);
            // An object that gives itself writes its properties.
            if !matches!(&given, Mixed::Object(same) if same.object() == object.object()) {
                return self.value(&given);
            }
        }
        let shape = var::shape(object);
        if names::is_a(value, b"UnitEnum") {
            let properties = shape.map_or_else(Vec::new, |shape| shape.properties);
            let backed = properties.into_iter().find(|held| held.name == b"value");

            return backed.map_or(Err(JsonError::NonBackedEnum), |held| self.value(&held.value));
        }
        // A closure and a generator have no property to write.
        let properties = shape.map_or_else(Vec::new, |shape| shape.properties);
        let public: Vec<(Key, Mixed)> = properties
            .into_iter()
            .filter(|held| held.visibility == Visibility::Public)
            .map(|held| (key_of(&Text::new(held.name)), held.value))
            .collect();

        self.entries(false, public.len(), public.into_iter())
    }

    /// Starts the member of a JSON object under `key`.
    fn key(&mut self, written: &mut bool, key: &[u8]) -> Result<(), JsonError> {
        if *written {
            self.out.push(b',');
        }
        *written = true;
        self.line();
        self.string(key)?;
        self.out.push(b':');
        if self.indent > 0 {
            self.out.push(b' ');
        }

        Ok(())
    }

    fn float(&mut self, float: f64) -> Result<(), JsonError> {
        if !float.is_finite() {
            if self.nonfinite_null {
                self.out.extend_from_slice(b"null");

                return Ok(());
            }

            return Err(JsonError::InfOrNan);
        }
        // In this range the shortest digits are the plain decimal PHP writes.
        if (1e-4..1e15).contains(&float.abs()) {
            let mut short = [0; 24];
            let mut buffer = zmij::Buffer::new();
            let written = match number::short_decimal(float, &mut short) {
                Some(written) => written,
                None => buffer.format_finite(float).as_bytes(),
            };
            let kept = if self.flags & PRESERVE_ZERO_FRACTION == 0 {
                written.strip_suffix(b".0").unwrap_or(written)
            } else {
                written
            };
            self.out.extend_from_slice(kept);

            return Ok(());
        }
        let written = number::float_text(float, None);
        let whole = !written.contains(&b'.');
        match written.iter().position(|&byte| byte == b'E') {
            Some(at) => {
                self.out.extend_from_slice(&written[..at]);
                self.out.push(b'e');
                self.out.extend_from_slice(&written[at + 1..]);
            }
            None => {
                self.out.extend_from_slice(&written);
                if whole && self.flags & PRESERVE_ZERO_FRACTION != 0 {
                    self.out.extend_from_slice(b".0");
                }
            }
        }

        Ok(())
    }

    fn entries<Name, Held>(
        &mut self,
        list: bool,
        count: usize,
        entries: impl Iterator<Item = (Name, Held)>,
    ) -> Result<(), JsonError>
    where
        Name: Borrow<Key>,
        Held: Borrow<Mixed>,
    {
        let (open, close) = if list { (b'[', b']') } else { (b'{', b'}') };
        self.open(open)?;
        for (position, (key, value)) in entries.enumerate() {
            self.next(position);
            if !list {
                self.name(key.borrow())?;
            }
            self.value(value.borrow())?;
        }
        self.close(close, count);

        Ok(())
    }

    /// Starts an array or an object.
    fn open(&mut self, with: u8) -> Result<(), JsonError> {
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.level += 1;
        self.out.push(with);

        Ok(())
    }

    /// Goes on to the entry at `position`.
    fn next(&mut self, position: usize) {
        if position > 0 {
            self.out.push(b',');
        }
        self.line();
    }

    /// Ends the array or the object of `count` entries.
    fn close(&mut self, with: u8, count: usize) {
        self.level -= 1;
        if count > 0 {
            self.line();
        }
        self.out.push(with);
    }

    /// Writes the key of an entry of an object.
    fn name(&mut self, key: &Key) -> Result<(), JsonError> {
        match key {
            Key::Word(word) => {
                self.out.push(b'"');
                self.out.extend_from_slice(itoa::Buffer::new().format(*word).as_bytes());
                self.out.push(b'"');
            }
            Key::Text(text) => self.string(text)?,
            Key::Object(_) => no_object_key(),
        }
        self.out.push(b':');
        if self.indent > 0 {
            self.out.push(b' ');
        }

        Ok(())
    }

    fn line(&mut self) {
        if self.indent > 0 {
            self.out.push(b'\n');
            self.out.resize(self.out.len() + self.indent * self.level, b' ');
        }
    }

    /// Writes `text` in quotes where it is short and every byte stands as it is, and says whether it did.
    fn short(&mut self, text: &[u8]) -> bool {
        if text.len() > SHORT {
            return false;
        }
        self.out.reserve(SHORT + 2);
        let Some(room) = self.out.spare_capacity_mut().first_chunk_mut::<{ SHORT + 2 }>() else { return false };
        room[0].write(b'"');
        let mut plain = true;
        let (held, rest) = room[1..].split_at_mut(text.len());
        for (at, &byte) in held.iter_mut().zip(text) {
            at.write(byte);
            plain &= PLAIN[usize::from(byte)];
        }
        rest[0].write(b'"');
        if plain {
            // SAFETY: both quotes and each byte between them are written above.
            unsafe { self.out.set_len(self.out.len() + text.len() + 2) };
        }

        plain
    }

    fn string(&mut self, text: &[u8]) -> Result<(), JsonError> {
        if self.short(text) {
            return Ok(());
        }
        if is_plain(text) {
            self.out.push(b'"');
            self.out.extend_from_slice(text);
            self.out.push(b'"');

            return Ok(());
        }
        let text = std::str::from_utf8(text).map_err(|_| JsonError::Utf8)?.as_bytes();
        self.out.push(b'"');
        let mut written = 0;
        let mut at = 0;
        while at < text.len() {
            let byte = text[at];
            if PLAIN[usize::from(byte)] {
                at += 1;
                continue;
            }
            let size = match byte {
                0x00..=0x7F => 1,
                0xC0..=0xDF => 2,
                0xE0..=0xEF => 3,
                _ => 4,
            };
            let terminator = matches!(text.get(at..at + 3), Some([0xE2, 0x80, 0xA8 | 0xA9]));
            let kept = match byte {
                b'/' => self.flags & UNESCAPED_SLASHES != 0,
                b'<' | b'>' => self.flags & HEX_TAG == 0,
                b'&' => self.flags & HEX_AMP == 0,
                b'\'' => self.flags & HEX_APOS == 0,
                0x80.. => {
                    self.flags & UNESCAPED_UNICODE != 0 && (!terminator || self.flags & UNESCAPED_LINE_TERMINATORS != 0)
                }
                _ => false,
            };
            if !kept {
                self.out.extend_from_slice(&text[written..at]);
                self.escape(&text[at..at + size]);
                written = at + size;
            }
            at += size;
        }
        self.out.extend_from_slice(&text[written..]);
        self.out.push(b'"');

        Ok(())
    }

    /// Writes the escape of the one character `bytes` holds.
    fn escape(&mut self, bytes: &[u8]) {
        match bytes {
            [b'"'] if self.flags & HEX_QUOT == 0 => self.out.extend_from_slice(b"\\\""),
            [b'\\'] => self.out.extend_from_slice(b"\\\\"),
            [b'/'] => self.out.extend_from_slice(b"\\/"),
            [0x08] => self.out.extend_from_slice(b"\\b"),
            [0x0C] => self.out.extend_from_slice(b"\\f"),
            [b'\n'] => self.out.extend_from_slice(b"\\n"),
            [b'\r'] => self.out.extend_from_slice(b"\\r"),
            [b'\t'] => self.out.extend_from_slice(b"\\t"),
            [byte @ 0..=0x7F] => {
                // PHP writes the flags' escapes in capital hex and the control characters' in small.
                let digits = if *byte < 0x20 { b"0123456789abcdef" } else { b"0123456789ABCDEF" };
                self.unit(u16::from(*byte), digits);
            }
            _ => {
                for unit in std::str::from_utf8(bytes).unwrap_or_default().encode_utf16() {
                    self.unit(unit, b"0123456789abcdef");
                }
            }
        }
    }

    fn unit(&mut self, unit: u16, digits: &[u8; 16]) {
        self.out.extend_from_slice(b"\\u");
        for shift in [12, 8, 4, 0] {
            self.out.push(digits[usize::from((unit >> shift) & 0xF)]);
        }
    }
}

/// The bytes of a text that is written as it is checked.
const SHORT: usize = 30;

/// Whether a JSON string holds every byte of `text` as it is. It reads the bytes 16 at a time, with no branch in them.
fn is_plain(text: &[u8]) -> bool {
    let (runs, rest) = text.as_chunks::<16>();
    let kept = |byte: u8| {
        (0x20..0x80).contains(&byte)
            && !matches!(byte, b'&' | b'\'')
            && !matches!(byte, b'<' | b'>')
            && byte != b'"'
            && byte != b'/'
            && byte != b'\\'
    };

    runs.iter().all(|run| run.iter().fold(true, |plain, &byte| plain & kept(byte)))
        && rest.iter().all(|&byte| PLAIN[usize::from(byte)])
}

/// The bytes a JSON string holds as they are under every flag.
const PLAIN: [bool; 256] = {
    let mut plain = [false; 256];
    let mut byte = 0x20;
    while byte < 0x80 {
        plain[byte] = !matches!(byte as u8, b'"' | b'\\' | b'/' | b'<' | b'>' | b'&' | b'\'');
        byte += 1;
    }

    plain
};

/// The bytes of a string a decoder passes over.
const UNREAD: [bool; 256] = {
    let mut unread = [false; 256];
    let mut byte = 0x20;
    while byte < 0x80 {
        unread[byte] = !matches!(byte as u8, b'"' | b'\\');
        byte += 1;
    }

    unread
};

/// The float of `number` with its last `decimals` digits after the point.
#[allow(clippy::float_arithmetic, reason = "the division rounds as reading the decimal does")]
fn decimal(number: u64, decimals: usize, negative: bool) -> f64 {
    let size = number as f64 / POWERS[decimals];

    if negative { -size } else { size }
}

/// The powers of ten that divide the 18 digits a number is read from.
const POWERS: [f64; 19] =
    [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18];

/// PHP's `json_decode` of `json` with its objects as arrays, nested no deeper than `depth`.
///
/// # Errors
///
/// Returns the error where PHP returns null with `json_last_error` set.
pub fn json_decode(json: &[u8], depth: usize) -> Result<Mixed, JsonError> {
    Decoder::<true>::new(json, depth).document()
}

/// PHP's `json_decode` of `json` with each object a `stdClass`, nested no deeper than `depth`.
///
/// # Errors
///
/// As [`json_decode`].
pub(crate) fn json_decode_objects(json: &[u8], depth: usize) -> Result<Mixed, JsonError> {
    Decoder::<true> { objects: true, ..Decoder::new(json, depth) }.document()
}

/// What `Json.parse` reads of `json`, spec section 22: as [`json_decode`] reads it, but an empty object is an empty
/// `Map`.
///
/// # Errors
///
/// As [`json_decode`].
pub(crate) fn json_read(json: &[u8]) -> Result<Mixed, JsonError> {
    Decoder::<true> { maps: true, ..Decoder::new(json, DEPTH) }.document()
}

/// PHP's `json_validate` of `json`, nested no deeper than `depth`.
#[must_use]
pub fn json_validate(json: &[u8], depth: usize) -> bool {
    checked(json, depth).is_ok()
}

/// The error `json_decode` of `json` would give, found with no value built.
pub(crate) fn checked(json: &[u8], depth: usize) -> Result<(), JsonError> {
    Decoder::<false>::new(json, depth).document().map(drop)
}

/// A decoder that keeps no value only checks the document, and answers null.
struct Decoder<'json, const KEEP: bool> {
    json: &'json [u8],
    at: usize,
    depth: usize,
    level: usize,
    maps: bool,
    objects: bool,
    /// The keys read last, each where [`Decoder::known_key`] looks for it, as most objects have the keys of others.
    keys: Vec<Option<Key>>,
    /// The entries of the objects being read, those of the innermost one last.
    entries: Vec<(Key, Mixed)>,
}

/// How many keys a decoder keeps, a power of two.
const KEYS: usize = 64;

/// The most keys of an object whose entries are compared with each other, and not looked up one by one.
const FEW: usize = 8;

/// The bytes of a JSON string: those of the document itself, or a text with its escapes read.
enum Spelled<'json> {
    Same { bytes: &'json [u8], ascii: bool },
    Changed(Vec<u8>),
}

impl<'json, const KEEP: bool> Decoder<'json, KEEP> {
    fn new(json: &'json [u8], depth: usize) -> Self {
        Self { json, at: 0, depth, level: 0, maps: false, objects: false, keys: Vec::new(), entries: Vec::new() }
    }

    fn document(&mut self) -> Result<Mixed, JsonError> {
        let value = self.value()?;
        self.space()?;
        if self.at < self.json.len() {
            return Err(self.unexpected());
        }

        Ok(value)
    }

    fn space(&mut self) -> Result<(), JsonError> {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.json.get(self.at) {
            self.at += 1;
        }

        Ok(())
    }

    /// What PHP's scanner answers for a byte no token starts with here.
    fn unexpected(&self) -> JsonError {
        match self.json.get(self.at) {
            Some(0..0x20) => JsonError::ControlCharacter,
            Some(0x80..) if self.character().is_none() => JsonError::Utf8,
            _ => JsonError::Syntax,
        }
    }

    /// The bytes of the UTF-8 character at `at`, or `None` where there is none.
    fn character(&self) -> Option<usize> {
        let rest = &self.json[self.at..];
        let size = match rest.first()? {
            0x00..=0x7F => 1,
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return None,
        };

        std::str::from_utf8(rest.get(..size)?).ok().map(|_| size)
    }

    fn expect(&mut self, byte: u8) -> Result<(), JsonError> {
        self.space()?;
        if self.json.get(self.at) != Some(&byte) {
            return Err(self.unexpected());
        }
        self.at += 1;

        Ok(())
    }

    /// Whether the next token is `byte`, which is then read.
    fn takes(&mut self, byte: u8) -> Result<bool, JsonError> {
        self.space()?;
        let found = self.json.get(self.at) == Some(&byte);
        self.at += usize::from(found);

        Ok(found)
    }

    fn value(&mut self) -> Result<Mixed, JsonError> {
        self.space()?;
        match self.json.get(self.at) {
            Some(b'"') => {
                let read = self.string()?;
                if !KEEP {
                    return Ok(Mixed::Null);
                }

                Ok(Mixed::String(match read {
                    Spelled::Same { bytes, ascii } => Text::of_json(bytes, ascii),
                    Spelled::Changed(bytes) => Text::new(bytes),
                }))
            }
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(b'[') => self.list(),
            Some(b'{') => self.object(),
            _ => {
                for (word, value) in
                    [(&b"null"[..], Mixed::Null), (b"true", Mixed::Bool(true)), (b"false", Mixed::Bool(false))]
                {
                    if self.json[self.at..].starts_with(word) {
                        self.at += word.len();

                        return Ok(value);
                    }
                }

                Err(self.unexpected())
            }
        }
    }

    fn enter(&mut self) -> Result<(), JsonError> {
        self.at += 1;
        self.level += 1;

        if self.level >= self.depth { Err(JsonError::Depth) } else { Ok(()) }
    }

    fn list(&mut self) -> Result<Mixed, JsonError> {
        self.enter()?;
        let mut values = Vec::new();
        if !self.takes(b']')? {
            loop {
                let value = self.value()?;
                if KEEP {
                    values.push(value);
                }
                if !self.takes(b',')? {
                    self.expect(b']')?;
                    break;
                }
            }
        }
        self.level -= 1;

        Ok(if KEEP { Mixed::Array(Array::from(values)) } else { Mixed::Null })
    }

    /// The key of the string that starts at `at`.
    fn key(&mut self) -> Result<Key, JsonError> {
        let bytes = match self.string()? {
            Spelled::Same { bytes, .. } if KEEP => bytes,
            Spelled::Changed(bytes) => return Ok(key_of(&Text::new(bytes))),
            Spelled::Same { .. } => return Ok(Key::Word(0)),
        };
        if self.keys.is_empty() {
            self.keys = vec![None; KEYS];
        }
        let end = |byte: Option<&u8>| byte.copied().map_or(0, usize::from);
        let place = (bytes.len() + end(bytes.first()) * 5 + end(bytes.last()) * 17) % KEYS;
        let known = &mut self.keys[place];
        match known {
            Some(Key::Text(text)) if **text == *bytes => {}
            _ => *known = Some(key_of(&Text::copied(bytes))),
        }

        known.clone().ok_or(JsonError::Syntax)
    }

    /// The array of the entries past `from`, where the last of those with one key counts, as PHP's does.
    fn keyed(&mut self, from: usize) -> Array {
        let entries = &self.entries[from..];
        let twice = |(at, (key, _)): (usize, &(Key, Mixed))| entries[..at].iter().any(|(before, _)| before == key);
        if entries.len() <= FEW && !entries.iter().enumerate().any(twice) {
            return Array::distinct_of(self.entries.drain(from..));
        }
        let mut array = Array::new();
        for (key, value) in self.entries.drain(from..) {
            array.insert(key, value);
        }

        array
    }

    fn object(&mut self) -> Result<Mixed, JsonError> {
        self.enter()?;
        let from = self.entries.len();
        if !self.takes(b'}')? {
            loop {
                self.space()?;
                if self.json.get(self.at) != Some(&b'"') {
                    return Err(self.unexpected());
                }
                let key = self.key()?;
                self.expect(b':')?;
                let value = self.value()?;
                if KEEP {
                    self.entries.push((key, value));
                }
                if !self.takes(b',')? {
                    self.expect(b'}')?;
                    break;
                }
            }
        }
        self.level -= 1;
        if !KEEP {
            return Ok(Mixed::Null);
        }
        if self.maps && self.entries.len() == from {
            return Ok(Mixed::Map(Keyed::of_mixed()));
        }
        let array = Mixed::Array(self.keyed(from));

        Ok(if self.objects { std_class::to_object(&array) } else { array })
    }

    /// Reads digits onto `number`, and gives how many. `number` is right while all of them are 19 at most.
    fn digits(&mut self, number: &mut u64) -> usize {
        let from = self.at;
        while let Some(digit) = self.json.get(self.at).map(|byte| byte.wrapping_sub(b'0')).filter(|digit| *digit < 10) {
            *number = number.wrapping_mul(10).wrapping_add(u64::from(digit));
            self.at += 1;
        }

        self.at - from
    }

    fn number(&mut self) -> Result<Mixed, JsonError> {
        let from = self.at;
        let negative = self.json[self.at] == b'-';
        self.at += usize::from(negative);
        let mut number = 0;
        let mut whole = 1;
        if self.json.get(self.at) == Some(&b'0') {
            self.at += 1;
        } else {
            whole = self.digits(&mut number);
            if whole == 0 {
                return Err(JsonError::Syntax);
            }
        }
        let mut float = false;
        let mut decimals = 0;
        if self.json.get(self.at) == Some(&b'.') && self.json.get(self.at + 1).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
            decimals = self.digits(&mut number);
            float = true;
        }
        let mut exponent = false;
        if matches!(self.json.get(self.at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.json.get(self.at + 1), Some(b'+' | b'-')));
            if self.json.get(self.at + 1 + sign).is_some_and(u8::is_ascii_digit) {
                self.at += 1 + sign;
                self.digits(&mut 0);
                float = true;
                exponent = true;
            }
        }
        if !KEEP {
            return Ok(Mixed::Null);
        }
        // 18 digits fit an `int`. A number below 2^53 and a power of ten up to 10^22 are floats, so what the one
        // divided by the other rounds to is the float nearest to the number.
        if !float && whole <= 18 {
            return Ok(Mixed::Int(if negative { -number.cast_signed() } else { number.cast_signed() }));
        }
        if !exponent && whole + decimals <= 18 && number < 1 << 53 {
            return Ok(Mixed::Float(decimal(number, decimals, negative)));
        }
        let written = std::str::from_utf8(&self.json[from..self.at]).map_err(|_| JsonError::Syntax)?;
        if !float && let Ok(int) = written.parse() {
            return Ok(Mixed::Int(int));
        }

        written.parse().map(Mixed::Float).map_err(|_| JsonError::Syntax)
    }

    /// The bytes of the string that starts at `at`.
    fn string(&mut self) -> Result<Spelled<'json>, JsonError> {
        self.at += 1;
        let mut out = Vec::new();
        let mut ascii = true;
        let mut written = self.at;
        loop {
            let Some(&byte) = self.json.get(self.at) else {
                return Err(JsonError::ControlCharacter);
            };
            match byte {
                b'"' => break,
                b'\\' => {
                    out.extend_from_slice(&self.json[written..self.at]);
                    self.escape(&mut out)?;
                    written = self.at;
                }
                0..0x20 => return Err(JsonError::ControlCharacter),
                0x20..0x80 => {
                    // The run of bytes that need no look of their own.
                    let rest = &self.json[self.at..];
                    let run = rest.iter().position(|&byte| !UNREAD[usize::from(byte)]);
                    self.at += run.unwrap_or(rest.len());
                }
                _ => {
                    ascii = false;
                    self.at += self.character().ok_or(JsonError::Utf8)?;
                }
            }
        }
        let bytes = &self.json[written..self.at];
        self.at += 1;
        if !KEEP || out.is_empty() {
            return Ok(Spelled::Same { bytes, ascii });
        }
        out.extend_from_slice(bytes);

        Ok(Spelled::Changed(out))
    }

    fn hex(&self, from: usize) -> Option<u32> {
        let digits = self.json.get(from..from + 4)?;

        digits.iter().try_fold(0, |unit, &digit| Some(unit * 16 + char::from(digit).to_digit(16)?))
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), JsonError> {
        let byte = match self.json.get(self.at + 1) {
            Some(&byte @ (b'"' | b'\\' | b'/')) => byte,
            Some(b'b') => 0x08,
            Some(b'f') => 0x0C,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => {
                let mut code = self.hex(self.at + 2).ok_or(JsonError::Syntax)?;
                self.at += 6;
                if (0xD800..0xDC00).contains(&code) && self.json[self.at..].starts_with(b"\\u") {
                    let low = self.hex(self.at + 2).ok_or(JsonError::Syntax)?;
                    if (0xDC00..0xE000).contains(&low) {
                        code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                        self.at += 6;
                    }
                }
                let character = char::from_u32(code).ok_or(JsonError::Utf16)?;
                out.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());

                return Ok(());
            }
            _ => return Err(JsonError::Syntax),
        };
        out.push(byte);
        self.at += 2;

        Ok(())
    }
}
