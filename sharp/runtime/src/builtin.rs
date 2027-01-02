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
use crate::decimal;
use crate::decimal::Decimal;
use crate::decimal::Number;
use crate::file;
use crate::hash;
use crate::math;
use crate::mixed::Mixed;
use crate::number;
use crate::ordered::Ranked;
use crate::ordered::SHORT;
use crate::ordered::ranked;
use crate::ordered::sort_short;
use crate::ordered::words_by_ints;
use crate::process;
use crate::string;
use crate::url;
use crate::value::FieldList;
use crate::value::Held;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;
use crate::value::push_int;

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
    sharp_hash_sha256 hash::sha256,
    sharp_hash_sha512 hash::sha512,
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

/// The number the text is, where it has few digits.
#[inline]
fn few(text: &Text) -> Option<Decimal> {
    if let Some(few) = text.few() {
        return Some(few);
    }
    match text.number() {
        Some(Number::Few(few)) => Some(*few),
        Some(Number::Many(..)) => None,
        None => Decimal::read(text),
    }
}

/// Calls `of` with two numbers of any size.
fn of_any<T>(first: &Text, second: &Text, of: impl Fn(&Number, &Number) -> Option<T>) -> Option<T> {
    let (one, other);
    let first = match first.number() {
        Some(held) => held,
        None => {
            one = number_of(first)?;
            &one
        }
    };
    let second = match second.number() {
        Some(held) => held,
        None => {
            other = number_of(second)?;
            &other
        }
    };

    of(first, second)
}

/// The number of a text that holds few digits, or that reads as one.
#[inline]
fn number_of(text: &Text) -> Option<Number> {
    text.few().map(Number::Few).or_else(|| Number::read(text))
}

/// The decimals of a number.
fn scale_of(number: &Text) -> i64 {
    if let Some(scale) = number.few().map(Decimal::scale).or_else(|| number.number().map(Number::scale)) {
        return i64::from(scale);
    }

    memchr::memchr(b'.', number).map_or(0, |point| i64::try_from(number.len() - point - 1).unwrap_or(i64::MAX))
}

/// The number of a text that is written as bcmath writes one, or null.
fn canonical(text: &Text) -> Option<Text> {
    if text.holds_number() {
        return Some(text.clone());
    }
    if let Some(few) = Decimal::read_canonical(text) {
        return Some(Text::of_number(Number::Few(few)));
    }
    if !decimal::is_canonical(text) {
        return None;
    }

    // Each use of the number would read the digits again.
    Some(Number::read(text).map_or_else(|| text.clone(), Text::of_number))
}

/// The answer of a `BcMath\Number`, which compiled code holds as its canonical text, or null where it throws.
fn number(answer: Result<Vec<u8>, bcmath::Refused>) -> Option<Text> {
    answer.ok().map(Text::new)
}

/// What `of` gives for two numbers of few digits, where both are and it answers.
#[inline]
fn of_few<T>(first: &Text, second: &Text, of: impl Fn(Decimal, Decimal) -> Option<T>) -> Option<T> {
    of(few(first)?, few(second)?)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_bccomp(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> i64 {
    if scale >= scale_of(&first).max(scale_of(&second))
        && let Some(order) = of_few(&first, &second, Decimal::order)
    {
        return order as i64;
    }

    bcmath::bccomp(&first, &second, scale).unwrap_or_default()
}

/// PHP's `base_convert` of a number written in `from`, which it gives in `to`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_base_convert(number: ManuallyDrop<Text>, from: i64, to: i64) -> Text {
    Text::new(math::base_convert(&number, from, to, &mut |_| {}).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_new(text: ManuallyDrop<Text>) -> Option<Text> {
    canonical(&text).or_else(|| number(bcmath::number(&text)))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_of_int(value: i64) -> Text {
    Text::of_number(Number::of(value))
}

/// [`canonical`] of the text.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_of(text: ManuallyDrop<Text>) -> Option<Text> {
    canonical(&text)
}

/// The text of a number with its digits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_written(number: ManuallyDrop<Text>) -> Text {
    number.digits()
}

/// Whether the text is written as bcmath writes a number, and an integer where only one will do.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_is(text: ManuallyDrop<Text>, whole: bool) -> bool {
    decimal::is_canonical(&text) && !(whole && text.contains(&b'.'))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_scale(value: ManuallyDrop<Text>) -> i64 {
    scale_of(&value)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_add(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    if let Some(found) = of_few(&first, &second, Decimal::plus) {
        return Some(Text::of_number(Number::Few(found)));
    }

    of_any(&first, &second, |one, other| Some(Text::of_number(one.plus(other))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_sub(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    if let Some(found) = of_few(&first, &second, Decimal::minus) {
        return Some(Text::of_number(Number::Few(found)));
    }

    of_any(&first, &second, |one, other| Some(Text::of_number(one.minus(other))))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_mul(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> Option<Text> {
    if let Some(found) = of_few(&first, &second, Decimal::times) {
        return Some(Text::of_number(Number::Few(found)));
    }

    of_any(&first, &second, |one, other| one.times(other).map(Text::of_number))
}

/// Null on a divisor of zero.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_div(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> Option<Text> {
    if let Ok(scale) = u32::try_from(scale)
        && let Some(found) = of_few(&first, &second, |first, second| first.over(second, scale))
    {
        return Some(Text::of_number(Number::Few(found)));
    }
    if let Ok(scale) = u32::try_from(scale) {
        return of_any(&first, &second, |one, other| one.over(other, scale).map(Text::of_number));
    }

    number(bcmath::bcdiv(&first.digits(), &second.digits(), scale))
}

/// Null on a divisor of zero. A `scale` below zero is one the call leaves out.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_mod(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> Option<Text> {
    let most = scale_of(&first).max(scale_of(&second));
    let scale = if scale < 0 { most } else { scale };
    if scale == most {
        if let Some(found) = of_few(&first, &second, Decimal::rest) {
            return Some(Text::of_number(Number::Few(found)));
        }

        return of_any(&first, &second, |one, other| one.rest(other).map(Text::of_number));
    }

    number(bcmath::bcmod(&first.digits(), &second.digits(), scale))
}

/// A `scale` below zero is one the call leaves out, of a positive `exponent`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_pow(base: ManuallyDrop<Text>, exponent: i64, scale: i64) -> Option<Text> {
    let scale = if scale < 0 { scale_of(&base).saturating_mul(exponent) } else { scale };

    number(bcmath::bcpow(&base.digits(), exponent.to_string().as_bytes(), scale))
}

/// `mode` is the case of PHP's `RoundingMode` in the order [`math::RoundingMode`] lists them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_round(value: ManuallyDrop<Text>, precision: i64, mode: i64) -> Option<Text> {
    let mode = math::RoundingMode::of(mode);
    if let Ok(scale) = u32::try_from(precision)
        && let Some(found) = few(&value).and_then(|value| value.round(scale, mode))
    {
        return Some(Text::of_number(Number::Few(found)));
    }

    number(bcmath::bcround_by(&value.digits(), precision, mode))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_compare(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> i64 {
    if let Some(order) = of_few(&first, &second, Decimal::order) {
        return order as i64;
    }

    of_any(&first, &second, |one, other| Some(one.order(other) as i64)).unwrap_or_default()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_is_numeric(text: ManuallyDrop<Text>) -> bool {
    decimal::is_canonical(&text) || number::is_numeric(&text)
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
    sharp_hash_equals hash::hash_equals,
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
    use std::ops::Range;

    use crate::Scalar;
    use crate::Warn;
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
    use crate::mbstring;
    use crate::mixed::Mixed;
    use crate::mixed::numeric_order;
    use crate::names::Words;
    use crate::network;
    use crate::normalizer;
    use crate::number;
    use crate::pack;
    use crate::pcre;
    use crate::secret;
    use crate::secret::Refusal;
    use crate::string;
    use crate::value::Key;
    use crate::value::Keyed;
    use crate::value::List;
    use crate::value::Slot;
    use crate::value::Text;
    use crate::value::places;

    type Taken = ManuallyDrop<Text>;

    thread_local! {
        /// Why the last `sharp_json_encode` or `sharp_json_decode` of the thread gave nothing.
        static JSON_FAILURE: Cell<Option<JsonError>> = const { Cell::new(None) };
    }

    /// PHP's `<=>` of two values: -1, 0 or 1.
    ///
    /// # Safety
    ///
    /// Each points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_compare(first: *const Slot, second: *const Slot) -> i64 {
        // SAFETY: the caller's contract above.
        let first = Mixed::of_slot(unsafe { &*first });
        // SAFETY: the caller's contract above.
        let second = Mixed::of_slot(unsafe { &*second });

        first.compare(&second) as i64
    }

    /// The same of two `string`s, of which two that are numbers compare as those.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_order(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>) -> i64 {
        numeric_order(&first, &second).unwrap_or_else(|| string::ordered(&first, &second)) as i64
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

    /// The text a `Hashed` hashes: a string as it is, as other systems hash a password, and any other value's stored
    /// text, or null where JSON can't hold it, as `sharp_json_encode` gives.
    ///
    /// # Safety
    ///
    /// `value` points at a value of any type as compiled code holds it, which keeps its holder.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn sharp_hashed_text(value: *const Slot, flags: i64) -> Option<Text> {
        // SAFETY: the caller's contract above.
        match Mixed::of_slot(unsafe { &*value }) {
            Mixed::String(text) => Some(text),
            // SAFETY: the caller's contract above.
            _ => unsafe { sharp_json_encode(value, flags, 0) },
        }
    }

    /// `Internal.hashValue`: the Argon2id hash of a `Hashed` value's text.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_hash_value(stored: Taken) -> Text {
        Text::new(hash::password_hash(&stored).into_bytes())
    }

    /// `Internal.verifyHash`: whether `hashed` is the hash of the text `stored`.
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

    fn texts<'text>(parts: impl IntoIterator<Item = &'text [u8]>) -> List<Text> {
        List::new(parts.into_iter().map(Text::of).collect())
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
    pub extern "C" fn sharp_zone_has_rules(name: Taken) -> bool {
        crate::date::zone_of(&name, 0).is_some_and(|zone| zone.rules)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_zone_is_in_database(name: Taken) -> bool {
        crate::date::timezone_identifiers_list(true).iter().any(|known| known.as_bytes() == &**name)
            && sharp_zone_has_rules(name)
    }

    /// Whether the encoding is UTF-8 and each character of the text is one byte, so its places are those of its bytes.
    #[inline]
    fn one_byte_each(text: &Text, encoding: &Text) -> bool {
        **encoding == *b"UTF-8" && text.has_one_byte_each()
    }

    /// Whether the encoding is UTF-8 and the text is of that.
    fn is_utf8(text: &Text, encoding: &Text) -> bool {
        **encoding == *b"UTF-8" && crate::value::Chars::utf8(text).is_some()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strlen(text: Taken, encoding: Taken) -> i64 {
        if one_byte_each(&text, &encoding) {
            return text.len() as i64;
        }
        if is_utf8(&text, &encoding) {
            return places::characters(&text) as i64;
        }

        quietly(|warn| mbstring::mb_strlen::<[u8]>(&text, Some(&encoding), warn)).unwrap_or_default()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_substr(text: Taken, start: i64, count: i64, encoding: Taken) -> Text {
        if one_byte_each(&text, &encoding) {
            return text.part(string::substr(&text, start, Some(count)));
        }
        if let (Ok(start), Ok(count)) = (usize::try_from(start), usize::try_from(count))
            && is_utf8(&text, &encoding)
        {
            return places::part(&text, start, count);
        }

        Text::new(
            quietly(|warn| mbstring::mb_substr(&text[..], start, Some(count), Some(&encoding), warn))
                .unwrap_or_default(),
        )
    }

    /// The position PHP gives, or -1 where it gives `false`.
    macro_rules! positions {
        ($($symbol:ident $function:ident |$given:ident| $bytes:expr, $wide:expr,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, needle: Taken, offset: i64, encoding: Taken) -> i64 {
                if one_byte_each(&text, &encoding) && crate::value::Chars::utf8(&*needle).is_some() {
                    let $given = offset;
                    if let Some(found) = $bytes(&text, &needle) {
                        return found;
                    }
                } else if is_utf8(&text, &encoding)
                    && crate::value::Chars::utf8(&*needle).is_some()
                    && let Some(found) = $wide(&text, &needle, offset)
                {
                    return found;
                }
                let found = quietly(|warn| mbstring::$function(&text[..], &needle, offset, Some(&encoding), warn));

                found.ok().flatten().unwrap_or(-1)
            }
        )* };
    }

    positions! {
        sharp_mb_strpos mb_strpos |offset| |text: &[u8], needle: &[u8]| {
            Some(string::strpos(text, needle, offset).ok().flatten().unwrap_or(-1))
        }, |text: &Text, needle: &[u8], offset: i64| {
            let start = usize::try_from(offset).ok().filter(|start| *start <= places::characters(text))?;

            (!needle.is_empty()).then(|| places::first(text, needle, start).map_or(-1, |found| found as i64))
        },
        sharp_mb_strrpos mb_strrpos |offset| |text: &[u8], needle: &[u8]| {
            (offset == 0).then(|| string::strrpos(text, needle, 0).ok().flatten().unwrap_or(-1))
        }, |_: &Text, _: &[u8], _: i64| None,
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_convert_case(text: Taken, mode: i64, encoding: Taken) -> Text {
        let to = match mode {
            mbstring::MB_CASE_UPPER | mbstring::MB_CASE_UPPER_SIMPLE => Some(true),
            mbstring::MB_CASE_LOWER
            | mbstring::MB_CASE_LOWER_SIMPLE
            | mbstring::MB_CASE_FOLD
            | mbstring::MB_CASE_FOLD_SIMPLE => Some(false),
            _ => None,
        };
        if let Some(is_upper) = to
            && one_byte_each(&text, &encoding)
        {
            return text.in_case(is_upper);
        }

        Text::new(quietly(|warn| mbstring::mb_convert_case(&text[..], mode, Some(&encoding), warn)).unwrap_or_default())
    }

    macro_rules! trims {
        ($($symbol:ident $function:ident $start:literal $end:literal,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, characters: ManuallyDrop<Option<Text>>) -> Text {
                let have_one_byte_each = |text: &Text| text.has_one_byte_each();
                if text.has_one_byte_each() && characters.as_ref().is_none_or(have_one_byte_each) {
                    let goes = |byte: &u8| match &*characters {
                        Some(characters) => characters.contains(byte),
                        None => matches!(byte, b' ' | b'\t'..=b'\r' | 0),
                    };
                    let start = if $start { text.iter().position(|byte| !goes(byte)) } else { Some(0) };
                    let end = if $end { text.iter().rposition(|byte| !goes(byte)) } else { text.len().checked_sub(1) };

                    return match (start, end) {
                        (Some(start), Some(end)) => text.part(&text[start..=end]),
                        _ => Text::of(b""),
                    };
                }
                let characters = characters.as_ref().map(|characters| &**characters);

                Text::new(quietly(|warn| mbstring::$function(&text[..], characters, None, warn)).unwrap_or_default())
            }
        )* };
    }

    trims! {
        sharp_mb_trim mb_trim true true,
        sharp_mb_ltrim mb_ltrim true false,
        sharp_mb_rtrim mb_rtrim false true,
    }

    macro_rules! cased {
        ($($symbol:ident $function:ident $whole:expr,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, encoding: Taken) -> Text {
                if let Some(is_upper) = $whole
                    && one_byte_each(&text, &encoding)
                {
                    return text.in_case(is_upper);
                }

                Text::new(quietly(|warn| mbstring::$function(&text[..], Some(&encoding), warn)).unwrap_or_default())
            }
        )* };
    }

    cased! {
        sharp_mb_strtolower mb_strtolower Some(false),
        sharp_mb_strtoupper mb_strtoupper Some(true),
        sharp_mb_ucfirst mb_ucfirst None,
        sharp_mb_lcfirst mb_lcfirst None,
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_pad(text: Taken, width: i64, pad: Taken, side: i64, encoding: Taken) -> Text {
        if one_byte_each(&text, &encoding) {
            let missing = usize::try_from(width).unwrap_or_default().saturating_sub(text.len());
            if missing == 0 {
                return Text::clone(&text);
            }
            if let (&[pad], 0 | 1) = (&**pad, side)
                && pad.is_ascii()
            {
                return text.padded(pad, missing, side == 0);
            }
        }

        let padded = quietly(|warn| mbstring::mb_str_pad::<[u8]>(&text, width, &pad, side, Some(&encoding), warn));

        Text::new(padded.unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_split(text: Taken, length: i64, encoding: Taken) -> List<Text> {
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

    /// The code point of each character.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_code_points(text: Taken) -> List<i64> {
        List::new(if text.is_ascii() {
            text.iter().map(|&sign| i64::from(sign)).collect()
        } else {
            String::from_utf8_lossy(&text).chars().map(|sign| i64::from(u32::from(sign))).collect()
        })
    }

    /// [`sharp_code_points`] for a list whose `int`s are small.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_code_points_halves(text: Taken) -> List<i32> {
        List::new(if text.is_ascii() {
            text.iter().map(|&sign| i32::from(sign)).collect()
        } else {
            String::from_utf8_lossy(&text).chars().map(|sign| u32::from(sign).cast_signed()).collect()
        })
    }

    /// Each character as a text of its own.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_characters(text: Taken) -> List<Text> {
        if text.has_one_byte_each() {
            return List::new(text.iter().map(|byte| Text::of_byte(*byte)).collect());
        }
        let signs = String::from_utf8_lossy(&text);

        List::new(signs.chars().map(|sign| Text::of(sign.encode_utf8(&mut [0; 4]).as_bytes())).collect())
    }

    /// The characters of the text, to be read by index with the two functions below.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_letters(text: Taken) -> Text {
        text.letters()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_letters_count(letters: Taken) -> i64 {
        letters.count_letters() as i64
    }

    /// The character at an index the letters have.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_letter(letters: Taken, index: i64) -> Text {
        letters.letter(index as usize)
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
        quietly(|warn| mbstring::mb_ord(&text[..], Some(&encoding), warn)).ok().flatten().unwrap_or(-1)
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

    /// PHP's `strspn` from `offset` to the end.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strspn(text: Taken, characters: Taken, offset: i64) -> i64 {
        string::strspn(&text, &characters, offset, None)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_strspn_first(text: Taken, characters: Taken) -> i64 {
        string::strspn(&text, &characters, 0, None)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_repeat(text: Taken, times: i64) -> Text {
        Text::new(string::str_repeat(&text, times).unwrap_or_default())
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
    pub extern "C" fn sharp_url_places(url: Taken) -> i64 {
        crate::url::places(&url).unwrap_or(-1)
    }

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
            Mixed::Int(value) => Text::new(value.to_string().into_bytes()),
            Mixed::Float(value) => Text::new(number::float_text(value, Some(14))),
            Mixed::String(value) => value,
            _ => unreachable!("the checker takes a union of no other type here"),
        }
    }

    /// The text of a `float`, to 14 significant digits.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_float_to_text(value: f64) -> Text {
        Text::new(number::float_text(value, Some(14)))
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
        Text::new(quietly(|warn| html::htmlspecialchars(&text, 11, None, true, warn).into_owned()))
    }

    /// PHP's `htmlspecialchars_decode` with its default flags.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_html_unescape(text: Taken) -> Text {
        Text::new(html::htmlspecialchars_decode(&text, 11).into_owned())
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
        List::new(data.iter().map(|&byte| i64::from(byte)).collect())
    }

    /// [`sharp_byte_values`] for a list whose `int`s are small.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_byte_values_small(data: Taken) -> List<u8> {
        List::new(data.to_vec())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_byte_values_halves(data: Taken) -> List<i32> {
        List::new(data.iter().map(|&byte| i32::from(byte)).collect())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack_ints(format: Taken, values: ManuallyDrop<List<i64>>) -> Text {
        // PHP keeps the lowest eight bits of each.
        if **format == *b"C*" {
            return Text::new(values.iter().map(|&value| value as u8).collect());
        }

        packed(&format, &values)
    }

    /// [`sharp_pack_ints`] for a list whose `int`s are small.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack_ints_small(format: Taken, values: ManuallyDrop<List<u8>>) -> Text {
        if **format == *b"C*" { Text::of(&values) } else { packed(&format, &values) }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack_ints_halves(format: Taken, values: ManuallyDrop<List<i32>>) -> Text {
        packed(&format, &values)
    }

    fn packed<N>(format: &Text, values: &[N]) -> Text
    where
        N: Copy + Into<i64>,
    {
        let values: Vec<Scalar<'_>> = values.iter().map(|&value| Scalar::Int(value.into())).collect();

        Text::new(quietly(|warn| pack::pack(format, &values, warn)).unwrap_or_default())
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
        Text::joined(&separator, &pieces)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode_all(separator: Taken, text: Taken) -> List<Text> {
        sharp_explode(separator, text, i64::MAX)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode(separator: Taken, text: Taken, limit: i64) -> List<Text> {
        if let (&[byte], i64::MAX) = (&**separator, limit) {
            return List::new(text.cut(byte));
        }

        texts(string::explode(&separator, &text, limit).unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_replace(search: Taken, replace: Taken, subject: Taken) -> Text {
        /// The places that are kept from the look for them, so most texts are looked through once.
        const NEAR: usize = 32;
        if search.first().is_none_or(|first| string::lacks(*first, &subject)) {
            return Text::clone(&subject);
        }
        let mut near = [0; NEAR];
        let mut count = 0;
        let mut places = string::places(&search, &subject);
        for (place, at) in near.iter_mut().zip(places.by_ref()) {
            *place = at;
            count += 1;
        }
        if count == 0 {
            return Text::clone(&subject);
        }
        if let Some(next) = places.next().filter(|_| count == NEAR) {
            let first = near.into_iter().chain([next]);

            return replaced_at(&subject, first.chain(places), search.len(), &replace);
        }
        let length = subject.len() - count * search.len() + count * replace.len();
        let write = |start: *mut u8| {
            let (mut to, mut from) = (start, 0);
            let mut put = |piece: &[u8]| {
                // SAFETY: the pieces are as long together as the text that is made.
                unsafe { std::ptr::copy_nonoverlapping(piece.as_ptr(), to, piece.len()) };
                // SAFETY: as above.
                to = unsafe { to.add(piece.len()) };
            };
            for &at in &near[..count] {
                put(&subject[from..at]);
                put(&replace);
                from = at + search.len();
            }
            put(&subject[from..]);
        };

        // SAFETY: the pieces between the places and what stands at each fill the text.
        unsafe { Text::written(length, write) }
    }

    /// The text with the replacement for the `length` bytes at each of many places.
    fn replaced_at(text: &[u8], places: impl Iterator<Item = usize>, length: usize, replacement: &[u8]) -> Text {
        let mut replaced = Vec::with_capacity(text.len());
        let mut from = 0;
        for at in places {
            replaced.extend_from_slice(&text[from..at]);
            replaced.extend_from_slice(replacement);
            from = at + length;
        }
        replaced.extend_from_slice(&text[from..]);

        Text::new(replaced)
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
        let found = quietly(|warn| pcre::preg_match(&pattern, &subject, warn).map(|found| found.is_some()));

        found.map_or(-1, i64::from)
    }

    thread_local! {
        /// What the thread's last `sharp_preg_match_groups` or `sharp_preg_match_sets` matched, until it is taken.
        static GROUPS: Cell<Option<Keyed>> = const { Cell::new(None) };
        static SETS: Cell<Option<List<Keyed>>> = const { Cell::new(None) };
    }

    /// A match as PHP's `$matches` holds it: each group under its name and its number, then the last `(*MARK)` passed.
    fn matched(found: &pcre::Matches<'_>) -> Keyed {
        let text = |bytes: &[u8]| Mixed::String(Text::of(bytes)).into_slot();
        let mut groups = Keyed::new(true);
        for (number, group) in (0..).zip(&found.groups) {
            let value = group.value.unwrap_or_default();
            if let Some(name) = &group.name {
                let name = Key::Text(Text::of(name));
                // Where two groups share a name, an unmatched one leaves the name's earlier value.
                if group.value.is_some() || groups.find(&name).is_none() {
                    groups.put(name, text(value));
                }
            }
            groups.put(Key::Word(number), text(value));
        }
        if let Some(mark) = &found.mark {
            groups.put(Key::Text(Text::new(b"MARK".to_vec())), text(mark));
        }

        groups
    }

    /// `preg_match` with its `$matches`, which `sharp_preg_matched` gives: 1 or 0, or -1 where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_match_groups(pattern: Taken, subject: Taken) -> i64 {
        let found = quietly(|warn| pcre::preg_match(&pattern, &subject, warn));
        let groups = found.as_ref().ok().and_then(Option::as_ref);
        GROUPS.set(Some(groups.map_or_else(|| Keyed::new(true), matched)));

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
        let found = quietly(|warn| pcre::preg_match_all(&pattern, &subject, warn, |found| matched(&found)));
        let count = found.as_ref().map_or(-1, |found| i64::try_from(found.len()).unwrap_or(i64::MAX));
        SETS.set(Some(List::new(found.unwrap_or_default())));

        count
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_sets() -> List<Keyed> {
        SETS.take().unwrap_or_else(|| List::new(Vec::new()))
    }

    thread_local! {
        /// Where the thread's last `sharp_preg_match_places` found each match, until it is taken.
        static PLACES: Cell<Option<Text>> = const { Cell::new(None) };
    }

    /// How many bytes a number of the places takes: a place in a text of a terabyte at most.
    const WIDE: usize = 5;

    /// A place that is none, which no text reaches.
    const NOWHERE: u64 = (1 << (WIDE * 8)) - 1;

    fn put_number(places: &mut Vec<u8>, number: usize) {
        let number = (number as u64).min(NOWHERE);
        places.extend((0..WIDE).map(|byte| (number >> (byte * 8)) as u8));
    }

    /// The number at the byte of the places.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_number(places: Taken, at: i64) -> i64 {
        number_at(&places, at as usize) as i64
    }

    fn number_at(places: &Text, at: usize) -> usize {
        places
            .get(at..at + WIDE)
            .unwrap_or_default()
            .iter()
            .rev()
            .fold(0, |number, &byte| (number << 8) | usize::from(byte))
    }

    /// [`sharp_preg_match_sets`], which gives where each match is through `sharp_preg_places`: how many groups it has,
    /// where each starts and ends, how many bytes the name of its mark has, and the name.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_match_places(pattern: Taken, subject: Taken) -> i64 {
        let (mut places, mut count) = (Vec::new(), 0);
        let found = quietly(|warn| {
            pcre::preg_match_places(&pattern, &subject, warn, |offsets, mark| {
                put_number(&mut places, offsets.len() / 2);
                for &at in offsets {
                    put_number(&mut places, at);
                }
                put_number(&mut places, mark.as_ref().map_or(usize::MAX, Vec::len));
                places.extend(mark.unwrap_or_default());
                count += 1;
            })
        });
        PLACES.set(Some(Text::new(places)));

        found.map_or(-1, |()| count)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_places() -> Text {
        PLACES.take().unwrap_or_else(|| Text::new(Vec::new()))
    }

    /// Where the name of the mark stands of the match whose numbers start at `at`, if it has one, and where the next
    /// match starts.
    fn mark_at(places: &Text, at: usize) -> (Option<Range<usize>>, usize) {
        let named = at + WIDE * (1 + number_at(places, at) * 2);
        let (length, start) = (number_at(places, named), named + WIDE);
        if length as u64 == NOWHERE { (None, start) } else { (Some(start..start + length), start + length) }
    }

    /// Where the numbers of the next match start after those at `at`, or of the first one after -1, and -1 after the last.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_place_after(places: Taken, at: i64) -> i64 {
        let next = usize::try_from(at).map_or(0, |at| mark_at(&places, at).1);

        if next < places.len() { next as i64 } else { -1 }
    }

    /// The match whose numbers start at `at`, as [`matched`] gives it.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_set_of(places: Taken, pattern: Taken, subject: Taken, at: i64) -> Keyed {
        let at = at as usize;
        let names = pcre::preg_groups(&pattern);
        let groups = (0..number_at(&places, at)).map(|number| {
            let [start, end] = [1, 2].map(|end| number_at(&places, at + WIDE * (number * 2 + end)));

            pcre::Group { name: names.get(number).cloned().flatten(), value: subject.get(start..end) }
        });
        let mark = mark_at(&places, at).0.and_then(|name| places.get(name)).map(<[u8]>::to_vec);

        matched(&pcre::Matches { groups: groups.collect(), mark })
    }

    /// [`sharp_preg_split`], which gives where each part starts and ends.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_split_places(pattern: Taken, subject: Taken) -> Option<Text> {
        let mut places = Vec::new();
        let start = subject.as_ptr().addr();
        let found = quietly(|warn| {
            pcre::preg_split_each(&pattern, &subject, warn, |part| {
                let at = part.as_ptr().addr() - start;
                put_number(&mut places, at);
                put_number(&mut places, at + part.len());
            })
        });

        found.ok().map(|()| Text::new(places))
    }

    /// The parts, or null where PHP gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_split(pattern: Taken, subject: Taken) -> Option<List<Text>> {
        let parts = quietly(|warn| pcre::preg_split(&pattern, &subject, warn));

        parts.ok().map(texts)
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
            .map(|(text, _)| replaced_text(&subject, text))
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

        replaced.map(|(text, _)| replaced_text(&subject, text))
    }

    /// The text a replace gave, which is the subject where the pattern matched nothing.
    fn replaced_text(subject: &Text, text: Cow<'_, [u8]>) -> Text {
        match text {
            Cow::Borrowed(_) => subject.clone(),
            Cow::Owned(text) => Text::new(text),
        }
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
        let fields = csv::str_getcsv(&text, delimiter, enclosure, first(&escape));

        List::new(fields.into_iter().map(|field| Text::new(field.unwrap_or_default())).collect())
    }

    #[cfg(test)]
    mod tests {
        use std::mem::ManuallyDrop;

        use super::sharp_str_replace;
        use crate::value::Text;

        #[test]
        fn a_text_is_replaced_at_each_place_it_stands() {
            let held = |text: &str| ManuallyDrop::new(Text::new(text.as_bytes().to_vec()));
            for gap in [0, 1, 5, 31, 32, 33, 70] {
                for count in [0, 1, 2, 31, 32, 33, 34, 100] {
                    for (search, replacement) in
                        [("ab", "c"), ("ab", ""), ("x", "long one"), ("abcabd", "abc"), ("-a", "--a")]
                    {
                        let subject = [&*format!("{}{search}", "-a".repeat(gap)).repeat(count), "abcab"].concat();
                        let replaced = sharp_str_replace(held(search), held(replacement), held(&subject));
                        assert_eq!(
                            &*replaced,
                            subject.replace(search, replacement).as_bytes(),
                            "{search} {gap} {count}"
                        );
                    }
                }
            }
        }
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
    List::new(arguments().iter().map(|argument| Text::new(argument.clone())).collect())
}

/// Whether the first argument names the program file, as `sharp run` is given one. The program then reads the arguments
/// after that name as its own, behind the path the process started by.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_program_is(file: ManuallyDrop<Text>) -> bool {
    let started = started_with();
    let Some(named) = started.get(1) else {
        return false;
    };
    let wanted: &[u8] = &file;
    let given = named.strip_prefix(b"./").unwrap_or(named);
    let same = given == wanted || given.strip_suffix(wanted).is_some_and(|folder| folder.ends_with(b"/"));
    if same {
        let rest = started.iter().take(1).chain(started.iter().skip(2)).cloned().collect();
        keep_script_arguments(rest);
    }

    same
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

/// `Internal.activity`: 0, since no step runs in a native build, whose `Steps` is not compiled yet.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_activity() -> i64 {
    0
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

/// Where the first value that equals the one given stands.
fn place_of(values: &[i64], wanted: i64) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    if values.len() > 64 && is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has what the function is built for.
        return unsafe { place_with_avx2(values, wanted) };
    }

    place_in_runs(values, wanted)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn place_with_avx2(values: &[i64], wanted: i64) -> Option<usize> {
    place_in_runs(values, wanted)
}

#[inline(always)]
fn place_in_runs(values: &[i64], wanted: i64) -> Option<usize> {
    let mut runs = values.chunks_exact(16);
    // Each of a run is compared with no jump, so the processor does so at once.
    let at = runs.by_ref().position(|run| run.iter().filter(|value| **value == wanted).count() > 0);
    let start = at.map_or(values.len() - runs.remainder().len(), |at| at * 16);

    values[start..].iter().position(|value| *value == wanted).map(|at| start + at)
}

/// Where the first value of the `List` that equals the one given stands, or -1.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_place_of_int(values: ManuallyDrop<List<i64>>, wanted: i64) -> i64 {
    place_of(&values, wanted).map_or(-1, |at| at as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_has_int(values: ManuallyDrop<List<i64>>, wanted: i64) -> bool {
    place_of(&values, wanted).is_some()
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
    sharp_list_has_float f64,
    sharp_list_has_bool bool,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_has_text(values: ManuallyDrop<List<Text>>, value: ManuallyDrop<Text>) -> bool {
    values.iter().any(|held| held.same(&value))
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
    sharp_list_reversed_small u8,
    sharp_list_reversed_halves i32,
    sharp_list_reversed_references Reference,
}

fn floats(left: &f64, right: &f64) -> Ordering {
    left.partial_cmp(right).unwrap_or(Ordering::Equal)
}

fn texts(left: &Text, right: &Text) -> Ordering {
    crate::string::ordered(left, right)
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

/// The place of each key in the order of the keys, as `compare` orders them. Equal keys keep their order.
fn order_by<K>(keys: &[K], descending: bool, compare: impl Fn(&K, &K) -> Ordering) -> Vec<usize> {
    let mut order: Vec<(&K, usize)> = keys.iter().zip(0..).collect();
    order.sort_by(|(left, _), (right, _)| if descending { compare(right, left) } else { compare(left, right) });

    order.into_iter().map(|(_, at)| at).collect()
}

/// The place of each key in the order of the keys, which are texts. Equal keys keep their order.
///
/// Most texts differ in their first bytes, which are compared as one number beside each key, with no look at the text.
fn order_of_texts(keys: &[Text], descending: bool) -> Vec<usize> {
    let mut order: Vec<(u64, usize)> = keys.iter().map(Text::first_bytes).zip(0..).collect();
    let compare = |(one, left): &(u64, usize), (other, right): &(u64, usize)| {
        one.cmp(other).then_with(|| texts(&keys[*left], &keys[*right]))
    };
    order.sort_by(|left, right| if descending { compare(right, left) } else { compare(left, right) });

    order.into_iter().map(|(_, at)| at).collect()
}

/// The place of each key in the order of the keys, which are numbers. Equal keys keep their order.
fn order_of<K>(keys: &[K], descending: bool) -> Vec<usize>
where
    K: Ranked,
{
    ranked(keys, descending).into_iter().map(|(_, at)| at as usize).collect()
}

/// The functions that give a `List` in the order of the keys beside its values. Each takes the holder of the list, so
/// one that nobody else reads changes in place.
macro_rules! list_sorted {
    ($($key:ty, $order:expr => $($symbol:ident $list:ty)*;)*) => { $( $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: $list, keys: List<$key>, descending: bool) -> $list {
            let order: fn(&[$key], bool) -> Vec<usize> = $order;
            let order = order(&keys, descending);
            // The keys may be the values.
            drop(keys);

            values.ordered(order)
        }
    )* )* };
}

list_sorted! {
    i64, order_of =>
        sharp_list_sorted_bytes_by_ints List<bool>
        sharp_list_sorted_references_by_ints List<Reference>
        sharp_list_sorted_mixed_by_ints List<Held>
        sharp_list_sorted_fields_by_ints FieldList;
    f64, order_of =>
        sharp_list_sorted_words_by_floats List<i64>
        sharp_list_sorted_bytes_by_floats List<bool>
        sharp_list_sorted_references_by_floats List<Reference>
        sharp_list_sorted_mixed_by_floats List<Held>
        sharp_list_sorted_fields_by_floats FieldList;
    Text, order_of_texts =>
        sharp_list_sorted_words_by_texts List<i64>
        sharp_list_sorted_bytes_by_texts List<bool>
        sharp_list_sorted_references_by_texts List<Reference>
        sharp_list_sorted_mixed_by_texts List<Held>
        sharp_list_sorted_fields_by_texts FieldList;
    Held, |keys, descending| order_by(keys, descending, nullable) =>
        sharp_list_sorted_words_by_nullables List<i64>
        sharp_list_sorted_bytes_by_nullables List<bool>
        sharp_list_sorted_references_by_nullables List<Reference>
        sharp_list_sorted_mixed_by_nullables List<Held>
        sharp_list_sorted_fields_by_nullables FieldList;
}

/// The `int`s, or the bits of the `float`s, in the order of the `int`s beside them, which move together.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_sorted_words_by_ints(values: List<i64>, keys: List<i64>, descending: bool) -> List<i64> {
    if values.len() <= SHORT && std::ptr::eq(&raw const *values, &raw const *keys) {
        drop(keys);
        let mut values = values;
        if values.len() > 1 {
            sort_short(values.written(), descending);
        }

        return values;
    }

    List::new(words_by_ints(&values, &keys, descending))
}

/// The functions that change a `List`. Compiled code asks each only for an index the list has.
macro_rules! list_changes {
    ($($element:ty: $clear:ident $take_out:ident $insert:ident $extend:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $clear(list: &mut List<$element>) {
            list.clear();
        }

        /// Has the values after the one at the index move to its place. The compiled code read it before, and holds it.
        #[unsafe(no_mangle)]
        pub extern "C" fn $take_out(list: ManuallyDrop<List<$element>>, index: usize) {
            let mut list = list;
            let _held = ManuallyDrop::new(list.take(index));
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $insert(list: &mut List<$element>, index: usize, value: ManuallyDrop<$element>) -> bool {
            let value = <$element>::clone(&value);
            list.insert(index, value);

            true
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $extend(list: &mut List<$element>, more: ManuallyDrop<List<$element>>) {
            list.change(|values| values.extend_from_slice(&more));
        }
    )* };
}

list_changes! {
    i64: sharp_list_clear_words sharp_list_take_out_words sharp_list_insert_words sharp_list_extend_words,
    bool: sharp_list_clear_bytes sharp_list_take_out_bytes sharp_list_insert_bytes sharp_list_extend_bytes,
    u8: sharp_list_clear_small sharp_list_take_out_small sharp_list_insert_small sharp_list_extend_small,
    i32: sharp_list_clear_halves sharp_list_take_out_halves sharp_list_insert_halves sharp_list_extend_halves,
    Reference: sharp_list_clear_references sharp_list_take_out_references sharp_list_insert_references
        sharp_list_extend_references,
}

/// The functions that give a run of a `List`'s values. The compiled code checks the range.
macro_rules! list_runs {
    ($($element:ty: $slice:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $slice(values: List<$element>, start: usize, length: usize) -> List<$element> {
            values.run(start, length)
        }
    )* };
}

list_runs! {
    i64: sharp_list_slice_words,
    bool: sharp_list_slice_bytes,
    u8: sharp_list_slice_small,
    i32: sharp_list_slice_halves,
    Reference: sharp_list_slice_references,
}

/// The functions that remove the first value of a `List` that equals one, and say whether it held one.
macro_rules! list_remove {
    ($($symbol:ident $element:ty,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(list: &mut List<$element>, value: $element) -> bool {
            let found = list.iter().position(|held| *held == value);
            found.map(|at| list.change(|values| values.remove(at))).is_some()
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
    found.map(|at| list.change(|values| values.remove(at))).is_some()
}

/// `Internal.text`: `bytes` as UTF-8, each maximal sequence that is not UTF-8 replaced by U+FFFD.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_of_bytes(bytes: ManuallyDrop<Text>) -> Text {
    if crate::value::Chars::utf8(&**bytes).is_some() {
        return Text::clone(&bytes);
    }
    Text::new(String::from_utf8_lossy(&bytes).into_owned().into_bytes())
}

/// An `int?` as compiled code holds it.
#[repr(C)]
pub struct MaybeInt {
    pub int: i64,
    pub there: bool,
}

/// The number of the digits, 18 at most, or none where a byte is no digit.
#[expect(clippy::little_endian_bytes, reason = "the first byte is in the lowest bits")]
fn few_digits(digits: &[u8]) -> Option<i64> {
    if let Some((before, last)) = digits.split_last_chunk::<8>() {
        return Some(few_digits(before)? * 100_000_000 + eight_digits(u64::from_le_bytes(*last))?);
    }

    digits.iter().try_fold(0, |number, byte| {
        let digit = byte.wrapping_sub(b'0');

        (digit <= 9).then(|| number * 10 + i64::from(digit))
    })
}

/// The `count` bytes at the start of the word, 8 at most, as those at its end, after zeros as digits.
#[inline(always)]
#[expect(clippy::little_endian_bytes, reason = "the first byte is in the lowest bits")]
fn ending(word: u64, count: usize) -> u64 {
    let zeros = u64::from_le_bytes(*b"00000000");

    match count {
        8.. => word,
        count => (word << (8 * (8 - count))) | (zeros >> (8 * count)),
    }
}

/// The number of the eight digits, of which the first is in the lowest byte, or none where a byte is no digit.
#[inline(always)]
fn eight_digits(word: u64) -> Option<i64> {
    const EACH: u64 = 0x0101_0101_0101_0101;
    let digits = word.wrapping_sub(EACH * 0x30);
    if (word.wrapping_add(EACH * 0x46) | digits) & (EACH * 0x80) != 0 {
        return None;
    }
    let pairs = (digits * 10 + (digits >> 8)) & 0x00ff_00ff_00ff_00ff;
    let fours = (pairs * 100 + (pairs >> 16)) & 0x0000_ffff_0000_ffff;

    Some(((fours * 10_000 + (fours >> 32)) & 0xffff_ffff) as i64)
}

/// The `int` that `text` writes in `radix`, from 2 to 36, after a sign or none, or null where it writes none or one that
/// is out of range.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_read(text: ManuallyDrop<Text>, radix: i64) -> MaybeInt {
    let none = MaybeInt { int: 0, there: false };
    let (below, digits) = match &**text {
        [b'-', digits @ ..] => (true, digits),
        [b'+', digits @ ..] | digits => (false, digits),
    };
    if digits.is_empty() {
        return none;
    }
    // Any so few digits in base ten fit.
    if radix == 10 && digits.len() <= 18 {
        let int = match text.only_word() {
            Some(word) => eight_digits(ending(word >> (8 * (text.len() - digits.len())), digits.len())),
            None => few_digits(digits),
        };

        return match int {
            Some(int) => MaybeInt { int: if below { -int } else { int }, there: true },
            None => none,
        };
    }
    // It counts down, since the smallest `int` has no counterpart above zero.
    let mut int = 0i64;
    for &byte in digits {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'z' => byte - b'a' + 10,
            b'A'..=b'Z' => byte - b'A' + 10,
            _ => return none,
        };
        let digit = i64::from(digit);
        if digit >= radix {
            return none;
        }
        let Some(next) = int.checked_mul(radix).and_then(|int| int.checked_sub(digit)) else {
            return none;
        };
        int = next;
    }
    if below {
        return MaybeInt { int, there: true };
    }

    int.checked_neg().map_or(none, |int| MaybeInt { int, there: true })
}

/// The `float` the text writes with no exponent, where the number of its digits and the power of ten under it are both
/// `float`s, so their quotient is rounded once (Clinger 1990).
#[expect(clippy::float_arithmetic, reason = "the quotient is the float the text writes")]
fn plain_float(text: &[u8]) -> Option<f64> {
    const TENS: [f64; 23] = [
        1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19,
        1e20, 1e21, 1e22,
    ];
    let (below, digits) = match text {
        [b'-', digits @ ..] => (true, digits),
        [b'+', digits @ ..] | digits => (false, digits),
    };
    // As many digits fit an `int` in any case.
    if digits.is_empty() || digits.len() > 19 {
        return None;
    }
    let (mut number, mut point) = (0u64, None);
    for (at, &byte) in digits.iter().enumerate() {
        match byte {
            b'0'..=b'9' => number = number * 10 + u64::from(byte - b'0'),
            b'.' if point.is_none() => point = Some(at),
            _ => return None,
        }
    }
    let places = point.map_or(0, |at| digits.len() - 1 - at);
    if number > 1 << f64::MANTISSA_DIGITS || point.is_some() && places == 0 {
        return None;
    }
    let float = number as f64 / TENS[places];

    Some(if below { -float } else { float })
}

/// The `float` that `text` writes in decimal, or `NaN` where it writes none or one that is out of range.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_float_read(text: ManuallyDrop<Text>) -> f64 {
    if let Some(float) = plain_float(&text) {
        return float;
    }
    if !is_float(&text) {
        return f64::NAN;
    }

    std::str::from_utf8(&text)
        .ok()
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|float| float.is_finite())
        .unwrap_or(f64::NAN)
}

fn unsigned(text: &[u8]) -> &[u8] {
    text.strip_prefix(b"-").or_else(|| text.strip_prefix(b"+")).unwrap_or(text)
}

/// How many digits the text starts with.
fn digits(text: &[u8]) -> usize {
    text.iter().take_while(|byte| byte.is_ascii_digit()).count()
}

/// Whether the text is an `int` in decimal of any size, after a sign or none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_is_written(text: ManuallyDrop<Text>) -> bool {
    let written = unsigned(&text);

    !written.is_empty() && digits(written) == written.len()
}

/// Whether the text is a number in decimal with no exponent, whose point stands between digits, after a sign or none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_is_written(text: ManuallyDrop<Text>) -> bool {
    let written = unsigned(&text);
    let whole = digits(written);
    let fraction = written[whole..].strip_prefix(b".");

    whole > 0 && fraction.map_or(whole == written.len(), |places| !places.is_empty() && digits(places) == places.len())
}

/// The sign and the digits in `radix`, from 2 to 36, that `text` is, without the zeros it starts with, or null where it
/// is something else.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_digits(text: ManuallyDrop<Text>, radix: i64) -> Option<Text> {
    let written = unsigned(&text);
    let is_digit = |byte: &u8| char::from(*byte).to_digit(36).is_some_and(|digit| i64::from(digit) < radix);
    if written.is_empty() || !written.iter().all(is_digit) {
        return None;
    }
    let zeros = written.iter().take_while(|byte| **byte == b'0').count().min(written.len() - 1);
    let sign = &text[..text.len() - written.len()];

    Some(Text::new([sign, &written[zeros..]].concat()))
}

/// Whether `text` writes a `float` in decimal, after a sign or none.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_float_is_written(text: ManuallyDrop<Text>) -> bool {
    is_float(&text)
}

fn is_float(text: &[u8]) -> bool {
    let unsigned = unsigned(text);
    let whole = digits(unsigned);
    let mut rest = &unsigned[whole..];
    let mut written = whole > 0;
    if let Some(fraction) = rest.strip_prefix(b".") {
        let places = digits(fraction);
        written = places > 0;
        rest = &fraction[places..];
    }
    if let Some(exponent) = rest.strip_prefix(b"e").or_else(|| rest.strip_prefix(b"E")) {
        let exponent = self::unsigned(exponent);
        let places = digits(exponent);
        written &= places > 0;
        rest = &exponent[places..];
    }

    written && rest.is_empty()
}

/// `Int.format`: the `int` with `separator` between each three digits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_format(value: i64, separator: ManuallyDrop<Text>) -> Text {
    let mut digits = Vec::with_capacity(20);
    push_int(&mut digits, value);
    let sign = usize::from(value < 0);
    let first = (digits.len() - sign - 1) % 3 + 1 + sign;
    let mut written = Vec::with_capacity(digits.len() + separator.len() * 6);
    written.extend_from_slice(&digits[..first]);
    for group in digits[first..].chunks_exact(3) {
        written.extend_from_slice(&separator);
        written.extend_from_slice(group);
    }

    Text::new(written)
}

/// `Int.toHex`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_hex(value: i64) -> Text {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut written = [0; 17];
    let mut start = written.len();
    let mut left = value.unsigned_abs();
    loop {
        start -= 1;
        written[start] = DIGITS[(left & 15) as usize];
        left >>= 4;
        if left == 0 {
            break;
        }
    }
    if value < 0 {
        start -= 1;
        written[start] = b'-';
    }

    Text::of(&written[start..])
}

/// `Date.padded`: the number with zeros before it, up to `width` digits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_padded(value: i64, width: i64) -> Text {
    if let 2..=8 = width
        && let Ok(mut left) = u32::try_from(value)
        && left < 10u32.pow(width as u32)
    {
        let mut word = 0u64;
        for _ in 0..width {
            word = (word << 8) | u64::from(u32::from(b'0') + left % 10);
            left /= 10;
        }
        // SAFETY: the word holds `width` digits, then zeros.
        return unsafe { Text::of_word(word, width as usize) };
    }
    let mut zeros = 0;
    while width - zeros > 1 && 10i64.checked_pow((width - zeros - 1) as u32).is_none_or(|least| value < least) {
        zeros += 1;
    }
    let mut written = Vec::with_capacity(24);
    written.resize(zeros as usize, b'0');
    push_int(&mut written, value);

    Text::of(&written)
}

/// `Digits.at`: the number that `count` digits from `start` write, or null where there are not as many.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_digits_at(text: ManuallyDrop<Text>, start: i64, count: i64) -> MaybeInt {
    let digits = text.get(start as usize..(start + count) as usize);
    let int = digits.and_then(|digits| {
        digits.iter().try_fold(0i64, |int, byte| {
            let digit = byte.wrapping_sub(b'0');

            (digit <= 9).then(|| int.wrapping_mul(10).wrapping_add(i64::from(digit)))
        })
    });

    MaybeInt { int: int.unwrap_or_default(), there: int.is_some() }
}

/// `Digits.from`: how many digits stand from `start` on.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_digits_from(text: ManuallyDrop<Text>, start: i64) -> i64 {
    let rest = text.get(start as usize..).unwrap_or_default();

    rest.iter().take_while(|byte| byte.is_ascii_digit()).count() as i64
}

/// `Digits.isMarked`: whether the byte at the place is the one of `mark`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_is_marked(text: ManuallyDrop<Text>, at: i64, mark: ManuallyDrop<Text>) -> bool {
    text.get(at as usize).is_some_and(|byte| mark.first() == Some(byte))
}
