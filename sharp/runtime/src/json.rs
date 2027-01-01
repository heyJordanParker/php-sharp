//! ext/json's `json_encode` and `json_decode`, with objects decoded as arrays.

#![expect(clippy::multiple_unsafe_ops_per_block, reason = "the parts of one read or copy are safe for one reason")]

mod typed;

use crate::value::no_object_key;
use crate::value::push_int;
use std::borrow::Borrow;
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::ptr;
use std::rc::Rc;

use foldhash::fast::RandomState;

use crate::any::boxed;
use crate::classes::std_class;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::names;
use crate::names::Visibility;
use crate::number;
use crate::parallel;
use crate::record::elements;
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
            JsonError::UnsupportedType | JsonError::Secret(_) => 8,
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
    let mut encoder = Encoder {
        out,
        flags,
        indent,
        depth,
        level: 0,
        nonfinite_null: false,
        seal: None,
        open: Vec::new(),
        keys: Vec::new(),
        last: None,
    };
    encoder.value(value)?;

    Ok(encoder.out)
}

/// What `Sharp.Encoding.Json.encode` writes: `json_encode` with `flags`, a NaN or infinite float as null, and each
/// nested value on its own line, `indent` spaces deeper than its parent, when `indent` is above 0.
pub(crate) fn json_written(value: &Mixed, flags: u32, indent: usize) -> Result<Vec<u8>, JsonError> {
    let mut encoder = Encoder::of_library(flags, indent);
    encoder.value(value)?;

    Ok(encoder.out)
}

/// [`json_written`] of the value of the shape at `at`, which it reads where it lies.
///
/// # Safety
///
/// As [`boxed`].
pub(crate) unsafe fn json_of_held(
    at: *const u8,
    shape: &[u8],
    flags: u32,
    indent: usize,
) -> Result<Vec<u8>, JsonError> {
    let mut encoder = Encoder::of_library(flags, indent);
    // SAFETY: the caller's contract above.
    unsafe { encoder.shaped(at, shape) }?;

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
        keys: Vec::new(),
        last: None,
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
        keys: Vec::new(),
        last: None,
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

/// The keys of a class's fields as they are written, each with what follows it.
type Keys = Rc<[Box<[u8]>]>;

/// The fields of a class whose objects are written field by field with nothing left out.
type Members = Rc<[PlainMember]>;

thread_local! {
    /// The fields of each class the thread wrote an object of, by the flags they were written with. A class's description
    /// is a constant of the program.
    static MEMBERS: RefCell<HashMap<(*const Described, u32), Option<Members>, RandomState>> = RefCell::default();
}

struct PlainMember {
    /// What stands before the value: the `{` or the `,`, and the key with its `:`.
    before: Box<[u8]>,
    offset: usize,
    kind: MemberKind,
}

#[derive(Clone, Copy)]
enum MemberKind {
    Int,
    Float,
    Text,
    Other(&'static [u8]),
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
    /// Each class an object of was written, with its fields' keys as they are written.
    keys: Vec<(*const Described, Keys)>,
    /// The class an object of was written last, with its fields where they are all plain.
    last: Option<(*const Described, Option<Members>)>,
}

impl Encoder {
    fn of_library(flags: u32, indent: usize) -> Self {
        Self {
            out: Vec::with_capacity(128),
            flags,
            indent,
            depth: DEPTH,
            level: 0,
            nonfinite_null: true,
            seal: None,
            open: Vec::new(),
            keys: Vec::new(),
            last: None,
        }
    }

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
            Mixed::Int(int) => self.int(*int),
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
                let entries = table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)));
                self.entries(false, table.len(), entries)?;
            }
            Mixed::Set(table) => {
                let entries = table.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)));
                self.entries(self.flags & FORCE_OBJECT == 0, table.len(), entries)?;
            }
            Mixed::Object(held) => self.object(held)?,
            Mixed::Resource(_) => return Err(JsonError::UnsupportedType),
        }

        Ok(())
    }

    fn object(&mut self, object: &Reference) -> Result<(), JsonError> {
        if object.described().is_some() {
            return self.object_of(object);
        }
        match std_class::properties(object).or_else(|| names::date(object)) {
            Some(properties) => self.entries(false, properties.len(), properties.iter()),
            None => self.object_of(object),
        }
    }

    /// Writes the value of the shape at `at` where it lies, as [`Encoder::value`] writes what [`boxed`] makes of it.
    ///
    /// # Safety
    ///
    /// As [`boxed`].
    #[expect(clippy::cast_ptr_alignment, reason = "the shape says that a value of the type is there")]
    unsafe fn shaped(&mut self, at: *const u8, shape: &[u8]) -> Result<(), JsonError> {
        match shape {
            [b'?', held @ (b'i' | b'f' | b'b')] => {
                // SAFETY: the flag follows the value, and is one byte.
                let there = unsafe { at.add(if *held == b'b' { 1 } else { 8 }).read() } != 0;
                if there {
                    // SAFETY: the value starts the `T?`.
                    return unsafe { self.shaped(at, std::slice::from_ref(held)) };
                }
                put(&mut self.out, b"null");
            }
            [b'?', b's' | b'o' | b'L', ..] => {
                // SAFETY: a counted `T?` is the pointer a `T` is, null for none.
                if unsafe { at.cast::<usize>().read() } != 0 {
                    // SAFETY: as above.
                    return unsafe { self.shaped(at, &shape[1..]) };
                }
                put(&mut self.out, b"null");
            }
            // SAFETY: an `int` is an `i64`.
            [b'i'] => self.int(unsafe { at.cast::<i64>().read() }),
            // SAFETY: a `float` is an `f64`.
            [b'f'] => self.float(unsafe { at.cast::<f64>().read() })?,
            // SAFETY: a `bool` is one byte.
            [b'b'] => put(&mut self.out, if unsafe { at.read() } != 0 { b"true" } else { b"false" }),
            // SAFETY: a `string` is a `Text`, which the caller holds.
            [b's'] => self.string(&unsafe { at.cast::<ManuallyDrop<Text>>().read() })?,
            // SAFETY: an object is a `Reference`, which the caller holds.
            [b'o'] => self.object(&*unsafe { at.cast::<ManuallyDrop<Reference>>().read() })?,
            [b'L', element @ ..] => {
                // SAFETY: a `List` holds each element as its shape says.
                let (start, count, size) = unsafe { elements(at, element) };
                if self.flags & FORCE_OBJECT != 0 {
                    // SAFETY: as above.
                    return self.value(&unsafe { boxed(at, shape) });
                }
                if self.level >= self.depth {
                    return Err(JsonError::Depth);
                }
                self.out.push(b'[');
                if count > 0 {
                    self.level += 1;
                    for index in 0..count {
                        if index > 0 {
                            self.out.push(b',');
                        }
                        self.line();
                        // SAFETY: the list has an element at the index.
                        unsafe { self.shaped(start.add(index * size), element) }?;
                    }
                    self.level -= 1;
                    self.line();
                }
                self.out.push(b']');
            }
            // A `bool?` has its flag elsewhere in a table than in an object.
            [b'M', _, value @ ..] if value != b"?b" => {
                // SAFETY: a `Map` is a `Keyed`, which the caller holds.
                let table = unsafe { at.cast::<ManuallyDrop<Keyed>>().read() };
                let entries = table.iter().map(|(key, slot)| (InPlace(key.held()), slot));
                // SAFETY: each slot holds a value of the shape.
                self.members(entries, table.len(), |encoder, slot| unsafe {
                    encoder.shaped(slot.as_ptr().cast(), value)
                })?;
            }
            // SAFETY: the caller's contract above.
            _ => return self.value(&unsafe { boxed(at, shape) }),
        }

        Ok(())
    }

    fn int(&mut self, int: i64) {
        push_int(&mut self.out, int);
    }

    /// The keys of the class's fields as they are written, each with what follows it.
    fn keys_of(&mut self, class: &Described, fields: &[DescribedField]) -> Result<Keys, JsonError> {
        if let Some((_, keys)) = self.keys.iter().find(|(known, _)| ptr::eq(*known, class)) {
            return Ok(Rc::clone(keys));
        }
        let out = std::mem::take(&mut self.out);
        let mut keys = Vec::with_capacity(fields.len());
        for field in fields {
            self.out.clear();
            self.string(field.key.get())?;
            self.out.extend_from_slice(if self.indent > 0 { b": " } else { b":" });
            keys.push(self.out.as_slice().into());
        }
        self.out = out;
        let keys: Keys = keys.into();
        self.keys.push((class, Rc::clone(&keys)));

        Ok(keys)
    }

    /// The fields of the class, where each is written as it lies and nothing is written beside them.
    fn plain_members(&mut self, class: &'static Described) -> Result<Option<Members>, JsonError> {
        if self.indent > 0 {
            return Ok(None);
        }
        if let Some((last, members)) = &self.last
            && ptr::eq(*last, class)
        {
            return Ok(members.clone());
        }
        let known = MEMBERS.with_borrow(|known| known.get(&(ptr::from_ref(class), self.flags)).cloned());
        let members = match known {
            Some(members) => members,
            None => self.members_of(class)?,
        };
        self.last = Some((class, members.clone()));

        Ok(members)
    }

    /// Works out what [`Self::plain_members`] gives, and keeps it for the thread.
    fn members_of(&mut self, class: &'static Described) -> Result<Option<Members>, JsonError> {
        // SAFETY: compiled code writes `count` fields at `fields`, which are constants.
        let fields = unsafe { std::slice::from_raw_parts(class.fields, class.count) };
        let is_plain = class.writes.is_none() && class.value == 0 && class.tag_key.get().is_empty();
        let are_plain =
            |field: &DescribedField| field.read.is_none() && field.omits_null == 0 && field.path.length == 0;
        let members = if is_plain && !fields.is_empty() && fields.iter().all(are_plain) {
            let keys = self.keys_of(class, fields)?;
            let members = fields.iter().zip(&*keys).enumerate().map(|(at, (field, key))| PlainMember {
                before: [if at == 0 { b"{" } else { b"," }, &**key].concat().into(),
                offset: field.offset,
                kind: match field.shape.get() {
                    b"i" => MemberKind::Int,
                    b"f" => MemberKind::Float,
                    b"s" => MemberKind::Text,
                    shape => MemberKind::Other(shape),
                },
            });

            Some(members.collect())
        } else {
            None
        };
        MEMBERS.with_borrow_mut(|known| known.insert((ptr::from_ref(class), self.flags), members.clone()));

        Ok(members)
    }

    /// Writes the fields of the object, whose class has these.
    #[expect(clippy::cast_ptr_alignment, reason = "the shape says that a value of the type is there")]
    fn plain_object(&mut self, object: &Reference, members: &[PlainMember]) -> Result<(), JsonError> {
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.level += 1;
        for member in members {
            put(&mut self.out, &member.before);
            // SAFETY: the offset is of a slot the object has, which holds a value of the field's shape.
            unsafe {
                let at = object.object().cast::<u8>().add(member.offset);
                match member.kind {
                    MemberKind::Int => self.int(at.cast::<i64>().read()),
                    MemberKind::Float => self.float(at.cast::<f64>().read())?,
                    MemberKind::Text => self.string(&at.cast::<ManuallyDrop<Text>>().read())?,
                    MemberKind::Other(shape) => self.shaped(at, shape)?,
                }
            }
        }
        self.level -= 1;
        self.out.push(b'}');

        Ok(())
    }

    fn object_of(&mut self, object: &Reference) -> Result<(), JsonError> {
        let Some(class) = object.described() else { return self.declared(object) };
        if let Some(members) = self.plain_members(class)? {
            return self.plain_object(object, &members);
        }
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
        let keys = self.keys_of(class, fields)?;
        for (field, key) in fields.iter().zip(&*keys) {
            if field.read.is_none() && field.omits_null == 0 && field.path.length == 0 {
                self.next(&mut written, key);
                // SAFETY: the offset is of a slot the object has, which holds a value of the field's shape.
                unsafe { self.shaped(object.object().cast::<u8>().add(field.offset), field.shape.get()) }?;
                continue;
            }
            let value = field_of(object, field)?;
            if field.omits_null != 0 && matches!(value, Mixed::Null) {
                continue;
            }
            self.next(&mut written, key);
            let outer = self.seal;
            if !field.path.get().is_empty() {
                self.seal = Some(field.path.get());
            }
            let done = self.value(&value);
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
        let mut stored = Encoder {
            out,
            flags,
            indent: 0,
            depth: DEPTH,
            level: 0,
            nonfinite_null: true,
            seal,
            open: Vec::new(),
            keys: Vec::new(),
            last: None,
        };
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
            let given = names::answer(b"jsonSerialize", value);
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

    /// Starts the member of a JSON object under `key`, which is written with what follows it.
    fn next(&mut self, written: &mut bool, key: &[u8]) {
        if *written {
            self.out.push(b',');
        }
        *written = true;
        self.line();
        put(&mut self.out, key);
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
            let mut buffer = zmij::Buffer::new();
            let written = buffer.format_finite(float).as_bytes();
            let kept = if self.flags & PRESERVE_ZERO_FRACTION == 0 {
                written.strip_suffix(b".0").unwrap_or(written)
            } else {
                written
            };
            put(&mut self.out, kept);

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
        if !list {
            return self.members(entries, count, |encoder, value| encoder.value(value.borrow()));
        }
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.out.push(b'[');
        if count == 0 {
            self.out.push(b']');

            return Ok(());
        }
        self.level += 1;
        for (position, (_, value)) in entries.enumerate() {
            if position > 0 {
                self.out.push(b',');
            }
            self.line();
            self.value(value.borrow())?;
        }
        self.level -= 1;
        self.line();
        self.out.push(b']');

        Ok(())
    }

    /// Writes a JSON object of the `count` entries, each of whose values `write` writes.
    fn members<Name, Held>(
        &mut self,
        entries: impl Iterator<Item = (Name, Held)>,
        count: usize,
        write: impl Fn(&mut Self, Held) -> Result<(), JsonError>,
    ) -> Result<(), JsonError>
    where
        Name: Borrow<Key>,
    {
        if self.level >= self.depth {
            return Err(JsonError::Depth);
        }
        self.out.push(b'{');
        if count == 0 {
            self.out.push(b'}');

            return Ok(());
        }
        self.level += 1;
        for (position, (key, value)) in entries.enumerate() {
            if position > 0 {
                self.out.push(b',');
            }
            self.line();
            match key.borrow() {
                Key::Word(word) => {
                    self.out.push(b'"');
                    self.int(*word);
                    self.out.push(b'"');
                }
                Key::Text(text) => self.string(text)?,
                Key::Object(_) => no_object_key(),
            }
            self.out.push(b':');
            if self.indent > 0 {
                self.out.push(b' ');
            }
            write(self, value)?;
        }
        self.level -= 1;
        self.line();
        self.out.push(b'}');

        Ok(())
    }

    fn line(&mut self) {
        if self.indent > 0 {
            self.out.push(b'\n');
            self.out.resize(self.out.len() + self.indent * self.level, b' ');
        }
    }

    fn string(&mut self, text: &[u8]) -> Result<(), JsonError> {
        if text.iter().all(|&byte| PLAIN[usize::from(byte)]) {
            self.out.reserve(text.len() + 2);
            self.out.push(b'"');
            put(&mut self.out, text);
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

/// Adds the bytes. Most of what JSON is made of is short, which this copies with no call.
#[inline(always)]
fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    let length = bytes.len();
    if length > 32 {
        return out.extend_from_slice(bytes);
    }
    out.reserve(length);
    let from = bytes.as_ptr();
    // SAFETY: there is room for `length` bytes, and each copy stays within them: one from the start and one that ends
    // where they do, which meet or overlap.
    unsafe {
        let to = out.as_mut_ptr().add(out.len());
        match length {
            16.. => {
                ptr::copy_nonoverlapping(from, to, 16);
                ptr::copy_nonoverlapping(from.add(length - 16), to.add(length - 16), 16);
            }
            8.. => {
                ptr::copy_nonoverlapping(from, to, 8);
                ptr::copy_nonoverlapping(from.add(length - 8), to.add(length - 8), 8);
            }
            4.. => {
                ptr::copy_nonoverlapping(from, to, 4);
                ptr::copy_nonoverlapping(from.add(length - 4), to.add(length - 4), 4);
            }
            1.. => {
                to.write(from.read());
                to.add(length / 2).write(from.add(length / 2).read());
                to.add(length - 1).write(from.add(length - 1).read());
            }
            _ => {}
        }
        out.set_len(out.len() + length);
    }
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

/// PHP's `json_decode` of `json` with its objects as arrays, nested no deeper than `depth`.
///
/// # Errors
///
/// Returns the error where PHP returns null with `json_last_error` set.
pub fn json_decode(json: &[u8], depth: usize) -> Result<Mixed, JsonError> {
    Decoder::<true> { json, at: 0, depth, level: 0, maps: false }.document()
}

/// What `Json.parse` reads of `json`, spec section 22: as [`json_decode`] reads it, but an empty object is an empty
/// `Map`.
///
/// # Errors
///
/// As [`json_decode`].
pub(crate) fn json_read(json: &[u8]) -> Result<Mixed, JsonError> {
    Decoder::<true> { json, at: 0, depth: DEPTH, level: 0, maps: true }.document()
}

/// PHP's `json_validate` of `json`, nested no deeper than `depth`.
#[must_use]
pub fn json_validate(json: &[u8], depth: usize) -> bool {
    checked(json, depth).is_ok()
}

/// The error `json_decode` of `json` would give, found with no value built.
pub(crate) fn checked(json: &[u8], depth: usize) -> Result<(), JsonError> {
    Decoder::<false> { json, at: 0, depth, level: 0, maps: false }.document().map(drop)
}

/// A decoder that keeps no value only checks the document, and answers null.
struct Decoder<'json, const KEEP: bool> {
    json: &'json [u8],
    at: usize,
    depth: usize,
    level: usize,
    maps: bool,
}

impl<const KEEP: bool> Decoder<'_, KEEP> {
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
                let bytes = self.string()?;

                Ok(if KEEP { Mixed::String(Text::new(bytes)) } else { Mixed::Null })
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
        let mut array = KEEP.then(Array::new);
        if !self.takes(b']')? {
            loop {
                let value = self.value()?;
                if let Some(array) = &mut array {
                    array.push(value);
                }
                if !self.takes(b',')? {
                    self.expect(b']')?;
                    break;
                }
            }
        }
        self.level -= 1;

        Ok(array.map_or(Mixed::Null, Mixed::Array))
    }

    fn object(&mut self) -> Result<Mixed, JsonError> {
        self.enter()?;
        let mut array = KEEP.then(Array::new);
        if !self.takes(b'}')? {
            loop {
                self.space()?;
                if self.json.get(self.at) != Some(&b'"') {
                    return Err(self.unexpected());
                }
                let key = self.string()?;
                self.expect(b':')?;
                let value = self.value()?;
                if let Some(array) = &mut array {
                    array.insert(key_of(&Text::new(key)), value);
                }
                if !self.takes(b',')? {
                    self.expect(b'}')?;
                    break;
                }
            }
        }
        self.level -= 1;

        Ok(array.map_or(Mixed::Null, |array| {
            if self.maps && array.is_empty() { Mixed::Map(Keyed::of_mixed()) } else { Mixed::Array(array) }
        }))
    }

    fn digits(&mut self) -> usize {
        let from = self.at;
        while self.json.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }

        self.at - from
    }

    fn number(&mut self) -> Result<Mixed, JsonError> {
        let from = self.at;
        self.at += usize::from(self.json[self.at] == b'-');
        if self.json.get(self.at) == Some(&b'0') {
            self.at += 1;
        } else if self.digits() == 0 {
            return Err(JsonError::Syntax);
        }
        let mut float = false;
        if self.json.get(self.at) == Some(&b'.') && self.json.get(self.at + 1).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
            self.digits();
            float = true;
        }
        if matches!(self.json.get(self.at), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.json.get(self.at + 1), Some(b'+' | b'-')));
            if self.json.get(self.at + 1 + sign).is_some_and(u8::is_ascii_digit) {
                self.at += 1 + sign;
                self.digits();
                float = true;
            }
        }
        if !KEEP {
            return Ok(Mixed::Null);
        }
        let written = std::str::from_utf8(&self.json[from..self.at]).map_err(|_| JsonError::Syntax)?;
        if !float && let Ok(int) = written.parse() {
            return Ok(Mixed::Int(int));
        }

        written.parse().map(Mixed::Float).map_err(|_| JsonError::Syntax)
    }

    /// The bytes of the string that starts at `at`.
    fn string(&mut self) -> Result<Vec<u8>, JsonError> {
        self.at += 1;
        let mut out = Vec::new();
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
                _ => self.at += self.character().ok_or(JsonError::Utf8)?,
            }
        }
        let rest = &self.json[written..self.at];
        self.at += 1;
        if !KEEP {
            return Ok(Vec::new());
        }
        if out.is_empty() {
            return Ok(rest.to_vec());
        }
        out.extend_from_slice(rest);

        Ok(out)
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
