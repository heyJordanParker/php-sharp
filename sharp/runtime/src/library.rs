//! PHP's functions as a text calls them: by name, with values of any type.

pub mod arguments;
mod contexts;
pub(crate) mod curl;
mod dates;
mod filtering;
mod hashing;
mod intl;
mod multibyte;
mod openssl;
mod program;
mod signals;
mod standard;
mod system;
pub(crate) mod traces;
mod writers;

pub use traces::Interpreted;
pub use traces::Running;
pub use traces::interpreting;

use crate::value::no_object_key;
use std::borrow::Cow;
use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Once;
use std::sync::atomic::AtomicPtr;
use std::sync::atomic::Ordering;
use std::time::Duration;

use self::writers::Writer;
use crate::DEPRECATION;
use crate::Scalar;
use crate::array;
use crate::base64;
use crate::child;
use crate::classes::std_class;
use crate::clock;
use crate::compiled;
use crate::console;
use crate::csv;
use crate::ctype;
use crate::cycles;
use crate::date;
use crate::defined;
use crate::file;
use crate::format;
use crate::format::FormatError;
use crate::handlers;
use crate::hash;
use crate::html;
use crate::ini;
use crate::ini_file;
use crate::json;
use crate::json::JsonError;
use crate::math;
use crate::math::RoundingMode;
use crate::mbstring;
use crate::memory;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::mt;
use crate::names;
use crate::names::Parameters;
use crate::names::Words;
use crate::number;
use crate::pack;
use crate::password;
use crate::pcre;
use crate::process;
use crate::random;
use crate::resource;
use crate::resource::Resource;
use crate::stream;
use crate::stream::Stream;
use crate::string;
use crate::url;
use crate::value::Key;
use crate::value::Slot;
use crate::value::Text;
use crate::var;
use crate::version;

/// What a function gives: its value, or the class PHP throws and why.
type Refusal = (&'static [u8], String);
type Given = Result<Mixed, Refusal>;

type Function = fn(&[Mixed]) -> Given;

/// Each function a text calls, by the parameters PHP's stubs declare it with, a `=` after each one a call may leave
/// out.
const FUNCTIONS: &[(&str, Function)] = &[
    ("var_dump(mixed $value, mixed ...$values)", var_dump),
    ("var_export(mixed $value, bool $return=)", var_export),
    ("print_r(mixed $value, bool $return=)", print_r),
    ("printf(string $format, mixed ...$values)", printf),
    ("sprintf(string $format, mixed ...$values)", |a| Ok(written(sprintf(a)?))),
    ("json_encode(mixed $value, int $flags=, int $depth=)", json_encode),
    ("json_decode(string $json, ?bool $associative=, int $depth=, int $flags=)", json_decode),
    ("json_validate(string $json, int $depth=, int $flags=)", json_validate),
    ("json_last_error()", |_| Ok(Mixed::Int(JSON_FAILED.get().map_or(0, JsonError::code)))),
    ("json_last_error_msg()", |_| {
        Ok(written(JSON_FAILED.get().map_or("No error", JsonError::message).as_bytes().to_vec()))
    }),
    ("serialize(mixed $value)", |a| unthrown(written(var::serialize(at(a, 0))))),
    ("gettype(mixed $value)", |a| Ok(Mixed::text(at(a, 0).gettype()))),
    ("get_debug_type(mixed $value)", get_debug_type),
    ("get_class(object $object=)", get_class),
    ("function_exists(string $function)", |a| {
        let name = bytes(at(a, 0));
        Ok(Mixed::Bool(names::has_function(&name) || row(&name).is_some()))
    }),
    ("call_user_func(callable $callback, mixed ...$args)", |a| call(at(a, 0), a[1..].to_vec())),
    ("call_user_func_array(callable $callback, array $args)", |a| {
        returned(names::call_value_with(at(a, 0), &array_of(at(a, 1))?))
    }),
    ("array_map(?callable $callback, array $array, array ...$arrays)", array_map),
    ("is_null(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Null)))),
    ("is_bool(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Bool(_))))),
    ("is_int(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Int(_))))),
    ("is_integer(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Int(_))))),
    ("is_float(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Float(_))))),
    ("is_string(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::String(_))))),
    ("is_array(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Array(_))))),
    ("is_object(mixed $value)", |a| Ok(Mixed::Bool(matches!(at(a, 0), Mixed::Object(_))))),
    ("is_scalar(mixed $value)", |a| {
        let scalar = matches!(at(a, 0), Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) | Mixed::String(_));
        Ok(Mixed::Bool(scalar))
    }),
    ("is_numeric(mixed $value)", |a| {
        Ok(Mixed::Bool(match at(a, 0) {
            Mixed::Int(_) | Mixed::Float(_) => true,
            Mixed::String(text) => number::is_numeric(text),
            _ => false,
        }))
    }),
    ("intval(mixed $value, int $base=)", |a| Ok(Mixed::Int(int(at(a, 0))))),
    ("floatval(mixed $value)", |a| Ok(Mixed::Float(float(at(a, 0))))),
    ("doubleval(mixed $value)", |a| Ok(Mixed::Float(float(at(a, 0))))),
    ("boolval(mixed $value)", |a| Ok(Mixed::Bool(at(a, 0).to_bool()))),
    ("strval(mixed $value)", |a| Ok(written(bytes(at(a, 0))))),
    ("strlen(string $string)", |a| Ok(Mixed::Int(string::strlen(&bytes(at(a, 0)))))),
    ("count(Countable|array $value, int $mode=)", |a| {
        let mode = given(a, 1).map_or(0, int);
        Ok(Mixed::Int(crate::offsets::entries(&array_of(at(a, 0))?, mode)))
    }),
    ("sizeof(Countable|array $value, int $mode=)", |a| {
        let mode = given(a, 1).map_or(0, int);
        Ok(Mixed::Int(crate::offsets::entries(&array_of(at(a, 0))?, mode)))
    }),
    ("str_repeat(string $string, int $times)", |a| {
        string::str_repeat(&bytes(at(a, 0)), int(at(a, 1))).map(written).map_err(value_error)
    }),
    ("implode(string|array $separator, ?array $array=)", implode),
    ("join(string|array $separator, ?array $array=)", implode),
    ("explode(string $separator, string $string, int $limit=)", |a| {
        let (separator, text) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let limit = a.get(2).map_or(i64::MAX, int);
        let parts = string::explode(&separator, &text, limit).map_err(value_error)?;
        Ok(Mixed::Array(Array::list(parts.into_iter().map(Mixed::text))))
    }),
    ("strtolower(string $string)", |a| Ok(written(string::strtolower(&bytes(at(a, 0)))))),
    ("strtoupper(string $string)", |a| Ok(written(string::strtoupper(&bytes(at(a, 0)))))),
    ("ucfirst(string $string)", |a| Ok(written(string::ucfirst(&bytes(at(a, 0)))))),
    ("ucwords(string $string, string $separators=)", |a| {
        Ok(written(string::ucwords(&bytes(at(a, 0)), None, &mut names::warn)))
    }),
    ("trim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::trim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut names::warn)))
    }),
    ("ltrim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::ltrim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut names::warn)))
    }),
    ("rtrim(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::rtrim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut names::warn)))
    }),
    ("chop(string $string, string $characters=)", |a| {
        Ok(Mixed::text(string::rtrim(&bytes(at(a, 0)), optional(a, 1).as_deref(), &mut names::warn)))
    }),
    ("str_contains(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_contains(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("str_starts_with(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_starts_with(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("str_ends_with(string $haystack, string $needle)", |a| {
        Ok(Mixed::Bool(string::str_ends_with(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("substr(string $string, int $offset, ?int $length=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        Ok(Mixed::text(string::substr(&bytes(at(a, 0)), int(at(a, 1)), length)))
    }),
    ("mb_substr(string $string, int $start, ?int $length=, ?string $encoding=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        mbstring::mb_substr(&bytes(at(a, 0)), int(at(a, 1)), length, None, &mut names::warn)
            .map(written)
            .map_err(|error| (b"ValueError".as_slice(), error.0))
    }),
    ("strpos(string $haystack, string $needle, int $offset=)", |a| {
        let found = string::strpos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(found.map_or(Mixed::Bool(false), Mixed::Int))
    }),
    ("strrpos(string $haystack, string $needle, int $offset=)", |a| {
        let found =
            string::strrpos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(found.map_or(Mixed::Bool(false), Mixed::Int))
    }),
    ("strcmp(string $string1, string $string2)", |a| Ok(Mixed::Int(bytes(at(a, 0)).cmp(&bytes(at(a, 1))) as i64))),
    ("strcasecmp(string $string1, string $string2)", |a| {
        Ok(Mixed::Int(string::strcasecmp(&bytes(at(a, 0)), &bytes(at(a, 1)))))
    }),
    ("ord(string $character)", |a| Ok(Mixed::Int(string::ord(&bytes(at(a, 0)))))),
    ("chr(int $codepoint)", |a| Ok(written(vec![string::chr(int(at(a, 0)), &mut names::warn)]))),
    ("bin2hex(string $string)", |a| Ok(written(string::bin2hex(&bytes(at(a, 0)))))),
    ("acos(float $num)", |a| Ok(Mixed::Float(math::acos(float(at(a, 0)))))),
    ("acosh(float $num)", |a| Ok(Mixed::Float(math::acosh(float(at(a, 0)))))),
    ("asin(float $num)", |a| Ok(Mixed::Float(math::asin(float(at(a, 0)))))),
    ("asinh(float $num)", |a| Ok(Mixed::Float(math::asinh(float(at(a, 0)))))),
    ("atan(float $num)", |a| Ok(Mixed::Float(math::atan(float(at(a, 0)))))),
    ("atanh(float $num)", |a| Ok(Mixed::Float(math::atanh(float(at(a, 0)))))),
    ("cos(float $num)", |a| Ok(Mixed::Float(math::cos(float(at(a, 0)))))),
    ("cosh(float $num)", |a| Ok(Mixed::Float(math::cosh(float(at(a, 0)))))),
    ("deg2rad(float $num)", |a| Ok(Mixed::Float(math::deg2rad(float(at(a, 0)))))),
    ("exp(float $num)", |a| Ok(Mixed::Float(math::exp(float(at(a, 0)))))),
    ("expm1(float $num)", |a| Ok(Mixed::Float(math::expm1(float(at(a, 0)))))),
    ("log10(float $num)", |a| Ok(Mixed::Float(math::log10(float(at(a, 0)))))),
    ("log1p(float $num)", |a| Ok(Mixed::Float(math::log1p(float(at(a, 0)))))),
    ("rad2deg(float $num)", |a| Ok(Mixed::Float(math::rad2deg(float(at(a, 0)))))),
    ("sin(float $num)", |a| Ok(Mixed::Float(math::sin(float(at(a, 0)))))),
    ("sinh(float $num)", |a| Ok(Mixed::Float(math::sinh(float(at(a, 0)))))),
    ("sqrt(float $num)", |a| Ok(Mixed::Float(math::sqrt(float(at(a, 0)))))),
    ("tan(float $num)", |a| Ok(Mixed::Float(math::tan(float(at(a, 0)))))),
    ("tanh(float $num)", |a| Ok(Mixed::Float(math::tanh(float(at(a, 0)))))),
    ("fmod(float $num1, float $num2)", |a| Ok(Mixed::Float(math::fmod(float(at(a, 0)), float(at(a, 1)))))),
    ("fpow(float $num, float $exponent)", |a| Ok(Mixed::Float(float(at(a, 0)).powf(float(at(a, 1)))))),
    ("hypot(float $x, float $y)", |a| Ok(Mixed::Float(float(at(a, 0)).hypot(float(at(a, 1)))))),
    ("pi()", |_| Ok(Mixed::Float(std::f64::consts::PI))),
    ("decbin(int $num)", |a| Ok(written(math::decbin(int(at(a, 0)))))),
    ("decoct(int $num)", |a| Ok(written(math::decoct(int(at(a, 0)))))),
    ("dechex(int $num)", |a| Ok(written(math::dechex(int(at(a, 0)))))),
    ("crc32(string $string)", |a| Ok(Mixed::Int(string::crc32(&bytes(at(a, 0)))))),
    ("md5(string $string, bool $binary=)", |a| {
        Ok(written(hash::md5(&bytes(at(a, 0)), a.get(1).is_some_and(Mixed::to_bool))))
    }),
    ("urlencode(string $string)", |a| Ok(written(url::urlencode(&bytes(at(a, 0)))))),
    ("rawurlencode(string $string)", |a| Ok(written(url::rawurlencode(&bytes(at(a, 0)))))),
    ("htmlspecialchars(string $string, int $flags=, ?string $encoding=, bool $double_encode=)", htmlspecialchars),
    ("array_keys(array $array, mixed $filter_value=, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_keys(&array_of(at(a, 0))?, a.get(1), strict)))
    }),
    ("array_values(array $array)", |a| Ok(Mixed::Array(array::array_values(&array_of(at(a, 0))?)))),
    ("array_reverse(array $array, bool $preserve_keys=)", |a| {
        let preserved = a.get(1).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_reverse(&array_of(at(a, 0))?, preserved)))
    }),
    ("array_slice(array $array, int $offset, ?int $length=, bool $preserve_keys=)", |a| {
        let length = a.get(2).filter(|held| !matches!(held, Mixed::Null)).map(int);
        let preserved = a.get(3).is_some_and(Mixed::to_bool);
        Ok(Mixed::Array(array::array_slice(&array_of(at(a, 0))?, int(at(a, 1)), length, preserved)))
    }),
    ("array_flip(array $array)", |a| Ok(Mixed::Array(array::array_flip(&array_of(at(a, 0))?, &mut names::warn)))),
    ("array_unique(array $array, int $flags=)", |a| {
        Ok(Mixed::Array(array::array_unique(&array_of(at(a, 0))?, &mut names::warn)))
    }),
    ("array_product(array $array)", |a| Ok(array::array_product(&array_of(at(a, 0))?, &mut names::warn))),
    ("array_sum(array $array)", |a| Ok(array::array_sum(&array_of(at(a, 0))?, &mut names::warn))),
    ("array_merge(array ...$arrays)", |a| {
        let arrays = a.iter().map(array_of).collect::<Result<Vec<_>, _>>()?;
        Ok(Mixed::Array(array::array_merge(&arrays)))
    }),
    ("array_combine(array $keys, array $values)", |a| {
        let combined = array::array_combine(&array_of(at(a, 0))?, &array_of(at(a, 1))?, &mut names::warn);
        combined.map(Mixed::Array).map_err(value_error)
    }),
    ("array_fill(int $start_index, int $count, mixed $value)", |a| {
        array::array_fill(int(at(a, 0)), int(at(a, 1)), at(a, 2)).map(Mixed::Array).map_err(value_error)
    }),
    ("array_is_list(array $array)", |a| Ok(Mixed::Bool(array::array_is_list(&array_of(at(a, 0))?)))),
    ("array_key_first(array $array)", |a| Ok(array::array_key_first(&array_of(at(a, 0))?))),
    ("array_key_exists($key, array $array)", |a| Ok(Mixed::Bool(array_of(at(a, 1))?.get(&key(at(a, 0))).is_some()))),
    ("key_exists($key, array $array)", |a| Ok(Mixed::Bool(array_of(at(a, 1))?.get(&key(at(a, 0))).is_some()))),
    ("in_array(mixed $needle, array $haystack, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(Mixed::Bool(array::in_array(at(a, 0), &array_of(at(a, 1))?, strict)))
    }),
    ("array_search(mixed $needle, array $haystack, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        Ok(array::array_search(at(a, 0), &array_of(at(a, 1))?, strict).unwrap_or(Mixed::Bool(false)))
    }),
    ("range($start, $end, int|float $step=)", range),
    ("max(mixed $value, mixed ...$values)", |a| extreme(a, std::cmp::Ordering::Greater)),
    ("min(mixed $value, mixed ...$values)", |a| extreme(a, std::cmp::Ordering::Less)),
    ("abs(int|float $num)", |a| {
        Ok(match at(a, 0) {
            Mixed::Float(value) => Mixed::Float(value.abs()),
            other => int(other).checked_abs().map_or_else(|| Mixed::Float(float(other).abs()), Mixed::Int),
        })
    }),
    ("floor(int|float $num)", |a| Ok(Mixed::Float(float(at(a, 0)).floor()))),
    ("ceil(int|float $num)", |a| Ok(Mixed::Float(float(at(a, 0)).ceil()))),
    ("intdiv(int $num1, int $num2)", |a| {
        let divided = math::intdiv(int(at(a, 0)), int(at(a, 1)));
        divided.map(Mixed::Int).map_err(|error| match error {
            math::DivisionError::ByZero => (b"DivisionByZeroError".as_slice(), "Division by zero".to_owned()),
            _ => (b"ArithmeticError".as_slice(), "Division of PHP_INT_MIN by -1 is not an integer".to_owned()),
        })
    }),
    ("fdiv(float $num1, float $num2)", |a| Ok(Mixed::Float(float(at(a, 0)) / float(at(a, 1))))),
    ("pow(mixed $num, mixed $exponent)", |a| {
        let whole = match (at(a, 0), at(a, 1)) {
            (Mixed::Int(base), Mixed::Int(exponent)) => {
                u32::try_from(*exponent).ok().and_then(|exponent| base.checked_pow(exponent))
            }
            _ => None,
        };
        Ok(whole.map_or_else(|| Mixed::Float(float(at(a, 0)).powf(float(at(a, 1)))), Mixed::Int))
    }),
    ("addcslashes(string $string, string $characters)", |a| {
        Ok(written(string::addcslashes(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn)))
    }),
    ("array_all(array $array, callable $callback)", |a| {
        let held = array_of(at(a, 0))?;
        called(at(a, 1), |callback| Mixed::Bool(array::array_all(&held, callback)))
    }),
    ("array_any(array $array, callable $callback)", |a| {
        let held = array_of(at(a, 0))?;
        called(at(a, 1), |callback| Mixed::Bool(array::array_any(&held, callback)))
    }),
    ("array_chunk(array $array, int $length, bool $preserve_keys=)", |a| {
        let preserved = a.get(2).is_some_and(Mixed::to_bool);
        array::array_chunk(&array_of(at(a, 0))?, int(at(a, 1)), preserved).map(Mixed::Array).map_err(value_error)
    }),
    ("array_count_values(array $array)", |a| {
        Ok(Mixed::Array(array::array_count_values(&array_of(at(a, 0))?, &mut names::warn)))
    }),
    ("array_diff(array $array, array ...$arrays)", |a| {
        Ok(Mixed::Array(array::array_diff(&array_of(at(a, 0))?, &arrays(&a[1..])?, &mut names::warn)))
    }),
    ("array_udiff(array $array, ...$rest)", |a| walked(a, array::Matched::Value, [true, false], array::array_udiff)),
    ("array_diff_ukey(array $array, ...$rest)", |a| walked(a, array::Matched::Key, [false, true], array::array_udiff)),
    ("array_diff_uassoc(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Entry, [false, true], array::array_udiff)
    }),
    ("array_udiff_uassoc(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Entry, [true, true], array::array_udiff)
    }),
    ("array_uintersect(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Value, [true, false], array::array_uintersect)
    }),
    ("array_intersect_ukey(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Key, [false, true], array::array_uintersect)
    }),
    ("array_intersect_uassoc(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Entry, [false, true], array::array_uintersect)
    }),
    ("array_uintersect_uassoc(array $array, ...$rest)", |a| {
        walked(a, array::Matched::Entry, [true, true], array::array_uintersect)
    }),
    ("array_udiff_assoc(array $array, ...$rest)", |a| by_value(a, false)),
    ("array_uintersect_assoc(array $array, ...$rest)", |a| by_value(a, true)),
    ("array_change_key_case(array $array, int $case=)", |a| {
        let upper = a.get(1).map_or(0, int) != 0;

        Ok(Mixed::Array(array::array_change_key_case(&array_of(at(a, 0))?, upper)))
    }),
    ("array_diff_key(array $array, array ...$arrays)", |a| {
        Ok(Mixed::Array(array::array_diff_key(&array_of(at(a, 0))?, &arrays(&a[1..])?)))
    }),
    ("array_filter(array $array, ?callable $callback=, int $mode=)", |a| {
        let held = array_of(at(a, 0))?;
        let wanted = match a.get(2).map_or(0, int) {
            1 => array::Given::Both,
            2 => array::Given::Key,
            _ => array::Given::Value,
        };
        match given(a, 1) {
            Some(callable) => {
                called(callable, |callback| Mixed::Array(array::array_filter(&held, Some(callback), wanted)))
            }
            None => Ok(Mixed::Array(array::array_filter(&held, None, wanted))),
        }
    }),
    ("array_intersect(array $array, array ...$arrays)", |a| {
        Ok(Mixed::Array(array::array_intersect(&array_of(at(a, 0))?, &arrays(&a[1..])?, &mut names::warn)))
    }),
    ("array_intersect_key(array $array, array ...$arrays)", |a| {
        Ok(Mixed::Array(array::array_intersect_key(&array_of(at(a, 0))?, &arrays(&a[1..])?)))
    }),
    ("array_key_last(array $array)", |a| Ok(array::array_key_last(&array_of(at(a, 0))?))),
    ("array_merge_recursive(array ...$arrays)", |a| Ok(Mixed::Array(array::array_merge_recursive(&arrays(a)?)))),
    ("array_pad(array $array, int $length, mixed $value)", |a| {
        array::array_pad(&array_of(at(a, 0))?, int(at(a, 1)), at(a, 2)).map(Mixed::Array).map_err(value_error)
    }),
    ("array_reduce(array $array, callable $callback, mixed $initial=)", |a| {
        let held = array_of(at(a, 0))?;
        let initial = at(a, 2).clone();
        called(at(a, 1), |callback| array::array_reduce(&held, callback, initial))
    }),
    ("array_replace(array $array, array ...$replacements)", |a| {
        Ok(Mixed::Array(array::array_replace(&array_of(at(a, 0))?, &arrays(&a[1..])?)))
    }),
    ("array_replace_recursive(array $array, array ...$replacements)", |a| {
        Ok(Mixed::Array(array::array_replace_recursive(&array_of(at(a, 0))?, &arrays(&a[1..])?)))
    }),
    ("basename(string $path, string $suffix=)", |a| {
        Ok(Mixed::text(string::basename(&bytes(at(a, 0)), &optional(a, 1).unwrap_or_default())))
    }),
    ("bindec(string $binary_string)", |a| Ok(scalar(math::bindec(&bytes(at(a, 0)), &mut names::warn)))),
    ("chdir(path $directory)", |a| Ok(Mixed::Bool(file::chdir(&bytes(at(a, 0)))))),
    ("dirname(string $path, int $levels=)", |a| {
        let levels = a.get(1).map_or(1, int);
        string::dirname(&bytes(at(a, 0)), levels).map(Mixed::text).map_err(value_error)
    }),
    ("error_reporting(?int $error_level=)", |a| Ok(Mixed::Int(ini::error_reporting(given(a, 0).map(int))))),
    ("file(opened $filename, int $flags=, $context=)", |a| {
        let lines = file::file(&bytes(at(a, 0)), a.get(1).map_or(0, int), &mut names::warn).map_err(value_error)?;
        Ok(or_false(lines.map(Mixed::Array)))
    }),
    ("file_exists(string $filename)", |a| Ok(Mixed::Bool(file::file_exists(&bytes(at(a, 0)))))),
    ("file_get_contents(opened $filename, bool $use_include_path=, $context=, int $offset=, ?int $length=)", |a| {
        Ok(or_false(file::file_get_contents(&bytes(at(a, 0))).map(written)))
    }),
    ("file_put_contents(opened $filename, mixed $data, int $flags=, $context=)", |a| {
        let flags = a.get(2).map_or(0, int);
        Ok(or_false(file::file_put_contents(&bytes(at(a, 0)), &bytes(at(a, 1)), flags).map(Mixed::Int)))
    }),
    ("filemtime(string $filename)", |a| {
        Ok(or_false(file::filemtime(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("fileowner(string $filename)", |a| {
        Ok(or_false(file::fileowner(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("fileperms(string $filename)", |a| {
        Ok(or_false(file::fileperms(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("gc_collect_cycles()", |_| Ok(Mixed::Int(cycles::gc_collect_cycles()))),
    ("gc_disable()", |_| {
        cycles::gc_disable();
        Ok(Mixed::Null)
    }),
    ("gc_enable()", |_| {
        cycles::gc_enable();
        Ok(Mixed::Null)
    }),
    ("gc_enabled()", |_| Ok(Mixed::Bool(cycles::gc_enabled()))),
    ("gc_status()", |_| Ok(Mixed::Array(cycles::gc_status()))),
    ("getcwd()", |_| Ok(or_false(file::getcwd().map(written)))),
    ("getenv(?string $name=, bool $local_only=)", |a| {
        let Some(name) = given(a, 0) else {
            return Err((b"Error", "getenv() of every variable is not answered yet".to_owned()));
        };
        Ok(or_false(process::getenv(&bytes(name)).map(written)))
    }),
    ("hexdec(string $hex_string)", |a| Ok(scalar(math::hexdec(&bytes(at(a, 0)), &mut names::warn)))),
    ("ini_get(string $option)", |a| Ok(or_false(ini::ini_get(&bytes(at(a, 0))).map(written)))),
    ("ini_set(string $option, string|int|float|bool|null $value)", |a| {
        Ok(or_false(ini::ini_set(&bytes(at(a, 0)), &bytes(at(a, 1))).map(written)))
    }),
    ("is_dir(string $filename)", |a| Ok(Mixed::Bool(file::is_dir(&bytes(at(a, 0)))))),
    ("is_file(string $filename)", |a| Ok(Mixed::Bool(file::is_file(&bytes(at(a, 0)))))),
    ("is_finite(float $num)", |a| Ok(Mixed::Bool(math::is_finite(float(at(a, 0)))))),
    ("is_link(string $filename)", |a| Ok(Mixed::Bool(file::is_link(&bytes(at(a, 0)))))),
    ("is_nan(float $num)", |a| Ok(Mixed::Bool(math::is_nan(float(at(a, 0)))))),
    ("log(float $num, float $base=)", |a| {
        math::log(float(at(a, 0)), a.get(1).map(float)).map(Mixed::Float).map_err(value_error)
    }),
    ("memory_get_peak_usage(bool $real_usage=)", |_| Ok(Mixed::Int(memory::memory_get_peak_usage()))),
    ("memory_get_usage(bool $real_usage=)", |_| Ok(Mixed::Int(memory::memory_get_usage()))),
    ("mkdir(path $directory, int $permissions=, bool $recursive=, $context=)", |a| {
        let mode = a.get(1).map_or(0o777, int);
        let recursive = a.get(2).is_some_and(Mixed::to_bool);
        Ok(Mixed::Bool(file::mkdir(&bytes(at(a, 0)), mode, recursive, &mut names::warn)))
    }),
    ("ob_end_clean()", |_| Ok(Mixed::Bool(console::ob_end_clean(&mut names::warn)))),
    ("ob_get_clean()", |_| Ok(or_false(console::ob_get_clean().map(written)))),
    ("ob_get_contents()", |_| Ok(or_false(console::ob_get_contents().map(written)))),
    ("octdec(string $octal_string)", |a| Ok(scalar(math::octdec(&bytes(at(a, 0)), &mut names::warn)))),
    ("posix_kill(int $process_id, int $signal)", |a| {
        Ok(Mixed::Bool(process::posix_kill(int(at(a, 0)), int(at(a, 1)))))
    }),
    ("putenv(string $assignment)", |a| process::putenv(&bytes(at(a, 0))).map(Mixed::Bool).map_err(value_error)),
    ("rmdir(path $directory, $context=)", |a| Ok(Mixed::Bool(file::rmdir(&bytes(at(a, 0)), &mut names::warn)))),
    ("str_pad(string $string, int $length, string $pad_string=, int $pad_type=)", |a| {
        let pad = optional(a, 2).unwrap_or_else(|| b" ".to_vec());
        let side = a.get(3).map_or(1, int);
        string::str_pad(&bytes(at(a, 0)), int(at(a, 1)), &pad, side).map(written).map_err(value_error)
    }),
    ("strip_tags(string $string, array|string|null $allowed_tags=)", |a| {
        let allowed = match given(a, 1) {
            Some(Mixed::Array(_)) => {
                return Err((b"Error", "strip_tags() of an array of tags is not answered yet".to_owned()));
            }
            allowed => allowed.map(bytes),
        };
        Ok(written(string::strip_tags(&bytes(at(a, 0)), allowed.as_deref())))
    }),
    ("stripos(string $haystack, string $needle, int $offset=)", |a| {
        let found =
            string::stripos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(or_false(found.map(Mixed::Int)))
    }),
    ("strncasecmp(string $string1, string $string2, int $length)", |a| {
        string::strncasecmp(&bytes(at(a, 0)), &bytes(at(a, 1)), int(at(a, 2))).map(Mixed::Int).map_err(value_error)
    }),
    ("strncmp(string $string1, string $string2, int $length)", |a| {
        string::strncmp(&bytes(at(a, 0)), &bytes(at(a, 1)), int(at(a, 2))).map(Mixed::Int).map_err(value_error)
    }),
    ("strstr(string $haystack, string $needle, bool $before_needle=)", |a| {
        let before = a.get(2).is_some_and(Mixed::to_bool);
        Ok(or_false(string::strstr(&bytes(at(a, 0)), &bytes(at(a, 1)), before).map(Mixed::text)))
    }),
    ("time()", |_| Ok(Mixed::Int(clock::time()))),
    ("unlink(path $filename, $context=)", |a| Ok(Mixed::Bool(file::unlink(&bytes(at(a, 0)), &mut names::warn)))),
    ("set_error_handler(?callable $callback, int $error_levels=)", |a| {
        // `E_ALL`.
        Ok(handlers::set_error_handler(at(a, 0).clone(), a.get(1).map_or(30719, int)))
    }),
    ("get_error_handler()", |_| Ok(handlers::get_error_handler())),
    ("restore_error_handler()", |_| {
        handlers::restore_error_handler();
        Ok(Mixed::Bool(true))
    }),
    ("set_exception_handler(?callable $callback)", |a| Ok(handlers::set_exception_handler(at(a, 0).clone()))),
    ("get_exception_handler()", |_| Ok(handlers::get_exception_handler())),
    ("restore_exception_handler()", |_| {
        handlers::restore_exception_handler();
        Ok(Mixed::Bool(true))
    }),
    ("trigger_error(string $message, int $error_level=)", trigger_error),
    ("user_error(string $message, int $error_level=)", trigger_error),
    ("unserialize(string $data, array $options=)", |a| {
        if a.get(1).is_some_and(Mixed::to_bool) {
            return Err((b"Error", "unserialize() with options is not answered yet".to_owned()));
        }
        var::unserialize(&bytes(at(a, 0)), &mut names::warn)
    }),
    ("strrev(string $string)", |a| Ok(written(string::strrev(&bytes(at(a, 0)))))),
    ("ob_start(?callable $callback=, int $chunk_size=, int $flags=)", |a| {
        if given(a, 0).is_some() || a.get(1).map_or(0, int) != 0 {
            let why = "ob_start() with a callback or a chunk size is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        console::ob_start();

        Ok(Mixed::Bool(true))
    }),
    ("assert(mixed $assertion, Throwable|string|null $description=)", |a| {
        if at(a, 0).to_bool() {
            return Ok(Mixed::Bool(true));
        }
        match given(a, 1) {
            Some(thrown @ Mixed::Object(_)) => assert!(names::throw(thrown.clone()), "assert() was given no Throwable"),
            description => {
                let why = description.map(bytes).unwrap_or_default();
                let thrown = names::raise(b"assertionerror", &String::from_utf8_lossy(&why));
                assert!(thrown, "the program has no AssertionError");
            }
        }

        Err((b"Error", String::new()))
    }),
    ("spl_autoload_register(?callable $callback=, bool $throw=, bool $prepend=)", |a| {
        let Some(loader) = given(a, 0) else {
            let why = "spl_autoload_register() of the include path's loader is not answered yet";

            return Err((b"Error", why.to_owned()));
        };
        handlers::register_loader(loader.clone(), a.get(2).is_some_and(Mixed::to_bool));

        Ok(Mixed::Bool(true))
    }),
    ("spl_autoload_unregister(callable $callback)", |a| Ok(Mixed::Bool(handlers::unregister_loader(at(a, 0))))),
    ("spl_autoload_functions()", |_| Ok(Mixed::Array(Array::from(handlers::loaders())))),
    ("spl_autoload_call(string $class)", |a| {
        handlers::load_class(&bytes(at(a, 0)));
        if crate::throw::throwing() {
            return Err((b"Error", String::new()));
        }

        Ok(Mixed::Null)
    }),
    ("class_exists(string $class, bool $autoload=)", |a| exists(a, names::is_class)),
    ("interface_exists(string $interface, bool $autoload=)", |a| exists(a, names::is_interface)),
    ("trait_exists(string $trait, bool $autoload=)", |a| exists(a, names::is_trait)),
    ("enum_exists(string $enum, bool $autoload=)", |a| exists(a, names::is_enum)),
    ("register_shutdown_function(callable $callback, mixed ...$args)", |a| {
        handlers::register_shutdown(at(a, 0).clone(), a.get(1..).unwrap_or_default().to_vec());

        Ok(Mixed::Null)
    }),
    ("fopen(opened $filename, string $mode, bool $use_include_path=, $context=)", |a| {
        if a.get(2).is_some_and(Mixed::to_bool) {
            let why = "fopen() with the include path is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        let mut opened = stream::fopen(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn);
        // A file takes no option of a context, which the stream keeps.
        if let (Some(opened), Some(Mixed::Resource(context))) = (&mut opened, given(a, 3)) {
            opened.context = Some(context.clone());
        }

        Ok(or_false(opened.map(|opened| Mixed::Resource(Resource::new(opened)))))
    }),
    // `STDIN`, `STDOUT` and `STDERR`, which a script reads as constants.
    ("__stdin()", |_| Ok(or_false(Resource::standard(1).map(Mixed::Resource)))),
    ("__stdout()", |_| Ok(or_false(Resource::standard(2).map(Mixed::Resource)))),
    ("__stderr()", |_| Ok(or_false(Resource::standard(3).map(Mixed::Resource)))),
    ("tmpfile()", |_| Ok(or_false(stream::tmpfile().map(|opened| Mixed::Resource(Resource::new(opened)))))),
    ("is_resource(mixed $value)", |a| Ok(Mixed::Bool(resource::is_resource(at(a, 0))))),
    ("fclose($stream)", |a| {
        streamed(a, "fclose", |_| ())?;
        if let Mixed::Resource(open) = at(a, 0) {
            open.close();
        }

        Ok(Mixed::Bool(true))
    }),
    ("fread($stream, int $length)", |a| {
        let length = usize::try_from(int(at(a, 1))).ok().filter(|&length| length > 0);
        let read = streamed(a, "fread", |open| {
            // A socket that gave nothing in time answers false.
            let read = length.map(|length| open.fread(length));
            let failed = open.timed_out() && read.as_ref().is_some_and(Vec::is_empty);

            (read, failed)
        })?;
        let (read, failed) = read;
        if failed {
            return Ok(Mixed::Bool(false));
        }
        let why = "fread(): Argument #2 ($length) must be greater than 0";

        read.map(written).ok_or_else(|| (b"ValueError".as_slice(), why.to_owned()))
    }),
    ("fwrite($stream, string $data, ?int $length=)", |a| write_to(a, "fwrite")),
    ("fputs($stream, string $data, ?int $length=)", |a| write_to(a, "fputs")),
    ("fprintf($stream, string $format, mixed ...$values)", |a| {
        let text = sprintf(a.get(1..).unwrap_or_default()).map_err(|(class, why)| (class, one_more(why)))?;

        write_to(&[at(a, 0).clone(), written(text)], "fprintf")
    }),
    ("vfprintf($stream, string $format, array $values)", |a| {
        let text = vsprintf(a.get(1..).unwrap_or_default())?;

        write_to(&[at(a, 0).clone(), written(text)], "vfprintf")
    }),
    (
        "fputcsv($stream, array $fields, string $separator=, string $enclosure=, string $escape=, ?string $eol=)",
        fputcsv,
    ),
    ("fgetcsv($stream, ?int $length=, string $separator=, string $enclosure=, string $escape=)", fgetcsv),
    ("utf8_encode(string $string)", |a| {
        deprecated("utf8_encode");

        Ok(written(string::utf8_encode(&bytes(at(a, 0)))))
    }),
    ("utf8_decode(string $string)", |a| {
        deprecated("utf8_decode");

        Ok(written(string::utf8_decode(&bytes(at(a, 0)))))
    }),
    ("fgets($stream, ?int $length=)", |a| {
        let Some(length) = given(a, 1).map(int) else {
            return Ok(or_false(streamed(a, "fgets", Stream::fgets)?.map(written)));
        };
        if length <= 0 {
            return Err((b"ValueError", "fgets(): Argument #2 ($length) must be greater than 0".to_owned()));
        }
        let most = usize::try_from(length - 1).unwrap_or(usize::MAX);
        let line = streamed(a, "fgets", |open| if most == 0 { None } else { open.line(most) })?;

        Ok(or_false(line.map(written)))
    }),
    ("fseek($stream, int $offset, int $whence=)", |a| {
        let (offset, whence) = (int(at(a, 1)), a.get(2).map_or(0, int));

        Ok(Mixed::Int(if streamed(a, "fseek", |open| open.fseek(offset, whence))? { 0 } else { -1 }))
    }),
    ("ftell($stream)", |a| Ok(or_false(streamed(a, "ftell", Stream::ftell)?.map(Mixed::Int)))),
    ("fgetc($stream)", |a| Ok(or_false(streamed(a, "fgetc", Stream::fgetc)?.map(written)))),
    ("fpassthru($stream)", |a| {
        let rest = streamed(a, "fpassthru", Stream::stream_get_contents)?;
        console::write(|output| output.write_all(&rest));

        Ok(Mixed::Int(rest.len() as i64))
    }),
    ("ftruncate($stream, int $size)", |a| {
        let Ok(size) = u64::try_from(int(at(a, 1))) else {
            let why = "ftruncate(): Argument #2 ($size) must be greater than or equal to 0";

            return Err((b"ValueError", why.to_owned()));
        };

        Ok(Mixed::Bool(streamed(a, "ftruncate", |open| open.ftruncate(size))?))
    }),
    ("opendir(path $directory, $context=)", |a| {
        let opened = stream::opendir(&bytes(at(a, 0)), &mut names::warn);

        Ok(or_false(opened.map(|opened| Mixed::Resource(Resource::new(opened)))))
    }),
    ("readdir($dir_handle)", |a| Ok(or_false(streamed(a, "readdir", Stream::readdir)?.map(written)))),
    ("rewinddir($dir_handle)", |a| {
        streamed(a, "rewinddir", Stream::rewinddir)?;

        Ok(Mixed::Null)
    }),
    ("closedir($dir_handle)", |a| {
        streamed(a, "closedir", |_| ())?;
        if let Mixed::Resource(open) = at(a, 0) {
            open.close();
        }

        Ok(Mixed::Null)
    }),
    ("scandir(path $directory, int $sorting_order=, $context=)", |a| {
        let path = bytes(at(a, 0));
        if path.is_empty() {
            let why = "scandir(): Argument #1 ($directory) must not be empty";

            return Err((b"ValueError", why.to_owned()));
        }
        let names = stream::scandir(&path, a.get(1).map_or(0, int), &mut names::warn);

        Ok(or_false(names.map(|names| Mixed::Array(Array::list(names.into_iter().map(written))))))
    }),
    ("feof($stream)", |a| Ok(Mixed::Bool(streamed(a, "feof", |open| open.feof())?))),
    ("rewind($stream)", |a| Ok(Mixed::Bool(streamed(a, "rewind", Stream::rewind)?))),
    // What is written is the file's at once.
    ("fflush($stream)", |a| streamed(a, "fflush", |_| Mixed::Bool(true))),
    ("stream_get_contents($stream, ?int $length=, int $offset=)", |a| {
        if given(a, 1).is_some() || a.get(2).is_some_and(|offset| int(offset) != -1) {
            let why = "stream_get_contents() of a part is not answered yet";

            return Err((b"Error", why.to_owned()));
        }

        Ok(written(streamed(a, "stream_get_contents", Stream::stream_get_contents)?))
    }),
    ("define(string $constant_name, mixed $value, bool $case_insensitive=)", |a| {
        if a.get(2).is_some_and(Mixed::to_bool) {
            let why = "define(): Argument #3 ($case_insensitive) is ignored since declaration of case-insensitive \
                       constants is no longer supported";
            names::warn(why);
        }
        let added = defined::define(&bytes(at(a, 0)), at(a, 1).clone());
        unthrown(Mixed::Bool(added))
    }),
    ("defined(string $constant_name)", |a| {
        let found = defined::find(&bytes(at(a, 0))).is_some();
        unthrown(Mixed::Bool(found))
    }),
    ("constant(string $name)", |a| unthrown(defined::read(&bytes(at(a, 0))))),
    ("class_alias(string $class, string $alias, bool $autoload=)", class_alias),
    ("getmypid()", |_| Ok(Mixed::Int(process::getmypid()))),
    ("sys_get_temp_dir()", |_| Ok(written(file::sys_get_temp_dir()))),
    ("escapeshellarg(path $arg)", |a| Ok(written(process::escapeshellarg(&bytes(at(a, 0)))))),
    ("shell_exec(path $command)", |a| {
        let command = bytes(at(a, 0));
        let why = match command.as_slice() {
            [] => "shell_exec(): Argument #1 ($command) must not be empty",
            held => {
                let output = child::shell_exec(held, &mut names::warn);

                return Ok(match output {
                    Some(output) if output.is_empty() => Mixed::Null,
                    Some(output) => written(output),
                    None => Mixed::Bool(false),
                });
            }
        };

        Err((b"ValueError", why.to_owned()))
    }),
    ("preg_grep(string $pattern, array $array, int $flags=)", preg_grep),
    ("ctype_alnum(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_alnum(at(a, 0))))),
    ("ctype_alpha(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_alpha(at(a, 0))))),
    ("ctype_cntrl(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_cntrl(at(a, 0))))),
    ("ctype_digit(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_digit(at(a, 0))))),
    ("ctype_lower(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_lower(at(a, 0))))),
    ("ctype_graph(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_graph(at(a, 0))))),
    ("ctype_print(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_print(at(a, 0))))),
    ("ctype_punct(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_punct(at(a, 0))))),
    ("ctype_space(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_space(at(a, 0))))),
    ("ctype_upper(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_upper(at(a, 0))))),
    ("ctype_xdigit(mixed $text)", |a| Ok(Mixed::Bool(ctype::ctype_xdigit(at(a, 0))))),
    ("gmdate(string $format, ?int $timestamp=)", |a| {
        let timestamp = given(a, 1).map_or_else(clock::time, int);

        Ok(written(date::gmdate(&bytes(at(a, 0)), timestamp)))
    }),
    ("preg_split(string $pattern, string $subject, int $limit=, int $flags=)", writers::preg_split),
    ("preg_last_error()", |_| Ok(Mixed::Int(pcre::preg_last_error().map_or(0, |error| error as i64)))),
    ("preg_last_error_msg()", |_| Ok(written(pcre::preg_last_error_msg(pcre::preg_last_error()).as_bytes().to_vec()))),
    ("realpath(path $path)", |a| Ok(or_false(file::realpath(&bytes(at(a, 0))).map(written)))),
    ("sleep(int $seconds)", |a| {
        let Ok(seconds) = u64::try_from(int(at(a, 0))) else {
            let why = "sleep(): Argument #1 ($seconds) must be greater than or equal to 0";

            return Err((b"ValueError", why.to_owned()));
        };
        std::thread::sleep(Duration::from_secs(seconds));

        Ok(Mixed::Int(0))
    }),
    ("usleep(int $microseconds)", |a| {
        process::usleep(int(at(a, 0))).map_err(value_error)?;

        Ok(Mixed::Null)
    }),
    ("base_convert(string $num, int $from_base, int $to_base)", |a| {
        let converted = math::base_convert(&bytes(at(a, 0)), int(at(a, 1)), int(at(a, 2)), &mut names::warn);

        converted.map(written).map_err(|error| (b"ValueError".as_slice(), error.message()))
    }),
    ("mt_srand(?int $seed=, int $mode=)", |a| {
        mt::mt_srand(given(a, 0).map(int), a.get(1).map_or(0, int), &mut names::warn);

        Ok(Mixed::Null)
    }),
    ("mt_rand(int $min=, int $max=)", |a| match a {
        [] => Ok(Mixed::Int(mt::mt_rand())),
        [min, max] => mt::mt_rand_between(int(min), int(max)).map(Mixed::Int).map_err(value_error),
        _ => Err((b"ArgumentCountError", "mt_rand() expects exactly 2 arguments, 1 given".to_owned())),
    }),
    ("random_bytes(int $length)", |a| random::random_bytes(int(at(a, 0))).map(written).map_err(value_error)),
    ("random_int(int $min, int $max)", |a| {
        random::random_int(int(at(a, 0)), int(at(a, 1))).map(Mixed::Int).map_err(value_error)
    }),
    ("hrtime(bool $as_number=)", |a| {
        let now = clock::hrtime();
        if a.first().is_some_and(Mixed::to_bool) {
            return Ok(Mixed::Int(now));
        }
        let parts = [now.div_euclid(1_000_000_000), now.rem_euclid(1_000_000_000)];

        Ok(Mixed::Array(Array::list(parts.into_iter().map(Mixed::Int))))
    }),
    ("number_format(float $num, int $decimals=, ?string $decimal_separator=, ?string $thousands_separator=)", |a| {
        let places = a.get(1).map_or(0, int);
        let point = given(a, 2).map_or_else(|| b".".to_vec(), bytes);
        let separator = given(a, 3).map_or_else(|| b",".to_vec(), bytes);

        Ok(written(math::number_format(float(at(a, 0)), places, &point, &separator)))
    }),
    ("wordwrap(string $string, int $width=, string $break=, bool $cut_long_words=)", |a| {
        let width = a.get(1).map_or(75, int);
        let line_break = optional(a, 2).unwrap_or_else(|| b"\n".to_vec());
        let cut = a.get(3).is_some_and(Mixed::to_bool);

        string::wordwrap(&bytes(at(a, 0)), width, &line_break, cut).map(written).map_err(value_error)
    }),
    (
        "levenshtein(string $string1, string $string2, int $insertion_cost=, int $replacement_cost=, \
      int $deletion_cost=)",
        |a| {
            let cost = |place| a.get(place).map_or(1, int);
            let distance = string::levenshtein(&bytes(at(a, 0)), &bytes(at(a, 1)), cost(2), cost(3), cost(4));

            Ok(Mixed::Int(distance))
        },
    ),
    ("preg_quote(string $str, ?string $delimiter=)", |a| {
        let delimiter = given(a, 1).map(bytes);

        Ok(written(pcre::preg_quote(&bytes(at(a, 0)), delimiter.as_deref())))
    }),
    ("gethostname()", |_| Ok(or_false(process::gethostname().map(written)))),
    ("array_column(array $array, int|string|null $column_key, int|string|null $index_key=)", |a| {
        let (column, index) = (given(a, 1).map(key), given(a, 2).map(key));
        let rows = array_of(at(a, 0))?;

        Ok(Mixed::Array(array::array_column(&rows, column.as_ref(), index.as_ref(), &mut names::warn)))
    }),
    ("get_object_vars(object $object)", |a| Ok(Mixed::Array(names::caller(|from, _| object_vars(at(a, 0), from))))),
    ("get_mangled_object_vars(object $object)", |a| {
        let mut held = Array::default();
        // A date and a zone have no property of their own to read.
        if let Mixed::Object(object) = at(a, 0)
            && let Some(shape) = names::shape(object)
            && !matches!(shape.class.as_slice(), b"DateTime" | b"DateTimeImmutable" | b"DateTimeZone")
        {
            held = std_class::mangled(shape);
        }

        Ok(Mixed::Array(held))
    }),
    ("get_class_methods(mixed $object_or_class)", get_class_methods),
    ("property_exists(mixed $object_or_class, string $property)", property_exists),
    ("get_called_class()", |_| {
        let called = names::caller(|_, called| called.to_vec());
        if called.is_empty() {
            let why = "get_called_class() must be called from within a class";

            return Err((b"Error", why.to_owned()));
        }

        Ok(written(names::written(&called)))
    }),
    ("get_parent_class(mixed $object_or_class=)", get_parent_class),
    ("method_exists(mixed $object_or_class, string $method)", |a| {
        let class = match at(a, 0) {
            object @ Mixed::Object(_) => names::class_of(object, b""),
            other => {
                let class = bytes(other);
                handlers::load_class(&class);

                class
            }
        };
        let found = names::has_method(&class, &bytes(at(a, 1)));

        unthrown(Mixed::Bool(found))
    }),
    ("is_callable(mixed $value, bool $syntax_only=, $callable_name=)", |a| {
        if a.get(1).is_some_and(Mixed::to_bool) || a.len() > 2 {
            let why = "is_callable() of a name or of syntax alone is not answered yet";

            return Err((b"Error", why.to_owned()));
        }

        Ok(Mixed::Bool(names::is_callable(at(a, 0))))
    }),
    ("ob_clean()", |_| {
        let Some(_) = console::ob_get_clean() else {
            no_buffer("ob_clean(): Failed to delete buffer. No buffer to delete");

            return Ok(Mixed::Bool(false));
        };
        console::ob_start();

        Ok(Mixed::Bool(true))
    }),
    ("ob_flush()", |_| {
        let Some(held) = console::ob_get_clean() else {
            no_buffer("ob_flush(): Failed to flush buffer. No buffer to flush");

            return Ok(Mixed::Bool(false));
        };
        console::write(|output| output.write_all(&held));
        console::ob_start();

        Ok(Mixed::Bool(true))
    }),
    ("ob_get_flush()", |_| {
        let Some(held) = console::ob_get_clean() else {
            no_buffer("ob_get_flush(): Failed to delete and flush buffer. No buffer to delete or flush");

            return Ok(Mixed::Bool(false));
        };
        console::write(|output| output.write_all(&held));

        Ok(written(held))
    }),
    ("pack(string $format, mixed ...$values)", |a| {
        let values: Vec<Scalar<'_>> = a.iter().skip(1).map(borrowed).collect();

        pack::pack(&bytes(at(a, 0)), &values, &mut names::warn).map(written).map_err(refused_code)
    }),
    ("unpack(string $format, string $string, int $offset=)", |a| {
        let offset = a.get(2).map_or(0, int);
        let found = pack::unpack(&bytes(at(a, 0)), &bytes(at(a, 1)), offset, &mut names::warn).map_err(refused_code)?;

        Ok(or_false(found.map(Mixed::Array)))
    }),
    ("tempnam(path $directory, path $prefix)", |a| {
        Ok(or_false(file::tempnam(&bytes(at(a, 0)), &bytes(at(a, 1))).map(written)))
    }),
    ("strtr(string $string, array|string $from, ?string $to=)", strtr),
    ("round(int|float $num, int $precision=, int|RoundingMode $mode=)", |a| {
        let mode = match a.get(2).map_or(1, int) {
            1 => RoundingMode::HalfAwayFromZero,
            2 => RoundingMode::HalfTowardsZero,
            3 => RoundingMode::HalfEven,
            4 => RoundingMode::HalfOdd,
            _ => return Err((b"Error", "round() of this mode is not answered yet".to_owned())),
        };

        Ok(Mixed::Float(math::round(float(at(a, 0)), a.get(1).map_or(0, int), mode)))
    }),
    ("base64_encode(string $string)", |a| Ok(written(base64::base64_encode(&bytes(at(a, 0)))))),
    ("base64_decode(string $string, bool $strict=)", |a| {
        let mut text = bytes(at(a, 0));
        // With no `$strict`, PHP decodes the bytes of the alphabet and drops every other one.
        if !a.get(1).is_some_and(Mixed::to_bool) {
            text.retain(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'));
            if text.len() % 4 == 1 {
                text.pop();
            }
        }

        Ok(or_false(base64::base64_decode(&text).map(written)))
    }),
    (
        "http_build_query(array|object $data, string $numeric_prefix=, ?string $arg_separator=, int $encoding_type=)",
        |a| {
            let data = array_of(at(a, 0))?;
            let prefix = optional(a, 1).unwrap_or_default();
            let separator = given(a, 2).map(bytes);
            let encoding = a.get(3).map_or(1, int);
            let query = url::http_build_query(&data, &prefix, separator.as_deref(), encoding, &mut names::warn);

            Ok(written(query))
        },
    ),
    ("array_diff_assoc(array $array, array ...$arrays)", |a| {
        let others = a.iter().skip(1).map(array_of).collect::<Result<Vec<_>, _>>()?;
        let kept = array::array_diff_assoc(&array_of(at(a, 0))?, &others, &mut names::warn);

        Ok(Mixed::Array(kept))
    }),
    ("substr_replace(array|string $string, array|string $replace, array|int $offset, array|int|null $length=)", |a| {
        if a.iter().any(|argument| matches!(argument, Mixed::Array(_))) {
            return Err((b"Error", "substr_replace() of an array is not answered yet".to_owned()));
        }
        let (text, replacement) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let length = given(a, 3).map(int);

        Ok(written(string::substr_replace(&text, &replacement, int(at(a, 2)), length)))
    }),
    ("copy(path $from, path $to, $context=)", |a| {
        let from = bytes(at(a, 0));
        if let Err(error) = std::fs::File::open(file::local(&from)) {
            let why = file::reason(&error);
            names::warn(&format!("copy({}): Failed to open stream: {why}", String::from_utf8_lossy(&from)));

            return Ok(Mixed::Bool(false));
        }

        Ok(Mixed::Bool(file::copy(&from, &bytes(at(a, 1)))))
    }),
    ("htmlentities(string $string, int $flags=, ?string $encoding=, bool $double_encode=)", |a| {
        let text = bytes(at(a, 0));
        let flags = a.get(1).map_or(html::ENT_QUOTES | html::ENT_SUBSTITUTE, int);
        let encoding = given(a, 2).map(bytes);
        let twice = a.get(3).is_none_or(Mixed::to_bool);

        let encoded = html::htmlentities(&text, flags, encoding.as_deref(), twice, &mut names::warn);

        Ok(written(encoded.into_owned()))
    }),
    ("html_entity_decode(string $string, int $flags=, ?string $encoding=)", |a| {
        let text = bytes(at(a, 0));
        let flags = a.get(1).map_or(html::ENT_QUOTES | html::ENT_SUBSTITUTE, int);
        let encoding = given(a, 2).map(bytes);

        let decoded = html::html_entity_decode(&text, flags, encoding.as_deref(), &mut names::warn);

        Ok(written(decoded.into_owned()))
    }),
    ("htmlspecialchars_decode(string $string, int $flags=)", |a| {
        let text = bytes(at(a, 0));
        let flags = a.get(1).map_or(html::ENT_QUOTES | html::ENT_SUBSTITUTE, int);

        Ok(written(html::htmlspecialchars_decode(&text, flags).into_owned()))
    }),
    ("parse_url(string $url, int $component=)", parse_url),
    ("strspn(string $string, string $characters, int $offset=, ?int $length=)", |a| {
        let (text, characters) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let count = string::strspn(&text, &characters, a.get(2).map_or(0, int), given(a, 3).map(int));

        Ok(Mixed::Int(count))
    }),
    ("strcspn(string $string, string $characters, int $offset=, ?int $length=)", |a| {
        let (text, characters) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let count = string::strcspn(&text, &characters, a.get(2).map_or(0, int), given(a, 3).map(int));

        Ok(Mixed::Int(count))
    }),
    ("substr_count(string $haystack, string $needle, int $offset=, ?int $length=)", |a| {
        let (text, needle) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let count = string::substr_count(&text, &needle, a.get(2).map_or(0, int), given(a, 3).map(int));

        count.map(Mixed::Int).map_err(value_error)
    }),
    ("strpbrk(string $string, string $characters)", |a| {
        let (text, characters) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let found = string::strpbrk(&text, &characters).map_err(value_error)?;

        Ok(or_false(found.map(|rest| written(rest.to_vec()))))
    }),
    ("array_fill_keys(array $keys, mixed $value)", |a| {
        let keys = array_of(at(a, 0))?;

        Ok(Mixed::Array(array::array_fill_keys(&keys, at(a, 1), &mut names::warn)))
    }),
    ("version_compare(string $version1, string $version2, ?string $operator=)", version_compare),
    ("is_writable(string $filename)", |a| Ok(Mixed::Bool(file::is_writable(&bytes(at(a, 0)))))),
    ("is_writeable(string $filename)", |a| Ok(Mixed::Bool(file::is_writable(&bytes(at(a, 0)))))),
    ("is_readable(string $filename)", |a| Ok(Mixed::Bool(file::is_readable(&bytes(at(a, 0)))))),
    ("str_getcsv(string $string, string $separator=, string $enclosure=, string $escape=)", str_getcsv),
    ("urldecode(string $string)", |a| Ok(written(url::urldecode(&bytes(at(a, 0)))))),
    ("rawurldecode(string $string)", |a| Ok(written(url::rawurldecode(&bytes(at(a, 0)))))),
    ("atan2(float $y, float $x)", |a| Ok(Mixed::Float(math::atan2(float(at(a, 0)), float(at(a, 1)))))),
    ("is_infinite(float $num)", |a| Ok(Mixed::Bool(math::is_infinite(float(at(a, 0)))))),
    ("spl_object_id(object $object)", |a| Ok(Mixed::Int(handle(at(a, 0), "spl_object_id")?.into()))),
    ("spl_object_hash(object $object)", |a| {
        let handle = handle(at(a, 0), "spl_object_hash")?;

        Ok(written(format!("{handle:016x}{:016x}", 0).into_bytes()))
    }),
    ("filesize(string $filename)", |a| {
        Ok(or_false(file::filesize(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("fileinode(string $filename)", |a| {
        Ok(or_false(file::fileinode(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("filetype(string $filename)", |a| {
        Ok(or_false(file::filetype(&bytes(at(a, 0)), &mut names::warn).map(|kind| Mixed::text(kind.as_bytes()))))
    }),
    ("symlink(path $target, path $link)", |a| {
        Ok(Mixed::Bool(file::symlink(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn)))
    }),
    ("link(path $target, path $link)", |a| {
        Ok(Mixed::Bool(file::link(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn)))
    }),
    ("readlink(path $path)", |a| Ok(or_false(file::readlink(&bytes(at(a, 0)), &mut names::warn).map(written)))),
    ("rename(path $from, path $to, $context=)", |a| {
        Ok(Mixed::Bool(file::rename(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn)))
    }),
    ("chmod(path $filename, int $permissions)", |a| {
        Ok(Mixed::Bool(file::chmod(&bytes(at(a, 0)), int(at(a, 1)), &mut names::warn)))
    }),
    ("touch(path $filename, ?int $mtime=, ?int $atime=)", |a| {
        let (written, read) = (given(a, 1).map(int), given(a, 2).map(int));

        Ok(Mixed::Bool(file::touch(&bytes(at(a, 0)), written, read, &mut names::warn)))
    }),
    // No `stat` is kept, so there is none to clear.
    ("clearstatcache(bool $clear_realpath_cache=, string $filename=)", |_| Ok(Mixed::Null)),
    ("vsprintf(string $format, array $values)", |a| Ok(written(vsprintf(a)?))),
    ("vprintf(string $format, array $values)", |a| {
        let text = vsprintf(a)?;
        console::write(|output| output.write_all(&text));

        Ok(Mixed::Int(text.len() as i64))
    }),
    ("str_split(string $string, int $length=)", |a| {
        let text = bytes(at(a, 0));
        let pieces = string::str_split(&text, a.get(1).map_or(1, int)).map_err(value_error)?;

        Ok(Mixed::Array(Array::list(pieces.map(Mixed::text))))
    }),
    ("addslashes(string $string)", |a| Ok(written(string::addslashes(&bytes(at(a, 0)))))),
    ("stripslashes(string $string)", |a| Ok(written(string::stripslashes(&bytes(at(a, 0)))))),
    ("quotemeta(string $string)", |a| Ok(written(string::quotemeta(&bytes(at(a, 0)))))),
    ("str_rot13(string $string)", |a| Ok(written(string::str_rot13(&bytes(at(a, 0)))))),
    ("nl2br(string $string, bool $use_xhtml=)", |a| {
        Ok(written(string::nl2br(&bytes(at(a, 0)), a.get(1).is_none_or(Mixed::to_bool))))
    }),
    ("substr_compare(string $haystack, string $needle, int $offset, ?int $length=, bool $case_insensitive=)", |a| {
        let (text, other) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let caseless = a.get(4).is_some_and(Mixed::to_bool);
        let order = string::substr_compare(&text, &other, int(at(a, 2)), given(a, 3).map(int), caseless);

        order.map(Mixed::Int).map_err(value_error)
    }),
    ("hex2bin(string $string)", |a| {
        Ok(or_false(match string::hex2bin(&bytes(at(a, 0))) {
            Ok(read) => Some(written(read)),
            Err(string::NotHex::OddLength) => {
                names::warn("hex2bin(): Hexadecimal input string must have an even length");
                None
            }
            Err(string::NotHex::Digit) => {
                names::warn("hex2bin(): Input string must be hexadecimal string");
                None
            }
        }))
    }),
    ("stristr(string $haystack, string $needle, bool $before_needle=)", |a| {
        let (text, needle) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let found = string::stristr(&text, &needle, a.get(2).is_some_and(Mixed::to_bool));

        Ok(or_false(found.map(Mixed::text)))
    }),
    ("soundex(string $string)", |a| Ok(Mixed::text(&string::soundex(&bytes(at(a, 0)))))),
    ("strnatcmp(string $string1, string $string2)", |a| {
        Ok(Mixed::Int(string::natural_order(&bytes(at(a, 0)), &bytes(at(a, 1)), false)))
    }),
    ("strnatcasecmp(string $string1, string $string2)", |a| {
        Ok(Mixed::Int(string::natural_order(&bytes(at(a, 0)), &bytes(at(a, 1)), true)))
    }),
    ("quoted_printable_encode(string $string)", |a| Ok(written(string::quoted_printable_encode(&bytes(at(a, 0)))))),
    ("quoted_printable_decode(string $string)", |a| Ok(written(string::quoted_printable_decode(&bytes(at(a, 0)))))),
    ("parse_ini_string(string $ini_string, bool $process_sections=, int $scanner_mode=)", |a| {
        Ok(parsed_ini(&bytes(at(a, 0)), a, b"Unknown"))
    }),
    ("parse_ini_file(path $filename, bool $process_sections=, int $scanner_mode=)", |a| {
        let path = bytes(at(a, 0));
        if path.is_empty() {
            return Err((b"ValueError", "parse_ini_file(): Argument #1 ($filename) must not be empty".to_owned()));
        }
        let text = file::read_for("parse_ini_file", &path, &mut names::warn);

        Ok(text.map_or(Mixed::Bool(false), |text| parsed_ini(&text, a, &path)))
    }),
    ("array_rand(array $array, int $num=)", |a| {
        array::array_rand(&array_of(at(a, 0))?, a.get(1).map_or(1, int)).map_err(value_error)
    }),
    ("pathinfo(string $path, int $flags=)", |a| {
        let path = bytes(at(a, 0));
        let flags = a.get(1).map_or(string::PATHINFO_ALL, int);
        let parts = string::pathinfo(&path, flags);
        if flags != string::PATHINFO_ALL {
            return Ok(Mixed::text(parts.first().map_or(b"", |&(_, part)| part)));
        }
        let mut told = Array::new();
        for (name, part) in parts {
            told.insert(Key::Text(Text::of(name)), Mixed::text(part));
        }

        Ok(Mixed::Array(told))
    }),
    ("readfile(opened $filename, bool $use_include_path=, $context=)", |a| {
        let text = file::read_for("readfile", &bytes(at(a, 0)), &mut names::warn);

        Ok(or_false(text.map(|text| {
            console::write(|output| output.write_all(&text));

            Mixed::Int(text.len() as i64)
        })))
    }),
    ("glob(path $pattern, int $flags=)", |a| {
        let paths = file::glob(&bytes(at(a, 0)), a.get(1).map_or(0, int), &mut names::warn);

        Ok(or_false(paths.map(|paths| Mixed::Array(Array::list(paths.into_iter().map(written))))))
    }),
    ("metaphone(string $string, int $max_phonemes=)", |a| {
        let most = a.get(1).map_or(0, int);
        let Ok(most) = usize::try_from(most) else {
            let why = "metaphone(): Argument #2 ($max_phonemes) must be greater than or equal to 0";

            return Err((b"ValueError", why.to_owned()));
        };

        Ok(written(string::metaphone(&bytes(at(a, 0)), most)))
    }),
    ("strtok(string $string, ?string $token=)", |a| {
        let (text, delimiters) = match (given(a, 1), at(a, 0)) {
            (Some(delimiters), Mixed::String(text)) => (Some(text.clone()), bytes(delimiters)),
            (Some(delimiters), other) => (Some(Text::new(bytes(other))), bytes(delimiters)),
            (None, delimiters) => (None, bytes(delimiters)),
        };

        Ok(or_false(string::strtok(text, &delimiters, &mut names::warn).map(written)))
    }),
    ("escapeshellcmd(path $command)", |a| Ok(written(process::escapeshellcmd(&bytes(at(a, 0)))))),
    ("filegroup(string $filename)", |a| {
        Ok(or_false(file::filegroup(&bytes(at(a, 0)), &mut names::warn).map(Mixed::Int)))
    }),
    ("stat(string $filename)", |a| Ok(stat_told(&bytes(at(a, 0)), false))),
    ("lstat(string $filename)", |a| Ok(stat_told(&bytes(at(a, 0)), true))),
    ("linkinfo(path $path)", |a| Ok(Mixed::Int(file::linkinfo(&bytes(at(a, 0)), &mut names::warn)))),
    ("disk_total_space(path $directory)", |a| Ok(disk_told(&bytes(at(a, 0)), false))),
    ("disk_free_space(path $directory)", |a| Ok(disk_told(&bytes(at(a, 0)), true))),
    ("diskfreespace(path $directory)", |a| Ok(disk_told(&bytes(at(a, 0)), true))),
    ("crypt(string $string, string $salt)", |a| Ok(written(password::crypt(&bytes(at(a, 0)), &bytes(at(a, 1)))))),
    ("password_hash(string $password, string|int|null $algo, array $options=)", password_hash),
    ("password_verify(string $password, string $hash)", password_verify),
    ("password_get_info(string $hash)", |a| Ok(password_get_info(&bytes(at(a, 0))))),
    ("password_needs_rehash(string $hash, string|int|null $algo, array $options=)", password_needs_rehash),
    ("chunk_split(string $string, int $length=, string $separator=)", |a| {
        let length = a.get(1).map_or(76, int);
        let end = optional(a, 2).unwrap_or_else(|| b"\r\n".to_vec());

        string::chunk_split(&bytes(at(a, 0)), length, &end).map(written).map_err(value_error)
    }),
    ("strrchr(string $haystack, string $needle, bool $before_needle=)", |a| {
        let (text, needle) = (bytes(at(a, 0)), bytes(at(a, 1)));
        let found = string::strrchr(&text, &needle, a.get(2).is_some_and(Mixed::to_bool));

        Ok(or_false(found.map(|part| written(part.to_vec()))))
    }),
    ("strripos(string $haystack, string $needle, int $offset=)", |a| {
        let found =
            string::strripos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(or_false(found.map(Mixed::Int)))
    }),
    ("array_intersect_assoc(array $array, array ...$arrays)", |a| {
        let others = a.iter().skip(1).map(array_of).collect::<Result<Vec<_>, _>>()?;
        let kept = array::array_intersect_assoc(&array_of(at(a, 0))?, &others, &mut names::warn);

        Ok(Mixed::Array(kept))
    }),
    ("setlocale(int $category, string|array|null $locales, ?string ...$rest)", |a| {
        let mut locales = Vec::new();
        for given in a.iter().skip(1) {
            match given {
                Mixed::Array(array) => locales.extend(array.iter().map(|(_, locale)| bytes(&locale))),
                Mixed::Null => locales.push(b"0".to_vec()),
                locale => locales.push(bytes(locale)),
            }
        }

        Ok(or_false(process::setlocale(int(at(a, 0)), &locales).map(written)))
    }),
];

/// The argument at the place, which a function reads only where the table says it is given.
fn at(arguments: &[Mixed], place: usize) -> &Mixed {
    arguments.get(place).unwrap_or(&Mixed::Null)
}

/// A function of the table, with its parameters as a call is checked against them.
struct Row {
    name: &'static str,
    parameters: Vec<Parameter>,
    required: usize,
    most: usize,
    function: Run,
}

/// Whether a row's function only reads its arguments.
#[derive(Clone, Copy)]
enum Run {
    Reads(Function),
    Writes(Writer),
}

struct Parameter {
    name: &'static str,
    /// Its type as PHP's messages write it.
    written: &'static str,
    mask: u64,
    taken: Taken,
}

/// What PHP takes of a `string`: any, a path, which holds no NUL byte, or the path of what it opens, which is not
/// empty either. A row writes them `string`, `path` and `opened`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Taken {
    Any,
    Path,
    Opened,
}

impl Row {
    /// Checks the arguments and calls the function, which leaves in them what it wrote.
    fn answer(&self, given: &mut [Mixed]) -> Given {
        self.check(given)?;
        let called = || match self.function {
            Run::Reads(function) => function(given),
            Run::Writes(function) => function(given),
        };

        catch_unwind(AssertUnwindSafe(called)).unwrap_or_else(|payload| {
            let name = self.name;
            let why = payload.downcast_ref::<String>().cloned().unwrap_or_else(|| format!("{name}() stopped"));

            Err((b"Error".as_slice(), why))
        })
    }

    fn read(signature: &'static str, function: Run) -> Self {
        let (name, listed) = signature.split_once('(').unwrap_or((signature, ""));
        let listed = listed.strip_suffix(')').unwrap_or(listed);
        let (mut parameters, mut required, mut most) = (Vec::new(), 0, 0);
        for parameter in listed.split(", ").filter(|parameter| !parameter.is_empty()) {
            let declared = parameter.trim_end_matches('=');
            let (written, name) = declared.split_once(' ').unwrap_or(("mixed", declared));
            most += 1;
            if name.contains("...") {
                most = usize::MAX;
            } else if !parameter.ends_with('=') {
                required = most;
            }
            let name = name.trim_start_matches(['&', '.']);
            let (written, taken) = match written {
                "path" => ("string", Taken::Path),
                "opened" => ("string", Taken::Opened),
                written => (written, Taken::Any),
            };
            parameters.push(Parameter { name, written, mask: compiled::mask(written), taken });
        }

        Self { name, parameters, required, most, function }
    }

    /// Reads each argument as its parameter's type takes it, and refuses a call as PHP does.
    fn check(&self, arguments: &mut [Mixed]) -> Result<(), (&'static [u8], String)> {
        let (name, passed) = (self.name, arguments.len());
        if passed < self.required || passed > self.most {
            let (bound, count) =
                if passed < self.required { ("at least", self.required) } else { ("at most", self.most) };
            let bound = if self.required == self.most { "exactly" } else { bound };
            let plural = if count == 1 { "" } else { "s" };
            let why = format!("{name}() expects {bound} {count} argument{plural}, {passed} given");

            return Err((b"ArgumentCountError", why));
        }
        for (place, argument) in arguments.iter_mut().enumerate() {
            // Those past the last parameter are more of a variadic one.
            let Some(parameter) = self.parameters.get(place).or_else(|| self.parameters.last()) else {
                break;
            };
            let value = std::mem::replace(argument, Mixed::Null);
            if matches!(value, Mixed::Null) && compiled::reads_null(parameter.mask) {
                let (position, held, written) = (place + 1, parameter.name, parameter.written);
                names::warn(&format!(
                    "{DEPRECATION}{name}(): Passing null to parameter #{position} ({held}) of type {written} is \
                     deprecated"
                ));
            }
            *argument = compiled::argument(value, parameter.mask).map_err(|value| {
                let (position, held, written) = (place + 1, parameter.name, parameter.written);
                let given = names::type_name(&value);
                // PHP names no variadic parameter.
                let held = if self.most == usize::MAX && position >= self.parameters.len() {
                    String::new()
                } else {
                    format!(" ({held})")
                };
                let why = format!("{name}(): Argument #{position}{held} must be of type {written}, {given} given");

                (b"TypeError".as_slice(), why)
            })?;
            if parameter.taken == Taken::Any {
                continue;
            }
            let Mixed::String(path) = argument else {
                continue;
            };
            if path.contains(&0) {
                let (position, held) = (place + 1, parameter.name);
                let why = format!("{name}(): Argument #{position} ({held}) must not contain any null bytes");

                return Err((b"ValueError", why));
            }
            if parameter.taken == Taken::Opened && path.is_empty() {
                return Err((b"ValueError", "Path must not be empty".to_owned()));
            }
        }

        Ok(())
    }
}

/// The functions whose answer depends on the class that calls them: those that call what they are given, and those
/// that read a class's name, or that keep what they are given to call later. Compiled code says where it calls these
/// alone.
const READ_CALLER: &[&str] = &[
    "array_all",
    "pcntl_signal",
    "array_any",
    "array_diff_uassoc",
    "array_diff_ukey",
    "array_filter",
    "array_intersect_uassoc",
    "array_intersect_ukey",
    "array_map",
    "array_reduce",
    "array_udiff",
    "array_udiff_assoc",
    "array_udiff_uassoc",
    "array_uintersect",
    "array_uintersect_assoc",
    "array_uintersect_uassoc",
    "call_user_func",
    "call_user_func_array",
    "curl_exec",
    "constant",
    "defined",
    "get_called_class",
    "get_class_methods",
    "get_object_vars",
    "preg_replace_callback",
    "preg_replace_callback_array",
    "property_exists",
    "get_parent_class",
    "is_callable",
    "register_shutdown_function",
    "spl_autoload_register",
];

/// PHP's `get_object_vars` for code of the class `from`, or of no class.
fn object_vars(value: &Mixed, from: &[u8]) -> Array {
    let mut held = Array::default();
    // A date and a zone have no property of their own to read.
    if let Mixed::Object(object) = value
        && let Some(shape) = names::shape(object)
        && !matches!(shape.class.as_slice(), b"DateTime" | b"DateTimeImmutable" | b"DateTimeZone")
    {
        for property in shape.properties {
            if names::reaches(property.visibility, &property.declared_by, from) {
                held.insert(key(&written(property.name)), property.value);
            }
        }
    }

    held
}

/// Whether the function of the name reads the class that calls it, as `calling_at` says it.
#[must_use]
pub fn reads_caller(name: &[u8]) -> bool {
    READ_CALLER.iter().any(|held| held.as_bytes().eq_ignore_ascii_case(name))
}

/// The functions that find a class, a function or a constant of the program by its name, or call what they are given.
/// Beside them stand those that [`READ_CALLER`]. A program that calls any of them declares its names. Each other
/// function has a function of its own, `sharp_row_` and its name, which build.rs writes, so a program that calls it links
/// no other row.
const FIND: &[&str] = &[
    "array_find",
    "array_find_key",
    "array_walk",
    "array_walk_recursive",
    "class_alias",
    "class_exists",
    "class_implements",
    "class_parents",
    "class_uses",
    "curl_close",
    "curl_copy_handle",
    "curl_errno",
    "curl_error",
    "curl_escape",
    "curl_getinfo",
    "curl_init",
    "curl_reset",
    "curl_setopt",
    "curl_setopt_array",
    "curl_unescape",
    "debug_backtrace",
    "debug_print_backtrace",
    "define",
    "enum_exists",
    "filter_var",
    "filter_var_array",
    "function_exists",
    "get_class",
    "get_debug_type",
    "get_error_handler",
    "get_exception_handler",
    "get_mangled_object_vars",
    "hash_copy",
    "hash_final",
    "hash_init",
    "hash_update",
    "hash_update_file",
    "hash_update_stream",
    "interface_exists",
    "is_a",
    "is_subclass_of",
    "iterator_count",
    "iterator_to_array",
    "json_encode",
    "method_exists",
    "ob_start",
    "parse_ini_file",
    "parse_ini_string",
    "pcntl_signal_dispatch",
    "pcntl_signal_get_handler",
    "print_r",
    "restore_error_handler",
    "restore_exception_handler",
    "serialize",
    "set_error_handler",
    "set_exception_handler",
    "spl_autoload_call",
    "spl_autoload_functions",
    "spl_autoload_unregister",
    "stream_context_create",
    "stream_context_get_params",
    "stream_context_set_params",
    "trait_exists",
    "uasort",
    "uksort",
    "unserialize",
    "usort",
    "var_dump",
    "var_export",
];

/// The functions that ask of a value of any type what type it is, so an object of no name is as good as any.
const TELL: &[&str] = &[
    "get_resource_id",
    "get_resource_type",
    "gettype",
    "is_array",
    "is_bool",
    "is_float",
    "is_int",
    "is_integer",
    "is_null",
    "is_object",
    "is_resource",
    "is_scalar",
    "is_string",
    "spl_object_id",
];

/// The functions that only read their arguments, in the order of their rows.
const READERS: [&[(&str, Function)]; 13] = [
    FUNCTIONS,
    multibyte::MULTIBYTE,
    program::PROGRAM,
    filtering::FILTERING,
    hashing::HASHING,
    curl::CURL,
    openssl::OPENSSL,
    standard::STANDARD,
    system::SYSTEM,
    signals::SIGNALS,
    contexts::CONTEXTS,
    traces::TRACES,
    dates::DATES,
];

/// Each function's signature, and what runs it.
fn signatures() -> impl Iterator<Item = (&'static str, Run)> {
    let reading =
        READERS.iter().flat_map(|held| held.iter()).map(|(signature, function)| (*signature, Run::Reads(*function)));
    let writing = writers::WRITERS.iter().map(|(signature, function)| (*signature, Run::Writes(*function)));
    // Last, so every other row keeps its number whether or not the program links ICU.
    let linked = if crate::icu::linked().is_some() { intl::INTL } else { &[] };
    let linked = linked.iter().map(|(signature, function)| (*signature, Run::Reads(*function)));
    let linked_writing = if crate::icu::linked().is_some() { intl::WRITERS } else { &[] };
    let linked_writing = linked_writing.iter().map(|(signature, function)| (*signature, Run::Writes(*function)));

    reading.chain(writing).chain(linked).chain(linked_writing)
}

/// How many rows there are where the program does not link ICU.
const ALWAYS: usize = {
    let (mut rows, mut held) = (writers::WRITERS.len(), 0);
    while held < READERS.len() {
        rows += READERS[held].len();
        held += 1;
    }

    rows
};

/// How many rows there are where the program links ICU.
const MOST: usize = ALWAYS + intl::INTL.len() + intl::WRITERS.len();

/// The signature of the row at the place and what runs it, worked out as the runtime compiles, so a function of its own
/// for the row holds on to no other.
const fn signature_at(mut place: usize) -> (&'static str, Run) {
    let mut held = 0;
    while held < READERS.len() {
        if place < READERS[held].len() {
            let (signature, function) = READERS[held][place];

            return (signature, Run::Reads(function));
        }
        place -= READERS[held].len();
        held += 1;
    }
    let (signature, function) = writers::WRITERS[place];

    (signature, Run::Writes(function))
}

/// The function of its own of each row that finds nothing by a name.
mod alone {
    use std::sync::LazyLock;

    use super::Row;
    use super::ran;
    use super::signature_at;
    use crate::names::Words;

    /// The function of the row at the place, and where the row writes an argument, the one that also gives what it wrote.
    macro_rules! row {
        ($place:literal $module:ident $symbol:literal $($writing:literal)?) => {
            mod $module {
                use super::*;

                static ROW: LazyLock<Row> = LazyLock::new(|| {
                    const ROW: (&str, super::super::Run) = signature_at($place);

                    Row::read(ROW.0, ROW.1)
                });

                /// As [`super::super::sharp_library_row`] runs the row.
                ///
                /// # Safety
                ///
                /// As there.
                #[unsafe(export_name = $symbol)]
                pub unsafe extern "C" fn row(arguments: *const Words, count: usize) -> Words {
                    // SAFETY: the caller's contract.
                    unsafe { ran(&ROW, arguments, count, false) }
                }

                $(
                    /// As [`row`], with what the row wrote.
                    ///
                    /// # Safety
                    ///
                    /// As there.
                    #[unsafe(export_name = $writing)]
                    pub unsafe extern "C" fn writing(arguments: *const Words, count: usize) -> Words {
                        // SAFETY: the caller's contract.
                        unsafe { ran(&ROW, arguments, count, true) }
                    }
                )?
            }
        };
    }

    include!(concat!(env!("OUT_DIR"), "/rows.rs"));
}

/// The row at the place, which the first call of its function reads: a program calls few of them.
fn row_at(place: usize) -> &'static Row {
    static READ: [AtomicPtr<Row>; MOST] = [const { AtomicPtr::new(std::ptr::null_mut()) }; MOST];
    // SAFETY: a place holds null, or a row that is never freed.
    if let Some(row) = unsafe { READ[place].load(Ordering::Acquire).as_ref() } {
        return row;
    }
    let (signature, function) = signatures().nth(place).unwrap_or_else(|| panic!("no function has the row {place}"));
    let row: &'static Row = Box::leak(Box::new(Row::read(signature, function)));
    READ[place].store(std::ptr::from_ref(row).cast_mut(), Ordering::Release);

    row
}

/// Every function's row: those that only read their arguments, then those that write one.
fn rows() -> impl Iterator<Item = &'static Row> {
    (0..signatures().count()).map(row_at)
}

/// A bit for each argument of the function that an object of a class with no name is as good for as one with: a resource,
/// whose parameter PHP gives no type, or a value the function only tells the type of.
fn takes_objects(signature: &str) -> u32 {
    let (name, listed) = signature.split_once('(').unwrap_or((signature, ""));
    let places = (0..).zip(listed.split(", "));

    places.filter(|(_, held)| held.starts_with('$') || TELL.contains(&name)).map(|(place, _)| 1 << place).sum()
}

/// Each function's name in the order of its row.
///
/// Beside each stand the arguments it writes, those of them it reads first, `caller` where it [`reads_caller`], and where
/// it has a function of its own, `alone` and the arguments that may be an object of a class with no name. The compiler
/// reads them as it builds, from `rows.txt`.
#[must_use]
pub fn row_table() -> String {
    let line = |(signature, row): (&'static str, &'static Row)| {
        let (written, read) = writes(row.name.as_bytes());

        let caller = if reads_caller(row.name.as_bytes()) { " caller" } else { "" };
        let alone = if caller.is_empty() && !FIND.contains(&row.name) {
            format!(" alone {}", takes_objects(signature))
        } else {
            String::new()
        };

        [row.name, " ", &written.to_string(), " ", &read.to_string(), caller, &alone, "\n"].concat()
    };

    // ICU's rows come last, and only a program that links it has them.
    let icu: Vec<&str> = intl::INTL.iter().map(|(of, _)| *of).chain(intl::WRITERS.iter().map(|(of, _)| *of)).collect();
    let linked_always = |(_, row): &(&str, &'static Row)| !icu.iter().any(|of| of.split('(').next() == Some(row.name));

    signatures().map(|(signature, _)| signature).zip(rows()).filter(linked_always).map(line).collect()
}

/// The name and the parameters of PHP's function of the name.
pub(crate) fn parameters(name: &[u8]) -> Option<(Vec<u8>, Parameters)> {
    let row = rows().find(|row| row.name.as_bytes().eq_ignore_ascii_case(name))?;
    let variadic = row.most == usize::MAX;
    let count = row.parameters.len();

    Some((row.name.as_bytes().to_vec(), Parameters { count, required: row.required, variadic }))
}

/// What a text's call names a function by that writes its arguments, to be given what it wrote.
const WRITING: &str = "&";

/// Declares every function by its name. One that writes an argument is also declared by `&` and its name, which answers
/// a list of what it gave and then each argument as it left it.
pub(crate) fn declare_all() {
    static DECLARED: Once = Once::new();
    DECLARED.call_once(|| {
        for row in rows() {
            let context = std::ptr::from_ref(row).cast();
            names::declare_function(row.name.as_bytes(), run, context);
            if matches!(row.function, Run::Writes(_)) {
                names::declare_function([WRITING, row.name].concat().as_bytes(), run_writing, context);
            }
        }
    });
}

/// The number [`sharp_library_row`] runs the function of the name by, `&` before the name of one that writes an
/// argument asking for what it wrote. Twice the row's place, and one for what it wrote.
#[must_use]
pub fn row(name: &[u8]) -> Option<u32> {
    let (name, writing) = match name.strip_prefix(WRITING.as_bytes()) {
        Some(name) => (name, true),
        None => (name, false),
    };
    let place = rows().position(|row| {
        row.name.as_bytes().eq_ignore_ascii_case(name) && (!writing || matches!(row.function, Run::Writes(_)))
    })?;

    u32::try_from(place).ok().map(|place| place * 2 + u32::from(writing))
}

/// Runs the function of a number [`row`] gave, for compiled code that names it, with no lookup by name.
///
/// # Safety
///
/// `arguments` points at `count` values, one holder of each, which this takes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_library_row(number: u32, arguments: *const Words, count: usize) -> Words {
    let row = row_at((number / 2) as usize);

    // SAFETY: the caller's contract.
    unsafe { ran(row, arguments, count, number % 2 == 1) }
}

/// [`sharp_library_row`] for a function that [`reads_caller`], called by code of `class` where `static` means `called`.
///
/// # Safety
///
/// As [`sharp_library_row`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_library_row_from(
    number: u32,
    arguments: *const Words,
    count: usize,
    class: std::mem::ManuallyDrop<Text>,
    called: std::mem::ManuallyDrop<Text>,
) -> Words {
    // SAFETY: the caller's contract above.
    names::calling_from(&class, &called, || unsafe { sharp_library_row(number, arguments, count) })
}

/// PHP's `fgets` of a stream, or null where it gives `false`.
///
/// # Panics
///
/// Panics where PHP throws and no program is there to take it.
///
/// # Safety
///
/// `stream` points at a value of any type as compiled code holds it, which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_fgets(stream: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    let stream = [Mixed::of_slot(unsafe { &*stream })];
    match streamed(&stream, "fgets", |open| open.next_line(Text::of)) {
        Ok(line) => line,
        Err((class, why)) => {
            assert!(names::raise(class, &why), "{why}");

            None
        }
    }
}

/// Which arguments the function of the name writes, a bit for each place, and which of those it reads first.
#[must_use]
pub fn writes(name: &[u8]) -> (u32, u32) {
    for (signature, _) in writers::WRITERS.iter().chain(intl::WRITERS) {
        let Some((found, listed)) = signature.split_once('(') else {
            continue;
        };
        if !found.as_bytes().eq_ignore_ascii_case(name) {
            continue;
        }
        let (mut written, mut read) = (0, 0);
        for (place, parameter) in listed.trim_end_matches(')').split(", ").enumerate() {
            if parameter.contains('&') {
                // A variadic one is each place from here on.
                written |= if parameter.contains("...") { u32::MAX << place } else { 1 << place };
                // `&$count=` is written alone, and `mixed &$output=` is read first where the call gives it.
                let kept = !parameter.ends_with('=') || parameter.starts_with("mixed &");
                let places = if parameter.contains("...") { u32::MAX << place } else { 1 << place };
                read |= if kept { places } else { 0 };
            }
        }

        return (written, read);
    }

    (0, 0)
}

unsafe extern "C" fn run(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `declare` gave the context, a row that lives as long as the program.
    let row = unsafe { &*context.cast::<Row>() };

    // SAFETY: the caller's contract.
    unsafe { ran(row, arguments, count, false) }
}

unsafe extern "C" fn run_writing(context: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: `declare` gave the context, a row that lives as long as the program.
    let row = unsafe { &*context.cast::<Row>() };

    // SAFETY: the caller's contract.
    unsafe { ran(row, arguments, count, true) }
}

/// Calls the row's function with the arguments the caller gives, on the stack where there are few of them.
///
/// # Safety
///
/// `arguments` points at `count` values, one holder of each.
unsafe fn ran(row: &Row, arguments: *const Words, count: usize, writing: bool) -> Words {
    let taken = |at: usize| {
        // SAFETY: the caller gives `count` values.
        let argument = unsafe { arguments.add(at) };
        // SAFETY: each is initialized.
        let words = unsafe { argument.read() };
        // SAFETY: the caller gives one holder of each.
        unsafe { words.take() }.received()
    };
    let call = |given: &mut [Mixed]| {
        let returned = row.answer(given);
        let returned = if writing {
            returned.map(|value| {
                let mut left = Array::list([value]);
                for argument in given {
                    left.push(std::mem::replace(argument, Mixed::Null));
                }

                Mixed::Array(left)
            })
        } else {
            returned
        };

        answered(row, returned)
    };

    match count {
        0 => call(&mut []),
        1 => call(&mut [taken(0)]),
        2 => call(&mut [taken(0), taken(1)]),
        3 => call(&mut [taken(0), taken(1), taken(2)]),
        4 => call(&mut [taken(0), taken(1), taken(2), taken(3)]),
        _ => call(&mut (0..count).map(taken).collect::<Vec<_>>()),
    }
}

fn answered(row: &Row, returned: Given) -> Words {
    match returned {
        Ok(value) => Words::new(value),
        Err((class, why)) => {
            // A function a call of this one threw is thrown already.
            assert!(!why.is_empty() || crate::throw::throwing(), "{}() failed", row.name);
            assert!(why.is_empty() || names::raise(class, &why), "{why}");

            Words::default()
        }
    }
}

fn refused_code(refused: pack::Refused) -> Refusal {
    (b"ValueError", refused.0)
}

fn value_error(error: crate::ValueError) -> (&'static [u8], String) {
    (b"ValueError", error.0.to_owned())
}

fn written(bytes: Vec<u8>) -> Mixed {
    Mixed::String(Text::new(bytes))
}

fn bytes(value: &Mixed) -> Vec<u8> {
    text_of(value, &mut names::warn)
}

fn optional(arguments: &[Mixed], at: usize) -> Option<Vec<u8>> {
    arguments.get(at).map(bytes)
}

fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Int(value) => *value,
        Mixed::Float(value) => *value as i64,
        Mixed::String(text) => number::intval(text, 10),
        other => i64::from(other.to_bool()),
    }
}

fn float(value: &Mixed) -> f64 {
    match value {
        Mixed::Float(value) => *value,
        Mixed::String(text) => Scalar::String(text).to_float(),
        other => int(other) as f64,
    }
}

fn key(value: &Mixed) -> Key {
    match value {
        Mixed::String(text) => key_of(text),
        Mixed::Null => key_of(&Text::new(Vec::new())),
        other => Key::Word(int(other)),
    }
}

fn array_of(value: &Mixed) -> Result<Array, (&'static [u8], String)> {
    // Compiled code passes a `Map` and a `Set` as themselves.
    match value.clone().received() {
        Mixed::Array(array) => Ok(array),
        other => {
            let why = format!("An argument must be of type array, {} given", String::from_utf8_lossy(other.gettype()));

            Err((b"TypeError", why))
        }
    }
}

fn values(value: &Mixed) -> Result<Vec<Mixed>, (&'static [u8], String)> {
    Ok(array_of(value)?.iter().map(|(_, value)| value).collect())
}

/// The argument at the place, when the call gives one that is not null.
fn given(arguments: &[Mixed], place: usize) -> Option<&Mixed> {
    arguments.get(place).filter(|held| !matches!(held, Mixed::Null))
}

/// What PHP gives for a function that found nothing to answer.
fn or_false(found: Option<Mixed>) -> Mixed {
    found.unwrap_or(Mixed::Bool(false))
}

fn scalar(value: Scalar<'_>) -> Mixed {
    match value {
        Scalar::Null => Mixed::Null,
        Scalar::Bool(value) => Mixed::Bool(value),
        Scalar::Int(value) => Mixed::Int(value),
        Scalar::Float(value) => Mixed::Float(value),
        Scalar::String(value) => Mixed::text(value),
    }
}

fn arrays(values: &[Mixed]) -> Result<Vec<Array>, (&'static [u8], String)> {
    values.iter().map(array_of).collect()
}

/// Gives `asked` the callback a function of an array asks, and throws what the callback threw.
fn called(callable: &Mixed, asked: impl FnOnce(&mut array::Callback<'_>) -> Mixed) -> Given {
    let mut thrown = None;
    let answer = asked(&mut |arguments| {
        // No call follows one that threw.
        if thrown.is_some() {
            return Mixed::Null;
        }
        call(callable, arguments.to_vec()).unwrap_or_else(|error| {
            thrown = Some(error);

            Mixed::Null
        })
    });

    thrown.map_or(Ok(answer), Err)
}

type Walk = fn(array::Matched, &[Array], array::Compared<'_, '_, '_>) -> Array;

/// A function that compares by the callbacks its last arguments are: the one of the values, then the one of the keys.
fn walked(arguments: &[Mixed], matched: array::Matched, [values, keys]: [bool; 2], walk: Walk) -> Given {
    let count = usize::from(values) + usize::from(keys);
    let (held, callables) = arguments.split_at(arguments.len().saturating_sub(count));
    if held.is_empty() || callables.len() < count {
        return Err((b"ArgumentCountError", "At least an array and a callback are wanted".to_owned()));
    }
    let held = arrays(held)?;
    let thrown = RefCell::new(None);
    let asking = |callable: &Mixed| {
        let (callable, thrown) = (callable.clone(), &thrown);
        move |given: &[Mixed]| {
            // No call follows one that threw.
            if thrown.borrow().is_some() {
                return Mixed::Null;
            }
            call(&callable, given.to_vec()).unwrap_or_else(|error| {
                *thrown.borrow_mut() = Some(error);

                Mixed::Null
            })
        }
    };
    let mut of_values = values.then(|| asking(&callables[0]));
    let mut of_keys = keys.then(|| asking(&callables[count - 1]));
    let kept = walk(
        matched,
        &held,
        array::Compared {
            values: of_values.as_mut().map(|callback| callback as &mut array::Callback<'_>),
            keys: of_keys.as_mut().map(|callback| callback as &mut array::Callback<'_>),
            warn: &mut names::warn,
        },
    );

    thrown.take().map_or(Ok(Mixed::Array(kept)), Err)
}

/// `array_udiff_assoc` and `array_uintersect_assoc`.
fn by_value(arguments: &[Mixed], everywhere: bool) -> Given {
    let Some((callable, held)) = arguments.split_last().filter(|(_, held)| !held.is_empty()) else {
        return Err((b"ArgumentCountError", "At least an array and a callback are wanted".to_owned()));
    };
    let held = arrays(held)?;

    called(callable, |callback| Mixed::Array(array::array_udiff_assoc(&held[0], &held[1..], callback, everywhere)))
}

/// What `parse_ini_string` and `parse_ini_file` give for the text of `file`.
fn parsed_ini(text: &[u8], arguments: &[Mixed], file: &[u8]) -> Mixed {
    let sections = arguments.get(1).is_some_and(Mixed::to_bool);
    let Some(mode) = ini_file::Mode::of(arguments.get(2).map_or(0, int)) else {
        names::warn("Invalid scanner mode");
        return Mixed::Bool(false);
    };

    or_false(ini_file::parse(text, sections, mode, file, &mut names::warn).map(Mixed::Array))
}

/// Whether `$algo` names bcrypt, the hash PHP takes by default.
fn is_bcrypt(algo: &Mixed) -> bool {
    match algo {
        Mixed::Null => true,
        Mixed::Int(number) => matches!(number, 0 | 1),
        other => bytes(other) == b"2y",
    }
}

/// The option of the name among `password_hash`'s.
fn option(options: Option<&Mixed>, name: &[u8]) -> Result<Option<Mixed>, (&'static [u8], String)> {
    let options = options.map(array_of).transpose()?;

    Ok(options.and_then(|options| options.get(&Key::Text(Text::of(name)))))
}

/// The `cost` among `password_hash`'s options, or bcrypt's own.
fn cost(options: Option<&Mixed>) -> Result<i64, (&'static [u8], String)> {
    Ok(option(options, b"cost")?.as_ref().map_or(password::BCRYPT_COST, int))
}

/// A name or a hash of argon2, which no native program makes.
fn argon(text: &[u8]) -> bool {
    text.starts_with(b"argon2") || text.starts_with(b"$argon2")
}

fn password_hash(a: &[Mixed]) -> Given {
    let algo = at(a, 1);
    if argon(&bytes(algo)) {
        return Err((b"Error", "password_hash() with argon2 is not answered yet".to_owned()));
    }
    if !is_bcrypt(algo) {
        let why = "password_hash(): Argument #2 ($algo) must be a valid password hashing algorithm";

        return Err((b"ValueError", why.to_owned()));
    }
    if option(a.get(2), b"salt")?.is_some() {
        let ignored = "option has been ignored, since providing a custom salt is no longer supported";
        names::warn(&format!("password_hash(): The \"salt\" {ignored}"));
    }
    let cost = cost(a.get(2))?;
    if !(4..=31).contains(&cost) {
        return Err((b"ValueError", format!("Invalid bcrypt cost parameter specified: {cost}")));
    }
    let random = random::random_bytes(16).map_err(value_error)?;

    password::bcrypt(&bytes(at(a, 0)), cost, &random).map(written).map_err(value_error)
}

fn password_verify(a: &[Mixed]) -> Given {
    let hash = bytes(at(a, 1));
    if argon(&hash) {
        return Err((b"Error", "password_verify() of an argon2 hash is not answered yet".to_owned()));
    }

    Ok(Mixed::Bool(password::verify(&bytes(at(a, 0)), &hash)))
}

fn password_get_info(hash: &[u8]) -> Mixed {
    let cost = password::bcrypt_cost(hash);
    let mut options = Array::new();
    if let Some(cost) = cost {
        options.insert(Key::Text(Text::new(b"cost".to_vec())), Mixed::Int(cost));
    }
    let mut told = Array::new();
    told.insert(Key::Text(Text::new(b"algo".to_vec())), cost.map_or(Mixed::Null, |_| Mixed::text(b"2y")));
    let name: &[u8] = if cost.is_some() { b"bcrypt" } else { b"unknown" };
    told.insert(Key::Text(Text::new(b"algoName".to_vec())), Mixed::text(name));
    told.insert(Key::Text(Text::new(b"options".to_vec())), Mixed::Array(options));

    Mixed::Array(told)
}

fn password_needs_rehash(a: &[Mixed]) -> Given {
    let hash = bytes(at(a, 0));
    if argon(&hash) || argon(&bytes(at(a, 1))) {
        return Err((b"Error", "password_needs_rehash() of argon2 is not answered yet".to_owned()));
    }
    let held = password::bcrypt_cost(&hash);
    let needed = !is_bcrypt(at(a, 1)) || held != Some(cost(a.get(2))?);

    Ok(Mixed::Bool(needed))
}

/// `stat`'s array: the thirteen numbers under their places, and then under their names.
fn stat_told(path: &[u8], link: bool) -> Mixed {
    or_false(file::stat_entries(path, link, &mut names::warn).map(|entries| stat_array(&entries)))
}

/// `stat`'s answer: each number under its place, and under its name.
fn stat_array(entries: &[(&'static [u8], i64)]) -> Mixed {
    let mut told = Array::list(entries.iter().map(|&(_, number)| Mixed::Int(number)));
    for &(name, number) in entries {
        told.insert(Key::Text(Text::of(name)), Mixed::Int(number));
    }

    Mixed::Array(told)
}

fn disk_told(path: &[u8], free: bool) -> Mixed {
    or_false(file::disk_space(path, free, &mut names::warn).map(Mixed::Float))
}

fn trigger_error(arguments: &[Mixed]) -> Given {
    let level = arguments.get(1).map_or(handlers::E_USER_NOTICE, int);
    match level {
        handlers::E_USER_WARNING | handlers::E_USER_NOTICE | handlers::E_USER_DEPRECATED => {}
        handlers::E_USER_ERROR => {
            return Err((b"Error", "trigger_error() with E_USER_ERROR is not answered yet".to_owned()));
        }
        _ => {
            let why = "trigger_error(): Argument #2 ($error_level) must be one of E_USER_ERROR, E_USER_WARNING, \
                       E_USER_NOTICE, or E_USER_DEPRECATED";

            return Err((b"ValueError", why.to_owned()));
        }
    }
    names::raise_error(level, &String::from_utf8_lossy(&bytes(at(arguments, 0))));
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(Mixed::Bool(true))
}

/// Runs `used` on the open stream the function's first argument is.
fn streamed<R>(
    arguments: &[Mixed],
    function: &str,
    used: impl FnOnce(&mut Stream) -> R,
) -> Result<R, (&'static [u8], String)> {
    let parameter = if function.ends_with("dir") { "dir_handle" } else { "stream" };
    let refused =
        |why: String| (b"TypeError".as_slice(), format!("{function}(): Argument #1 (${parameter}) must be {why}"));
    match at(arguments, 0) {
        Mixed::Resource(resource) => resource.with(used).ok_or_else(|| refused("an open stream resource".to_owned())),
        other => Err(refused(format!("of type resource, {} given", names::type_name(other)))),
    }
}

fn write_to(arguments: &[Mixed], function: &str) -> Given {
    let mut data = bytes(at(arguments, 1));
    if let Some(length) = given(arguments, 2) {
        data.truncate(usize::try_from(int(length)).unwrap_or(0));
    }
    Ok(match streamed(arguments, function, |open| open.write(&data))? {
        Ok(count) => Mixed::Int(count),
        Err(error) => {
            let (size, number) = (data.len(), error.raw_os_error().unwrap_or(0));
            let why = crate::file::reason(&error);
            let said = format!("{function}(): Write of {size} bytes failed with errno={number} {why}");
            names::raise_error(handlers::E_NOTICE, &said);

            Mixed::Bool(false)
        }
    })
}

fn class_alias(arguments: &[Mixed]) -> Given {
    let (class, alias) = (bytes(at(arguments, 0)), bytes(at(arguments, 1)));
    let class = class.strip_prefix(b"\\").unwrap_or(&class);
    let alias = alias.strip_prefix(b"\\").unwrap_or(&alias);
    if arguments.get(2).is_none_or(Mixed::to_bool) {
        handlers::load_class(class);
    }
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }
    if !names::knows(class) {
        names::warn(&format!("Class \"{}\" not found", String::from_utf8_lossy(class)));

        return Ok(Mixed::Bool(false));
    }
    let added = names::declare_alias(class, alias);
    if !added {
        names::warn(&format!("Cannot redeclare class {}", String::from_utf8_lossy(alias)));
    }

    Ok(Mixed::Bool(added))
}

fn preg_grep(arguments: &[Mixed]) -> Given {
    if arguments.get(2).is_some_and(|flags| int(flags) != 0) {
        return Err((b"Error", "preg_grep() with flags is not answered yet".to_owned()));
    }
    let subjects = array_of(at(arguments, 1))?;
    let entries: Vec<_> = subjects.iter().map(|(key, value)| (key, bytes(&value), value)).collect();
    let texts: Vec<&[u8]> = entries.iter().map(|(_, text, _)| text.as_slice()).collect();
    let Ok((matched, _)) = pcre::preg_grep(&bytes(at(arguments, 0)), &texts, &mut names::warn) else {
        return Ok(Mixed::Bool(false));
    };
    // What matched comes in the subjects' order, so each is found after the one before.
    let mut kept = Array::default();
    let mut rest = entries.iter();
    for found in matched {
        if let Some((key, _, value)) = rest.find(|(_, text, _)| std::ptr::eq(text.as_slice(), found)) {
            kept.insert(key.clone(), value.clone());
        }
    }

    Ok(Mixed::Array(kept))
}

fn get_class_methods(a: &[Mixed]) -> Given {
    let class = match at(a, 0) {
        object @ Mixed::Object(_) => Some(names::class_of(object, b"")),
        Mixed::String(name) => {
            handlers::load_class(name);

            Some(name.to_vec())
        }
        _ => None,
    };
    let methods = match class {
        Some(class) => names::caller(|from, _| names::class_methods(&class, from))
            .ok_or_else(|| (b"Error" as &[u8], unlisted("get_class_methods", &class)))?,
        None => None,
    };
    let Some(methods) = methods else {
        let given = match at(a, 0) {
            Mixed::String(name) => format!("\"{}\"", String::from_utf8_lossy(name)),
            other => names::type_name(other),
        };
        let why = format!(
            "get_class_methods(): Argument #1 ($object_or_class) must be an object or a valid class name, {given} given"
        );

        return Err((b"TypeError", why));
    };

    unthrown(Mixed::Array(Array::list(methods.into_iter().map(written))))
}

fn property_exists(a: &[Mixed]) -> Given {
    let name = bytes(at(a, 1));
    // An object also has its parent's private property to the code of that parent.
    let own = |object: &Mixed| {
        names::caller(|from, _| {
            !from.is_empty() && names::is_a(object, from) && names::declares_property(from, &name) == Some(true)
        })
    };
    let class = match at(a, 0) {
        Mixed::Object(object) => {
            if std_class::properties(object).is_some() {
                return Ok(Mixed::Bool(names::property_value(object, &name).is_some()));
            }

            if own(at(a, 0)) {
                return Ok(Mixed::Bool(true));
            }

            names::class_of(at(a, 0), b"")
        }
        Mixed::String(class) => {
            handlers::load_class(class);

            class.to_vec()
        }
        other => {
            let why = format!(
                "property_exists(): Argument #1 ($object_or_class) must be of type object|string, {} given",
                names::type_name(other)
            );

            return Err((b"TypeError", why));
        }
    };
    let found = names::declares_property(&class, &name)
        .ok_or_else(|| (b"Error" as &[u8], unlisted("property_exists", &class)))?;

    unthrown(Mixed::Bool(found))
}

/// The error for a class whose members were not declared, so no answer is made up.
fn unlisted(function: &str, class: &[u8]) -> String {
    format!("{function}() of the compiled class {} is not answered yet", String::from_utf8_lossy(class))
}

fn get_parent_class(arguments: &[Mixed]) -> Given {
    let class = match arguments.first() {
        None => names::caller(|class, _| class.to_vec()),
        Some(object @ Mixed::Object(_)) => names::class_of(object, b""),
        Some(other) => {
            let class = match other {
                Mixed::String(name) => {
                    handlers::load_class(name);

                    Some(name.to_vec())
                }
                _ => None,
            };
            if crate::throw::throwing() {
                return Err((b"Error", String::new()));
            }
            let Some(class) = class.filter(|class| names::knows(class)) else {
                let why = "get_parent_class(): Argument #1 ($object_or_class) must be an object or a valid class name, \
                           ";

                return Err((b"TypeError", format!("{why}{} given", names::type_name(other))));
            };

            class
        }
    };
    let parent = names::parent_of(&class);

    Ok(if parent.is_empty() { Mixed::Bool(false) } else { written(names::written(&parent)) })
}

/// PHP's notice where no output buffer is open.
fn no_buffer(message: &str) {
    names::raise_error(handlers::E_NOTICE, message);
}

/// A value `pack` takes, which no array or object is.
fn borrowed(value: &Mixed) -> Scalar<'_> {
    match value {
        Mixed::Bool(value) => Scalar::Bool(*value),
        Mixed::Int(value) => Scalar::Int(*value),
        Mixed::Float(value) => Scalar::Float(*value),
        Mixed::String(text) => Scalar::String(text),
        _ => Scalar::Null,
    }
}

fn strtr(arguments: &[Mixed]) -> Given {
    let text = bytes(at(arguments, 0));
    if let Some(to) = given(arguments, 2) {
        return Ok(written(string::strtr(&text, &bytes(at(arguments, 1)), &bytes(to))));
    }
    let Mixed::Array(pairs) = at(arguments, 1) else {
        let why = "strtr(): Argument #2 ($from) must be of type array, ";

        return Err((b"TypeError", format!("{why}{} given", names::type_name(at(arguments, 1)))));
    };
    let pairs: Vec<(Vec<u8>, Vec<u8>)> = pairs
        .iter()
        .map(|(from, to)| {
            let from = match from {
                Key::Word(word) => word.to_string().into_bytes(),
                Key::Text(name) => name.to_vec(),
                Key::Object(_) => no_object_key(),
            };

            (from, bytes(&to))
        })
        .collect();

    Ok(written(string::strtr_pairs(&text, &pairs, &mut names::warn)))
}

/// PHP's `parse_url` of the whole URL, as compiled code calls it.
pub(crate) fn parsed_url(url: &Text) -> Mixed {
    parse_url(&[Mixed::String(url.clone())]).unwrap_or(Mixed::Bool(false))
}

fn parse_url(arguments: &[Mixed]) -> Given {
    const PARTS: [&[u8]; 8] = [b"scheme", b"host", b"port", b"user", b"pass", b"path", b"query", b"fragment"];
    let component = arguments.get(1).map_or(-1, int);
    let wanted = usize::try_from(component).ok();
    if component < -1 || wanted.is_some_and(|wanted| wanted >= PARTS.len()) {
        let why = "parse_url(): Argument #2 ($component) must be a valid URL component identifier, ";

        return Err((b"ValueError", format!("{why}{component} given")));
    }
    let url = bytes(at(arguments, 0));
    let Some(found) = url::parse_url(&url) else {
        return Ok(Mixed::Bool(false));
    };
    let written = |part: Cow<'_, [u8]>| written(part.into_owned());
    let parts = [
        found.scheme.map(written),
        found.host.map(written),
        found.port.map(|port| Mixed::Int(port.into())),
        found.user.map(written),
        found.pass.map(written),
        found.path.map(written),
        found.query.map(written),
        found.fragment.map(written),
    ];
    if let Some(wanted) = wanted {
        return Ok(parts.into_iter().nth(wanted).flatten().unwrap_or(Mixed::Null));
    }
    let mut held = Array::default();
    for (name, part) in PARTS.iter().zip(parts) {
        if let Some(part) = part {
            held.insert(key(&written(Cow::Borrowed(*name))), part);
        }
    }

    Ok(Mixed::Array(held))
}

fn version_compare(arguments: &[Mixed]) -> Given {
    let order = version::version_compare(&bytes(at(arguments, 0)), &bytes(at(arguments, 1)));
    let Some(operator) = given(arguments, 2).map(bytes) else {
        return Ok(Mixed::Int(order));
    };
    let answer = match operator.as_slice() {
        b"<" | b"lt" => order < 0,
        b"<=" | b"le" => order <= 0,
        b">" | b"gt" => order > 0,
        b">=" | b"ge" => order >= 0,
        b"==" | b"=" | b"eq" => order == 0,
        b"!=" | b"<>" | b"ne" => order != 0,
        _ => {
            let why = "version_compare(): Argument #3 ($operator) must be a valid comparison operator";

            return Err((b"ValueError", why.to_owned()));
        }
    };

    Ok(Mixed::Bool(answer))
}

/// What `fprintf` counts its arguments with: the stream is one more than `sprintf` has.
fn one_more(why: String) -> String {
    let Some((required, rest)) = why.split_once(" arguments are required, ") else {
        return why;
    };
    let given = rest.trim_end_matches(" given");
    let count =
        |number: &str| number.parse::<usize>().map_or_else(|_| number.to_owned(), |count| (count + 1).to_string());

    format!("{} arguments are required, {} given", count(required), count(given))
}

fn deprecated(function: &str) {
    let why = "since 8.2, visit the php.net documentation for various alternatives";
    names::raise_error(handlers::E_DEPRECATED, &format!("Function {function}() is deprecated {why}"));
}

/// The separator, enclosure and escape a CSV function takes from the place on.
fn dialect(arguments: &[Mixed], place: usize, function: &str) -> Result<(u8, u8, Option<u8>), Refusal> {
    let refused = |at: usize, name: &str, why: &str| {
        (b"ValueError".as_slice(), format!("{function}(): Argument #{} (${name}) {why}", at + 1))
    };
    let one = |at: usize, or: u8, name: &str| match arguments.get(at).map(bytes) {
        None => Ok(or),
        Some(given) => match given.as_slice() {
            &[byte] => Ok(byte),
            _ => Err(refused(at, name, "must be a single character")),
        },
    };
    let separator = one(place, b',', "separator")?;
    let enclosure = one(place + 1, b'"', "enclosure")?;
    let escape = match arguments.get(place + 2).map(bytes) {
        None => {
            let why = "the $escape parameter must be provided as its default value will change";
            names::raise_error(handlers::E_DEPRECATED, &format!("{function}(): {why}"));

            Some(b'\\')
        }
        Some(given) => match given.as_slice() {
            [] => None,
            &[byte] => Some(byte),
            _ => return Err(refused(place + 2, "escape", "must be empty or a single character")),
        },
    };

    Ok((separator, enclosure, escape))
}

fn listed(fields: Vec<Option<Vec<u8>>>) -> Mixed {
    Mixed::Array(Array::list(fields.into_iter().map(|field| field.map_or(Mixed::Null, written))))
}

fn str_getcsv(arguments: &[Mixed]) -> Given {
    let (separator, enclosure, escape) = dialect(arguments, 1, "str_getcsv")?;

    Ok(listed(csv::str_getcsv(&bytes(at(arguments, 0)), separator, enclosure, escape)))
}

fn fputcsv(arguments: &[Mixed]) -> Given {
    let (separator, enclosure, escape) = dialect(arguments, 2, "fputcsv")?;
    let Mixed::Array(fields) = at(arguments, 1) else {
        let given = names::type_name(at(arguments, 1));

        return Err((b"TypeError", format!("fputcsv(): Argument #2 ($fields) must be of type array, {given} given")));
    };
    let fields: Vec<Vec<u8>> = fields.iter().map(|(_, field)| bytes(&field)).collect();
    let end = given(arguments, 5).map_or_else(|| b"\n".to_vec(), bytes);
    let line = csv::line(&fields, separator, enclosure, escape, &end);

    write_to(&[at(arguments, 0).clone(), written(line)], "fputcsv")
}

fn fgetcsv(arguments: &[Mixed]) -> Given {
    let (separator, enclosure, escape) = dialect(arguments, 2, "fgetcsv")?;
    let length = given(arguments, 1).map_or(0, int);
    if !(0..i64::MAX).contains(&length) {
        let why = format!("fgetcsv(): Argument #2 ($length) must be between 0 and {}", i64::MAX - 1);

        return Err((b"ValueError", why));
    }
    // A length bounds the first line alone.
    let most = usize::try_from(length).ok().filter(|&most| most > 0).unwrap_or(usize::MAX);
    let fields = streamed(arguments, "fgetcsv", |open| {
        let first = open.line(most)?;

        Some(csv::record(first, separator, enclosure, escape, &mut || open.fgets()))
    })?;

    Ok(fields.map_or(Mixed::Bool(false), listed))
}

/// PHP's number of the object, which an object of a compiled class doesn't have yet.
fn handle(value: &Mixed, function: &str) -> Result<u32, (&'static [u8], String)> {
    let Mixed::Object(object) = value else {
        let why = format!("{function}(): Argument #1 ($object) must be of type object, ");

        return Err((b"TypeError", format!("{why}{} given", names::type_name(value))));
    };

    object.handle().ok_or_else(|| (b"Error".as_slice(), format!("{function}() of this object is not answered yet")))
}

/// What the function gives, unless what it called has thrown.
fn unthrown(value: Mixed) -> Given {
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(value)
}

/// Calls what PHP takes as a callable, and takes what it gives.
fn call(callable: &Mixed, arguments: Vec<Mixed>) -> Given {
    returned(names::call_value(callable, arguments))
}

/// What a call of a value gave, where it was callable and threw nothing.
fn returned(given: Option<Mixed>) -> Given {
    let Some(returned) = given else {
        return Err((b"TypeError", "A value of this type is not callable".to_owned()));
    };
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(returned)
}

fn array_map(arguments: &[Mixed]) -> Given {
    if arguments.len() > 2 {
        return array_map_side_by_side(arguments);
    }
    let mut held = array_of(at(arguments, 1))?;
    if matches!(at(arguments, 0), Mixed::Null) {
        return Ok(Mixed::Array(held));
    }
    let entries: Vec<_> = held.iter().collect();
    for (key, value) in entries {
        held.insert(key, call(at(arguments, 0), vec![value])?);
    }

    Ok(Mixed::Array(held))
}

/// `array_map` of several arrays, whose entries it walks side by side. A shorter one gives `null` once it ends, the
/// keys are numbered from 0, and with no callback each place is a list of the entries.
fn array_map_side_by_side(arguments: &[Mixed]) -> Given {
    let callback = at(arguments, 0);
    let mut walked = Vec::with_capacity(arguments.len() - 1);
    for (place, argument) in arguments.iter().enumerate().skip(1) {
        let Mixed::Array(array) = argument else {
            let (position, given) = (place + 1, names::type_name(argument));
            let why = format!("array_map(): Argument #{position} must be of type array, {given} given");

            return Err((b"TypeError", why));
        };
        walked.push(array.iter().map(|(_, value)| value).collect::<Vec<_>>());
    }
    let longest = walked.iter().map(Vec::len).max().unwrap_or(0);
    let mut mapped = Array::new();
    for place in 0..longest {
        let entries: Vec<Mixed> =
            walked.iter().map(|values| values.get(place).cloned().unwrap_or(Mixed::Null)).collect();
        mapped.push(match callback {
            Mixed::Null => Mixed::Array(Array::list(entries)),
            callback => call(callback, entries)?,
        });
    }

    Ok(Mixed::Array(mapped))
}

fn var_dump(arguments: &[Mixed]) -> Given {
    for value in arguments {
        var::var_dump(value);
    }

    unthrown(Mixed::Null)
}

fn var_export(arguments: &[Mixed]) -> Given {
    let returned = var::var_export(at(arguments, 0), arguments.get(1).is_some_and(Mixed::to_bool));

    unthrown(returned.map_or(Mixed::Null, written))
}

fn print_r(arguments: &[Mixed]) -> Given {
    let printed = var::print_r(at(arguments, 0), arguments.get(1).is_some_and(Mixed::to_bool));

    unthrown(printed.map_or(Mixed::Bool(true), written))
}

impl format::Argument for Mixed {
    fn int(&self, warn: &mut crate::Warn<'_>) -> i64 {
        self.scalar().map_or_else(|| int(self), |value| value.to_int(warn))
    }

    fn float(&self, _: &mut crate::Warn<'_>) -> f64 {
        compiled::float_of(self)
    }

    fn text(&self, warn: &mut crate::Warn<'_>) -> Cow<'_, [u8]> {
        match self {
            Mixed::String(text) => Cow::Borrowed(text),
            Mixed::Object(_) => Cow::Owned(object_text(self)),
            other => Cow::Owned(text_of(other, warn)),
        }
    }

    fn count(&self) -> Option<i64> {
        match self {
            Mixed::Int(value) => Some(*value),
            _ => None,
        }
    }
}

/// What an object's `__toString` gives, or PHP's `Error` thrown and nothing.
fn object_text(value: &Mixed) -> Vec<u8> {
    let class = names::class_of(value, b"");
    if names::has_method(&class, b"__toString") {
        return bytes(&names::invoke_method(b"__toString", vec![value.clone()], &class));
    }
    let class = String::from_utf8_lossy(&class);
    let _ = names::raise(b"Error", &format!("Object of class {class} could not be converted to string"));

    Vec::new()
}

fn sprintf(arguments: &[Mixed]) -> Result<Vec<u8>, Refusal> {
    formatted(arguments).map_err(|error| match error {
        FormatError::TooFew(required) => {
            let (required, given) = (required + 1, arguments.len());

            (b"ArgumentCountError".as_slice(), format!("{required} arguments are required, {given} given"))
        }
        FormatError::Refused(why) => (b"ValueError".as_slice(), why.into_owned()),
    })
}

fn formatted(arguments: &[Mixed]) -> Result<Vec<u8>, FormatError> {
    let format = bytes(at(arguments, 0));
    let values = arguments.get(1..).unwrap_or_default();

    format::sprintf(&format, values, &mut names::warn)
}

fn vsprintf(arguments: &[Mixed]) -> Result<Vec<u8>, Refusal> {
    let mut given = vec![at(arguments, 0).clone()];
    given.extend(values(at(arguments, 1))?);
    match formatted(&given) {
        Err(FormatError::TooFew(required)) => {
            let why = format!("The arguments array must contain {required} items, {} given", given.len() - 1);

            Err((b"ValueError", why))
        }
        _ => sprintf(&given),
    }
}

fn printf(arguments: &[Mixed]) -> Given {
    let text = sprintf(arguments)?;
    console::write(|output| output.write_all(&text));

    Ok(Mixed::Int(text.len() as i64))
}

const JSON_OBJECT_AS_ARRAY: i64 = 1;
const JSON_THROW_ON_ERROR: i64 = 1 << 22;

thread_local! {
    /// Why the last JSON call that did not throw failed, for `json_last_error`.
    static JSON_FAILED: Cell<Option<JsonError>> = const { Cell::new(None) };
}

/// The flags of a JSON call, refused where one is none of `answered`.
fn json_flags(arguments: &[Mixed], place: usize, function: &str, answered: i64) -> Result<i64, Refusal> {
    let flags = arguments.get(place).map_or(0, int);
    if flags & !(answered | JSON_THROW_ON_ERROR) != 0 {
        return Err((b"Error", format!("{function}() with the flags {flags} is not answered yet")));
    }

    Ok(flags)
}

/// PHP's `$depth`, which is above 0.
fn json_depth(arguments: &[Mixed], place: usize, function: &str) -> Result<usize, Refusal> {
    let depth = arguments.get(place).map_or(512, int);
    let why = format!("{function}(): Argument #{} ($depth) must be greater than 0", place + 1);

    usize::try_from(depth).ok().filter(|&depth| depth > 0).ok_or((b"ValueError", why))
}

/// Gives what a JSON call gave, and on failure either throws PHP's `JsonException` or gives `failed` and keeps why
/// for `json_last_error`.
fn json_given(given: Result<Mixed, JsonError>, flags: i64, failed: Mixed) -> Given {
    let throws = flags & JSON_THROW_ON_ERROR != 0;
    match given {
        Ok(value) => {
            if !throws {
                JSON_FAILED.set(None);
            }

            Ok(value)
        }
        Err(error) if throws && names::makes(b"JsonException") => {
            let message = Mixed::text(error.message().as_bytes());
            let made = names::invoke_new(b"JsonException", vec![message, Mixed::Int(error.code())]);
            // Where it is thrown already, the refusal says nothing more.
            let unthrown = if names::throw(made) { "" } else { error.message() };

            Err((b"Error", unthrown.to_owned()))
        }
        Err(error) => {
            JSON_FAILED.set(Some(error));

            Ok(failed)
        }
    }
}

fn json_encode(arguments: &[Mixed]) -> Given {
    let answered = json::HEX_TAG | json::HEX_AMP | json::HEX_APOS | json::HEX_QUOT | json::FORCE_OBJECT;
    let answered = answered | json::UNESCAPED_SLASHES | json::PRETTY_PRINT | json::UNESCAPED_UNICODE;
    let answered = i64::from(answered | json::PRESERVE_ZERO_FRACTION | json::UNESCAPED_LINE_TERMINATORS);
    let flags = json_flags(arguments, 1, "json_encode", answered)?;
    let depth = usize::try_from(arguments.get(2).map_or(512, int)).unwrap_or(0);
    let value = at(arguments, 0);
    let encoded = json::json_encode(value, u32::try_from(flags & answered).unwrap_or(0), depth);

    json_given(encoded.map(written), flags, Mixed::Bool(false))
}

fn json_decode(arguments: &[Mixed]) -> Given {
    let flags = json_flags(arguments, 3, "json_decode", JSON_OBJECT_AS_ARRAY)?;
    let depth = json_depth(arguments, 2, "json_decode")?;
    let text = bytes(at(arguments, 0));
    let arrays = given(arguments, 1).map_or(flags & JSON_OBJECT_AS_ARRAY != 0, Mixed::to_bool);
    let decode = if arrays { json::json_decode } else { json::json_decode_objects };
    let decoded = decode(&text, depth);

    json_given(decoded, flags, Mixed::Null)
}

/// PHP's `json_decode` of `json`, which raises what it refuses.
pub(crate) fn json_decoded(json: Text, arrays: bool) -> Mixed {
    json_decode(&[Mixed::String(json), Mixed::Bool(arrays)]).unwrap_or_else(|(class, why)| {
        assert!(names::raise(class, &why), "{why}");

        Mixed::Null
    })
}

fn json_validate(arguments: &[Mixed]) -> Given {
    let flags = json_flags(arguments, 2, "json_validate", 0)?;
    let depth = json_depth(arguments, 1, "json_validate")?;
    let checked = json::checked(&bytes(at(arguments, 0)), depth);

    json_given(checked.map(|()| Mixed::Bool(true)), flags, Mixed::Bool(false))
}

fn get_debug_type(arguments: &[Mixed]) -> Given {
    let name: &[u8] = match at(arguments, 0) {
        Mixed::Null => b"null",
        Mixed::Bool(_) => b"bool",
        Mixed::Int(_) => b"int",
        Mixed::Float(_) => b"float",
        Mixed::String(_) => b"string",
        Mixed::Object(_) => return get_class(arguments),
        other => other.gettype(),
    };

    Ok(Mixed::text(name))
}

/// `class_exists` and its like, which load the name first unless they are told not to.
fn exists(a: &[Mixed], declared: fn(&[u8]) -> bool) -> Given {
    let name = bytes(at(a, 0));
    let name = name.strip_prefix(b"\\").unwrap_or(&name);
    if a.get(1).is_none_or(Mixed::to_bool) {
        handlers::load_class(name);
    }
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(Mixed::Bool(declared(name)))
}

fn get_class(arguments: &[Mixed]) -> Given {
    let class = names::class_of(at(arguments, 0), b"");
    if class.is_empty() {
        return Err((b"TypeError", "get_class(): Argument #1 ($object) must be of type object".to_owned()));
    }

    let mut name = names::written(&class);
    // A PHP# class is declared with dots, and only an anonymous class has one of its own.
    if !name.contains(&b'@') {
        name.iter_mut().filter(|byte| **byte == b'.').for_each(|byte| *byte = b'\\');
    }

    Ok(written(name))
}

fn implode(arguments: &[Mixed]) -> Given {
    let (separator, pieces) = match arguments {
        [pieces @ Mixed::Array(_)] => (Vec::new(), array_of(pieces)?),
        [separator, pieces, ..] => (bytes(separator), array_of(pieces)?),
        _ => (Vec::new(), array_of(at(arguments, 0))?),
    };

    Ok(written(array::implode(&separator, &pieces, &mut names::warn)))
}

/// PHP's `filter_var` of a filter and its flags, where no flag makes it throw.
pub(crate) fn filtered(value: Mixed, filter: i64, flags: i64) -> Mixed {
    filtering::filter_var(&[value, Mixed::Int(filter), Mixed::Int(flags)]).unwrap_or(Mixed::Null)
}

fn htmlspecialchars(arguments: &[Mixed]) -> Given {
    let text = bytes(at(arguments, 0));
    // `ENT_QUOTES | ENT_SUBSTITUTE | ENT_HTML401`, PHP's own default.
    let flags = arguments.get(1).map_or(11, int);
    let twice = arguments.get(3).is_none_or(Mixed::to_bool);

    Ok(written(html::htmlspecialchars(&text, flags, None, twice, &mut names::warn).into_owned()))
}

fn range(arguments: &[Mixed]) -> Given {
    array::range(at(arguments, 0), at(arguments, 1), arguments.get(2), &mut names::warn)
        .map(Mixed::Array)
        .map_err(|error| (b"ValueError".as_slice(), error.0))
}

fn extreme(arguments: &[Mixed], wanted: std::cmp::Ordering) -> Given {
    let held = match arguments {
        [only] => values(only)?,
        several => several.to_vec(),
    };
    let mut held = held.into_iter();
    let Some(mut best) = held.next() else {
        return Err((b"ValueError", "An array with no values has no largest or smallest one".to_owned()));
    };
    for value in held {
        if value.compare(&best) == wanted {
            best = value;
        }
    }

    Ok(best)
}
