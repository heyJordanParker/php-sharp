//! PHP's functions as compiled code calls them, by C's calling convention. A `string` a function takes stays its
//! caller's.

use std::mem::ManuallyDrop;

use crate::base64;
use crate::math;
use crate::number;
use crate::string;
use crate::url;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;

/// The functions of one float that give one.
macro_rules! of_one_float {
    ($($symbol:ident $function:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(value: f64) -> f64 {
            math::$function(value)
        }
    )* };
}

of_one_float! {
    sharp_abs_float abs_float,
    sharp_acos acos,
    sharp_asin asin,
    sharp_atan atan,
    sharp_ceil ceil,
    sharp_cos cos,
    sharp_exp exp,
    sharp_floor floor,
    sharp_log10 log10,
    sharp_sin sin,
    sharp_sqrt sqrt,
    sharp_tan tan,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_atan2(y: f64, x: f64) -> f64 {
    math::atan2(y, x)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_log(value: f64) -> f64 {
    math::log(value, None).unwrap_or(f64::NAN)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_round(value: f64, places: i64) -> f64 {
    math::round(value, places, math::RoundingMode::HalfAwayFromZero)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_finite(value: f64) -> bool {
    math::is_finite(value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_nan(value: f64) -> bool {
    math::is_nan(value)
}

/// PHP's `**` of two floats.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_pow(base: f64, exponent: f64) -> f64 {
    base.powf(exponent)
}

/// The functions of one `string` that give a new one.
macro_rules! of_one_string {
    ($($symbol:ident $function:path,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(text: ManuallyDrop<Text>) -> Text {
            Text::new($function(&text))
        }
    )* };
}

of_one_string! {
    sharp_base64_encode base64::base64_encode,
    sharp_bin2hex string::bin2hex,
    sharp_rawurldecode url::rawurldecode,
    sharp_rawurlencode url::rawurlencode,
    sharp_strtolower string::strtolower,
    sharp_strtoupper string::strtoupper,
    sharp_ucfirst string::ucfirst,
}

/// The functions of one `string` that give an int.
macro_rules! int_of_a_string {
    ($($symbol:ident $function:path,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(text: ManuallyDrop<Text>) -> i64 {
            $function(&text)
        }
    )* };
}

int_of_a_string! {
    sharp_crc32 string::crc32,
    sharp_ord string::ord,
    sharp_strlen string::strlen,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_intval(text: ManuallyDrop<Text>) -> i64 {
    number::intval(&text, 10)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_numeric(text: ManuallyDrop<Text>) -> bool {
    number::is_numeric(&text)
}

/// The questions one `string` answers of another.
macro_rules! of_two_strings {
    ($($symbol:ident $function:path,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(text: ManuallyDrop<Text>, part: ManuallyDrop<Text>) -> bool {
            $function(&text, &part)
        }
    )* };
}

of_two_strings! {
    sharp_str_contains string::str_contains,
    sharp_str_ends_with string::str_ends_with,
    sharp_str_starts_with string::str_starts_with,
}

/// `Internal.processorCount`: the processors online, and 1 where the system cannot say.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_processor_count() -> i64 {
    // SAFETY: the call reads only the name it is given.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };

    online.max(1)
}

/// PHP's `max` of the standard library's lists of ints, which each hold a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_max(values: ManuallyDrop<List<i64>>) -> i64 {
    math::max(&values).unwrap_or_default()
}

/// PHP's `min`, as `sharp_max` is its `max`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_min(values: ManuallyDrop<List<i64>>) -> i64 {
    math::min(&values).unwrap_or_default()
}

/// The functions of a `List` and a value that say whether it holds one that equals it, as `==` does.
macro_rules! list_has {
    ($($symbol:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: ManuallyDrop<List<$element>>, value: $element) -> bool {
            values.contains(&value)
        }
    )* };
}

list_has! {
    sharp_list_has_int i64,
    sharp_list_has_float f64,
    sharp_list_has_bool bool,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_has_text(values: ManuallyDrop<List<Text>>, value: ManuallyDrop<Text>) -> bool {
    values.iter().any(|held| **held == **value)
}

/// The functions that give a `List`'s values in a new `List`, last first.
macro_rules! list_reversed {
    ($($symbol:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: ManuallyDrop<List<$element>>) -> List<$element> {
            List::new(values.iter().rev().cloned().collect())
        }
    )* };
}

list_reversed! {
    sharp_list_reversed_words i64,
    sharp_list_reversed_bytes bool,
    sharp_list_reversed_references Reference,
}
