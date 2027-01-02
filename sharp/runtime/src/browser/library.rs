//! PHP's functions that a page calls, each under a name of its own, so a page holds the ones it calls and no more.

use crate::compiled::float_of;
use crate::math;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::text_of;
use crate::string;
use crate::url;
use crate::value::Text;
use crate::words::Words;

#[link(wasm_import_module = "sharp")]
unsafe extern "C" {
    /// Milliseconds since 1970.
    safe fn epoch() -> f64;
}

/// What a page calls each function by, and what runs it on the values it is given.
macro_rules! functions {
    ($($symbol:ident($($value:ident),*) => $gives:expr;)*) => {
        $(
            /// # Safety
            ///
            /// Each of the words is a value, one holder of which this takes.
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn $symbol($($value: Words),*) -> Words {
                // SAFETY: the caller's contract.
                $(let $value = unsafe { $value.take() };)*

                Words::new($gives)
            }
        )*
    };
}

functions! {
    sharp_php_strval_1(text) => written(bytes(&text));
    sharp_php_urlencode_1(text) => written(url::urlencode(&bytes(&text)));
    sharp_php_urldecode_1(text) => written(url::urldecode(&bytes(&text)));
    sharp_php_rawurlencode_1(text) => written(url::rawurlencode(&bytes(&text)));
    sharp_php_rawurldecode_1(text) => written(url::rawurldecode(&bytes(&text)));
    sharp_php_http_build_query_1(data) => {
        written(url::http_build_query(&array(data), b"", None, 1, &mut |_| {}))
    };
    sharp_php_floatval_1(value) => Mixed::Float(float_of(&value));
    sharp_php_strrpos_2(text, needle) => {
        let found = string::strrpos(&bytes(&text), &bytes(&needle), 0).ok().flatten();

        found.map_or(Mixed::Bool(false), Mixed::Int)
    };
    sharp_php_microtime_0() => {
        let micros = (epoch() * 1000.0) as i64;

        written(format!("0.{:06}00 {}", micros % 1_000_000, micros / 1_000_000).into_bytes())
    };
    sharp_php_strrev_1(text) => written(string::strrev(&bytes(&text)));
    sharp_php_str_split_2(text, length) => {
        let text = bytes(&text);
        let pieces = string::str_split(&text, int(&length)).into_iter().flatten();

        Mixed::Array(Array::list(pieces.map(|piece| written(piece.to_vec()))))
    };
    sharp_php_dechex_1(number) => written(math::dechex(int(&number)));
    sharp_php_number_format_4(number, places, point, separator) => {
        let places = int(&places);

        written(math::number_format(float_of(&number), places, &bytes(&point), &bytes(&separator)))
    };
}

fn bytes(value: &Mixed) -> Vec<u8> {
    text_of(value, &mut |_| {})
}

fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Int(value) => *value,
        other => float_of(other) as i64,
    }
}

fn written(bytes: Vec<u8>) -> Mixed {
    Mixed::String(Text::new(bytes))
}

/// The array of what compiled code passes, a `Map` as itself.
fn array(value: Mixed) -> Array {
    match value.received() {
        Mixed::Array(array) => array,
        _ => Array::default(),
    }
}
