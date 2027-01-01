//! ext/random's `Random\Randomizer` on its secure engine, which the system seeds.

use std::ffi::c_void;

use crate::classes::directory::text;
use crate::classes::directory::thrown;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::random::random_bytes;
use crate::random::random_int;
use crate::value::Reference;
use crate::value::Table;

/// What each object holds: nothing, since every draw comes from the thread's generator.
struct Secure;

static TABLE: Table = Table::built_in::<Box<Secure>>();

pub(crate) static CLASS: BuiltIn = BuiltIn {
    name: b"Random\\Randomizer",
    table: &TABLE,
    make: construct,
    methods: &[
        (b"getInt", get_int),
        (b"nextFloat", next_float),
        (b"getBytes", get_bytes),
        (b"shuffleArray", shuffle_array),
    ],
    statics: &[],
};

/// What a method does with the values its call passes after its object.
///
/// # Safety
///
/// `arguments` points at `count` values, the first a `Randomizer`, and the call gives one holder of each.
unsafe fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&[Mixed]) -> Mixed) -> Words {
    // SAFETY: the caller's contract above.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: a call gives one holder of each argument.
    let values: Vec<Mixed> = words.iter().map(|words| unsafe { words.take() }).collect();

    Words::new(answer(values.get(1..).unwrap_or_default()))
}

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call passes `count` values.
    let words = unsafe { std::slice::from_raw_parts(arguments, count) };
    // SAFETY: a call gives one holder of each argument.
    let engine = words.iter().map(|words| unsafe { words.take() }).any(|value| !matches!(value, Mixed::Null));
    if engine {
        return Words::new(thrown(b"error", "An engine for Random\\Randomizer is not compiled yet"));
    }

    Words::new(Mixed::Object(Reference::built_in(&TABLE, Box::new(Secure))))
}

unsafe extern "C" fn get_int(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |values: &[Mixed]| {
        let [Mixed::Int(min), Mixed::Int(max)] = values else {
            return thrown(b"typeerror", "Random\\Randomizer::getInt(): the bounds must be of type int");
        };

        random_int(*min, *max).map_or_else(
            |_| {
                thrown(
                    b"valueerror",
                    "Random\\Randomizer::getInt(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)",
                )
            },
            Mixed::Int,
        )
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// A float from 0 to before 1, from the 53 high bits of a draw.
#[expect(clippy::float_arithmetic, reason = "a draw of 53 bits is scaled to a fraction")]
#[expect(clippy::cast_precision_loss, reason = "53 bits are a float's whole precision")]
unsafe extern "C" fn next_float(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |_: &[Mixed]| {
        let drawn = random_int(i64::MIN, i64::MAX).unwrap_or_default().cast_unsigned() >> 11;

        Mixed::Float(drawn as f64 * (f64::EPSILON / 2.0))
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

unsafe extern "C" fn get_bytes(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |values: &[Mixed]| {
        let length = match values {
            [Mixed::Int(length)] => *length,
            _ => {
                return thrown(
                    b"typeerror",
                    "Random\\Randomizer::getBytes(): Argument #1 ($length) must be of type int",
                );
            }
        };

        random_bytes(length).map_or_else(
            |_| thrown(b"valueerror", "Random\\Randomizer::getBytes(): Argument #1 ($length) must be greater than 0"),
            text,
        )
    };

    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}

/// The array's values in a new order, each order as likely, as a list.
unsafe extern "C" fn shuffle_array(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    let answer = |values: &[Mixed]| {
        let [Mixed::Array(array)] = values else {
            return thrown(
                b"typeerror",
                "Random\\Randomizer::shuffleArray(): Argument #1 ($array) must be of type array",
            );
        };
        let mut shuffled: Vec<Mixed> = array.iter().map(|(_, value)| value).collect();
        for left in (1..shuffled.len()).rev() {
            let bound = i64::try_from(left).unwrap_or(i64::MAX);
            let drawn = random_int(0, bound).ok().and_then(|drawn| usize::try_from(drawn).ok()).unwrap_or_default();
            shuffled.swap(left, drawn);
        }

        Mixed::Array(Array::list(shuffled))
    };
    // SAFETY: a method's call passes its arguments so.
    unsafe { method(arguments, count, answer) }
}
