//! What compiled PHP calls on an array and on a value of any type. A value is its two words, the second of which says
//! what the first one is.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

use std::cmp::Ordering;
use std::mem::ManuallyDrop;

use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::Number;
use crate::mixed::borrowed;
use crate::mixed::key_of;
use crate::mixed::number_key;
use crate::mixed::number_of;
use crate::mixed::numeric_order;
use crate::mixed::text_of;
use crate::value::Key;
use crate::value::Slot;
use crate::value::Text;

/// The key PHP reads a value as.
///
/// # Panics
///
/// Panics for an array and an object, which are no keys.
#[must_use]
pub fn key(value: &Mixed) -> Key {
    match value {
        Mixed::Null => Key::Text(Text::new(Vec::new())),
        Mixed::Bool(value) => Key::Word(i64::from(*value)),
        Mixed::Int(value) => Key::Word(*value),
        Mixed::Float(value) => Key::Word(*value as i64),
        Mixed::String(text) => key_of(text),
        Mixed::Resource(resource) => Key::Word(resource.id()),
        Mixed::Array(_) | Mixed::Object(_) => panic!("Illegal offset type"),
    }
}

/// Runs `read` on the key PHP reads the value as, which takes no holder of a `string`, as a lookup needs none.
#[inline]
pub fn with_key<R>(value: &Mixed, read: impl FnOnce(&Key) -> R) -> R {
    let Mixed::String(text) = value else {
        return read(&key(value));
    };
    match number_key(text) {
        Some(word) => read(&Key::Word(word)),
        // SAFETY: the key is another view of `value`'s holder, which outlives the call, and is never dropped.
        None => read(&ManuallyDrop::new(Key::Text(unsafe { std::ptr::read(text) }))),
    }
}

/// The value a key is.
#[must_use]
pub fn key_value(key: &Key) -> Mixed {
    match key {
        Key::Word(word) => Mixed::Int(*word),
        Key::Text(text) => Mixed::String(text.clone()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_new() -> Array {
    Array::new()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_count(array: ManuallyDrop<Array>) -> i64 {
    array.len() as i64
}

/// Writes the value of the key to `out`, as another holder of it, or null when the array lacks the key.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_get(array: ManuallyDrop<Array>, word: u64, tag: u64, out: &mut Slot) {
    *out = with_words(word, tag, |key| array.get(key)).unwrap_or(Mixed::Null).into_slot();
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_isset(array: ManuallyDrop<Array>, word: u64, tag: u64) -> bool {
    with_words(word, tag, |key| array.is_set(key))
}

/// Whether the array has the key, a null value or not.
pub(crate) fn sharp_array_has(array: &Array, word: u64, tag: u64) -> bool {
    with_words(word, tag, |key| array.get(key).is_some())
}

/// Sets a key of the array the slot holds, which takes the value and leaves the key to the caller.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_set(array: &mut Array, word: u64, tag: u64, value_word: u64, value_tag: u64) {
    array.insert(key(&borrowed(&[word, tag])), owned(value_word, value_tag));
}

/// Adds a value to the array the slot holds, which takes it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_push(array: &mut Array, word: u64, tag: u64) {
    array.push(owned(word, tag));
}

/// PHP's `$array[$key]++`.
///
/// # Panics
///
/// Panics for a value that is no number and not null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_increment(array: &mut Array, word: u64, tag: u64) {
    with_words(word, tag, |key| increment(array, key));
}

/// PHP's `$array[$key]++`.
///
/// # Panics
///
/// Panics for a value that is no number and not null.
pub fn increment(array: &mut Array, key: &Key) {
    array.update(key, |held| match held {
        None => Mixed::Int(1),
        Some(value) => incremented(&value),
    });
}

/// PHP's `++` of the key's value when it is set, and whether it was: the lookup of `isset` and the one of `++` in one.
pub fn increment_set(array: &mut Array, key: &Key) -> bool {
    array.change(key, incremented)
}

fn incremented(value: &Mixed) -> Mixed {
    match value {
        Mixed::Null => Mixed::Int(1),
        Mixed::Int(value) => value.checked_add(1).map_or(Mixed::Float(*value as f64 + 1.0), Mixed::Int),
        Mixed::Float(value) => Mixed::Float(value + 1.0),
        _ => panic!("Cannot increment this value"),
    }
}

/// Writes the key and the value of the first entry at or after `position`, as other holders of them, and moves
/// `position` past it. Says whether there was one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_next(
    array: ManuallyDrop<Array>,
    position: &mut usize,
    key_out: &mut Slot,
    value_out: &mut Slot,
) -> bool {
    let Some((next, key, value)) = array.entry_from(*position) else {
        return false;
    };
    *key_out = key_value(&key).into_slot();
    *value_out = value.into_slot();
    *position = next;

    true
}

/// Runs `read` on the key PHP reads the value of the two words as. The caller stays their holder.
fn with_words<R>(word: u64, tag: u64, read: impl FnOnce(&Key) -> R) -> R {
    with_key(&borrowed(&[word, tag]), read)
}

/// The value the two words are, whose holder it becomes.
pub(crate) fn owned(word: u64, tag: u64) -> Mixed {
    let value = Mixed::of_slot(&[word, tag]);
    // `of_slot` made another holder, so the one the words were is given up.
    crate::value::give_up([word, tag]);

    value
}

/// PHP's `(int)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_int(word: u64, tag: u64) -> i64 {
    int(&Mixed::of_slot(&[word, tag]))
}

/// PHP's `(int)` of a value.
#[must_use]
pub fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Null => 0,
        Mixed::Bool(value) => i64::from(*value),
        Mixed::Int(value) => *value,
        Mixed::Float(value) => *value as i64,
        Mixed::String(text) => {
            crate::number::numeric_prefix(text)
                .and_then(|(written, float)| {
                    if float { written.parse::<f64>().ok().map(|value| value as i64) } else { written.parse().ok() }
                })
                .unwrap_or(0)
        }
        Mixed::Array(array) => i64::from(!array.is_empty()),
        Mixed::Object(_) => 1,
        Mixed::Resource(resource) => resource.id(),
    }
}

/// PHP's `(string)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_text(word: u64, tag: u64) -> Text {
    text(&Mixed::of_slot(&[word, tag]))
}

/// PHP's `(string)` of a value.
#[must_use]
pub fn text(value: &Mixed) -> Text {
    match value {
        Mixed::String(text) => text.clone(),
        other => Text::new(text_of(other, &mut |_| {})),
    }
}

/// A value as PHP's arithmetic reads it.
///
/// # Panics
///
/// Panics for a text that is no number, an array and an object, as PHP's `TypeError` does.
fn number(value: &Mixed) -> Number {
    match value {
        Mixed::Null => Number::Int(0),
        Mixed::Bool(value) => Number::Int(i64::from(*value)),
        Mixed::Int(value) => Number::Int(*value),
        Mixed::Float(value) => Number::Float(*value),
        Mixed::String(text) => {
            number_of(text).unwrap_or_else(|| panic!("Unsupported operand types: a non-numeric string"))
        }
        Mixed::Array(_) | Mixed::Object(_) | Mixed::Resource(_) => panic!("Unsupported operand types"),
    }
}

fn float(number: &Number) -> f64 {
    match number {
        Number::Int(value) => *value as f64,
        Number::Float(value) => *value,
    }
}

/// PHP's `+`, `-`, `*`, `/` and `%`, in the order compiled code numbers them.
fn arithmetic(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    if let (0, Mixed::Array(one), Mixed::Array(two)) = (operator, one, two) {
        let mut union = one.clone();
        for (key, value) in two.iter() {
            if union.get(&key).is_none() {
                union.insert(key, value);
            }
        }

        return Mixed::Array(union);
    }
    let (one, two) = (number(one), number(two));
    if operator == 4 {
        let whole = |number: &Number| match number {
            Number::Int(value) => *value,
            Number::Float(value) => *value as i64,
        };
        let divisor = whole(&two);
        assert!(divisor != 0, "Modulo by zero");

        return Mixed::Int(whole(&one).checked_rem(divisor).unwrap_or(0));
    }
    assert!(operator != 3 || float(&two) != 0.0, "Division by zero");
    if let (Number::Int(one), Number::Int(two)) = (&one, &two) {
        let exact = match operator {
            0 => one.checked_add(*two),
            1 => one.checked_sub(*two),
            2 => one.checked_mul(*two),
            _ => one.checked_rem(*two).filter(|rest| *rest == 0).and_then(|_| one.checked_div(*two)),
        };
        if let Some(value) = exact {
            return Mixed::Int(value);
        }
    }
    let (one, two) = (float(&one), float(&two));

    Mixed::Float(match operator {
        0 => one + two,
        1 => one - two,
        2 => one * two,
        _ => one / two,
    })
}

/// PHP's order of two values, none for two that have no order, as a `NAN` has none.
///
/// # Panics
///
/// Panics for two arrays or two objects, which this does not order yet.
pub(crate) fn order(one: &Mixed, two: &Mixed) -> Option<Ordering> {
    match (one, two) {
        (Mixed::String(one), Mixed::String(two)) => numeric_order(one, two).or_else(|| Some((**one).cmp(&**two))),
        (Mixed::Null, Mixed::String(two)) => Some([].as_slice().cmp(&**two)),
        (Mixed::String(one), Mixed::Null) => Some((**one).cmp(&[][..])),
        (Mixed::Null | Mixed::Bool(_), _) | (_, Mixed::Null | Mixed::Bool(_)) => {
            Some(one.to_bool().cmp(&two.to_bool()))
        }
        (Mixed::String(text), Mixed::Int(_) | Mixed::Float(_)) if number_of(text).is_none() => {
            Some((**text).cmp(&text_of(two, &mut |_| {})))
        }
        (Mixed::Int(_) | Mixed::Float(_), Mixed::String(text)) if number_of(text).is_none() => {
            Some(text_of(one, &mut |_| {}).as_slice().cmp(&**text))
        }
        (Mixed::Array(_) | Mixed::Object(_), _) | (_, Mixed::Array(_) | Mixed::Object(_)) => {
            panic!("These values have no order here yet")
        }
        _ => match (number(one), number(two)) {
            (Number::Int(one), Number::Int(two)) => Some(one.cmp(&two)),
            (one, two) => float(&one).partial_cmp(&float(&two)),
        },
    }
}

/// An operator on two values of any type, which compiled code numbers as `mir::MixedOperator` does. It leaves the
/// operands to the caller.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_operator(
    operator: u64,
    one_word: u64,
    one_tag: u64,
    two_word: u64,
    two_tag: u64,
    out: &mut Slot,
) {
    let (one, two) = (Mixed::of_slot(&[one_word, one_tag]), Mixed::of_slot(&[two_word, two_tag]));
    *out = self::operator(operator, &one, &two).into_slot();
}

/// PHP's operator on two values, which `operator` numbers as compiled code does.
#[must_use]
pub fn operator(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    match operator {
        0..=4 => arithmetic(operator, one, two),
        5 => Mixed::Bool(one.equals(two)),
        6 => Mixed::Bool(!one.equals(two)),
        7 => Mixed::Bool(one.identical(two)),
        8 => Mixed::Bool(!one.identical(two)),
        9 => Mixed::Bool(order(one, two) == Some(Ordering::Less)),
        10 => Mixed::Bool(matches!(order(one, two), Some(Ordering::Less | Ordering::Equal))),
        11 => Mixed::Bool(order(one, two) == Some(Ordering::Greater)),
        _ => Mixed::Bool(matches!(order(one, two), Some(Ordering::Greater | Ordering::Equal))),
    }
}

const NULL: u64 = 1;
const BOOL: u64 = 2;
const INT: u64 = 4;
const FLOAT: u64 = 8;
const STRING: u64 = 16;
const ARRAY: u64 = 32;
const OBJECT: u64 = 64;
const STRICT: u64 = 128;

/// PHP's check of a value against a declared type, which `mask` names, at a parameter, a return or a property. It takes
/// the value and writes the one the type reads it as.
///
/// # Panics
///
/// Panics where PHP throws a `TypeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_check(word: u64, tag: u64, mask: u64, out: &mut Slot) {
    *out = check(owned(word, tag), mask).into_slot();
}

/// The value a declared type, which `mask` names, reads the value as.
///
/// # Panics
///
/// Panics where PHP throws a `TypeError`.
#[must_use]
pub fn check(value: Mixed, mask: u64) -> Mixed {
    let takes = |bit: u64| mask & bit != 0;
    let own = match value {
        Mixed::Null => NULL,
        Mixed::Bool(_) => BOOL,
        Mixed::Int(_) => INT,
        Mixed::Float(_) => FLOAT,
        Mixed::String(_) => STRING,
        Mixed::Array(_) => ARRAY,
        Mixed::Object(_) => OBJECT,
        Mixed::Resource(_) => 0,
    };
    if takes(own) {
        return value;
    }
    let weak = !takes(STRICT);
    let read = match &value {
        Mixed::Int(int) if takes(FLOAT) => Some(Mixed::Float(*int as f64)),
        Mixed::String(text) if weak && takes(INT | FLOAT) => match number_of(text) {
            Some(Number::Int(int)) if takes(INT) => Some(Mixed::Int(int)),
            Some(Number::Int(int)) => Some(Mixed::Float(int as f64)),
            Some(Number::Float(float)) if takes(FLOAT) => Some(Mixed::Float(float)),
            Some(Number::Float(float)) if float.fract() == 0.0 => Some(Mixed::Int(float as i64)),
            _ => None,
        },
        Mixed::Float(float) if weak && takes(INT) && float.fract() == 0.0 => Some(Mixed::Int(*float as i64)),
        Mixed::Bool(bool) if weak && takes(INT) => Some(Mixed::Int(i64::from(*bool))),
        Mixed::Int(_) | Mixed::Float(_) | Mixed::Bool(_) if weak && takes(STRING) => {
            Some(Mixed::String(Text::new(text_of(&value, &mut |_| {}))))
        }
        Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) if weak && takes(BOOL) => Some(Mixed::Bool(value.to_bool())),
        _ => None,
    };
    read.unwrap_or_else(|| panic!("TypeError: a value of a type its place does not take"))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_bool(word: u64, tag: u64) -> bool {
    Mixed::of_slot(&[word, tag]).to_bool()
}

/// PHP's `(float)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_float(word: u64, tag: u64) -> f64 {
    float_of(&Mixed::of_slot(&[word, tag]))
}

/// PHP's `(float)` of a value.
#[must_use]
pub fn float_of(value: &Mixed) -> f64 {
    match value {
        Mixed::Float(value) => *value,
        Mixed::String(text) => {
            crate::number::numeric_prefix(text).and_then(|(written, _)| written.parse().ok()).unwrap_or(0.0)
        }
        _ => int(value) as f64,
    }
}

/// A value as PHP's arithmetic reads it.
///
/// # Panics
///
/// Panics for a text that is no number, an array and an object, as PHP's `TypeError` does.
fn number(value: &Mixed) -> Number {
    match value {
        Mixed::Null => Number::Int(0),
        Mixed::Bool(value) => Number::Int(i64::from(*value)),
        Mixed::Int(value) => Number::Int(*value),
        Mixed::Float(value) => Number::Float(*value),
        Mixed::String(text) => {
            number_of(text).unwrap_or_else(|| panic!("Unsupported operand types: a non-numeric string"))
        }
        Mixed::Array(_) | Mixed::Object(_) => panic!("Unsupported operand types"),
    }
}

fn float(number: &Number) -> f64 {
    match number {
        Number::Int(value) => *value as f64,
        Number::Float(value) => *value,
    }
}

/// PHP's `+`, `-`, `*`, `/` and `%`, in the order compiled code numbers them.
fn arithmetic(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    if let (0, Mixed::Array(one), Mixed::Array(two)) = (operator, one, two) {
        let mut union = one.clone();
        for (key, value) in two.iter() {
            if union.get(&key).is_none() {
                union.insert(key, value);
            }
        }

        return Mixed::Array(union);
    }
    let (one, two) = (number(one), number(two));
    if operator == 4 {
        let whole = |number: &Number| match number {
            Number::Int(value) => *value,
            Number::Float(value) => *value as i64,
        };
        let divisor = whole(&two);
        assert!(divisor != 0, "Modulo by zero");

        return Mixed::Int(whole(&one).checked_rem(divisor).unwrap_or(0));
    }
    assert!(operator != 3 || float(&two) != 0.0, "Division by zero");
    if let (Number::Int(one), Number::Int(two)) = (&one, &two) {
        let exact = match operator {
            0 => one.checked_add(*two),
            1 => one.checked_sub(*two),
            2 => one.checked_mul(*two),
            _ => one.checked_rem(*two).filter(|rest| *rest == 0).and_then(|_| one.checked_div(*two)),
        };
        if let Some(value) = exact {
            return Mixed::Int(value);
        }
    }
    let (one, two) = (float(&one), float(&two));

    Mixed::Float(match operator {
        0 => one + two,
        1 => one - two,
        2 => one * two,
        _ => one / two,
    })
}

/// PHP's order of two values, none for two that have no order, as a `NAN` has none.
///
/// # Panics
///
/// Panics for two arrays or two objects, which this does not order yet.
pub(crate) fn order(one: &Mixed, two: &Mixed) -> Option<Ordering> {
    match (one, two) {
        (Mixed::String(one), Mixed::String(two)) => numeric_order(one, two).or_else(|| Some((**one).cmp(&**two))),
        (Mixed::Null, Mixed::String(two)) => Some([].as_slice().cmp(&**two)),
        (Mixed::String(one), Mixed::Null) => Some((**one).cmp(&[][..])),
        (Mixed::Null | Mixed::Bool(_), _) | (_, Mixed::Null | Mixed::Bool(_)) => {
            Some(one.to_bool().cmp(&two.to_bool()))
        }
        (Mixed::String(text), Mixed::Int(_) | Mixed::Float(_)) if number_of(text).is_none() => {
            Some((**text).cmp(&text_of(two, &mut |_| {})))
        }
        (Mixed::Int(_) | Mixed::Float(_), Mixed::String(text)) if number_of(text).is_none() => {
            Some(text_of(one, &mut |_| {}).as_slice().cmp(&**text))
        }
        (Mixed::Array(_) | Mixed::Object(_), _) | (_, Mixed::Array(_) | Mixed::Object(_)) => {
            panic!("These values have no order here yet")
        }
        _ => match (number(one), number(two)) {
            (Number::Int(one), Number::Int(two)) => Some(one.cmp(&two)),
            (one, two) => float(&one).partial_cmp(&float(&two)),
        },
    }
}

/// An operator on two values of any type, which compiled code numbers as `mir::MixedOperator` does. It leaves the
/// operands to the caller.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_operator(
    operator: u64,
    one_word: u64,
    one_tag: u64,
    two_word: u64,
    two_tag: u64,
    out: &mut Slot,
) {
    let (one, two) = (Mixed::of_slot(&[one_word, one_tag]), Mixed::of_slot(&[two_word, two_tag]));
    *out = self::operator(operator, &one, &two).into_slot();
}

/// PHP's operator on two values, which `operator` numbers as compiled code does.
#[must_use]
pub fn operator(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    match operator {
        0..=4 => arithmetic(operator, one, two),
        5 => Mixed::Bool(one.equals(two)),
        6 => Mixed::Bool(!one.equals(two)),
        7 => Mixed::Bool(one.identical(two)),
        8 => Mixed::Bool(!one.identical(two)),
        9 => Mixed::Bool(order(one, two) == Some(Ordering::Less)),
        10 => Mixed::Bool(matches!(order(one, two), Some(Ordering::Less | Ordering::Equal))),
        11 => Mixed::Bool(order(one, two) == Some(Ordering::Greater)),
        _ => Mixed::Bool(matches!(order(one, two), Some(Ordering::Greater | Ordering::Equal))),
    }
}

const NULL: u64 = 1;
const BOOL: u64 = 2;
const INT: u64 = 4;
const FLOAT: u64 = 8;
const STRING: u64 = 16;
const ARRAY: u64 = 32;
const OBJECT: u64 = 64;
const STRICT: u64 = 128;

/// PHP's check of a value against a declared type, which `mask` names, at a parameter, a return or a property. It takes
/// the value and writes the one the type reads it as.
///
/// # Panics
///
/// Panics where PHP throws a `TypeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_check(word: u64, tag: u64, mask: u64, out: &mut Slot) {
    *out = check(owned(word, tag), mask).into_slot();
}

/// The value a declared type, which `mask` names, reads the value as.
///
/// # Panics
///
/// Panics where PHP throws a `TypeError`.
#[must_use]
pub fn check(value: Mixed, mask: u64) -> Mixed {
    let takes = |bit: u64| mask & bit != 0;
    let own = match value {
        Mixed::Null => NULL,
        Mixed::Bool(_) => BOOL,
        Mixed::Int(_) => INT,
        Mixed::Float(_) => FLOAT,
        Mixed::String(_) => STRING,
        Mixed::Array(_) => ARRAY,
        Mixed::Object(_) => OBJECT,
    };
    if takes(own) {
        return value;
    }
    let weak = !takes(STRICT);
    let read = match &value {
        Mixed::Int(int) if takes(FLOAT) => Some(Mixed::Float(*int as f64)),
        Mixed::String(text) if weak && takes(INT | FLOAT) => match number_of(text) {
            Some(Number::Int(int)) if takes(INT) => Some(Mixed::Int(int)),
            Some(Number::Int(int)) => Some(Mixed::Float(int as f64)),
            Some(Number::Float(float)) if takes(FLOAT) => Some(Mixed::Float(float)),
            Some(Number::Float(float)) if float.fract() == 0.0 => Some(Mixed::Int(float as i64)),
            _ => None,
        },
        Mixed::Float(float) if weak && takes(INT) && float.fract() == 0.0 => Some(Mixed::Int(*float as i64)),
        Mixed::Bool(bool) if weak && takes(INT) => Some(Mixed::Int(i64::from(*bool))),
        Mixed::Int(_) | Mixed::Float(_) | Mixed::Bool(_) if weak && takes(STRING) => {
            Some(Mixed::String(Text::new(text_of(&value, &mut |_| {}))))
        }
        Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) if weak && takes(BOOL) => Some(Mixed::Bool(value.to_bool())),
        _ => None,
    };
    read.unwrap_or_else(|| panic!("TypeError: a value of a type its place does not take"))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_bool(word: u64, tag: u64) -> bool {
    Mixed::of_slot(&[word, tag]).to_bool()
}

/// PHP's `(float)` of a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_float(word: u64, tag: u64) -> f64 {
    float_of(&Mixed::of_slot(&[word, tag]))
}

/// PHP's `(float)` of a value.
#[must_use]
pub fn float_of(value: &Mixed) -> f64 {
    match value {
        Mixed::Float(value) => *value,
        Mixed::String(text) => {
            crate::number::numeric_prefix(text).and_then(|(written, _)| written.parse().ok()).unwrap_or(0.0)
        }
        _ => int(value) as f64,
    }
}
