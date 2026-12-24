//! A PHP value of any type and PHP's array, with Zend/zend_operators.c's comparisons.

use std::cmp::Ordering;
use std::mem::ManuallyDrop;

use crate::Scalar;
use crate::Warn;
use crate::number;
use crate::value::COUNTED_TAG;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

/// PHP's `mixed`.
#[derive(Debug, Clone)]
pub enum Mixed {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Text),
    Array(Array),
    Object(Reference),
}

const NULL: u64 = 0;
const BOOL: u64 = 1;
const INT: u64 = 2;
const FLOAT: u64 = 3;
const STRING: u64 = COUNTED_TAG;
const ARRAY: u64 = COUNTED_TAG + 1;
const OBJECT: u64 = COUNTED_TAG + 2;

/// The pointer a counted value is, as the word a slot holds, which takes its holder.
fn word<T>(value: T) -> u64 {
    const {
        assert!(size_of::<T>() == size_of::<u64>(), "a slot holds one word");
    }
    let value = ManuallyDrop::new(value);

    // SAFETY: each counted value is one pointer.
    unsafe { std::mem::transmute_copy::<T, u64>(&value) }
}

/// Another holder of the counted value a slot's word is.
///
/// # Safety
///
/// `word` is what [`word`] made of a `T`, whose holder is still in the slot.
unsafe fn held<T>(word: u64) -> T
where
    T: Clone,
{
    // SAFETY: the caller's contract above.
    let value = ManuallyDrop::new(unsafe { std::mem::transmute_copy::<u64, T>(&word) });

    T::clone(&value)
}

impl Mixed {
    #[must_use]
    pub fn text(bytes: &[u8]) -> Self {
        Mixed::String(Text::new(bytes.to_vec()))
    }

    /// The slot that holds this value, and becomes its holder.
    fn into_slot(self) -> Slot {
        match self {
            Mixed::Null => [0, NULL],
            Mixed::Bool(value) => [u64::from(value), BOOL],
            Mixed::Int(value) => [value.cast_unsigned(), INT],
            Mixed::Float(value) => [value.to_bits(), FLOAT],
            Mixed::String(text) => [word(text), STRING],
            Mixed::Array(array) => [word(array.0), ARRAY],
            Mixed::Object(object) => [word(object), OBJECT],
        }
    }

    /// The value a slot holds, as another holder of it.
    fn of_slot(&[value, tag]: &Slot) -> Self {
        match tag {
            NULL => Mixed::Null,
            BOOL => Mixed::Bool(value != 0),
            INT => Mixed::Int(value.cast_signed()),
            FLOAT => Mixed::Float(f64::from_bits(value)),
            // SAFETY: the tag says what `into_slot` wrote, and the slot still holds it.
            STRING => Mixed::String(unsafe { held(value) }),
            // SAFETY: as above.
            ARRAY => Mixed::Array(Array(unsafe { held(value) })),
            // SAFETY: as above.
            _ => Mixed::Object(unsafe { held(value) }),
        }
    }

    /// The value a slot holds, read in place: the slot stays its holder.
    fn in_slot(&[value, tag]: &Slot) -> ManuallyDrop<Self> {
        ManuallyDrop::new(match tag {
            // SAFETY: the tag says what `into_slot` wrote, and the value dropped never.
            STRING => Mixed::String(unsafe { std::mem::transmute_copy::<u64, Text>(&value) }),
            // SAFETY: as above.
            ARRAY => Mixed::Array(Array(unsafe { std::mem::transmute_copy::<u64, Keyed>(&value) })),
            // SAFETY: as above.
            OBJECT => Mixed::Object(unsafe { std::mem::transmute_copy::<u64, Reference>(&value) }),
            _ => Mixed::of_slot(&[value, tag]),
        })
    }

    /// Whether PHP reads the value as `true`.
    #[must_use]
    pub fn to_bool(&self) -> bool {
        match self {
            Mixed::Null => false,
            Mixed::Bool(value) => *value,
            Mixed::Int(value) => *value != 0,
            Mixed::Float(value) => *value != 0.0,
            Mixed::String(text) => !matches!(&**text, b"" | b"0"),
            Mixed::Array(array) => !array.is_empty(),
            Mixed::Object(_) => true,
        }
    }

    /// The value PHP's array and object functions read as no array and no object.
    #[must_use]
    pub fn scalar(&self) -> Option<Scalar<'_>> {
        match self {
            Mixed::Null => Some(Scalar::Null),
            Mixed::Bool(value) => Some(Scalar::Bool(*value)),
            Mixed::Int(value) => Some(Scalar::Int(*value)),
            Mixed::Float(value) => Some(Scalar::Float(*value)),
            Mixed::String(text) => Some(Scalar::String(text)),
            Mixed::Array(_) | Mixed::Object(_) => None,
        }
    }

    /// PHP's `===`.
    #[must_use]
    pub fn identical(&self, other: &Self) -> bool {
        match (self, other) {
            (Mixed::Null, Mixed::Null) => true,
            (Mixed::Bool(one), Mixed::Bool(two)) => one == two,
            (Mixed::Int(one), Mixed::Int(two)) => one == two,
            (Mixed::Float(one), Mixed::Float(two)) => one == two,
            (Mixed::String(one), Mixed::String(two)) => **one == **two,
            // One array is identical to itself, a `NAN` in it or not.
            (Mixed::Array(one), Mixed::Array(two)) => {
                one.0.same(&two.0)
                    || one.len() == two.len()
                        && one.iter().zip(two.iter()).all(|(one, two)| one.0 == two.0 && one.1.identical(&two.1))
            }
            (Mixed::Object(one), Mixed::Object(two)) => word(one.clone()) == word(two.clone()),
            _ => false,
        }
    }

    /// PHP's `==`.
    ///
    /// # Panics
    ///
    /// Panics for two different objects, which compare by their classes' properties.
    #[must_use]
    pub fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Mixed::Int(one), Mixed::Int(two)) => one == two,
            (Mixed::Float(one), Mixed::Float(two)) => one == two,
            (Mixed::Int(int), Mixed::Float(float)) | (Mixed::Float(float), Mixed::Int(int)) => *int as f64 == *float,
            (Mixed::String(one), Mixed::String(two)) => {
                **one == **two || numeric_order(one, two) == Some(Ordering::Equal)
            }
            (Mixed::Null, Mixed::Null) => true,
            (Mixed::Null, Mixed::String(text)) | (Mixed::String(text), Mixed::Null) => text.is_empty(),
            (Mixed::Null | Mixed::Bool(_), _) | (_, Mixed::Null | Mixed::Bool(_)) => self.to_bool() == other.to_bool(),
            (Mixed::Int(int), Mixed::String(text)) | (Mixed::String(text), Mixed::Int(int)) => match number_of(text) {
                Some(Number::Int(value)) => value == *int,
                Some(Number::Float(value)) => value == *int as f64,
                None => itoa::Buffer::new().format(*int).as_bytes() == &**text,
            },
            (Mixed::Float(float), Mixed::String(text)) | (Mixed::String(text), Mixed::Float(float)) => {
                match number_of(text) {
                    Some(Number::Int(value)) => value as f64 == *float,
                    Some(Number::Float(value)) => value == *float,
                    None => number::float_text(*float, Some(14)) == **text,
                }
            }
            (Mixed::Array(one), Mixed::Array(two)) => {
                one.0.same(&two.0)
                    || one.len() == two.len()
                        && one.iter().all(|(key, value)| two.get(&key).is_some_and(|other| value.equals(&other)))
            }
            (Mixed::Object(_), Mixed::Object(_)) => {
                assert!(self.identical(other), "comparing two objects needs their classes' properties");

                true
            }
            _ => false,
        }
    }
}

enum Number {
    Int(i64),
    Float(f64),
}

/// The number a string holds, when it is one whole, with whitespace before or after it.
fn number_of(text: &[u8]) -> Option<Number> {
    if !number::is_numeric(text) {
        return None;
    }
    let (written, float) = number::numeric_prefix(text)?;
    if !float && let Ok(value) = written.parse() {
        return Some(Number::Int(value));
    }

    written.parse().ok().map(Number::Float)
}

/// zendi_smart_strcmp of two strings that are both numbers.
fn numeric_order(one: &[u8], two: &[u8]) -> Option<Ordering> {
    let (first, second) = (number_of(one)?, number_of(two)?);
    let overflowed = |text: &[u8], number: &Number| {
        matches!(number, Number::Float(_)) && number::numeric_prefix(text).is_some_and(|(_, float)| !float)
    };
    let (first_over, second_over) = (overflowed(one, &first), overflowed(two, &second));
    let both = first_over && second_over;
    let past = |number: f64| if number > 0.0 { Ordering::Greater } else { Ordering::Less };
    let order = match (first, second) {
        // An integer too long for an int is past every int, though a float rounds the two together.
        (Number::Float(one), Number::Int(_)) if first_over => Some(past(one)),
        (Number::Int(_), Number::Float(two)) if second_over => Some(past(two).reverse()),
        (Number::Int(one), Number::Int(two)) => Some(one.cmp(&two)),
        (Number::Int(one), Number::Float(two)) => (one as f64).partial_cmp(&two),
        (Number::Float(one), Number::Int(two)) => one.partial_cmp(&(two as f64)),
        (Number::Float(one), Number::Float(two)) => one.partial_cmp(&two),
    };

    // Two integers too long for an int that round to one float are compared as text.
    if both && order == Some(Ordering::Equal) { Some(one.cmp(two)) } else { order }
}

/// PHP's `array`: an ordered hash table whose keys are ints and strings.
#[derive(Debug, Clone)]
pub struct Array(pub(crate) Keyed);

impl Default for Array {
    fn default() -> Self {
        Self(Keyed::of_mixed())
    }
}

impl Array {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The list of `values`, keyed from 0.
    #[must_use]
    pub fn list(values: impl IntoIterator<Item = Mixed>) -> Self {
        let mut array = Self::new();
        for value in values {
            array.push(value);
        }

        array
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn get(&self, key: &Key) -> Option<Mixed> {
        self.0.find(key).map(Mixed::of_slot)
    }

    pub fn insert(&mut self, key: Key, value: Mixed) {
        self.0.put(key, value.into_slot());
    }

    /// PHP's `$array[] = $value`.
    pub fn push(&mut self, value: Mixed) {
        self.insert(Key::Word(self.0.next_key()), value);
    }

    pub fn remove(&mut self, key: &Key) -> bool {
        self.0.remove(key)
    }

    /// The first entry.
    #[must_use]
    pub fn first(&self) -> Option<(Key, Mixed)> {
        self.0.end(false).map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)))
    }

    /// The last entry.
    #[must_use]
    pub fn last(&self) -> Option<(Key, Mixed)> {
        self.0.end(true).map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)))
    }

    /// PHP's `array_pop`, which gives an int key it takes back to the next `$array[] =`.
    pub fn pop(&mut self) -> Option<Mixed> {
        let (key, value) = self.last()?;
        let next = self.0.next_key();
        self.0.remove(&key);
        if key == Key::Word(next.wrapping_sub(1)) {
            self.0.set_next_key(next - 1);
        }

        Some(value)
    }

    /// The key of the first value that is `needle`, by `===` or `==`.
    pub(crate) fn position(&self, needle: &Mixed, strict: bool) -> Option<Key> {
        // An int is found by its slot alone, which no value is read out of.
        let found = match *needle {
            Mixed::Int(int) if strict => {
                let wanted = [int.cast_unsigned(), INT];
                self.0.iter().find(|&(_, slot)| *slot == wanted)
            }
            _ => self.0.iter().find(|&(_, slot)| {
                let value = Mixed::of_slot(slot);
                if strict { needle.identical(&value) } else { needle.equals(&value) }
            }),
        };

        found.map(|(key, _)| key.clone())
    }

    /// The entries, in the order they were added, each read in place.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (&Key, ManuallyDrop<Mixed>)> {
        self.0.iter().map(|(key, slot)| (key, Mixed::in_slot(slot)))
    }

    /// The entries, in the order they were added.
    pub fn iter(&self) -> impl Iterator<Item = (Key, Mixed)> {
        self.0.iter().map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)))
    }
}

/// The key a string is in an array: an int's decimal form is that int.
#[must_use]
pub fn key_of(text: &Text) -> Key {
    let digits = text.strip_prefix(b"-").unwrap_or(text);
    let canonical = match digits {
        [b'0'] => digits.len() == text.len(),
        [b'1'..=b'9', rest @ ..] => rest.iter().all(u8::is_ascii_digit),
        _ => false,
    };
    let number = canonical.then(|| std::str::from_utf8(text).ok().and_then(|text| text.parse().ok())).flatten();

    number.map_or_else(|| Key::Text(text.clone()), Key::Word)
}

/// The text PHP's `(string)` makes of a value.
///
/// # Panics
///
/// Panics for an object, which names its own text in its class.
pub fn text_of(value: &Mixed, warn: &mut Warn<'_>) -> Vec<u8> {
    if let Some(scalar) = value.scalar() {
        return scalar.to_text(warn);
    }
    assert!(matches!(value, Mixed::Array(_)), "an object's text needs its class");
    warn("Array to string conversion");

    b"Array".to_vec()
}
