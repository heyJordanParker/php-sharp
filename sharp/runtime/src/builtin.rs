//! PHP's functions as compiled code calls them, by C's calling convention. A `string` a function takes stays its
//! caller's.

use std::cmp::Ordering;
use std::ffi::CStr;
use std::ffi::OsStr;
use std::ffi::c_char;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::sync::OnceLock;

use crate::base64;
use crate::bcmath;
use crate::file;
use crate::list;
use crate::math;
use crate::mixed::Mixed;
use crate::number;
use crate::process;
use crate::string;
use crate::url;
use crate::value::Held;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;
use crate::value::alike;
use crate::wide_loops;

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
pub extern "C" fn sharp_levenshtein(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> i64 {
    string::levenshtein(&first, &second, 1, 1, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_intval(text: ManuallyDrop<Text>) -> i64 {
    number::intval(&text, 10)
}

/// The decimals the canonical text of a number holds.
fn scale_of(number: &[u8]) -> i64 {
    memchr::memchr(b'.', number).map_or(0, |point| i64::try_from(number.len() - point - 1).unwrap_or(i64::MAX))
}

/// The answer of a `BcMath\Number`, which compiled code holds as its canonical text, or null where it throws.
fn number(answer: Result<Vec<u8>, bcmath::Refused>) -> Option<Text> {
    answer.ok().map(Text::new)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_max_of(first: i64, second: i64) -> i64 {
    first.max(second)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_bccomp(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> i64 {
    bcmath::bccomp(&first, &second, scale).unwrap_or_default()
}

/// PHP's `base_convert` of a number written in `from`, which it gives in `to`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_base_convert(number: ManuallyDrop<Text>, from: i64, to: i64) -> Text {
    Text::new(math::base_convert(&number, from, to, &mut |_| {}).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_new(text: ManuallyDrop<Text>) -> Option<Text> {
    // As each number a `Decimal` or a `BigInteger` holds is.
    if bcmath::is_canonical(&text) {
        return Some(Text::clone(&text));
    }
    number(bcmath::number(&text))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_scale(value: ManuallyDrop<Text>) -> i64 {
    scale_of(&value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_add(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    number(bcmath::bcadd(&first, &second, scale_of(&first).max(scale_of(&second))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_sub(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    number(bcmath::bcsub(&first, &second, scale_of(&first).max(scale_of(&second))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_mul(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    number(bcmath::bcmul(&first, &second, scale_of(&first).saturating_add(scale_of(&second))))
}

/// Null on a divisor of zero.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_div(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> Option<Text> {
    number(bcmath::bcdiv(&first, &second, scale))
}

/// Null on a divisor of zero. A `scale` below zero is one the call leaves out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_mod(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> Option<Text> {
    let scale = if scale < 0 { scale_of(&first).max(scale_of(&second)) } else { scale };

    number(bcmath::bcmod(&first, &second, scale))
}

/// A `scale` below zero is one the call leaves out, of a positive `exponent`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_pow(base: ManuallyDrop<Text>, exponent: i64, scale: i64) -> Option<Text> {
    let scale = if scale < 0 { scale_of(&base).saturating_mul(exponent) } else { scale };

    number(bcmath::bcpow(&base, exponent.to_string().as_bytes(), scale))
}

/// `mode` is the case of PHP's `RoundingMode` in the order [`math::RoundingMode`] lists them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_round(value: ManuallyDrop<Text>, precision: i64, mode: i64) -> Option<Text> {
    use math::RoundingMode;

    let mode = match mode {
        0 => RoundingMode::HalfAwayFromZero,
        1 => RoundingMode::HalfTowardsZero,
        2 => RoundingMode::HalfEven,
        3 => RoundingMode::HalfOdd,
        4 => RoundingMode::TowardsZero,
        5 => RoundingMode::AwayFromZero,
        6 => RoundingMode::NegativeInfinity,
        _ => RoundingMode::PositiveInfinity,
    };

    number(bcmath::bcround_by(&value, precision, mode))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compare(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> i64 {
    let scale = scale_of(&first).max(scale_of(&second));

    bcmath::bccomp(&first, &second, scale).unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_numeric(text: ManuallyDrop<Text>) -> bool {
    bcmath::is_canonical(&text) || number::is_numeric(&text)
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

/// PHP's mbstring and string functions that `string`'s members run, each with the arguments they give it. The members
/// check their arguments before the call, so none of these meets an argument PHP refuses.
pub(crate) mod text {
    use std::borrow::Cow;
    use std::cell::Cell;
    use std::cell::RefCell;
    use std::mem::ManuallyDrop;

    use crate::Scalar;
    use crate::Warn;
    use crate::ascii;
    use crate::base64;
    use crate::csv;
    use crate::file;
    use crate::filter;
    use crate::format;
    use crate::hash;
    use crate::html;
    use crate::json;
    use crate::json::JsonError;
    use crate::library;
    use crate::math;
    use crate::mbstring;
    use crate::mixed;
    use crate::mixed::Mixed;
    use crate::mixed::borrowed;
    use crate::names::Words;
    use crate::network;
    use crate::normalizer;
    use crate::number;
    use crate::pack;
    use crate::pcre;
    use crate::secret;
    use crate::secret::Refusal;
    use crate::string;
    use crate::url;
    use crate::value::Chars;
    use crate::value::Key;
    use crate::value::Keyed;
    use crate::value::List;
    use crate::value::Slot;
    use crate::value::Text;
    use crate::wide;
    use crate::wide_loops;

    type Taken = ManuallyDrop<Text>;

    thread_local! {
        /// Why the last `sharp_json_encode` or `sharp_json_decode` of the thread gave nothing.
        static JSON_FAILURE: Cell<Option<JsonError>> = const { Cell::new(None) };
    }

    /// The text `Json.encode` writes for `value`, or none when JSON can't hold it.
    ///
    /// PHP's `<=>` of two values: -1, 0 or 1.
    ///
    /// # Safety
    ///
    /// Each points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_compare(first: *const Slot, second: *const Slot) -> i64 {
        // SAFETY: the caller's contract above.
        let first = unsafe { &*first };
        // SAFETY: the caller's contract above.
        let second = unsafe { &*second };
        // As the keys of most sorted collections are.
        if let Some((first, second)) = mixed::ints(first, second) {
            return first.cmp(&second) as i64;
        }

        borrowed(first).compare(&borrowed(second)) as i64
    }

    /// # Safety
    ///
    /// `value` points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_json_encode(value: *const Slot, flags: i64, indent: i64) -> Option<Text> {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });
        let flags = u32::try_from(flags).unwrap_or_default();

        match json::json_written(&value, flags, usize::try_from(indent).unwrap_or_default()) {
            Ok(text) => Some(Text::new(text)),
            Err(error) => {
                JSON_FAILURE.set(Some(error));

                None
            }
        }
    }

    /// Records why a writer gave no text, which [`sharp_json_error`] then says.
    pub(crate) fn json_failed(error: JsonError) {
        JSON_FAILURE.set(Some(error));
    }

    /// `Internal.hashValue`: the Argon2id hash of a `Hashed` value's stored text.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_hash_value(stored: Taken) -> Text {
        Text::new(hash::password_hash(&stored).into_bytes())
    }

    /// `Internal.verifyHash`: whether `hashed` is the hash of the stored text `stored`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_verify_hash(hashed: Taken, stored: Taken) -> bool {
        hash::password_verify(&stored, &hashed)
    }

    /// PHP's `json_encode` of `value`, or null where PHP gives `false`.
    ///
    /// # Safety
    ///
    /// `value` points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_json_encode_value(value: *const Slot) -> Option<Text> {
        // SAFETY: the caller's contract above.
        json::json_encode(&Mixed::of_slot(unsafe { &*value }), 0, 512).ok().map(Text::new)
    }

    /// PHP's `json_encode` of `value` with `flags`, or null where PHP gives `false`.
    ///
    /// # Safety
    ///
    /// `value` points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_json_encode_flags(value: *const Slot, flags: i64) -> Option<Text> {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });
        let flags = u32::try_from(flags).unwrap_or_default();

        json::json_encode(&value, flags, 512).ok().map(Text::new)
    }

    /// The first part of `value` JSON can't hold, as its path and what it holds, or null, spec section 24.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`].
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_json_problem(value: *const Slot) -> Option<List<Text>> {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });

        json::json_problem(&value).map(|(path, held)| texts([path.as_slice(), held.as_slice()]))
    }

    /// The text `JsonValue` compares and hashes a value by, spec section 24.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`].
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_json_text(value: *const Slot) -> Text {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });

        Text::new(json::json_text(&value))
    }

    /// Whether two values of a union of built-in types are `==`.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`], for both.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_any_equals(one: *const Slot, two: *const Slot) -> bool {
        // SAFETY: the caller's contract above.
        let one = Mixed::of_slot(unsafe { &*one });
        // SAFETY: the same.
        let two = Mixed::of_slot(unsafe { &*two });

        one.same_value(&two)
    }

    /// Whether two values of any type are `===`.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`], for both.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_any_identical(one: *const Slot, two: *const Slot) -> bool {
        // SAFETY: the caller's contract above.
        let one = Mixed::of_slot(unsafe { &*one });
        // SAFETY: the same.
        let two = Mixed::of_slot(unsafe { &*two });

        one.identical(&two)
    }

    /// PHP's `mb_convert_encoding` of a `string`, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_convert_encoding(text: Taken, to: Taken, from: Taken) -> Option<Text> {
        let input = Mixed::String(Text::clone(&text));
        let from = Mixed::String(Text::clone(&from));
        let written = quietly(|warn| mbstring::mb_convert_encoding(&input, &to, Some(&from), warn));
        let Ok(Some(Mixed::String(converted))) = written else {
            return None;
        };

        Some(converted)
    }

    /// `Internal.jsonDecode`: what `Json.parse` reads of `json`, or null on text that is no JSON, which
    /// [`sharp_json_failed`] then says.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_json_decode(json: Taken) -> Words {
        let read = json::json_read(&json);
        JSON_FAILURE.set(read.as_ref().err().copied());

        Words::new(read.unwrap_or(Mixed::Null))
    }

    /// PHP's `json_decode` of `json`, its objects read as arrays where `arrays` says so.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_json_decode_as(json: Taken, arrays: bool) -> Words {
        Words::new(library::json_decoded((*json).clone(), arrays))
    }

    /// `Internal.storedValue`: the stored form of a value, or null on one JSON can't hold, which
    /// [`sharp_json_error`] then says.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`].
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_stored_value(value: *const Slot) -> Words {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });
        let stored = json::json_stored(&value);
        JSON_FAILURE.set(stored.as_ref().err().copied());

        Words::new(stored.unwrap_or(Mixed::Null))
    }

    /// Whether the thread's last `sharp_json_decode` read no JSON.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_json_failed() -> bool {
        JSON_FAILURE.get().is_some()
    }

    /// Why `sharp_json_encode` gave none, `sharp_stored_value` stored none, or `sharp_json_decode` read no JSON.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_json_error() -> Text {
        let message = match JSON_FAILURE.get() {
            Some(JsonError::Secret(refusal)) => refusal.message(),
            failure => failure.map_or("", JsonError::message).to_owned(),
        };

        Text::new(message.into_bytes())
    }

    /// Whether the thread's last failure is one the engine throws as an `InvalidOperationException`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_json_refused() -> bool {
        matches!(JSON_FAILURE.get(), Some(JsonError::Secret(Refusal::Unset | Refusal::Outside)))
    }

    /// The value a `Secret`'s stored text holds in the field `field`, or null where no key decrypts it, which
    /// [`sharp_json_failed`] then says.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_secret_open(stored: Taken, field: Taken) -> Words {
        let opened = secret::decrypt(&stored, &field).map_err(JsonError::Secret);
        let read = opened.and_then(|text| json::json_read(&text));
        JSON_FAILURE.set(read.as_ref().err().copied());

        Words::new(read.unwrap_or(Mixed::Null))
    }

    /// Whether the thread's last `sharp_secret_open` failed because no key decrypts the text for the field.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_secret_unreadable() -> bool {
        !matches!(
            JSON_FAILURE.get(),
            Some(JsonError::Secret(Refusal::Unset | Refusal::Malformed(_) | Refusal::Outside))
        )
    }

    thread_local! {
        /// What the last call run by `quietly` that warned would have warned.
        static SILENCED: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    /// Runs `function`, and keeps what it would warn of for `sharp_silenced_warning`.
    fn quietly<R>(function: impl FnOnce(&mut Warn<'_>) -> R) -> R {
        function(&mut |warning| SILENCED.set(Some(warning.to_owned())))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_silenced_warning() -> Option<Text> {
        SILENCED.with_borrow(|warning| warning.as_ref().map(|warning| Text::new(warning.as_bytes().to_vec())))
    }

    /// Whether the encoding is the one every method of a `string` names.
    fn is_utf8(encoding: &Text) -> bool {
        **encoding == *b"UTF-8"
    }

    fn texts<'text>(parts: impl IntoIterator<Item = &'text [u8]>) -> List<Text> {
        List::new(parts.into_iter().map(Text::of_part).collect())
    }

    // What `Sharp.Time.TimeZone` asks PHP's `DateTimeZone`. A `TimeZone` holds only names that say a zone.

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_zone_names(old_names: bool) -> List<Text> {
        texts(crate::date::timezone_identifiers_list(old_names).iter().map(|name| name.as_bytes()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_zone_offset(name: Taken, timestamp: i64) -> i64 {
        crate::date::zone_of(&name, timestamp).map_or(0, |zone| zone.offset)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_zone_changes(name: Taken) -> bool {
        crate::date::zone_of(&name, 0).is_some_and(|zone| zone.changes)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_zone_in_database(name: Taken) -> bool {
        crate::date::is_in_database(&name)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strlen(text: Taken, encoding: Taken) -> i64 {
        if is_utf8(&encoding) {
            if text.ascii() {
                return text.len() as i64;
            }
            if text.utf8().is_some() {
                return wide::length(&text) as i64;
            }
        }

        quietly(|warn| mbstring::mb_strlen(&*text, Some(&encoding), warn)).unwrap_or_default()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_substr(text: Taken, start: i64, count: i64, encoding: Taken) -> Text {
        if is_utf8(&encoding) && text.ascii() {
            return text.part(string::substr(&text, start, Some(count)));
        }
        if is_utf8(&encoding) && text.utf8().is_some() && start != i64::MIN && count != i64::MIN {
            return wide::substr(&text, start, count);
        }

        Text::new(
            quietly(|warn| mbstring::mb_substr(&*text, start, Some(count), Some(&encoding), warn)).unwrap_or_default(),
        )
    }

    /// The position PHP gives, or -1 where it gives `false`.
    macro_rules! positions {
        ($($symbol:ident $function:ident $last:literal,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, needle: Taken, offset: i64, encoding: Taken) -> i64 {
                if is_utf8(&encoding) && text.utf8().is_some() && !text.ascii() {
                    return wide::position(&text, &needle, offset, $last).map_or(-1, |at| at as i64);
                }
                let found = quietly(|warn| mbstring::$function(&*text, &needle, offset, Some(&encoding), warn));

                found.ok().flatten().unwrap_or(-1)
            }
        )* };
    }

    positions! {
        sharp_mb_strpos mb_strpos false,
        sharp_mb_strrpos mb_strrpos true,
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_convert_case(text: Taken, mode: i64, encoding: Taken) -> Text {
        if is_utf8(&encoding) && text.ascii() {
            // `MB_CASE_*`, in the order of their numbers.
            match mode {
                0 | 4 => return ascii::cased(&text, true),
                1 | 3 | 5 | 7 => return ascii::cased(&text, false),
                2 | 6 => return ascii::titled(&text),
                _ => {}
            }
        }

        let changed =
            quietly(|warn| mbstring::mb_convert_case(&*text, mode, Some(&encoding), warn)).unwrap_or_default();

        if is_utf8(&encoding) { Text::of_changed(&text, changed) } else { Text::new(changed) }
    }

    macro_rules! trims {
        ($($symbol:ident $function:ident, $start:literal, $end:literal;)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, characters: ManuallyDrop<Option<Text>>) -> Text {
                let characters = characters.as_ref().map(|characters| &**characters);
                // A program that sets PHP's internal encoding trims by that.
                if mbstring::is_utf8_inside()
                    && let Some(trimmed) = ascii::trimmed(&text, characters, $start, $end)
                {
                    return trimmed;
                }

                Text::new(quietly(|warn| mbstring::$function(&*text, characters, None, warn)).unwrap_or_default())
            }
        )* };
    }

    trims! {
        sharp_mb_trim mb_trim, true, true;
        sharp_mb_ltrim mb_ltrim, true, false;
        sharp_mb_rtrim mb_rtrim, false, true;
    }

    macro_rules! cased {
        ($($symbol:ident $function:ident, $upper:literal, $first:literal;)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, encoding: Taken) -> Text {
                let changed = (is_utf8(&encoding) && if $first { text.utf8().is_some() } else { text.ascii() })
                    .then(|| if $first { ascii::first_cased(&text, $upper) } else { Some(ascii::cased(&text, $upper)) });
                if let Some(changed) = changed.flatten() {
                    return changed;
                }

                let changed = quietly(|warn| mbstring::$function(&*text, Some(&encoding), warn)).unwrap_or_default();

                if is_utf8(&encoding) { Text::of_changed(&text, changed) } else { Text::new(changed) }
            }
        )* };
    }

    cased! {
        sharp_mb_strtolower mb_strtolower, false, false;
        sharp_mb_strtoupper mb_strtoupper, true, false;
        sharp_mb_ucfirst mb_ucfirst, true, true;
        sharp_mb_lcfirst mb_lcfirst, false, true;
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_pad(text: Taken, width: i64, pad: Taken, side: i64, encoding: Taken) -> Text {
        // `STR_PAD_LEFT` and `STR_PAD_RIGHT`.
        if is_utf8(&encoding)
            && matches!(side, 0 | 1)
            && let Some(padded) = ascii::padded(&text, width, &pad, side == 0)
        {
            return padded;
        }
        let padded = quietly(|warn| mbstring::mb_str_pad(&*text, width, &pad, side, Some(&encoding), warn));

        Text::new(padded.unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_split(text: Taken, length: i64, encoding: Taken) -> List<Text> {
        if length == 1
            && **encoding == *b"UTF-8"
            && let Some(valid) = text.utf8()
        {
            let mut held = [0; 4];

            return List::new(
                valid.chars().map(|part| Text::of_part(part.encode_utf8(&mut held).as_bytes())).collect(),
            );
        }
        let parts = quietly(|warn| mbstring::mb_str_split(&text, length, Some(&encoding), warn));
        let parts = parts.ok().into_iter().flat_map(|parts| {
            parts
                .iter()
                .filter_map(|(_, part)| match part {
                    Mixed::String(part) => Some(part),
                    _ => None,
                })
                .collect::<Vec<_>>()
        });

        List::new(parts.collect())
    }

    /// Where `needle` first stands in `text`, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strpos_first(text: Taken, needle: Taken) -> i64 {
        let first = string::strpos(&text, &needle, 0).ok().flatten();

        first.unwrap_or(-1)
    }

    /// The code point, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_ord(text: Taken, encoding: Taken) -> i64 {
        quietly(|warn| mbstring::mb_ord(&*text, Some(&encoding), warn)).ok().flatten().unwrap_or(-1)
    }

    /// PHP's `mb_chr`, or null where it gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_chr(code: i64, encoding: Taken) -> Option<Text> {
        quietly(|warn| mbstring::mb_chr(code, Some(&encoding), warn)).ok().flatten().map(Text::new)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_substr_from(text: Taken, from: i64) -> Text {
        text.part(string::substr(&text, from, None))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_substr(text: Taken, from: i64, length: i64) -> Text {
        text.part(string::substr(&text, from, Some(length)))
    }

    /// PHP's `intval(substr($text, $from, $length))`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_intval_part(text: Taken, from: i64, length: i64) -> i64 {
        number::intval(string::substr(&text, from, Some(length)), 10)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_pad(text: Taken, length: i64, pad: Taken) -> Text {
        // `STR_PAD_RIGHT`.
        Text::new(string::str_pad(&text, length, &pad, 1).unwrap_or_default())
    }

    /// Where `needle` starts at or after `offset`, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strpos_at(text: Taken, needle: Taken, offset: i64) -> i64 {
        string::strpos(&text, &needle, offset).ok().flatten().unwrap_or(-1)
    }

    /// PHP's `strcspn` from `offset` to the end.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strcspn(text: Taken, characters: Taken, offset: i64) -> i64 {
        string::strcspn(&text, &characters, offset, None)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_repeat(text: Taken, times: i64) -> Text {
        Text::new(string::str_repeat(&text, times).unwrap_or_default())
    }

    /// PHP's `ctype_` functions of a `string`: whether it holds a byte, and each of them is of the class.
    macro_rules! classes {
        ($($symbol:ident $is:expr;)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken) -> bool {
                !text.is_empty() && text.iter().all($is)
            }
        )* };
    }

    classes! {
        sharp_is_alphanumeric u8::is_ascii_alphanumeric;
        sharp_is_alphabetic u8::is_ascii_alphabetic;
        sharp_is_digits u8::is_ascii_digit;
        sharp_is_lowercase u8::is_ascii_lowercase;
        sharp_is_space |byte| matches!(byte, b' ' | b'\t'..=b'\r');
        sharp_is_uppercase u8::is_ascii_uppercase;
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_dechex(value: i64) -> Text {
        Text::new(math::dechex(value)).known_ascii()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_floatval(text: Taken) -> f64 {
        Scalar::String(&text).to_float()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_hash_equals(known: Taken, given: Taken) -> bool {
        hash::hash_equals(&known, &given)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_number_format(value: f64, places: i64, point: Taken, separator: Taken) -> Text {
        Text::new(math::number_format(value, places, &point, &separator))
    }

    /// Where `needle` last stands in `text`, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strpos_last(text: Taken, needle: Taken) -> i64 {
        string::strrpos(&text, &needle, 0).ok().flatten().unwrap_or(-1)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_urlencode(text: Taken) -> Text {
        Text::new(url::urlencode(&text)).known_ascii()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_urldecode(text: Taken) -> Text {
        Text::new(url::urldecode(&text))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_trim_text(text: Taken) -> Text {
        text.part(quietly(|warn| string::trim(&text, None, warn)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_trim_characters(text: Taken, characters: Taken) -> Text {
        text.part(quietly(|warn| string::trim(&text, Some(&characters), warn)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_ltrim_characters(text: Taken, characters: Taken) -> Text {
        text.part(quietly(|warn| string::ltrim(&text, Some(&characters), warn)))
    }

    /// PHP's `str_split`: each byte of the text.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_split(text: Taken) -> List<Text> {
        texts(text.chunks(1))
    }

    /// PHP's `intval` of a text written in `base`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_intval_base(text: Taken, base: i64) -> i64 {
        number::intval(&text, base)
    }

    /// The bytes, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_hex2bin(text: Taken) -> Option<Text> {
        string::hex2bin(&text).ok().map(Text::new)
    }

    /// The normalized text, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_normalizer_normalize(text: Taken, form: i64) -> Option<Text> {
        let normalized = normalizer::normalizer_normalize(&text, form).ok().flatten();

        normalized.map(|text| Text::new(text.into_owned()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_rtrim(text: Taken, characters: Taken) -> Text {
        text.part(quietly(|warn| string::rtrim(&text, Some(&characters), warn)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_addcslashes(text: Taken, characters: Taken) -> Text {
        Text::new(quietly(|warn| string::addcslashes(&text, &characters, warn)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strtr(text: Taken, from: Taken, to: Taken) -> Text {
        Text::new(string::strtr(&text, &from, &to))
    }

    /// The bytes, or null where PHP gives `false`. The standard library reads strictly, so no other mode is.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_base64_decode(text: Taken, strict: bool) -> Option<Text> {
        strict.then(|| base64::base64_decode(&text)).flatten().map(Text::new)
    }

    /// PHP's `parse_url`: the array of the URL's parts, or `false` for one it can't read.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_parse_url(url: Taken) -> Words {
        Words::new(library::parsed_url(&url))
    }

    /// PHP's `filter_var` with `FILTER_VALIDATE_IP`, `_EMAIL` or `_URL`: the text, or null where it gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_filter_var(text: Taken, filter: i64) -> Option<Text> {
        let valid = match filter {
            273 => filter::url(&text),
            274 => filter::email(&text),
            275 => filter::ip(&text, 0),
            _ => false,
        };

        valid.then(|| Text::clone(&text))
    }

    /// PHP's `filter_var` of a value of any type, for a filter that gives a value of another type.
    ///
    /// # Safety
    ///
    /// `value` points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_filter_value(value: *const Slot, filter: i64, flags: i64) -> Words {
        // SAFETY: the caller's contract above.
        let value = Mixed::of_slot(unsafe { &*value });

        Words::new(library::filtered(value, filter, flags))
    }

    /// What a value of a union of `int`, `float`, `bool` and `string` shows in an interpolated string.
    ///
    /// # Safety
    ///
    /// As [`sharp_json_encode_flags`].
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_any_to_text(value: *const Slot) -> Text {
        // SAFETY: the caller's contract above.
        match Mixed::of_slot(unsafe { &*value }) {
            Mixed::Bool(value) => Text::new(if value { b"true".to_vec() } else { b"false".to_vec() }),
            Mixed::Int(value) => Text::of_int(value),
            Mixed::Float(value) => Text::of_float(value),
            Mixed::String(value) => value,
            _ => unreachable!("the checker takes a union of no other type here"),
        }
    }

    /// The text of a `float`, to 14 significant digits.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_float_to_text(value: f64) -> Text {
        Text::of_float(value)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_path_name(path: Taken) -> Text {
        Text::new(string::basename(&path, b"").to_vec())
    }

    /// PHP's `dirname`, one level up.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_path_directory(path: Taken) -> Text {
        Text::new(string::dirname(&path, 1).map(<[u8]>::to_vec).unwrap_or_default())
    }

    /// PHP's `pathinfo` with `PATHINFO_EXTENSION` or `PATHINFO_FILENAME`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_path_part(path: Taken, part: i64) -> Text {
        let found = if part == 4 { file::pathinfo_extension(&path) } else { file::pathinfo_filename(&path) };

        Text::new(found.to_vec())
    }

    /// PHP's `htmlspecialchars` with its default flags, `ENT_QUOTES | ENT_SUBSTITUTE | ENT_HTML401`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_html_escape(text: Taken) -> Text {
        // What is UTF-8 has no byte to put another in place of.
        if text.utf8().is_some() {
            let plain = html::ENTITIES.run(&text) == text.len();

            return if plain { Text::clone(&text) } else { html::ENTITIES.written(&text) };
        }

        Text::new(quietly(|warn| html::htmlspecialchars(&text, 11, None, true, warn).into_owned()))
    }

    /// PHP's `htmlspecialchars_decode` with its default flags.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_html_unescape(text: Taken) -> Text {
        match html::htmlspecialchars_decode(&text, 11) {
            Cow::Borrowed(_) => Text::clone(&text),
            Cow::Owned(decoded) => Text::new(decoded),
        }
    }

    /// PHP's `html_entity_decode` with its default flags.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_html_decode_entities(text: Taken) -> Text {
        Text::new(quietly(|warn| html::html_entity_decode(&text, 11, None, warn).into_owned()))
    }

    /// PHP's `strip_tags`, which allows no tag.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_html_strip_tags(text: Taken) -> Text {
        Text::new(string::strip_tags(&text, None))
    }

    /// PHP's `sprintf` of values that are no array and no object.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_sprintf_values(format: Taken, values: ManuallyDrop<List<Slot>>) -> Text {
        let values: Vec<Mixed> = values.iter().map(Mixed::of_slot).collect();

        Text::new(quietly(|warn| format::sprintf(&format, &scalars(&values), warn)).unwrap_or_default())
    }

    /// PHP's `pack` of values that are no array and no object.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack(format: Taken, values: ManuallyDrop<List<Slot>>) -> Text {
        let values: Vec<Mixed> = values.iter().map(Mixed::of_slot).collect();

        Text::new(quietly(|warn| pack::pack(&format, &scalars(&values), warn)).unwrap_or_default())
    }

    /// PHP's `unpack("C*", …)`: each byte of the data.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_byte_values(data: Taken) -> List<i64> {
        List::new(wide_loops::widened(&data))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack_ints(format: Taken, values: ManuallyDrop<List<i64>>) -> Text {
        let values: Vec<Scalar<'_>> = values.iter().map(|&value| Scalar::Int(value)).collect();

        Text::new(quietly(|warn| pack::pack(&format, &values, warn)).unwrap_or_default())
    }

    fn scalars(values: &[Mixed]) -> Vec<Scalar<'_>> {
        values
            .iter()
            .map(|value| match value {
                Mixed::Bool(value) => Scalar::Bool(*value),
                Mixed::Int(value) => Scalar::Int(*value),
                Mixed::Float(value) => Scalar::Float(*value),
                Mixed::String(value) => Scalar::String(value),
                _ => Scalar::Null,
            })
            .collect()
    }

    /// The bytes of the address, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_inet_pton(address: Taken) -> Option<Text> {
        network::inet_pton(&address).ok().flatten().map(Text::new)
    }

    /// The address as text, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_inet_ntop(address: Taken) -> Option<Text> {
        network::inet_ntop(&address).map(Text::new)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_chr(value: i64) -> Text {
        Text::new(vec![quietly(|warn| string::chr(value, warn))])
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_implode(separator: Taken, pieces: ManuallyDrop<List<Text>>) -> Text {
        Text::new(string::implode(&separator, pieces.iter().map(|piece| &**piece)))
    }

    /// What `string.parseCsv` takes.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_csv_is_record(text: Taken) -> bool {
        csv::is_record(&text)
    }

    /// The cookies of a `cookie` header by their names, the first of each, as `HttpRequest.cookieValues` reads them.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_cookie_values(header: Taken) -> Keyed {
        let mut cookies = Keyed::new(true);
        let mut put = |name: &[u8], value: &[u8]| {
            let name = Key::Text(Text::copied(name));
            if cookies.find(&name).is_none() {
                cookies.put(name, Mixed::String(Text::new(url::rawurldecode(value))).into_slot());
            }
        };
        let whole = header.utf8().is_some();
        for pair in header.split(|&byte| byte == b';') {
            if whole {
                let blank = |byte: &u8| matches!(byte, b' ' | b'\t');
                let start = pair.iter().take_while(|byte| blank(byte)).count();
                let end = pair[start..].iter().rev().take_while(|byte| blank(byte)).count();
                let pair = &pair[start..pair.len() - end];
                if let Some(at @ 1..) = pair.iter().position(|&byte| byte == b'=') {
                    put(&pair[..at], &pair[at + 1..]);
                }
                continue;
            }
            // What is no UTF-8 is read by the functions that count its characters.
            let pair = quietly(|warn| mbstring::mb_trim(pair, Some(b" \t"), None, warn)).unwrap_or_default();
            let at = quietly(|warn| mbstring::mb_strpos(&*pair, b"=", 0, Some(b"UTF-8"), warn)).ok().flatten();
            let Some(at @ 1..) = at else {
                continue;
            };
            let part = |start, count| {
                quietly(|warn| mbstring::mb_substr(&*pair, start, count, Some(b"UTF-8"), warn)).unwrap_or_default()
            };
            put(&part(0, Some(at)), &part(at + 1, None));
        }

        cookies
    }

    /// The hour, the minute and the second of a day, each below 100, such as `21:30:05`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_clock_text(hour: i64, minute: i64, second: i64) -> Text {
        let pair = |number: i64| {
            let number = number.unsigned_abs();

            [b'0' + (number / 10 % 10) as u8, b'0' + (number % 10) as u8]
        };
        let ([a, b], [c, d], [e, f]) = (pair(hour), pair(minute), pair(second));

        Text::copied(&[a, b, b':', c, d, b':', e, f]).known_ascii()
    }

    /// `List.toCsv`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_csv_of(fields: ManuallyDrop<List<Text>>) -> Text {
        Text::new(crate::csv::row(fields.iter().map(|field| &**field)))
    }

    /// `string.lines`: the texts between each `\r\n`, `\n` and `\r`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_lines(text: Taken) -> List<Text> {
        List::new(string::lines(&text).map(|line| text.part(line)).collect())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode_all(separator: Taken, text: Taken) -> List<Text> {
        texts(string::explode(&separator, &text, i64::MAX).unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode(separator: Taken, text: Taken, limit: i64) -> List<Text> {
        texts(string::explode(&separator, &text, limit).unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_replace(search: Taken, replace: Taken, subject: Taken) -> Text {
        Text::new(string::str_replace(&[&search], &[&replace], &subject))
    }

    /// The text from the first of `characters` on, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strpbrk(text: Taken, characters: Taken) -> Option<Text> {
        let found = string::strpbrk(&text, &characters).ok().flatten();

        found.map(|found| Text::new(found.to_vec()))
    }

    /// Whether the text matches: 1 or 0, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_match(pattern: Taken, subject: Taken) -> i64 {
        let found = quietly(|warn| pcre::preg_test(&pattern, &*subject, warn));

        found.map_or(-1, i64::from)
    }

    thread_local! {
        /// What the thread's last `sharp_preg_match_groups` or `sharp_preg_match_sets` matched, until it is taken.
        static GROUPS: Cell<Option<Keyed>> = const { Cell::new(None) };
        static SETS: Cell<Option<List<Keyed>>> = const { Cell::new(None) };
    }

    /// A match in `subject` as PHP's `$matches` holds it: each group under its name and its number, then the last
    /// `(*MARK)` passed.
    fn matched<'found>(
        subject: &Text,
        found: impl ExactSizeIterator<Item = (Option<&'found [u8]>, Option<&'found [u8]>)>,
        named: bool,
        mark: Option<&[u8]>,
    ) -> Keyed {
        let text = |bytes: &[u8]| Mixed::String(subject.part(bytes)).into_slot();
        let mut groups = Keyed::new(true);
        if !named && mark.is_none() {
            let entry = |(number, (_, value)): (usize, (_, Option<&[u8]>))| {
                (Key::Word(number as i64), text(value.unwrap_or_default()))
            };
            groups.fill(found.enumerate().map(entry));

            return groups;
        }
        for (number, (name, value)) in (0..).zip(found) {
            if let Some(name) = name {
                let name = Key::Text(Text::new(name.to_vec()));
                // Where two groups share a name, an unmatched one leaves the name's earlier value.
                if value.is_some() || groups.find(&name).is_none() {
                    groups.put(name, text(value.unwrap_or_default()));
                }
            }
            groups.put(Key::Word(number), text(value.unwrap_or_default()));
        }
        if let Some(mark) = mark {
            groups.put(Key::Text(Text::new(b"MARK".to_vec())), text(mark));
        }

        groups
    }

    /// `preg_match` with its `$matches`, which `sharp_preg_matched` gives: 1 or 0, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_match_groups(pattern: Taken, subject: Taken) -> i64 {
        let found = quietly(|warn| pcre::preg_match_from(&pattern, &*subject, 0, warn));
        let groups = found.as_ref().ok().and_then(Option::as_ref).map(|found| {
            let named = found.groups.iter().any(|group| group.name.is_some());
            let groups = found.groups.iter().map(|group| (group.name.as_deref(), group.value));

            matched(&subject, groups, named, found.mark.as_deref())
        });
        GROUPS.set(Some(groups.unwrap_or_else(|| Keyed::new(true))));

        found.map_or(-1, |found| i64::from(found.is_some()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_matched() -> Keyed {
        GROUPS.take().unwrap_or_else(|| Keyed::new(true))
    }

    /// `preg_match_all` with `PREG_SET_ORDER`, whose `$matches` `sharp_preg_sets` gives: how many, or -1 where PHP
    /// gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_match_sets(pattern: Taken, subject: Taken) -> i64 {
        let mut sets = Vec::new();
        let found = quietly(|warn| {
            pcre::preg_each_match(&pattern, &*subject, warn, |found| {
                sets.push(matched(&subject, found.groups(), found.is_named(), found.mark.as_deref()));
            })
        });
        if found.is_err() {
            sets.clear();
        }
        let count = found.map_or(-1, |()| i64::try_from(sets.len()).unwrap_or(i64::MAX));
        SETS.set(Some(List::new(sets)));

        count
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_sets() -> List<Keyed> {
        SETS.take().unwrap_or_else(|| List::new(Vec::new()))
    }

    /// The parts, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_split(pattern: Taken, subject: Taken) -> Option<List<Text>> {
        let parts = quietly(|warn| pcre::preg_split(&pattern, &subject, warn));

        parts.ok().map(|parts| List::new(parts.into_iter().map(|part| subject.part(part)).collect()))
    }

    thread_local! {
        /// How many matches the thread's last `sharp_preg_replace_counted` replaced.
        static REPLACED: Cell<i64> = const { Cell::new(0) };
    }

    /// The text with each match replaced, or null where PHP gives `null`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_replace_texts(pattern: Taken, replacement: Taken, subject: Taken) -> Option<Text> {
        quietly(|warn| pcre::preg_replace(&pattern, &replacement, &subject, -1, warn))
            .ok()
            .map(|(text, _)| Text::new(text))
    }

    /// The texts the pattern matches, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_grep_texts(pattern: Taken, texts: ManuallyDrop<List<Text>>) -> Option<List<Text>> {
        let subjects: Vec<&[u8]> = texts.iter().map(|text| &**text).collect();
        let kept = quietly(|warn| pcre::preg_grep(&pattern, &subjects, warn)).ok();

        kept.map(|(kept, _)| self::texts(kept))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_quote_texts(text: Taken, delimiter: Taken) -> Text {
        Text::new(pcre::preg_quote(&text, Some(&delimiter)))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_last_error_msg_texts() -> Text {
        Text::new(pcre::preg_last_error_msg(pcre::preg_last_error()).as_bytes().to_vec())
    }

    /// The text with each match replaced, or null where PHP gives `null`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_replace_counted(
        pattern: Taken,
        replacement: Taken,
        subject: Taken,
        limit: i64,
    ) -> Option<Text> {
        let replaced = quietly(|warn| pcre::preg_replace(&pattern, &replacement, &subject, limit, warn)).ok();
        REPLACED.set(replaced.as_ref().map_or(0, |(_, count)| *count));

        replaced.map(|(text, _)| Text::new(text))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_replaced() -> i64 {
        REPLACED.get()
    }

    /// A record's fields. The caller has checked that it is one, so no field is null.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_getcsv(text: Taken, delimiter: Taken, enclosure: Taken, escape: Taken) -> List<Text> {
        let first = |text: &[u8]| text.first().copied();
        let delimiter = first(&delimiter).unwrap_or(b',');
        let enclosure = first(&enclosure).unwrap_or(b'"');
        if let Some(fields) = csv::plain_fields(&text, delimiter, enclosure) {
            return List::new(fields.into_iter().map(|field| text.part(field)).collect());
        }
        let fields = csv::str_getcsv(&text, delimiter, enclosure, first(&escape));

        List::new(fields.into_iter().map(|field| Text::new(field.unwrap_or_default())).collect())
    }
}

/// What `main` was started with, the program's path first.
static ARGUMENTS: OnceLock<Vec<Vec<u8>>> = OnceLock::new();

/// Keeps `main`'s arguments, which Rust reads by itself on only some C libraries.
///
/// # Safety
///
/// `values` points at `count` C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_keep_arguments(count: i32, values: *const *const c_char) {
    let count = usize::try_from(count).unwrap_or_default();
    // SAFETY: the caller's contract above.
    let values = unsafe { std::slice::from_raw_parts(values, count) };
    // SAFETY: each is a C string.
    let arguments = values.iter().map(|&value| unsafe { CStr::from_ptr(value) }.to_bytes().to_vec());
    let _ = ARGUMENTS.set(arguments.collect());
}

/// What a script that PHP's command line runs is given as `$argv`, in place of what `main` was started with.
static SCRIPT: OnceLock<Vec<Vec<u8>>> = OnceLock::new();

/// The arguments the process was started with, the program's path first.
#[must_use]
pub fn started_with() -> &'static [Vec<u8>] {
    ARGUMENTS.get().map_or(&[], Vec::as_slice)
}

/// Gives the script the arguments PHP's command line names, its own path first.
pub fn keep_script_arguments(arguments: Vec<Vec<u8>>) {
    let _ = SCRIPT.set(arguments);
}

/// The arguments a script reads as `$argv`.
pub(crate) fn arguments() -> &'static [Vec<u8>] {
    SCRIPT.get().map_or_else(started_with, Vec::as_slice)
}

/// PHP's `PHP_BINARY`: the path the program was started by when that is the name `php`, so a program it starts takes the
/// same name, and else the program's own file.
pub(crate) fn binary() -> Vec<u8> {
    let program = started_with().first().map(|path| Path::new(OsStr::from_bytes(path)));
    let named = program.filter(|path| path.file_name().is_some_and(|name| name == "php"));
    let found = named.and_then(|path| {
        if path.components().count() > 1 {
            return std::path::absolute(path).ok();
        }
        let folders = std::env::var_os("PATH")?;

        std::env::split_paths(&folders).map(|folder| folder.join(path)).find(|candidate| candidate.is_file())
    });

    found.or_else(|| std::env::current_exe().ok()).map_or_else(Vec::new, |path| path.into_os_string().into_vec())
}

/// The process's arguments, as `Environment.arguments` gives them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_command_line() -> List<Text> {
    List::new(ARGUMENTS.get().into_iter().flatten().map(|argument| Text::new(argument.clone())).collect())
}

/// Whether `SHARP_ENV` picks the environment modules of the name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_environment(name: ManuallyDrop<Text>) -> bool {
    process::getenv(b"SHARP_ENV").is_some_and(|environment| environment.as_slice() == &**name)
}

/// PHP's `getenv` of one name, or null where it gives `false`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_getenv(name: ManuallyDrop<Text>) -> Option<Text> {
    process::getenv(&name).map(Text::new)
}

/// PHP's `getenv` of no name: each variable by its name.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_environment() -> Keyed {
    let mut variables = Keyed::new(true);
    for (name, value) in std::env::vars_os() {
        let value = Mixed::String(Text::new(value.into_vec()));
        variables.put(Key::Text(Text::new(name.into_vec())), value.into_slot());
    }

    variables
}

/// The entries of a folder by their names, each true for a folder that is not a link, or null where it can't be read.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_directory_entries(directory: ManuallyDrop<Text>) -> Option<Keyed> {
    let found = file::directory_entries(&directory)?;
    let mut entries = Keyed::new(false);
    for (name, folder) in found {
        entries.put(Key::Text(Text::new(name)), Mixed::Bool(folder).into_slot());
    }

    Some(entries)
}

/// PHP's `putenv` of `NAME=value`, whose name the caller checks.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_putenv(assignment: ManuallyDrop<Text>) -> bool {
    process::putenv(&assignment).unwrap_or(false)
}

/// PHP's `getcwd`, or null where it gives `false`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_current_directory() -> Option<Text> {
    file::getcwd().map(Text::new)
}

/// PHP's `chdir`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_chdir(path: ManuallyDrop<Text>) -> bool {
    file::chdir(&path)
}

/// PHP's `gethostname`, or null where it gives `false`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_gethostname() -> Option<Text> {
    process::gethostname().map(Text::new)
}

/// `Internal.processorCount`: the processors online, and 1 where the system cannot say.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_processor_count() -> i64 {
    // SAFETY: the call reads only the name it is given.
    let online = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };

    online.max(1)
}

thread_local! {
    /// Why the last `sharp_resolve` of the thread found no address.
    static RESOLVE_FAILURE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// `Internal.resolve`: each address the system resolver gives for the host, as text and once, in the order it gives
/// them. A host it can't find gives none, and `sharp_resolve_failed` says why.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve(host: ManuallyDrop<Text>) -> List<Text> {
    RESOLVE_FAILURE.with_borrow_mut(|failure| *failure = None);
    let fail = |why: String| {
        RESOLVE_FAILURE.with_borrow_mut(|failure| *failure = Some(why));

        List::new(Vec::new())
    };
    let name = String::from_utf8_lossy(&host).into_owned();
    let Ok(c_name) = std::ffi::CString::new(host.to_vec()) else {
        return fail(format!("Dns.addresses: \"{name}\" cannot be resolved: the name holds a null byte"));
    };
    // SAFETY: an all-zero `addrinfo` is the empty set of hints.
    let mut hints: libc::addrinfo = unsafe { std::mem::zeroed() };
    hints.ai_family = libc::AF_UNSPEC;
    hints.ai_socktype = libc::SOCK_STREAM;
    let mut found: *mut libc::addrinfo = std::ptr::null_mut();
    // SAFETY: the name is a C string, and `found` is a place for the list the call allocates.
    let status = unsafe { libc::getaddrinfo(c_name.as_ptr(), std::ptr::null(), &raw const hints, &raw mut found) };
    if status != 0 {
        // SAFETY: the call takes any status.
        let message = unsafe { libc::gai_strerror(status) };
        // SAFETY: `gai_strerror` gives a C string of the system.
        let why = unsafe { CStr::from_ptr(message) }.to_string_lossy().into_owned();

        return fail(format!("Dns.addresses: \"{name}\" cannot be resolved: {why}"));
    }
    let mut addresses: Vec<std::net::IpAddr> = Vec::new();
    let mut entry = found;
    while !entry.is_null() {
        // SAFETY: each entry of the list the call gave is valid until it is freed.
        let held = unsafe { &*entry };
        let address = match held.ai_family {
            // SAFETY: an `AF_INET` entry holds a `sockaddr_in`.
            libc::AF_INET => Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(u32::from_be(unsafe {
                (*held.ai_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr
            })))),
            // SAFETY: an `AF_INET6` entry holds a `sockaddr_in6`.
            libc::AF_INET6 => Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(unsafe {
                (*held.ai_addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr
            }))),
            _ => None,
        };
        if let Some(address) = address
            && !addresses.contains(&address)
        {
            addresses.push(address);
        }
        entry = held.ai_next;
    }
    // SAFETY: the list is the one the call gave, freed once.
    unsafe { libc::freeaddrinfo(found) };

    List::new(addresses.into_iter().map(|address| Text::new(address.to_string().into_bytes())).collect())
}

/// Whether the thread's last `sharp_resolve` found no address.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve_failed() -> bool {
    RESOLVE_FAILURE.with_borrow(Option::is_some)
}

/// Why the thread's last `sharp_resolve` found no address.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_resolve_error() -> Text {
    Text::new(RESOLVE_FAILURE.with_borrow(Clone::clone).unwrap_or_default().into_bytes())
}

/// PHP's `max` of the standard library's lists of ints, which each hold a value.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_max(values: ManuallyDrop<List<i64>>) -> i64 {
    math::max(&values).unwrap_or_default()
}

/// PHP's `abs` of an `int` other than the smallest one.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_abs_int(value: i64) -> i64 {
    value.wrapping_abs()
}

/// PHP's `max` of two `int`s.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_greater_int(first: i64, second: i64) -> i64 {
    first.max(second)
}

/// PHP's `min` of two `int`s.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lesser_int(first: i64, second: i64) -> i64 {
    first.min(second)
}

/// PHP's `max` of two `float`s, which keeps the first where neither is greater.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_greater_float(first: f64, second: f64) -> f64 {
    if second > first { second } else { first }
}

/// PHP's `min` of two `float`s, which keeps the first where neither is less.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_lesser_float(first: f64, second: f64) -> f64 {
    if second < first { second } else { first }
}

/// PHP's `min`, as `sharp_max` is its `max`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_min(values: ManuallyDrop<List<i64>>) -> i64 {
    math::min(&values).unwrap_or_default()
}

/// The functions of a `List` and a value that say whether it holds one that equals it, as `==` does.
macro_rules! list_has {
    ($($symbol:ident $element:ty: $has:expr,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: ManuallyDrop<List<$element>>, value: $element) -> bool {
            $has(&values, value)
        }
    )* };
}

list_has! {
    sharp_list_has_int i64: wide_loops::has_int,
    sharp_list_has_float f64: wide_loops::has_float,
    sharp_list_has_bool bool: |values: &[bool], value| values.contains(&value),
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_has_text(values: ManuallyDrop<List<Text>>, value: ManuallyDrop<Text>) -> bool {
    values.iter().any(|held| alike(held, &value))
}

/// A clone of each of `values`, last first.
fn backwards<T>(values: &[T]) -> Vec<T>
where
    T: Clone,
{
    values.iter().rev().cloned().collect()
}

/// The functions that give a `List`'s values in a new `List`, last first.
macro_rules! list_reversed {
    ($($symbol:ident $element:ty: $reversed:expr,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: ManuallyDrop<List<$element>>) -> List<$element> {
            List::new($reversed(&values))
        }
    )* };
}

list_reversed! {
    sharp_list_reversed_words i64: wide_loops::reversed,
    sharp_list_reversed_bytes bool: backwards,
    sharp_list_reversed_references Reference: backwards,
}

/// `values` in the order of `keys`, one key each, as `compare` orders them. Values of equal keys keep their order.
fn sorted_by<T, K>(values: &[T], keys: &[K], descending: bool, compare: impl Fn(&K, &K) -> Ordering) -> Vec<T>
where
    T: Clone,
{
    let mut pairs: Vec<(&K, &T)> = keys.iter().zip(values).collect();
    pairs.sort_by(|(left, _), (right, _)| if descending { compare(right, left) } else { compare(left, right) });

    pairs.into_iter().map(|(_, value)| value.clone()).collect()
}

/// `values` in the order of their keys' ranks, as [`sorted_by`] orders them.
fn sorted_by_rank<T>(values: &[T], ranks: impl ExactSizeIterator<Item = u64>, descending: bool) -> Vec<T>
where
    T: Clone,
{
    placed(values, list::order_of(ranks, descending))
}

/// The values at the `places`, or as they are where there are none.
fn placed<T>(values: &[T], places: Option<Vec<usize>>) -> Vec<T>
where
    T: Clone,
{
    match places {
        Some(places) => places.into_iter().map(|place| values[place].clone()).collect(),
        None => values.to_vec(),
    }
}

/// The functions that give a `List`'s values in the order of the numbers beside them, which each have a rank.
macro_rules! list_ranked {
    ($($symbol:ident $element:ty, $key:ty, $rank:path;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(
            values: ManuallyDrop<List<$element>>,
            keys: ManuallyDrop<List<$key>>,
            descending: bool,
        ) -> List<$element> {
            List::new(sorted_by_rank(&values, keys.iter().map(|&key| $rank(key)), descending))
        }
    )* };
}

list_ranked! {
    sharp_list_sorted_mixed_by_ints Held, i64, list::int_rank;
    sharp_list_sorted_mixed_by_floats Held, f64, list::float_rank;
    sharp_list_sorted_words_by_ints i64, i64, list::int_rank;
    sharp_list_sorted_bytes_by_ints bool, i64, list::int_rank;
    sharp_list_sorted_references_by_ints Reference, i64, list::int_rank;
    sharp_list_sorted_words_by_floats i64, f64, list::float_rank;
    sharp_list_sorted_bytes_by_floats bool, f64, list::float_rank;
    sharp_list_sorted_references_by_floats Reference, f64, list::float_rank;
}

/// Each `int` of the list once, where it comes first.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_distinct_words(values: ManuallyDrop<List<i64>>) -> List<i64> {
    List::new(list::distinct_ints(&values))
}

/// Each `string` of the list once, where it comes first.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_distinct_references(values: ManuallyDrop<List<Text>>) -> List<Text> {
    List::new(list::distinct_texts(&values))
}

/// The functions that give a `List`'s values in the order of the keys beside them.
macro_rules! list_sorted {
    ($($symbol:ident $element:ty, $key:ty, $compare:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(
            values: ManuallyDrop<List<$element>>,
            keys: ManuallyDrop<List<$key>>,
            descending: bool,
        ) -> List<$element> {
            List::new(sorted_by(&values, &keys, descending, $compare))
        }
    )* };
}

fn floats(left: &f64, right: &f64) -> Ordering {
    left.partial_cmp(right).unwrap_or(Ordering::Equal)
}

fn texts(left: &Text, right: &Text) -> Ordering {
    (**left).cmp(&**right)
}

/// The order of two keys that may be null, which a value of any type holds: null is before every other key.
fn nullable(left: &Held, right: &Held) -> Ordering {
    match (Mixed::of_slot(left.slot()), Mixed::of_slot(right.slot())) {
        (Mixed::Null, Mixed::Null) => Ordering::Equal,
        (Mixed::Null, _) => Ordering::Less,
        (_, Mixed::Null) => Ordering::Greater,
        (Mixed::Int(left), Mixed::Int(right)) => left.cmp(&right),
        (Mixed::Float(left), Mixed::Float(right)) => floats(&left, &right),
        (Mixed::String(left), Mixed::String(right)) => texts(&left, &right),
        _ => unreachable!("the keys of one sort are of one type"),
    }
}

list_sorted! {
    sharp_list_sorted_words_by_nullables i64, Held, nullable;
    sharp_list_sorted_bytes_by_nullables bool, Held, nullable;
    sharp_list_sorted_references_by_nullables Reference, Held, nullable;
    sharp_list_sorted_mixed_by_nullables Held, Held, nullable;
}

/// The functions that give a `List`'s values in the order of the `string`s beside them.
macro_rules! list_sorted_by_texts {
    ($($symbol:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(
            values: ManuallyDrop<List<$element>>,
            keys: ManuallyDrop<List<Text>>,
            descending: bool,
        ) -> List<$element> {
            List::new(placed(&values, list::order_of_texts(&keys, descending)))
        }
    )* };
}

list_sorted_by_texts! {
    sharp_list_sorted_mixed_by_texts Held,
    sharp_list_sorted_words_by_texts i64,
    sharp_list_sorted_bytes_by_texts bool,
    sharp_list_sorted_references_by_texts Reference,
}

/// The functions that change a `List`. Compiled code asks each only for an index the list has.
macro_rules! list_changes {
    ($($element:ty: $clear:ident $remove_at:ident $insert:ident $extend:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $clear(list: &mut List<$element>) {
            list.change(Vec::clear);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $remove_at(list: &mut List<$element>, index: usize) -> $element {
            list.remove(index)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $insert(list: &mut List<$element>, index: usize, value: ManuallyDrop<$element>) -> bool {
            let value = <$element>::clone(&value);
            list.insert(index, value);

            true
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $extend(list: &mut List<$element>, more: ManuallyDrop<List<$element>>) {
            list.extend(&more);
        }
    )* };
}

list_changes! {
    i64: sharp_list_clear_words sharp_list_remove_at_words sharp_list_insert_words sharp_list_extend_words,
    bool: sharp_list_clear_bytes sharp_list_remove_at_bytes sharp_list_insert_bytes sharp_list_extend_bytes,
    Reference: sharp_list_clear_references sharp_list_remove_at_references sharp_list_insert_references
        sharp_list_extend_references,
}

/// The functions that write one value of a `List` and give the one it held, take a run of a `List`'s values, and cut
/// it into runs, each in a new `List`. The compiled code checks the index, the range and the size.
macro_rules! list_runs {
    ($($element:ty: $set:ident $slice:ident $chunk:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $set(list: &mut List<$element>, index: usize, value: ManuallyDrop<$element>) -> $element {
            let value = <$element>::clone(&value);
            list.replace(index, value)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $slice(values: ManuallyDrop<List<$element>>, start: usize, length: usize) -> List<$element> {
            List::new(values[start..start + length].to_vec())
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $chunk(values: ManuallyDrop<List<$element>>, size: usize) -> List<List<$element>> {
            List::new(values.chunks(size).map(|run| List::new(run.to_vec())).collect())
        }
    )* };
}

list_runs! {
    i64: sharp_list_set_words sharp_list_slice_words sharp_list_chunk_words,
    bool: sharp_list_set_bytes sharp_list_slice_bytes sharp_list_chunk_bytes,
    Reference: sharp_list_set_references sharp_list_slice_references sharp_list_chunk_references,
}

/// The functions that remove the first value of a `List` that equals one, and say whether it held one.
macro_rules! list_remove {
    ($($symbol:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(list: &mut List<$element>, value: $element) -> bool {
            let found = list.iter().position(|held| *held == value);
            found.map(|at| list.remove(at)).is_some()
        }
    )* };
}

list_remove! {
    sharp_list_remove_int i64,
    sharp_list_remove_float f64,
    sharp_list_remove_bool bool,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_remove_text(list: &mut List<Text>, value: ManuallyDrop<Text>) -> bool {
    let found = list.iter().position(|held| **held == **value);
    found.map(|at| list.remove(at)).is_some()
}

/// The next line of the open file as UTF-8, with no line end, or null at the end.
///
/// # Safety
///
/// `handle` points at a value of any type as compiled code holds it, which keeps its holder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_next_line(handle: *const crate::value::Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    let handle = Mixed::of_slot(unsafe { &*handle });
    let Mixed::Resource(file) = handle else {
        return None;
    };
    let read = |file: &mut crate::stream::Stream| {
        let line = file.next_line()?;
        let ending = line.iter().rev().take_while(|&&byte| matches!(byte, b'\r' | b'\n')).count();

        Some(Text::of_part(&line[..line.len() - ending]))
    };

    Some(utf8(&file.with(read)??))
}

/// `Internal.text`: `bytes` as UTF-8, each maximal sequence that is not UTF-8 replaced by U+FFFD.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_of_bytes(bytes: ManuallyDrop<Text>) -> Text {
    utf8(&bytes)
}

fn utf8(bytes: &Text) -> Text {
    if crate::value::Chars::utf8(bytes).is_some() {
        return bytes.clone();
    }

    Text::new(String::from_utf8_lossy(bytes).into_owned().into_bytes())
}

#[cfg(test)]
mod tests {
    use std::mem::ManuallyDrop;

    use super::text::sharp_cookie_values;
    use crate::mixed::Mixed;
    use crate::value::Key;
    use crate::value::Text;

    /// The value of the cookie `name` of the `header`.
    fn cookie(header: &[u8], name: &[u8]) -> Option<Vec<u8>> {
        let cookies = sharp_cookie_values(ManuallyDrop::new(Text::new(header.to_vec())));
        let value = Mixed::of_slot(cookies.find(&Key::Text(Text::new(name.to_vec())))?);

        if let Mixed::String(value) = value { Some(value.to_vec()) } else { None }
    }

    #[test]
    fn a_header_that_is_no_utf8_gives_its_other_cookies() {
        let header = b"a=1; \x80b=2; c=\xFF3;\td=%41\t;e; =5;a=6";
        assert_eq!(cookie(header, b"a").as_deref(), Some(&b"1"[..]));
        assert_eq!(cookie(header, b"d").as_deref(), Some(&b"A"[..]));
        assert_eq!(cookie(header, b"e"), None);
        assert_eq!(cookie(header, b""), None);
    }
}
