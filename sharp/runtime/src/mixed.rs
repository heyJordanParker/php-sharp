//! A PHP value of any type and PHP's array, with Zend/zend_operators.c's comparisons.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::atomic::AtomicUsize;

use crate::Scalar;
use crate::Warn;
use crate::classes::date_time;
use crate::classes::std_class;
use crate::cycles::Each;
use crate::names;
use crate::number;
use crate::resource::Resource;
use crate::shared::Shared;
use crate::value;
use crate::value::Body;
use crate::value::COUNTED_TAG;
use crate::value::Elements;
use crate::value::Entry;
use crate::value::Header;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Tables;
use crate::value::Text;
use crate::value::give_up;
use crate::value::no_object_key;

/// PHP's `mixed`.
///
/// Compiled code reads one where it lies: the tag a slot holds in its first word, and the word of the value in its
/// second, of which a `bool` writes the first byte alone. A tag of one byte left 7 bytes of padding, which a move copied
/// byte by byte.
#[derive(Debug, Clone)]
#[repr(C, u64)]
pub enum Mixed {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Text),
    Array(Array),
    Object(Reference),
    Resource(Resource),
    /// PHP#'s `Map`, whose keys stay as the program wrote them, until plain PHP receives it as an array.
    Map(Keyed),
    /// PHP#'s `Set`, each element under itself as its key.
    Set(Keyed),
}

const _: () = assert!(size_of::<Mixed>() == size_of::<Slot>(), "a list's value is as large as a slot");

const NULL: u64 = 0;
const BOOL: u64 = 1;
const INT: u64 = 2;
const FLOAT: u64 = 3;
pub(crate) const STRING: u64 = COUNTED_TAG;
const ARRAY: u64 = COUNTED_TAG + 1;
pub(crate) const OBJECT: u64 = COUNTED_TAG + 2;
const RESOURCE: u64 = COUNTED_TAG + 3;
const MAP: u64 = COUNTED_TAG + 4;
const SET: u64 = COUNTED_TAG + 5;
/// A table's entry that holds a shared value, which every read of the entry reads through. A list holds none.
const SHARED: u64 = COUNTED_TAG + 6;

/// The pointer a counted value is, as the word a slot holds, which takes its holder.
fn word<T>(value: T) -> u64 {
    const {
        assert!(size_of::<T>() == size_of::<u64>(), "a slot holds one word");
    }
    let value = ManuallyDrop::new(value);

    // SAFETY: each counted value is one pointer.
    unsafe { std::mem::transmute_copy::<T, u64>(&value) }
}

/// The pointer a counted value is, which no holder is taken for.
fn address<T>(value: &T) -> u64 {
    const {
        assert!(size_of::<T>() == size_of::<u64>(), "a slot holds one word");
    }

    // SAFETY: each counted value is one pointer.
    unsafe { std::mem::transmute_copy::<T, u64>(value) }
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

/// The words of the value the slot gives: its own, or those of the shared value it holds.
fn through(slot: Slot) -> Slot {
    if slot[1] != SHARED {
        return slot;
    }
    // SAFETY: the tag says the word is a shared value, which the slot holds.
    ManuallyDrop::new(unsafe { std::mem::transmute_copy::<u64, Shared>(&slot[0]) }).words()
}

/// Writes into the shared value `held` holds the value `given` holds, taking its holder, and says whether `held` holds
/// one. A shared value given in its place replaces it instead.
pub(crate) fn written_through(held: Slot, given: Slot) -> bool {
    let through = held[1] == SHARED && given[1] != SHARED;
    if through {
        // SAFETY: the tag says the word is a shared value, which the slot holds.
        let shared = ManuallyDrop::new(unsafe { std::mem::transmute_copy::<u64, Shared>(&held[0]) });
        shared.set(ManuallyDrop::into_inner(borrowed(&given)));
    }

    through
}

/// Writes a table's entry: into the shared value it holds, or in place of what it holds.
fn write(slot: &mut Slot, value: Mixed) {
    if slot[1] == SHARED {
        // SAFETY: as in `through`.
        ManuallyDrop::new(unsafe { std::mem::transmute_copy::<u64, Shared>(&slot[0]) }).set(value);
    } else {
        give_up(std::mem::replace(slot, value.into_slot()));
    }
}

/// The `int`s two slots hold, or none when one of them holds another value.
#[inline]
pub(crate) fn ints(first: &Slot, second: &Slot) -> Option<(i64, i64)> {
    (first[1] == INT && second[1] == INT).then(|| (first[0].cast_signed(), second[0].cast_signed()))
}

/// The value a slot holds, read in place: the slot stays its holder, so the value is never dropped.
#[must_use]
pub fn borrowed(slot: &Slot) -> ManuallyDrop<Mixed> {
    let [value, tag] = through(*slot);
    ManuallyDrop::new(match tag {
        // SAFETY: the tag says what `into_slot` wrote, and the value dropped never.
        STRING => Mixed::String(unsafe { std::mem::transmute_copy::<u64, Text>(&value) }),
        // SAFETY: as above.
        ARRAY => Mixed::Array(Array(unsafe { std::mem::transmute_copy::<u64, Reference>(&value) })),
        // SAFETY: as above.
        OBJECT => Mixed::Object(unsafe { std::mem::transmute_copy::<u64, Reference>(&value) }),
        // SAFETY: as above.
        RESOURCE => Mixed::Resource(unsafe { std::mem::transmute_copy::<u64, Resource>(&value) }),
        // SAFETY: as above.
        MAP => Mixed::Map(unsafe { std::mem::transmute_copy::<u64, Keyed>(&value) }),
        // SAFETY: as above.
        SET => Mixed::Set(unsafe { std::mem::transmute_copy::<u64, Keyed>(&value) }),
        // The rest hold nothing counted.
        _ => Mixed::of_slot(&[value, tag]),
    })
}

impl Mixed {
    #[must_use]
    pub fn text(bytes: &[u8]) -> Self {
        Mixed::String(Text::copied(bytes))
    }

    /// The slot that holds this value, and becomes its holder.
    #[must_use]
    pub fn into_slot(self) -> Slot {
        match self {
            Mixed::Null => [0, NULL],
            Mixed::Bool(value) => [u64::from(value), BOOL],
            Mixed::Int(value) => [value.cast_unsigned(), INT],
            Mixed::Float(value) => [value.to_bits(), FLOAT],
            Mixed::String(text) => [word(text), STRING],
            Mixed::Array(array) => [word(array.0), ARRAY],
            Mixed::Object(object) => [word(object), OBJECT],
            Mixed::Resource(resource) => [word(resource), RESOURCE],
            Mixed::Map(table) => [word(table), MAP],
            Mixed::Set(table) => [word(table), SET],
        }
    }

    /// The value a slot holds, as another holder of it.
    pub(crate) fn of_slot(slot: &Slot) -> Self {
        let [value, tag] = through(*slot);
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
            RESOURCE => Mixed::Resource(unsafe { held(value) }),
            // SAFETY: as above.
            MAP => Mixed::Map(unsafe { held(value) }),
            // SAFETY: as above.
            SET => Mixed::Set(unsafe { held(value) }),
            // SAFETY: as above.
            _ => Mixed::Object(unsafe { held(value) }),
        }
    }

    /// PHP's `gettype`.
    #[must_use]
    pub fn gettype(&self) -> &'static [u8] {
        match self {
            Mixed::Null => b"NULL",
            Mixed::Bool(_) => b"boolean",
            Mixed::Int(_) => b"integer",
            Mixed::Float(_) => b"double",
            Mixed::String(_) => b"string",
            Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => b"array",
            Mixed::Object(_) => b"object",
            Mixed::Resource(resource) if resource.is_open() => b"resource",
            Mixed::Resource(_) => b"resource (closed)",
        }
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
            Mixed::Map(table) | Mixed::Set(table) => !table.is_empty(),
            Mixed::Object(_) | Mixed::Resource(_) => true,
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
            Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) | Mixed::Resource(_) => None,
        }
    }

    /// The value as plain PHP receives it: a `Map` and a `Set` as their arrays.
    pub(crate) fn received(self) -> Self {
        match self {
            Mixed::Map(table) => Mixed::Array(Array::of_map(&table)),
            Mixed::Set(table) => Mixed::Array(Array::of_set(&table)),
            value => value,
        }
    }

    /// Both values with a `Map` or a `Set` among them as the array PHP holds it as, or none when neither is one.
    #[inline]
    fn as_arrays(&self, other: &Self) -> Option<(Self, Self)> {
        let collection = |value: &Self| matches!(value, Mixed::Map(_) | Mixed::Set(_));

        (collection(self) || collection(other)).then(|| (self.clone().received(), other.clone().received()))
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
            (Mixed::Array(one), Mixed::Array(two)) => same_arrays(one, two, true),
            (Mixed::Object(one), Mixed::Object(two)) => address(one) == address(two),
            (Mixed::Resource(one), Mixed::Resource(two)) => one.same(two),
            (Mixed::Map(one), Mixed::Map(two)) | (Mixed::Set(one), Mixed::Set(two)) => {
                one.len() == two.len()
                    && one.iter().zip(two.iter()).all(|((one_key, one), (two_key, two))| {
                        one_key == two_key && Mixed::of_slot(one).identical(&Mixed::of_slot(two))
                    })
            }
            _ => false,
        }
    }

    /// PHP's `<=>`, which answers [`Ordering::Greater`] for two values that have no order.
    ///
    /// # Panics
    ///
    /// Panics for an object against any value but itself, a `bool` and null, which compare by its class.
    #[must_use]
    pub fn compare(&self, other: &Self) -> Ordering {
        // `ZEND_THREEWAY_COMPARE`, where a `NAN` is greater than what it meets.
        let floats = |one: f64, two: f64| one.partial_cmp(&two).unwrap_or(Ordering::Greater);
        if let Some((one, two)) = self.as_arrays(other) {
            return one.compare(&two);
        }
        match (self, other) {
            (Mixed::Resource(one), Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) | Mixed::Resource(_)) => {
                Mixed::Int(one.id()).compare(other)
            }
            (Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_), Mixed::Resource(two)) => {
                self.compare(&Mixed::Int(two.id()))
            }
            (Mixed::Int(one), Mixed::Int(two)) => one.cmp(two),
            (Mixed::Float(one), Mixed::Int(two)) => floats(*one, *two as f64),
            (Mixed::Int(one), Mixed::Float(two)) => floats(*one as f64, *two),
            (Mixed::Float(one), Mixed::Float(two)) => floats(*one, *two),
            (Mixed::Array(one), Mixed::Array(two)) => compare_arrays(one, two),
            (Mixed::Null, Mixed::Null) => Ordering::Equal,
            (Mixed::String(one), Mixed::String(two)) => numeric_order(one, two).unwrap_or_else(|| (**one).cmp(&**two)),
            (Mixed::Null, Mixed::String(text)) => 0.cmp(&text.len()),
            (Mixed::String(text), Mixed::Null) => text.len().cmp(&0),
            (Mixed::Int(int), Mixed::String(text)) => int_to_text(*int, text),
            (Mixed::String(text), Mixed::Int(int)) => int_to_text(*int, text).reverse(),
            (Mixed::Float(float), Mixed::String(_)) if float.is_nan() => Ordering::Greater,
            (Mixed::String(_), Mixed::Float(float)) if float.is_nan() => Ordering::Greater,
            (Mixed::Float(float), Mixed::String(text)) => float_to_text(*float, text),
            (Mixed::String(text), Mixed::Float(float)) => float_to_text(*float, text).reverse(),
            (Mixed::Object(_), Mixed::Null) => Ordering::Greater,
            (Mixed::Null, Mixed::Object(_)) => Ordering::Less,
            (Mixed::Null | Mixed::Bool(_), _) | (_, Mixed::Null | Mixed::Bool(_)) => {
                self.to_bool().cmp(&other.to_bool())
            }
            (Mixed::Object(_), Mixed::Object(_)) => object_order(self, other).unwrap_or(Ordering::Greater),
            (Mixed::Object(_), _) | (_, Mixed::Object(_)) => {
                assert!(self.identical(other), "comparing an object needs its class");

                Ordering::Equal
            }
            (Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_), _) => Ordering::Greater,
            (_, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_)) => Ordering::Less,
        }
    }

    /// PHP#'s `==` of two values of a union of built-in types, spec section 19: values of two types differ, but an
    /// `int` and a `float` compare as numbers. A `List` compares in order, and a `Map` and a `Set` in any order.
    #[must_use]
    pub(crate) fn same_value(&self, other: &Self) -> bool {
        match (self, other) {
            (Mixed::Int(int), Mixed::Float(float)) | (Mixed::Float(float), Mixed::Int(int)) => *int as f64 == *float,
            (Mixed::Array(one), Mixed::Array(two)) => {
                one.len() == two.len()
                    && one.iter().zip(two.iter()).all(|(one, two)| one.0 == two.0 && one.1.same_value(&two.1))
            }
            (Mixed::Map(one), Mixed::Map(two)) => {
                one.len() == two.len()
                    && one.iter().all(|(key, one)| {
                        two.find(&key).is_some_and(|two| Mixed::of_slot(one).same_value(&Mixed::of_slot(two)))
                    })
            }
            (Mixed::Set(one), Mixed::Set(two)) => {
                one.len() == two.len() && one.iter().all(|(key, _)| two.find(&key).is_some())
            }
            _ => self.identical(other),
        }
    }

    /// PHP's `==`.
    ///
    /// # Panics
    ///
    /// Panics for two different objects, which compare by their classes' properties.
    #[must_use]
    pub fn equals(&self, other: &Self) -> bool {
        if let Some((one, two)) = self.as_arrays(other) {
            return one.equals(&two);
        }
        match (self, other) {
            (Mixed::Resource(one), Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) | Mixed::Resource(_)) => {
                Mixed::Int(one.id()).equals(other)
            }
            (Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_), Mixed::Resource(two)) => {
                self.equals(&Mixed::Int(two.id()))
            }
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
            (Mixed::Array(one), Mixed::Array(two)) => same_arrays(one, two, false),
            (Mixed::Object(_), Mixed::Object(_)) => object_order(self, other) == Some(Ordering::Equal),
            _ => false,
        }
    }
}

/// PHP's order of two objects, or none where they have none. Two dates order by their instants, and two other objects
/// of one class by their properties, in turn. Objects of two classes, and two closures, have no order.
pub(crate) fn object_order(one: &Mixed, two: &Mixed) -> Option<Ordering> {
    if one.identical(two) {
        return Some(Ordering::Equal);
    }
    if let (Mixed::Object(one), Mixed::Object(two)) = (one, two)
        && let Some(order) = date_time::compared(one, two)
    {
        return Some(order);
    }
    let class = names::type_name(one);
    if class != names::type_name(two) || class == "Closure" {
        return None;
    }
    let Mixed::Object(inside) = one else {
        return None;
    };

    // Zend marks the object it compares the properties of, and throws where a comparison reaches it again.
    let inside = address(inside);
    if COMPARING.with(|comparing| comparing.borrow().contains(&inside)) {
        let _ = names::raise(b"Error", "Nesting level too deep - recursive dependency?");

        return None;
    }
    COMPARING.with(|comparing| comparing.borrow_mut().push(inside));
    let order = compare_arrays(&std_class::to_array(one), &std_class::to_array(two));
    COMPARING.with(|comparing| comparing.borrow_mut().pop());

    Some(order)
}

thread_local! {
    /// The objects whose properties a comparison of this thread is inside, the nearest last.
    static COMPARING: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// PHP's `===` of two arrays where `strict`, and else `==`. It keeps the arrays still to compare in a list of its own,
/// so no depth of nesting runs out of stack.
fn same_arrays(one: &Array, two: &Array, strict: bool) -> bool {
    let mut rest = vec![(one.clone(), two.clone())];
    while let Some((one, two)) = rest.pop() {
        // One array is equal to itself, a `NAN` in it or not.
        if one.same(&two) {
            continue;
        }
        if one.len() != two.len() {
            return false;
        }
        let mut ordered = two.iter();
        for (key, value) in one.iter() {
            // `===` takes the keys in their order, and `==` takes each key wherever it stands.
            let other = if strict {
                ordered.next().filter(|(other, _)| *other == key).map(|(_, value)| value)
            } else {
                two.get(&key)
            };
            match (value, other) {
                (Mixed::Array(value), Some(Mixed::Array(other))) => rest.push((value, other)),
                (value, Some(other)) if strict && value.identical(&other) => {}
                (value, Some(other)) if !strict && value.equals(&other) => {}
                _ => return false,
            }
        }
    }

    true
}

/// compare_long_to_string: by number when the string is one, else by bytes.
fn int_to_text(int: i64, text: &[u8]) -> Ordering {
    match number_of(text) {
        Some(Number::Int(value)) => int.cmp(&value),
        Some(Number::Float(value)) => (int as f64).partial_cmp(&value).unwrap_or(Ordering::Greater),
        None => itoa::Buffer::new().format(int).as_bytes().cmp(text),
    }
}

/// compare_double_to_string, of a float that is no `NAN`.
fn float_to_text(float: f64, text: &[u8]) -> Ordering {
    match number_of(text) {
        Some(Number::Int(value)) => float.partial_cmp(&(value as f64)).unwrap_or(Ordering::Greater),
        Some(Number::Float(value)) => float.partial_cmp(&value).unwrap_or(Ordering::Greater),
        None => number::float_text(float, Some(14)).as_slice().cmp(text),
    }
}

/// zend_compare_symbol_tables: the shorter is less, then each key's values in the first array's order, and an array
/// whose key the other lacks is greater.
pub(crate) fn compare_arrays(one: &Array, two: &Array) -> Ordering {
    if one.same(two) {
        return Ordering::Equal;
    }
    one.len().cmp(&two.len()).then_with(|| {
        let unequal = one.iter().find_map(|(key, value)| {
            let order = two.get(&key).map_or(Ordering::Greater, |other| value.compare(&other));

            (order != Ordering::Equal).then_some(order)
        });

        unequal.unwrap_or(Ordering::Equal)
    })
}

pub(crate) enum Number {
    Int(i64),
    Float(f64),
}

/// The number a string holds, when it is one whole, with whitespace before or after it.
pub(crate) fn number_of(text: &[u8]) -> Option<Number> {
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
pub(crate) fn numeric_order(one: &[u8], two: &[u8]) -> Option<Ordering> {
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
#[repr(transparent)]
#[derive(Debug, Clone)]
pub struct Array(Reference);

/// An array whose keys count from 0 as they were added is its values alone, as PHP's packed array is. Compiled code
/// reads which it is from the first byte, 0 for a list, and what it holds 8 bytes in.
#[derive(Clone)]
#[repr(C, u8)]
pub(crate) enum Store {
    List(Elements<Mixed>),
    Table(Keyed),
}

/// Most lists hold no counted value, and such a one is freed whole, with no step a value.
impl Drop for Store {
    fn drop(&mut self) {
        if let Store::List(values) = self
            && !any_counted(values)
        {
            // None of the values owns anything, so forgetting them leaks nothing.
            values.forget();
        }
    }
}

/// What an array's object holds. Compiled code reads the store, which comes first.
#[derive(Clone)]
#[repr(C)]
struct Held {
    store: Store,
    /// Where PHP's internal pointer stands in a list. A table keeps its own.
    cursor: usize,
}

impl Body for Held {
    const TABLES: Option<&'static Tables> = Some(&ARRAYS);
}

pub(crate) static ARRAYS: Tables = Tables::of::<Held>(visit_store);

/// Whether a value of `values` is counted, which this asks without a branch a value.
fn any_counted(values: &[Mixed]) -> bool {
    values.iter().fold(false, |counted, value| {
        counted | !matches!(value, Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_))
    })
}

/// Gives each counted value of `values` the holder a copy of their bytes is, and says whether a cycle can run through
/// one of them.
fn hold_again(values: &[Mixed]) -> bool {
    let mut cyclic = false;
    if any_counted(values) {
        for value in values {
            match value {
                Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) => {}
                Mixed::String(text) => std::mem::forget(text.clone()),
                Mixed::Resource(resource) => std::mem::forget(resource.clone()),
                Mixed::Array(array) => {
                    cyclic |= can_cycle(value);
                    std::mem::forget(array.clone());
                }
                Mixed::Object(object) => {
                    cyclic = true;
                    std::mem::forget(object.clone());
                }
                Mixed::Map(table) | Mixed::Set(table) => {
                    cyclic |= can_cycle(value);
                    std::mem::forget(table.clone());
                }
            }
        }
    }

    cyclic
}

/// Whether the array at `object` holds its entries in a table of their own.
///
/// # Safety
///
/// `object` is a live `Array`, and nothing else writes it now.
pub(crate) unsafe fn stands_over_a_table(object: NonNull<Header>) -> bool {
    // SAFETY: the caller's contract above.
    matches!(unsafe { value::body_of::<Store>(object) }, Store::Table(_))
}

/// Whether a value is one a cycle can run through: an object, or an array that holds one at any depth. An array changes
/// only where it has one holder, so one inside another changes through that one, which asks this again then.
pub(crate) fn can_cycle(value: &Mixed) -> bool {
    match value {
        Mixed::Object(_) => true,
        Mixed::Array(array) => !array.0.is_green(&ARRAYS),
        Mixed::Map(table) | Mixed::Set(table) => table.can_cycle(),
        Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) | Mixed::Resource(_) => false,
    }
}

/// Whether each key of the table is a `string`, and no value is shared with a variable.
pub(crate) fn is_named(table: &Keyed) -> bool {
    table.iter().all(|(key, slot)| matches!(&*key, Key::Text(_)) && slot[1] != SHARED)
}

/// [`can_cycle`] of the value a slot holds. A shared value takes another one without the slot, so a cycle can run
/// through any.
pub(crate) fn slot_can_cycle(slot: &Slot) -> bool {
    slot[1] > STRING && (slot[1] == SHARED || can_cycle(&borrowed(slot)))
}

/// Visits each array and object a list holds, or the table that holds the entries.
unsafe extern "C" fn visit_store(object: NonNull<Header>, each: Each, context: *mut c_void) {
    // SAFETY: only an `Array` has this visit in its table, and only the collector reads it now.
    match &mut unsafe { value::body_of::<Held>(object) }.store {
        Store::List(values) => {
            for slot in values.iter_mut().filter_map(counted_slot) {
                // SAFETY: the slot is one of the list's own.
                unsafe { each(slot, context) };
            }
        }
        // SAFETY: as above, with the table's one pointer.
        Store::Table(table) => unsafe { each(std::ptr::from_mut(table).cast(), context) },
    }
}

/// The slot of the value that holds an object the collector can follow, which is one pointer.
pub(crate) fn counted_slot(value: &mut Mixed) -> Option<*mut *mut Header> {
    let slot = |held: &mut Reference| std::ptr::from_mut(held).cast::<*mut Header>();
    match value {
        Mixed::Array(array) => Some(slot(&mut array.0)),
        Mixed::Object(object) => Some(slot(object)),
        Mixed::Map(table) | Mixed::Set(table) => Some(std::ptr::from_mut(table).cast()),
        Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) | Mixed::Resource(_) => None,
    }
}

impl Default for Array {
    fn default() -> Self {
        Self::from(Vec::new())
    }
}

impl From<Vec<Mixed>> for Array {
    /// The list of `values`, keyed from 0.
    fn from(values: Vec<Mixed>) -> Self {
        let cyclic = values.iter().any(can_cycle);
        Self::of_list(values, cyclic)
    }
}

impl Array {
    /// The list of `values`, keyed from 0, which `cyclic` says hold an array or an object.
    #[inline]
    pub(crate) fn of_list(values: Vec<Mixed>, cyclic: bool) -> Self {
        let array = Reference::new(Held { store: Store::List(Elements::new(values)), cursor: 0 });
        if cyclic {
            array.colour_as(&ARRAYS);
        }

        Self(array)
    }

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The list of `values`, keyed from 0.
    #[must_use]
    pub fn list(values: impl IntoIterator<Item = Mixed>) -> Self {
        Self::from(values.into_iter().collect::<Vec<_>>())
    }

    /// The array plain PHP receives for a `Map`, whose keys are PHP's, so the key `"5"` is the int 5.
    pub(crate) fn of_map(table: &Keyed) -> Self {
        let mut array = Self::new();
        for (key, slot) in table.iter() {
            let key = match &*key {
                Key::Text(text) => key_of(text),
                Key::Word(word) => Key::Word(*word),
                Key::Object(_) => no_object_key(),
            };
            array.insert(key, Mixed::of_slot(slot));
        }

        array
    }

    /// The array plain PHP receives for a `Set`, the list of its elements.
    pub(crate) fn of_set(table: &Keyed) -> Self {
        Self::list(table.iter().map(|(_, slot)| Mixed::of_slot(slot)))
    }

    /// An array emptied by taking its values out, which numbers from 0 again, and not after a negative key as a new one
    /// does.
    pub(crate) fn emptied() -> Self {
        let mut table = Keyed::of_mixed();
        table.set_next_key(0);

        Self(Reference::new(Held { store: Store::Table(table), cursor: 0 }))
    }

    pub(crate) fn store(&self) -> &Store {
        &self.held().store
    }

    #[inline]
    fn own(&mut self) -> &mut Store {
        &mut self.held_mut().store
    }

    #[inline]
    fn held(&self) -> &Held {
        // SAFETY: an `Array` refers to an object whose body is `Held`.
        unsafe { self.0.body() }
    }

    #[inline]
    fn held_mut(&mut self) -> &mut Held {
        // SAFETY: an `Array` refers to an object whose body is `Held`.
        unsafe { self.0.own() }
    }

    /// The place PHP's internal pointer stands at or before.
    fn cursor(&self) -> usize {
        let held = self.held();
        match &held.store {
            Store::List(_) => held.cursor,
            Store::Table(table) => table.cursor(),
        }
    }

    /// Moves the pointer, which copies an array with other holders only where it moves.
    fn set_cursor(&mut self, cursor: usize) {
        if cursor == self.cursor() {
            return;
        }
        let held = self.held_mut();
        match &mut held.store {
            Store::List(_) => held.cursor = cursor,
            Store::Table(table) => table.set_cursor(cursor),
        }
    }

    /// The places entries lie in, those removed among them.
    fn places(&self) -> usize {
        match self.store() {
            Store::List(values) => values.len(),
            Store::Table(table) => table.listed().len(),
        }
    }

    /// The first entry at or after `place`, and where it is.
    fn entry_at(&self, place: usize) -> Option<(usize, Key, Mixed)> {
        match self.store() {
            Store::List(values) => values.get(place).map(|value| (place, Key::Word(place as i64), value.clone())),
            Store::Table(table) => {
                table.entry_from(place).map(|(found, key, slot)| (found, key.clone(), Mixed::of_slot(slot)))
            }
        }
    }

    /// The place of the last entry before `place`.
    fn place_before(&self, place: usize) -> Option<usize> {
        match self.store() {
            Store::List(values) => place.min(values.len()).checked_sub(1),
            Store::Table(table) => table.entry_before(place),
        }
    }

    /// The entry PHP's internal pointer stands at, which `current` and `key` read.
    #[must_use]
    pub fn current(&self) -> Option<(Key, Mixed)> {
        self.entry_at(self.cursor()).map(|(_, key, value)| (key, value))
    }

    /// PHP's `reset`.
    pub fn rewind(&mut self) {
        self.set_cursor(0);
    }

    /// PHP's `end`.
    pub fn seek_last(&mut self) {
        let last = self.place_before(self.places()).unwrap_or(0);
        self.set_cursor(last);
    }

    /// PHP's `next`. A pointer past the last entry stays there, and stands at the next one added.
    pub fn forward(&mut self) {
        if let Some((at, ..)) = self.entry_at(self.cursor()) {
            let next = self.entry_at(at + 1).map_or_else(|| self.places(), |(found, ..)| found);
            self.set_cursor(next);
        }
    }

    /// PHP's `prev`, which leaves the array from its first entry.
    pub fn backward(&mut self) {
        if let Some((at, ..)) = self.entry_at(self.cursor()) {
            let previous = self.place_before(at).unwrap_or_else(|| self.places());
            self.set_cursor(previous);
        }
    }

    /// Says that the array took an array or an object, when `cyclic`.
    fn colour(&self, cyclic: bool) {
        if cyclic {
            self.0.colour_as(&ARRAYS);
        }
    }

    /// What `value` is written into: an array that takes an array or an object can be in a cycle from then on.
    #[inline]
    fn taking(&mut self, value: &Mixed) -> &mut Store {
        // The copy of a shared array comes first, so it is the copy that is colored.
        self.own();
        if can_cycle(value) {
            self.0.colour_as(&ARRAYS);
        }
        self.own()
    }

    /// The list of a second holder of each of `values`.
    pub(crate) fn copy_of(values: &[Mixed]) -> Self {
        Self::joined(&[values])
    }

    /// The list of a second holder of each value of each of `lists`, in their order, made in one pass and one copy of
    /// the bytes each, as `zend_hash_copy` makes it. A clone of each value on its own takes twice as long.
    pub(crate) fn joined(lists: &[&[Mixed]]) -> Self {
        let length = lists.iter().map(|values| values.len()).sum();
        let mut joined = Vec::<Mixed>::with_capacity(length);
        let mut cyclic = false;
        for values in lists {
            cyclic |= hold_again(values);
            let room = joined.spare_capacity_mut().as_mut_ptr().cast::<Mixed>();
            // SAFETY: the list has room for every value of every list, and does not overlap them.
            unsafe { std::ptr::copy_nonoverlapping(values.as_ptr(), room, values.len()) };
            // SAFETY: each value is written, and each counted one gained the holder its bytes are above.
            unsafe { joined.set_len(joined.len() + values.len()) };
        }

        Self::of_list(joined, cyclic)
    }

    /// An empty array with room for `entries` of a list, or of the table it becomes.
    pub(crate) fn with_room(entries: usize) -> Self {
        Self::of_list(Vec::with_capacity(entries), false)
    }

    /// The list of `values`, none of which is an array or an object, so no value is read to see.
    pub(crate) fn of_plain(values: Vec<Mixed>) -> Self {
        debug_assert!(!values.iter().any(can_cycle), "a list of arrays or objects is made by `Array::from`");

        Self(Reference::new(Held { store: Store::List(Elements::new(values)), cursor: 0 }))
    }

    /// The values, when the keys count from 0 as they were added.
    pub(crate) fn as_list(&self) -> Option<&[Mixed]> {
        match self.store() {
            Store::List(values) => Some(values),
            Store::Table(_) => None,
        }
    }

    /// The table of the entries, when each key is a `string`, and no value is shared with a variable.
    pub(crate) fn as_named(&self) -> Option<&Keyed> {
        match self.store() {
            Store::Table(table) if is_named(table) => Some(table),
            _ => None,
        }
    }

    /// Whether both are holders of one array.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }

    #[must_use]
    pub fn len(&self) -> usize {
        match self.store() {
            Store::List(values) => values.len(),
            Store::Table(table) => table.len(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn get(&self, key: &Key) -> Option<Mixed> {
        match (self.store(), key) {
            (Store::List(values), Key::Word(word)) => values.get(usize::try_from(*word).ok()?).cloned(),
            (Store::List(_), Key::Text(_) | Key::Object(_)) => None,
            (Store::Table(table), _) => table.find(key).map(Mixed::of_slot),
        }
    }

    /// As `get`, looking first at the place `kept` holds from the last read of a hash table.
    #[must_use]
    #[inline]
    pub fn get_at(&self, key: &Key, kept: &AtomicUsize) -> Option<Mixed> {
        match self.store() {
            Store::List(_) => self.get(key),
            Store::Table(table) => {
                let mut place = kept.load(std::sync::atomic::Ordering::Relaxed);
                let found = table.find_near(key, &mut place).map(Mixed::of_slot);
                kept.store(place, std::sync::atomic::Ordering::Relaxed);

                found
            }
        }
    }

    /// As `is_set`, looking where `get_at` does.
    #[must_use]
    #[inline]
    pub fn is_set_at(&self, key: &Key, kept: &AtomicUsize) -> bool {
        match self.store() {
            Store::List(_) => self.is_set(key),
            Store::Table(table) => {
                let mut place = kept.load(std::sync::atomic::Ordering::Relaxed);
                let set = table.find_near(key, &mut place).is_some_and(|slot| through(*slot)[1] != NULL);
                kept.store(place, std::sync::atomic::Ordering::Relaxed);

                set
            }
        }
    }

    /// PHP's `isset($array[$key])`: whether the array has the key, with a value that is not null.
    #[must_use]
    pub fn is_set(&self, key: &Key) -> bool {
        match (self.store(), key) {
            (Store::List(values), Key::Word(word)) => usize::try_from(*word)
                .ok()
                .and_then(|at| values.get(at))
                .is_some_and(|value| !matches!(value, Mixed::Null)),
            (Store::List(_), Key::Text(_) | Key::Object(_)) => false,
            (Store::Table(table), _) => table.find(key).is_some_and(|slot| through(*slot)[1] != NULL),
        }
    }

    /// The array whose entries the table holds.
    fn of_table(table: Keyed) -> Self {
        let cyclic = table.can_cycle();
        let array = Self(Reference::new(Held { store: Store::Table(table), cursor: 0 }));
        array.colour(cyclic);

        array
    }

    /// The array of entries whose keys all differ, made at its whole size.
    pub(crate) fn distinct(mut entries: Vec<(Key, Mixed)>) -> Self {
        let every = entries.len();

        Self::distinct_of(entries.drain(0..every))
    }

    /// [`Array::distinct`] of entries that a buffer holds.
    pub(crate) fn distinct_of(entries: std::vec::Drain<'_, (Key, Mixed)>) -> Self {
        if entries.as_slice().iter().zip(0..).all(|((key, _), at)| *key == Key::Word(at)) {
            return Self::from(entries.map(|(_, value)| value).collect::<Vec<_>>());
        }
        Self::keyed(entries)
    }

    /// The value under `key`, read in place.
    pub(crate) fn peek(&self, key: &Key) -> Option<ManuallyDrop<Mixed>> {
        match (self.store(), key) {
            (Store::List(values), Key::Word(word)) => {
                let value = values.get(usize::try_from(*word).ok()?)?;

                // SAFETY: the copy is never dropped, so the list stays the value's one holder.
                Some(ManuallyDrop::new(unsafe { std::ptr::read(value) }))
            }
            (Store::List(_), Key::Text(_) | Key::Object(_)) => None,
            (Store::Table(table), _) => table.find(key).map(borrowed),
        }
    }

    /// The array of entries whose keys all differ and are not a list's.
    pub(crate) fn keyed(entries: impl ExactSizeIterator<Item = (Key, Mixed)>) -> Self {
        let mut table = Keyed::of_mixed();
        table.fill(entries.map(|(key, value)| (key, value.into_slot())));

        Self::of_table(table)
    }

    /// The entries of a list of at most 64 values whose bit of `picked` is set, under their own keys.
    pub(crate) fn picked(values: &[Mixed], mut picked: u64) -> Self {
        let count = picked.count_ones() as usize;
        // The first `count` of them are a list still.
        if picked.checked_shr(count as u32).unwrap_or(0) == 0 {
            return Self::copy_of(&values[..count]);
        }
        let mut table = Keyed::of_mixed();
        table.fill(std::iter::repeat_n((), count).map(|()| {
            let at = picked.trailing_zeros() as usize;
            picked &= picked - 1;

            (Key::Word(at as i64), values[at].clone().into_slot())
        }));

        Self::of_table(table)
    }

    /// Whether an entry is under `key`, which reads no value.
    pub(crate) fn holds(&self, key: &Key) -> bool {
        match (self.store(), key) {
            (Store::List(values), Key::Word(word)) => usize::try_from(*word).is_ok_and(|at| at < values.len()),
            (Store::List(_), Key::Text(_) | Key::Object(_)) => false,
            (Store::Table(table), _) => table.find(key).is_some(),
        }
    }

    /// [`Array::get`], for a key read out of one array after another, whose place `place` keeps.
    #[inline(always)]
    pub(crate) fn get_near(&self, key: &Key, place: &mut usize) -> Option<Mixed> {
        match self.store() {
            Store::Table(table) => table.find_near(key, place).map(Mixed::of_slot),
            Store::List(_) => self.get(key),
        }
    }

    /// The array as a hash table, which it becomes when a key stops counting from 0.
    fn table(&mut self) -> &mut Keyed {
        let held = self.held_mut();
        let store = &mut held.store;
        if let Store::List(values) = store {
            let mut table = Keyed::of_mixed();
            table.reserve(values.capacity());
            for (at, value) in (0..).zip(values.change(std::mem::take)) {
                table.put(Key::Word(at), value.into_slot());
            }
            table.set_cursor(held.cursor);
            *store = Store::Table(table);
        }
        match store {
            Store::Table(table) => table,
            Store::List(_) => unreachable!("the list became a table above"),
        }
    }

    #[inline]
    pub fn insert(&mut self, key: Key, value: Mixed) {
        let cyclic = can_cycle(&value);
        // The copy of a shared array comes first, so it is the copy that is colored.
        match (self.own(), key) {
            // The next entry of a list, which every loop that fills one writes.
            (Store::List(values), Key::Word(word)) if word.cast_unsigned() == values.len() as u64 => values.push(value),
            (Store::Table(table), key) => {
                table.put(key, value.into_slot());
            }
            (Store::List(_), key) => self.put_elsewhere(key, value),
        }
        self.colour(cyclic);
    }

    /// [`Array::insert`] into a list of a key that is not its next one, out of line, so the loop that fills one is small.
    #[inline(never)]
    fn put_elsewhere(&mut self, key: Key, value: Mixed) {
        match (self.own(), key) {
            (Store::List(values), Key::Word(word)) if usize::try_from(word).is_ok_and(|at| at < values.len()) => {
                drop(std::mem::replace(&mut values[word as usize], value));
            }
            (_, key) => {
                self.table().put(key, value.into_slot());
            }
        }
    }

    /// Writes what `change` makes of the key's value, none when the array lacks the key, looking the key up once.
    pub(crate) fn update(&mut self, key: &Key, change: impl FnOnce(Option<Mixed>) -> Mixed) {
        let table = match self.own() {
            Store::Table(table) => table,
            Store::List(values) => {
                if let Key::Word(word) = key
                    && let Some(held) = usize::try_from(*word).ok().and_then(|at| values.get_mut(at))
                {
                    let changed = change(Some(held.clone()));
                    let cyclic = can_cycle(&changed);
                    drop(std::mem::replace(held, changed));
                    self.colour(cyclic);
                    return;
                }
                self.table()
            }
        };
        let cyclic = if let Some(slot) = table.find_mut(key) {
            let changed = change(Some(Mixed::of_slot(slot)));
            let cyclic = can_cycle(&changed);
            write(slot, changed);
            cyclic
        } else {
            let changed = change(None);
            let cyclic = can_cycle(&changed);
            table.put(key.clone(), changed.into_slot());
            cyclic
        };
        self.colour(cyclic);
    }

    /// Writes what `change` makes of the key's value when it is set, and says whether it was.
    pub(crate) fn change(&mut self, key: &Key, change: impl FnOnce(&Mixed) -> Mixed) -> bool {
        let slot = match self.own() {
            Store::Table(table) => table.find_mut(key),
            Store::List(values) => {
                let Key::Word(word) = key else {
                    return false;
                };
                let Some(held) = usize::try_from(*word).ok().and_then(|at| values.get_mut(at)) else {
                    return false;
                };
                if matches!(held, Mixed::Null) {
                    return false;
                }
                let changed = change(held);
                let cyclic = can_cycle(&changed);
                drop(std::mem::replace(held, changed));
                self.colour(cyclic);
                return true;
            }
        };
        let Some(slot) = slot.filter(|slot| through(**slot)[1] != NULL) else {
            return false;
        };
        let changed = change(&borrowed(slot));
        let cyclic = can_cycle(&changed);
        write(slot, changed);
        self.colour(cyclic);

        true
    }

    /// The shared value the key's entry holds, which it makes of the entry's value on the first call, as `&$array[$key]`
    /// does. A missing key is added as null. The array is a table from now on.
    pub fn share(&mut self, key: &Key) -> Shared {
        let table = self.table();
        if table.find(key).is_none() {
            table.put(key.clone(), Mixed::Null.into_slot());
        }
        let Some(slot) = table.find_mut(key) else {
            unreachable!("the key was added above");
        };
        if slot[1] == SHARED {
            // SAFETY: the tag says the word is a shared value, which the slot holds.
            return unsafe { held(slot[0]) };
        }
        let shared = Shared::new(ManuallyDrop::into_inner(borrowed(slot)));
        *slot = [word(shared.clone()), SHARED];
        table.colour();
        self.colour(true);

        shared
    }

    /// [`Array::share`] of a new entry with the next key, as `&$array[]` makes.
    pub fn share_next(&mut self) -> Shared {
        let next = self.table().next_key();
        self.share(&Key::Word(next))
    }

    /// Makes the key's entry hold the shared value, as `$array[$key] = &$value` does. The array is a table from now on.
    pub fn bind(&mut self, key: Key, shared: Shared) {
        let table = self.table();
        if let Some(slot) = table.find_mut(&key) {
            give_up(std::mem::replace(slot, [word(shared), SHARED]));
        } else {
            table.put(key, [word(shared), SHARED]);
        }
        table.colour();
        self.colour(true);
    }

    /// Appends an entry that holds the shared value, as `$array[] = &$value` does.
    pub fn bind_next(&mut self, shared: Shared) {
        let next = self.table().next_key();
        self.bind(Key::Word(next), shared);
    }

    /// The first entry at or after `position`, and the position after it.
    #[must_use]
    pub fn entry_from(&self, position: usize) -> Option<(usize, Key, Mixed)> {
        match self.store() {
            Store::List(values) => {
                values.get(position).map(|value| (position + 1, Key::Word(position as i64), value.clone()))
            }
            Store::Table(table) => {
                let (found, key, slot) = table.entry_from(position)?;

                Some((found + 1, key.clone(), Mixed::of_slot(slot)))
            }
        }
    }

    /// [`Array::entry_from`] written into the two slots a compiled `foreach` reads, each as another holder, with no
    /// value made and read again on the way.
    #[inline]
    pub(crate) fn entry_into(&self, position: usize, key_out: &mut Slot, value_out: &mut Slot) -> Option<usize> {
        match self.store() {
            Store::List(values) => {
                *value_out = values.get(position)?.clone().into_slot();
                *key_out = [position as u64, INT];

                Some(position + 1)
            }
            Store::Table(table) => {
                let (found, key, slot) = table.entry_from(position)?;
                *key_out = match &*key {
                    Key::Word(word) => [word.cast_unsigned(), INT],
                    Key::Text(text) => Mixed::String(text.clone()).into_slot(),
                    Key::Object(object) => Mixed::Object(object.clone()).into_slot(),
                };
                let slot = through(*slot);
                value::hold(slot);
                *value_out = slot;

                Some(found + 1)
            }
        }
    }

    /// The value of the first entry at or after `position`, and the position after it.
    #[must_use]
    #[inline]
    pub fn value_from(&self, position: usize) -> Option<(usize, Mixed)> {
        match self.store() {
            Store::List(values) => values.get(position).map(|value| (position + 1, value.clone())),
            Store::Table(table) => table.entry_from(position).map(|(found, _, slot)| (found + 1, Mixed::of_slot(slot))),
        }
    }

    /// PHP's `$array[] = $value`.
    #[inline]
    pub fn push(&mut self, value: Mixed) {
        match self.taking(&value) {
            Store::List(values) => values.push(value),
            Store::Table(table) => {
                table.put(Key::Word(table.next_key()), value.into_slot());
            }
        }
    }

    pub fn remove(&mut self, key: &Key) -> bool {
        // An array with no such key stays as it is.
        self.get(key).is_some() && self.table().remove(key)
    }

    /// The first entry.
    #[must_use]
    pub fn first(&self) -> Option<(Key, Mixed)> {
        match self.store() {
            Store::List(values) => values.first().map(|value| (Key::Word(0), value.clone())),
            Store::Table(table) => table.end(false).map(|(key, slot)| (key.clone(), Mixed::of_slot(slot))),
        }
    }

    /// The last entry.
    #[must_use]
    pub fn last(&self) -> Option<(Key, Mixed)> {
        match self.store() {
            Store::List(values) => values.last().map(|value| (Key::Word(values.len() as i64 - 1), value.clone())),
            Store::Table(table) => table.end(true).map(|(key, slot)| (key.clone(), Mixed::of_slot(slot))),
        }
    }

    /// PHP's `array_pop`, which gives an int key it takes back to the next `$array[] =`.
    pub fn pop(&mut self) -> Option<Mixed> {
        if self.is_empty() {
            return None;
        }
        // As PHP's does, which sets the pointer back.
        self.rewind();
        match self.own() {
            Store::List(values) => {
                let value = values.change(Vec::pop);
                if values.is_empty() {
                    *self = Self::emptied();
                }

                value
            }
            Store::Table(table) => {
                let (key, value) = table.end(true).map(|(key, slot)| (key.clone(), Mixed::of_slot(slot)))?;
                let next = table.next_key();
                table.remove(&key);
                if key == Key::Word(next.wrapping_sub(1)) {
                    table.set_next_key(next - 1);
                }

                Some(value)
            }
        }
    }

    /// The key of the first value that is `needle`, by `===` or `==`.
    pub(crate) fn position(&self, needle: &Mixed, strict: bool) -> Option<Key> {
        let matches = |value: &Mixed| if strict { needle.identical(value) } else { needle.equals(value) };
        let at = |place: usize| Key::Word(place as i64);
        // An int is found by its number alone, which no value is read out of.
        match (self.store(), needle) {
            (Store::List(values), &Mixed::Int(int)) if strict => {
                values.iter().position(|value| matches!(value, Mixed::Int(held) if *held == int)).map(at)
            }
            (Store::List(values), _) => values.iter().position(matches).map(at),
            (Store::Table(table), _) => {
                table.iter().find(|&(_, slot)| matches(&Mixed::of_slot(slot))).map(|(key, _)| key.clone())
            }
        }
    }

    /// The entries, in the order they were added, each read in place.
    pub(crate) fn entries(&self) -> impl Iterator<Item = (ManuallyDrop<Key>, ManuallyDrop<Mixed>)> {
        let (list, table) = match self.store() {
            Store::List(values) => (Some(&**values), None),
            Store::Table(table) => (None, Some(table)),
        };
        let listed = list.into_iter().flatten().zip(0..).map(|(value, at)| {
            // SAFETY: the copy is never dropped, so the list stays the value's one holder.
            (ManuallyDrop::new(Key::Word(at)), ManuallyDrop::new(unsafe { std::ptr::read(value) }))
        });
        let slots = table.into_iter().flat_map(Keyed::iter);

        listed.chain(slots.map(|(key, slot)| (key.held(), borrowed(slot))))
    }

    pub(crate) fn listed(&self) -> Option<&[Mixed]> {
        match self.store() {
            Store::List(values) => Some(values),
            Store::Table(_) => None,
        }
    }

    /// The key `$array[] =` takes next, which a sort keeps.
    pub(crate) fn next_key(&self) -> Option<i64> {
        match self.store() {
            Store::List(_) => None,
            Store::Table(table) => Some(table.next_key()),
        }
    }

    /// Numbers the next `$array[] =` as the array these entries came from did.
    pub(crate) fn keep_next_key(&mut self, next: i64) {
        if let Store::Table(table) = self.own() {
            table.set_next_key(next);
        }
    }

    /// How many hold the array.
    pub(crate) fn holders(&self) -> i64 {
        self.0.holders()
    }

    /// The entries of an array that isn't a list, each with where its shared value is when it is a reference. A list
    /// has none.
    pub(crate) fn table_entries(&self) -> impl Iterator<Item = (Key, Mixed, Option<*const c_void>)> {
        let table = match self.store() {
            Store::List(_) => None,
            Store::Table(table) => Some(table.listed()),
        };

        table.into_iter().flatten().filter_map(Entry::pair).map(|(key, slot)| {
            let shared = (slot[1] == SHARED).then_some(slot[0] as *const c_void);

            (Key::clone(&key), Mixed::of_slot(slot), shared)
        })
    }

    /// Whether the keys are the values' positions.
    pub(crate) fn is_packed(&self) -> bool {
        matches!(self.store(), Store::List(_))
    }

    /// The entries, in the order they were added.
    #[must_use]
    pub fn iter(&self) -> Iter<'_> {
        match self.store() {
            Store::List(values) => Iter(Walk::List(values.iter().enumerate())),
            Store::Table(table) => Iter(Walk::Table(table.listed().iter())),
        }
    }
}

impl<'array> IntoIterator for &'array Array {
    type Item = (Key, Mixed);
    type IntoIter = Iter<'array>;

    fn into_iter(self) -> Iter<'array> {
        self.iter()
    }
}

/// The entries of an array, in the order they were added. It asks which of the two an array is once, and each entry is
/// one step of that one's own walk.
pub struct Iter<'array>(Walk<'array>);

enum Walk<'array> {
    List(std::iter::Enumerate<std::slice::Iter<'array, Mixed>>),
    Table(std::slice::Iter<'array, Entry>),
}

impl Iterator for Iter<'_> {
    type Item = (Key, Mixed);

    #[inline(always)]
    fn next(&mut self) -> Option<(Key, Mixed)> {
        match &mut self.0 {
            Walk::List(values) => values.next().map(|(at, value)| (Key::Word(at as i64), value.clone())),
            Walk::Table(entries) => {
                entries.find_map(Entry::pair).map(|(key, slot)| (Key::clone(&key), Mixed::of_slot(slot)))
            }
        }
    }
}

/// The key a string is in an array: an int's decimal form is that int.
#[must_use]
pub fn key_of(text: &Text) -> Key {
    number_key(text).map_or_else(|| Key::Text(text.clone()), Key::Word)
}

/// The int a string is the decimal form of.
pub(crate) fn number_key(text: &[u8]) -> Option<i64> {
    let (negative, digits) = match text {
        [b'-', digits @ ..] => (true, digits),
        digits => (false, digits),
    };
    match digits {
        [b'0'] if !negative => return Some(0),
        [b'1'..=b'9', ..] => {}
        _ => return None,
    }

    digits.iter().try_fold(0i64, |number, &digit| {
        let digit = i64::from(digit.checked_sub(b'0').filter(|digit| *digit < 10)?);
        let number = number.checked_mul(10)?;

        if negative { number.checked_sub(digit) } else { number.checked_add(digit) }
    })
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
    if let Mixed::Resource(resource) = value {
        return resource.text();
    }
    assert!(matches!(value, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_)), "an object's text needs its class");
    warn("Array to string conversion");

    b"Array".to_vec()
}
