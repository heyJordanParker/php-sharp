//! What compiled PHP calls on an array and on a value of any type. A value is its two words, the second of which says
//! what the first one is.

#![expect(clippy::float_arithmetic, reason = "these are the running program's own `float`s")]

use crate::var::unserialize;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use crate::DEPRECATION;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::Number;
use crate::mixed::borrowed;
use crate::mixed::key_of;
use crate::mixed::number_key;
use crate::mixed::number_of;
use crate::mixed::numeric_order;
use crate::mixed::text_of;
use crate::names;
use crate::number::is_numeric;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Slot;
use crate::value::Text;

/// The key PHP reads a value as.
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
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) => panic!("Illegal offset type"),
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
        Key::Object(object) => Mixed::Object(object.clone()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_new() -> Array {
    Array::new()
}

/// The array of literals the compiler stored as `serialize` writes one.
///
/// # Safety
///
/// `text` points at `length` bytes.
///
/// # Panics
///
/// Panics where the bytes are no stored array, which the compiler never writes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_array_literal(text: *const u8, length: usize) -> Array {
    // SAFETY: the caller gives `length` bytes.
    let stored = unsafe { std::slice::from_raw_parts(text, length) };
    let read = unserialize(stored, &mut |_| {});
    let Ok(Mixed::Array(array)) = read else { panic!("The compiler stored an array the runtime does not read.") };

    array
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

/// PHP's `...$values` in an array literal, which takes them.
///
/// # Panics
///
/// Panics for a value that is no array.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_array_spread(array: &mut Array, word: u64, tag: u64) {
    spread(array, &owned(word, tag));
}

/// Adds each value under an `int` key at the next key of the array, and sets each under a `string` key at its own.
///
/// # Panics
///
/// Panics for a value that is no array, as PHP's `Error` does.
pub fn spread(array: &mut Array, values: &Mixed) {
    let Mixed::Array(values) = values.clone().received() else {
        panic!("Only arrays and Traversables can be unpacked");
    };
    for (key, value) in values.iter() {
        match key {
            Key::Word(_) => array.push(value),
            key => array.insert(key, value),
        }
    }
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
    stepped(value, true)
}

/// PHP's `++` and `--`, which count a text that is no number up as letters and digits, and never down.
fn stepped(value: &Mixed, up: bool) -> Mixed {
    let (verb, by) = if up { ("Increment", 1) } else { ("Decrement", -1) };
    match value {
        Mixed::Null if up => Mixed::Int(1),
        Mixed::Null | Mixed::Bool(_) => {
            let kind = if matches!(value, Mixed::Null) { "null" } else { "bool" };
            names::warn(&format!(
                "{verb} on type {kind} has no effect, this will change in the next major version of PHP"
            ));

            value.clone()
        }
        Mixed::Int(int) => int.checked_add(by).map_or_else(|| Mixed::Float(*int as f64 + by as f64), Mixed::Int),
        Mixed::Float(float) => Mixed::Float(float + by as f64),
        Mixed::String(text) if is_numeric(text) => match number(value) {
            Number::Int(int) => stepped(&Mixed::Int(int), up),
            Number::Float(float) => stepped(&Mixed::Float(float), up),
        },
        Mixed::String(text) if up => {
            names::warn(&format!(
                "{DEPRECATION}Increment on non-numeric string is deprecated, use str_increment() instead"
            ));

            Mixed::String(Text::new(counted_up(text)))
        }
        Mixed::String(text) if text.is_empty() => {
            names::warn(&format!("{DEPRECATION}Decrement on empty string is deprecated as non-numeric"));

            Mixed::Int(-1)
        }
        Mixed::String(_) => {
            names::warn(&format!("{DEPRECATION}Decrement on non-numeric string has no effect and is deprecated"));

            value.clone()
        }
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) | Mixed::Resource(_) => {
            let why = format!("Cannot {} {}", verb.to_ascii_lowercase(), names::type_name(value));
            assert!(names::raise(b"TypeError", &why), "{why}");

            value.clone()
        }
    }
}

/// The text after this one: `a` after `z` and `0` after `9` carry to the left, up to a byte that is neither.
fn counted_up(text: &[u8]) -> Vec<u8> {
    let mut counted = text.to_vec();
    let mut carried = b'1';
    for byte in counted.iter_mut().rev() {
        let (first, last, next) = match *byte {
            b'a'..=b'z' => (b'a', b'z', b'a'),
            b'A'..=b'Z' => (b'A', b'Z', b'A'),
            b'0'..=b'9' => (b'0', b'9', b'1'),
            _ => return counted,
        };
        if *byte != last {
            *byte += 1;

            return counted;
        }
        *byte = first;
        carried = next;
    }
    counted.insert(0, carried);

    counted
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
    let next = array.entry_into(*position, key_out, value_out);
    *position = next.unwrap_or(*position);

    next.is_some()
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
        Mixed::Map(table) | Mixed::Set(table) => i64::from(!table.is_empty()),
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
        Mixed::Object(_) => object_text(value),
        other => Text::new(text_of(other, &mut |why| names::warn(why))),
    }
}

/// What an object's `__toString` gives, or PHP's `Error` for one that has none.
fn object_text(object: &Mixed) -> Text {
    let class = names::class_of(object, b"");
    if names::has_method(&class, b"__toString")
        && let Mixed::String(text) = names::invoke_method(b"__toString", vec![object.clone()], &class)
    {
        return text;
    }
    if !crate::throw::throwing() {
        let named = String::from_utf8_lossy(&class);
        let message = format!("Object of class {named} could not be converted to string");
        assert!(names::raise(b"error", &message), "{message}");
    }

    Text::new(Vec::new())
}

/// A value as PHP's arithmetic reads it.
///
/// # Panics
///
/// Panics for a text that starts with no number, an array and an object, as PHP's `TypeError` does.
fn number(value: &Mixed) -> Number {
    match value {
        Mixed::Null => Number::Int(0),
        Mixed::Bool(value) => Number::Int(i64::from(*value)),
        Mixed::Int(value) => Number::Int(*value),
        Mixed::Float(value) => Number::Float(*value),
        Mixed::String(text) => number_of(text)
            // A text that only starts with a number is that number.
            .or_else(|| number_of(crate::number::numeric_prefix(text)?.0.as_bytes()))
            .unwrap_or_else(|| panic!("Unsupported operand types: a non-numeric string")),
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) | Mixed::Resource(_) => {
            panic!("Unsupported operand types")
        }
    }
}

/// An operand of an operator that takes any value, with PHP's warning for a text that holds more than its number.
fn operand(value: &Mixed) -> Number {
    if let Mixed::String(text) = value
        && !is_numeric(text)
    {
        names::warn("A non-numeric value encountered");
    }

    number(value)
}

/// An operand of `%`, a bit operator and a shift, which read an `int`, with PHP's warning for a fraction they drop.
fn int_operand(value: &Mixed) -> i64 {
    match operand(value) {
        Number::Int(value) => value,
        Number::Float(value) => {
            let whole = value as i64;
            if whole as f64 != value {
                let written = String::from_utf8_lossy(&crate::number::float_text(value, None)).into_owned();
                names::warn(&format!("{DEPRECATION}Implicit conversion from float {written} to int loses precision"));
            }

            whole
        }
    }
}

fn float(number: &Number) -> f64 {
    match number {
        Number::Int(value) => *value as f64,
        Number::Float(value) => *value,
    }
}

/// PHP's `+`, `-`, `*`, `/` and `%`, in the order compiled code numbers them.
/// PHP's `**`, which gives an `int` where both are and the result fits one.
fn power(one: &Mixed, two: &Mixed) -> Mixed {
    if no_number(one) || no_number(two) {
        if !no_number(one) {
            operand(one);
        }
        let why = format!("Unsupported operand types: {} ** {}", names::operand_name(one), names::operand_name(two));
        assert!(names::raise(b"TypeError", &why), "{why}");

        return Mixed::Null;
    }
    let (one, two) = (operand(one), operand(two));
    if let (Number::Int(one), Number::Int(two)) = (&one, &two)
        && let Some(value) = u32::try_from(*two).ok().and_then(|two| one.checked_pow(two))
    {
        return Mixed::Int(value);
    }

    Mixed::Float(float(&one).powf(float(&two)))
}

/// PHP's `&`, `|`, `^`, `<<`, `>>` and `~`, which the first three and `~` run byte by byte on `string`s.
fn bitwise(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    let joined = |one: u8, two: u8| match operator {
        13 => one & two,
        14 => one | two,
        _ => one ^ two,
    };
    match (operator, one, two) {
        (18, Mixed::String(one), _) => {
            return Mixed::String(Text::new(one.iter().map(|byte| !byte).collect()));
        }
        (13..=15, Mixed::String(one), Mixed::String(two)) => {
            let (one, two): (&[u8], &[u8]) = (one, two);
            let mut made: Vec<u8> = one.iter().zip(two).map(|(one, two)| joined(*one, *two)).collect();
            // `|` keeps the rest of the longer one, and the others stop at the shorter.
            if operator == 14 {
                let longer = if one.len() > two.len() { one } else { two };
                made.extend_from_slice(&longer[made.len()..]);
            }

            return Mixed::String(Text::new(made));
        }
        _ => {}
    }
    if no_number(one) || no_number(two) {
        if !no_number(one) {
            int_operand(one);
        }
        let symbol = ["&", "|", "^", "<<", ">>", "~"].get(operator as usize - 13).copied().unwrap_or("?");
        let why =
            format!("Unsupported operand types: {} {symbol} {}", names::operand_name(one), names::operand_name(two));
        assert!(names::raise(b"TypeError", &why), "{why}");

        return Mixed::Null;
    }
    let (one, two) = (int_operand(one), int_operand(two));
    if matches!(operator, 16 | 17) && two < 0 {
        assert!(names::raise(b"ArithmeticError", "Bit shift by negative number"), "Bit shift by negative number");

        return Mixed::Null;
    }
    let by = u32::try_from(two).unwrap_or(u32::MAX);

    Mixed::Int(match operator {
        13 => one & two,
        14 => one | two,
        15 => one ^ two,
        16 => one.checked_shl(by).unwrap_or(0),
        17 => one.checked_shr(by).unwrap_or(if one < 0 { -1 } else { 0 }),
        _ => !one,
    })
}

/// Throws PHP's `DivisionByZeroError`, and gives what an operator that threw gives.
fn divided_by_zero(why: &str) -> Mixed {
    assert!(names::raise(b"DivisionByZeroError", why), "{why}");

    Mixed::Null
}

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
    if no_number(one) || no_number(two) {
        if !no_number(one) {
            if operator == 4 {
                int_operand(one);
            } else {
                operand(one);
            }
        }
        let symbol = ["+", "-", "*", "/", "%"].get(operator as usize).copied().unwrap_or("?");
        let why =
            format!("Unsupported operand types: {} {symbol} {}", names::operand_name(one), names::operand_name(two));
        assert!(names::raise(b"TypeError", &why), "{why}");

        return Mixed::Null;
    }
    if operator == 4 {
        let (dividend, divisor) = (int_operand(one), int_operand(two));
        if divisor == 0 {
            return divided_by_zero("Modulo by zero");
        }

        return Mixed::Int(dividend.checked_rem(divisor).unwrap_or(0));
    }
    let (one, two) = (operand(one), operand(two));
    if operator == 3 && float(&two) == 0.0 {
        return divided_by_zero("Division by zero");
    }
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
/// Panics for a `Map`, a `Set`, or an object beside a value of another kind, which this does not order yet.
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
        (Mixed::Object(_), Mixed::Object(_)) => crate::mixed::object_order(one, two),
        (Mixed::Array(one), Mixed::Array(two)) => Some(crate::mixed::compare_arrays(one, two)),
        // An array is past every value that is no array, but the null and the bool above.
        (Mixed::Array(_), Mixed::String(_) | Mixed::Int(_) | Mixed::Float(_)) => Some(Ordering::Greater),
        (Mixed::String(_) | Mixed::Int(_) | Mixed::Float(_), Mixed::Array(_)) => Some(Ordering::Less),
        (Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_), _)
        | (_, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_)) => {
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

/// Whether PHP's arithmetic refuses the value, whatever the other one is.
#[must_use]
pub fn refuses(value: &Mixed) -> bool {
    matches!(value, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) | Mixed::Resource(_))
}

/// Whether an operator that reads numbers reads none from the value: one PHP's arithmetic refuses, or a text that
/// starts with no number.
#[must_use]
pub fn no_number(value: &Mixed) -> bool {
    refuses(value) || matches!(value, Mixed::String(text) if crate::number::numeric_prefix(text).is_none())
}

/// Whether the operator divides by zero, and whether it is `%`, which PHP words apart.
#[must_use]
pub fn divides_by_zero(operator: u64, two: &Mixed) -> Option<bool> {
    // The operator throws for a value it reads no number from.
    if no_number(two) {
        return None;
    }
    let zero = match operator {
        3 => float(&number(two)) == 0.0,
        4 => match number(two) {
            Number::Int(value) => value == 0,
            Number::Float(value) => value as i64 == 0,
        },
        _ => false,
    };

    zero.then_some(operator == 4)
}

/// PHP's operator on two values, which `operator` numbers as compiled code does.
#[must_use]
pub fn operator(operator: u64, one: &Mixed, two: &Mixed) -> Mixed {
    match operator {
        0..=4 => arithmetic(operator, one, two),
        13..=18 => bitwise(operator, one, two),
        19 => Mixed::Int(order(one, two).map_or(1, |order| order as i64)),
        20 => power(one, two),
        21 => stepped(one, true),
        22 => stepped(one, false),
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
pub(crate) const STRICT: u64 = 128;
/// An object of `stdClass`, where `OBJECT` takes one of any class.
const STD_CLASS: u64 = 256;

/// PHP's check of a value against a declared type, which `mask` names, at a parameter, a return or a property.
///
/// It takes the value and writes the one the type reads it as. For a value the type doesn't take, it writes `null`,
/// throws the `TypeError` that says `told`, and gives 1.
///
/// # Panics
///
/// Panics where the program has no compiled `TypeError`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_mixed_check(word: u64, tag: u64, mask: u64, out: &mut Slot, told: Text) -> u64 {
    match read_as(owned(word, tag), mask) {
        Ok(read) => {
            *out = read.into_slot();
            0
        }
        Err(value) => {
            refused(&value, &told);
            *out = Mixed::Null.into_slot();
            1
        }
    }
}

/// Throws PHP's `TypeError` to the compiled code that runs this. `told` holds a zero byte where the given type goes.
///
/// # Panics
///
/// Panics where the program has no compiled `TypeError`.
fn refused(given: &Mixed, told: &[u8]) {
    let why = refusal(given, told);
    assert!(crate::names::raise(b"typeerror", &why), "{why}");
}

/// The type of a value as a message names it, an object as its class with its type arguments in `\\` form.
fn given_type(given: &Mixed) -> String {
    let name = crate::names::type_name(given);
    let Mixed::Object(object) = given else {
        return name;
    };
    let name = name.replace('.', "\\");
    let Some(value) = object.class_value() else {
        return name;
    };
    let arguments: Vec<String> = crate::class_value::arguments(&value)
        .iter()
        .map(|argument| String::from_utf8_lossy(argument).replace('.', "\\"))
        .collect();
    if arguments.is_empty() { name } else { format!("{name}<{}>", arguments.join(", ")) }
}

/// What PHP's `TypeError` says of the value, which goes where `told` holds a zero byte.
#[must_use]
pub fn refusal(given: &Mixed, told: &[u8]) -> String {
    let mut parts = told.splitn(2, |byte| *byte == 0).map(String::from_utf8_lossy);
    let before = parts.next().unwrap_or_default();

    match parts.next() {
        Some(after) => format!("{before}{}{after}", given_type(given)),
        None => before.into_owned(),
    }
}

/// PHP's check of a value against a class type: the object the value holds, whose table is one of `tables`. It takes the
/// value's holder.
///
/// # Panics
///
/// Panics where the program has no compiled `TypeError`.
/// # Safety
///
/// `tables` holds `count` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_instance(
    word: u64,
    tag: u64,
    tables: *const *const c_void,
    count: u64,
    name: Text,
    told: Text,
) -> *mut c_void {
    let name = std::mem::ManuallyDrop::new(name);
    let object = word as usize as *mut c_void;
    // SAFETY: the caller gives `count` pointers.
    let tables = unsafe { std::slice::from_raw_parts(tables, count as usize) };
    let held = holds(word, tag, tables);
    let value = Mixed::of_slot(&[word, tag]);
    // An exception `Sharp` throws is a `Throwable`, and has no class of PHP's.
    let thrown = name.eq_ignore_ascii_case(b"Throwable") && crate::names::thrown_by_sharp(&value);
    if held || thrown || crate::names::is_a(&value, &name) {
        return object;
    }
    refused(&value, &told);

    std::ptr::null_mut()
}

/// # Safety
///
/// `tables` points at `count` pointers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_instance_of(
    word: u64,
    tag: u64,
    tables: *const *const c_void,
    count: u64,
    name: Text,
) -> u64 {
    let name = std::mem::ManuallyDrop::new(name);
    // SAFETY: the caller gives `count` pointers.
    let tables = unsafe { std::slice::from_raw_parts(tables, count as usize) };

    u64::from(holds(word, tag, tables) || crate::names::is_a(&Mixed::of_slot(&[word, tag]), &name))
}

/// Gives 1 or 0 as `names::instance_of` answers, or throws PHP's `Error` and gives 2.
///
/// # Panics
///
/// Panics where the program has no compiled `Error`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_instance_of_named(word: u64, tag: u64, class: u64, kind: u64) -> u64 {
    let (value, class) = (Mixed::of_slot(&[word, tag]), Mixed::of_slot(&[class, kind]));
    let Some(is) = crate::names::instance_of(&value, &class) else {
        let why = crate::names::NO_CLASS_NAME;
        assert!(crate::names::raise(b"error", why), "{why}");
        return 2;
    };

    u64::from(is)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_check_classes(word: u64, tag: u64, classes: Text, told: Text) -> u64 {
    let (classes, told) = (std::mem::ManuallyDrop::new(classes), std::mem::ManuallyDrop::new(told));
    let value = Mixed::of_slot(&[word, tag]);
    let other = crate::names::is_of_another(&value, &classes);
    if other {
        refused(&value, &told);
    }

    u64::from(other)
}

fn holds(word: u64, tag: u64, tables: &[*const c_void]) -> bool {
    // A value tagged an object holds one.
    tag == crate::mixed::OBJECT && {
        // SAFETY: an object starts with its holders and then its table.
        let slot = unsafe { (word as usize as *const *const c_void).add(1) };
        // SAFETY: the slot is inside the object.
        tables.contains(&unsafe { slot.read() })
    }
}

/// The mask of `mixed`.
const ANY: u64 = NULL | BOOL | INT | FLOAT | STRING | ARRAY | OBJECT;

/// The value as a place of the types takes it, or the value back where PHP throws a `TypeError`.
///
/// # Errors
///
/// The mask of a type as PHP's stubs write it.
pub(crate) fn mask(written: &str) -> u64 {
    if let Some(rest) = written.strip_prefix('?') {
        return NULL | mask(rest);
    }

    written.split('|').fold(0, |held, named| {
        held | match named {
            "null" => NULL,
            "bool" | "false" | "true" => BOOL,
            "int" => INT,
            "float" => FLOAT,
            "string" => STRING,
            "array" => ARRAY,
            // What is callable is found out by the call.
            "mixed" | "callable" => ANY,
            _ => OBJECT,
        }
    })
}

/// Whether one of PHP's own functions reads a null as the zero of a scalar it takes, which a user's function doesn't.
/// PHP deprecates it.
pub(crate) fn reads_null(mask: u64) -> bool {
    mask != ANY && mask & NULL == 0 && mask & (STRING | INT | FLOAT | BOOL) != 0
}

/// The value as a parameter of one of PHP's own functions takes it, or the value back where PHP throws a `TypeError`.
pub(crate) fn argument(value: Mixed, mask: u64) -> Result<Mixed, Mixed> {
    // A value of any type, a resource among them.
    if mask == ANY {
        return Ok(value);
    }
    if matches!(value, Mixed::Null) && reads_null(mask) {
        if mask & STRING != 0 {
            return Ok(Mixed::String(Text::new(Vec::new())));
        }
        if mask & INT != 0 {
            return Ok(Mixed::Int(0));
        }
        if mask & FLOAT != 0 {
            return Ok(Mixed::Float(0.0));
        }
        if mask & BOOL != 0 {
            return Ok(Mixed::Bool(false));
        }
    }

    read_as(value, mask)
}

/// Whether an `int` holds the `float` as it is.
fn whole(float: f64) -> bool {
    // 2^63 is the first `float` past `i64::MAX`.
    float.fract() == 0.0 && (i64::MIN as f64..-(i64::MIN as f64)).contains(&float)
}

/// The value as a place of the types takes it, or the value back where PHP throws a `TypeError`.
///
/// # Errors
///
/// Gives back a value the types don't take.
pub fn read_as(value: Mixed, mask: u64) -> Result<Mixed, Mixed> {
    let takes = |bit: u64| mask & bit != 0;
    let own = match value {
        Mixed::Null => NULL,
        Mixed::Bool(_) => BOOL,
        Mixed::Int(_) => INT,
        Mixed::Float(_) => FLOAT,
        Mixed::String(_) => STRING,
        Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) => ARRAY,
        Mixed::Object(_) => OBJECT,
        Mixed::Resource(_) => 0,
    };
    let std_class = takes(STD_CLASS) && matches!(&value, Mixed::Object(object) if object.properties().is_some());
    if takes(own) || std_class {
        return Ok(value);
    }
    let weak = !takes(STRICT);
    let read = match &value {
        Mixed::Int(int) if takes(FLOAT) => Some(Mixed::Float(*int as f64)),
        Mixed::String(text) if weak && takes(INT | FLOAT) => match number_of(text) {
            Some(Number::Int(int)) if takes(INT) => Some(Mixed::Int(int)),
            Some(Number::Int(int)) => Some(Mixed::Float(int as f64)),
            Some(Number::Float(float)) if takes(FLOAT) => Some(Mixed::Float(float)),
            Some(Number::Float(float)) if whole(float) => Some(Mixed::Int(float as i64)),
            _ => None,
        },
        Mixed::Float(float) if weak && takes(INT) && whole(*float) => Some(Mixed::Int(*float as i64)),
        Mixed::Bool(bool) if weak && takes(INT) => Some(Mixed::Int(i64::from(*bool))),
        Mixed::Int(_) | Mixed::Float(_) | Mixed::Bool(_) if weak && takes(STRING) => {
            Some(Mixed::String(Text::new(text_of(&value, &mut |_| {}))))
        }
        Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_) if weak && takes(BOOL) => Some(Mixed::Bool(value.to_bool())),
        _ => None,
    };

    read.ok_or(value)
}

/// The types a property's written type names, as `read_as` numbers them, or none where the type names more than numbers,
/// `bool`, `string` and null.
pub(crate) fn mask_of(written: &[u8]) -> Option<u64> {
    let written = std::str::from_utf8(written).ok()?;
    let (nullable, types) = written.strip_prefix('?').map_or((false, written), |types| (true, types));
    let mut mask = if nullable { NULL } else { 0 };
    for named in types.split('|') {
        mask |= match named.trim().to_ascii_lowercase().as_str() {
            "int" => INT,
            "float" => FLOAT,
            "string" => STRING,
            "bool" => BOOL,
            "null" => NULL,
            _ => return None,
        };
    }

    (mask != 0).then_some(mask)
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

/// What `HttpHeaders` refuses in `values`, as the engine words it, or an empty `string` when it takes each header.
///
/// A line break in a name or a value would start a header of its own, and two names that differ only in case are one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_headers_refusal(values: ManuallyDrop<Keyed>) -> Text {
    // Two names in lowercase differ in more than their case.
    let mut held: Vec<Text> = Vec::new();
    let is_lower = values.strings().all(|(name, _)| !name.iter().any(u8::is_ascii_uppercase));
    let breaks = |text: &[u8]| text.iter().any(|byte| matches!(byte, b'\r' | b'\n'));
    let refusal = |parts: &[&[u8]]| Text::new(parts.concat());
    for (name, value) in values.strings() {
        if breaks(&name) {
            return refusal(&[b"HttpRequest: a header name holds a line break"]);
        }
        if breaks(&value) {
            return refusal(&[b"HttpRequest: the value of the header \"", &name, b"\" holds a line break"]);
        }
        if is_lower {
            continue;
        }
        if let Some(first) = held.iter().find(|first| first.eq_ignore_ascii_case(&name)) {
            return refusal(&[b"HttpRequest: the headers `", first, b"` and `", &name, b"` differ only in case"]);
        }
        held.push(name);
    }

    Text::new(Vec::new())
}

/// The two words a value of any type passes between compiled code and the runtime.
#[repr(C)]
pub struct Words {
    word: u64,
    tag: u64,
}

impl Words {
    pub(crate) fn of(value: Mixed) -> Self {
        let [word, tag] = value.into_slot();

        Self { word, tag }
    }
}

thread_local! {
    /// The values the running call chain carries, spec section 34, the nearest last. A thread runs one chain at a time.
    static SCOPES: RefCell<Vec<(Vec<u8>, Mixed)>> = const { RefCell::new(Vec::new()) };
    /// The dispatches each `Database.transaction` holds, spec section 29, at the number that names its hold, or none
    /// once it closed.
    static HELD_EMITS: RefCell<Vec<Option<Vec<Reference>>>> = const { RefCell::new(Vec::new()) };
}

/// Holds `value` under `key` until `sharp_scope_leave`.
///
/// # Safety
///
/// `value` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_scope_enter(key: ManuallyDrop<Text>, value: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    let value = Mixed::of_slot(unsafe { &*value });
    SCOPES.with_borrow_mut(|scopes| scopes.push((key.to_vec(), value)));

    true
}

/// Ends the scope the newest `sharp_scope_enter` opened.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_scope_leave() -> bool {
    SCOPES.with_borrow_mut(Vec::pop).is_some()
}

/// The value the nearest scope holds under `key`, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_scope_value(key: ManuallyDrop<Text>) -> Words {
    let held = SCOPES.with_borrow(|scopes| {
        scopes.iter().rev().find(|(name, _)| name.as_slice() == &key[..]).map(|(_, value)| value.clone())
    });
    let [word, tag] = held.unwrap_or(Mixed::Null).into_slot();

    Words { word, tag }
}

/// The hold an `emit` joins, which the scope of its transaction names under `sharp.emits`.
fn open_hold() -> Option<usize> {
    SCOPES.with_borrow(|scopes| match scopes.iter().rev().find(|(name, _)| name.as_slice() == b"sharp.emits") {
        Some((_, Mixed::Int(number))) => usize::try_from(*number).ok(),
        _ => None,
    })
}

/// Opens a hold for the transaction `Database.transaction` begins, and gives the number that names it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_emits_hold() -> i64 {
    HELD_EMITS.with_borrow_mut(|holds| {
        holds.push(Some(Vec::new()));

        i64::try_from(holds.len() - 1).unwrap_or(i64::MAX)
    })
}

/// Keeps `dispatch`, an `Async` that has not run, in the open hold, and says whether there is one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_emit_held(dispatch: ManuallyDrop<Reference>) -> bool {
    let number = open_hold();

    HELD_EMITS.with_borrow_mut(|holds| match number.and_then(|number| holds.get_mut(number)?.as_mut()) {
        Some(hold) => {
            hold.push(Reference::clone(&dispatch));

            true
        }
        None => false,
    })
}

/// Closes a hold once its transaction commits: its dispatches join the hold of the transaction around it, or, when
/// there is none, are given to run in the order they were emitted.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_emits_release(number: i64) -> List<Reference> {
    let outer = open_hold();
    let released = HELD_EMITS.with_borrow_mut(|holds| {
        let number = usize::try_from(number).ok();
        let mut released = number.and_then(|number| holds.get_mut(number)?.take()).unwrap_or_default();
        if let Some(hold) = outer.and_then(|outer| holds.get_mut(outer)?.as_mut()) {
            hold.append(&mut released);
        }

        released
    });

    List::new(released)
}

/// Closes a hold once its transaction rolls back, so no listener hears what it held.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_emits_drop(number: i64) -> bool {
    let held = HELD_EMITS.with_borrow_mut(|holds| holds.get_mut(usize::try_from(number).ok()?)?.take());

    held.is_some()
}

/// The scopes and holds of one call chain.
#[derive(Default)]
pub struct Scopes(Vec<(Vec<u8>, Mixed)>, Vec<Option<Vec<Reference>>>);

/// Takes the running chain's scopes and holds off the thread.
#[must_use]
pub fn take_scopes() -> Scopes {
    Scopes(SCOPES.take(), HELD_EMITS.take())
}

/// Gives the thread the scopes and holds of the chain that runs again.
pub fn put_scopes(scopes: Scopes) {
    SCOPES.set(scopes.0);
    HELD_EMITS.set(scopes.1);
}

/// Ends every scope and hold, for a request that ended with no `finally` run.
pub fn end_scopes() {
    SCOPES.with_borrow_mut(Vec::clear);
    HELD_EMITS.with_borrow_mut(Vec::clear);
}

/// `spl_object_id`: an id no other object has while this one lives, as PHP's.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_object_id(object: *const u8) -> i64 {
    object.addr() as i64
}

/// The `Map` an `HttpHeaders` holds, as a value of any type: each header of `values` under its name in lowercase, so
/// `values` itself where each name is.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_headers(values: ManuallyDrop<Keyed>) -> Words {
    let table = if values.strings().any(|(name, _)| name.iter().any(u8::is_ascii_uppercase)) {
        let mut table = Keyed::new(true);
        for (name, value) in values.strings() {
            table.put(Key::Text(name.in_case(false)), Mixed::String(value).into_slot());
        }

        table
    } else {
        Keyed::clone(&values)
    };
    let [word, tag] = Mixed::Map(table).into_slot();

    Words { word, tag }
}

/// The table [`sharp_headers`] made.
///
/// # Safety
///
/// `table` points at the two words of an `Any`.
unsafe fn headers(table: *const Slot) -> Option<Keyed> {
    // SAFETY: the caller's contract above.
    match Mixed::of_slot(unsafe { &*table }) {
        Mixed::Map(table) => Some(table),
        _ => None,
    }
}

/// The value of the header `name`, written in any case, or null.
///
/// # Safety
///
/// `table` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_header(table: *const Slot, name: ManuallyDrop<Text>) -> Option<Text> {
    // SAFETY: the caller's contract above.
    unsafe { headers(table) }?.string(&Key::Text(name.in_case(false)))
}

/// The name of each header of the table, in its order.
///
/// # Safety
///
/// `table` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_header_names(table: *const Slot) -> List<Text> {
    // SAFETY: the caller's contract above.
    let table = unsafe { headers(table) };

    List::new(table.iter().flat_map(Keyed::strings).map(|(name, _)| name).collect())
}

/// The value of each header of the table, in its order.
///
/// # Safety
///
/// `table` points at the two words of an `Any`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_header_values(table: *const Slot) -> List<Text> {
    // SAFETY: the caller's contract above.
    let table = unsafe { headers(table) };

    List::new(table.iter().flat_map(Keyed::strings).map(|(_, value)| value).collect())
}

/// The hash of a struct that declares none, which takes one part more of its value.
fn hashed(held: i64, part: u64) -> i64 {
    held.wrapping_mul(31).wrapping_add(part.cast_signed())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_int(held: i64, value: i64) -> i64 {
    hashed(held, value.cast_unsigned())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_bool(held: i64, value: bool) -> i64 {
    hashed(held, u64::from(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_float(held: i64, value: f64) -> i64 {
    // `-0.0 == 0.0`, so the two hash as one.
    hashed(held, if value == 0.0 { 0 } else { value.to_bits() })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_text(held: i64, value: ManuallyDrop<Text>) -> i64 {
    hashed(held, value.key_hash())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_object(held: i64, value: *const std::ffi::c_void) -> i64 {
    hashed(held, value as u64)
}

/// The hash of a field of any type, which `==` compares where it holds a built-in value: one number is one part,
/// whether it is held as an `int` or a `float`.
///
/// # Safety
///
/// `value` points at a value of any type as compiled code holds it, which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_hash_any(held: i64, value: *const Slot) -> i64 {
    // SAFETY: the caller's contract above.
    match Mixed::of_slot(unsafe { &*value }) {
        Mixed::Bool(value) => sharp_hash_bool(held, value),
        Mixed::Int(value) => sharp_hash_float(held, value as f64),
        Mixed::Float(value) => sharp_hash_float(held, value),
        Mixed::String(text) => hashed(held, text.key_hash()),
        _ => held,
    }
}
