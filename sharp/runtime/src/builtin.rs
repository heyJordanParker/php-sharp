//! PHP's functions as compiled code calls them, by C's calling convention. A `string` a function takes stays its
//! caller's.

use std::cmp::Ordering;
use std::ffi::CStr;
use std::ffi::c_char;
use std::mem::ManuallyDrop;
use std::os::unix::ffi::OsStringExt;
use std::sync::OnceLock;

use crate::base64;
use crate::bcmath;
use crate::bcmath::Few;
use crate::clock;
use crate::file;
use crate::hash;
use crate::math;
use crate::mixed::Mixed;
use crate::number;
use crate::process;
use crate::string;
use crate::url;
use crate::value;
use crate::value::Element;
use crate::value::Held;
use crate::value::Key;
use crate::value::Keyed;
use crate::value::List;
use crate::value::Reference;
use crate::value::Text;
use crate::value::Wide;
use crate::value::are_same;
pub(crate) use text::padded_before;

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
    sharp_strrev string::strrev,
    sharp_strtolower string::strtolower,
    sharp_strtoupper string::strtoupper,
    sharp_ucfirst string::ucfirst,
    sharp_urldecode url::urldecode,
    sharp_urlencode url::urlencode,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_equals(known: ManuallyDrop<Text>, given: ManuallyDrop<Text>) -> bool {
    hash::hash_equals(&known, &given)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_getmypid() -> i64 {
    process::getmypid()
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_sys_get_temp_dir() -> Text {
    Text::new(file::sys_get_temp_dir())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_path_is_dir(path: ManuallyDrop<Text>) -> bool {
    file::is_dir(&path)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_path_is_file(path: ManuallyDrop<Text>) -> bool {
    file::is_file(&path)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_hmac_sha256(data: ManuallyDrop<Text>, key: ManuallyDrop<Text>) -> Text {
    Text::new(hash::hmac_sha256(&data, &key))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_hash_hmac_sha512(data: ManuallyDrop<Text>, key: ManuallyDrop<Text>) -> Text {
    Text::new(hash::hmac_sha512(&data, &key))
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

#[unsafe(no_mangle)]
pub extern "C" fn sharp_bccomp(first: ManuallyDrop<Text>, second: ManuallyDrop<Text>, scale: i64) -> i64 {
    if let Some((one, two)) = Few::read(&first).zip(Few::read(&second))
        && one.fits(scale)
        && two.fits(scale)
        && let Some(order) = one.compare(two)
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

/// PHP's `number_format`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_number_format(
    value: f64,
    places: i64,
    point: ManuallyDrop<Text>,
    separator: ManuallyDrop<Text>,
) -> Text {
    let few = math::digits_of(value, places).and_then(|(negative, digits)| {
        math::written_number(negative, digits, places as usize, &point, &separator, Text::copied)
    });

    few.unwrap_or_else(|| Text::new(math::number_format(value, places, &point, &separator)))
}

/// An `int` with the separator between each three of its digits.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_format(value: i64, separator: ManuallyDrop<Text>) -> Text {
    math::written_number(value < 0, value.unsigned_abs(), 0, b"", &separator, Text::copied)
        .unwrap_or_else(|| Text::new(math::number_format_int(value, 0, b"", &separator)))
}

/// An `int?` as compiled code holds it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaybeInt {
    pub value: i64,
    pub there: bool,
}

/// The `int` that the digits of `radix`, from 2 to 36, write, after a `+` or a `-` or none. Null for any other text and
/// for a number past the ends of an `int`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_read(text: ManuallyDrop<Text>, radix: i64) -> MaybeInt {
    let found = number::whole(&text, radix as u32);

    MaybeInt { value: found.unwrap_or_default(), there: found.is_some() }
}

/// Whether the text matches the pattern the compiler worked the table out from, as src/llvm/patterned.rs of it says.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_matches(table: ManuallyDrop<Text>, text: ManuallyDrop<Text>) -> i64 {
    let [count, table @ ..] = &**table else {
        return 0;
    };
    let ((kinds, states), width) = (table.split_at(256), usize::from(*count) + 1);
    let mut state = 0;
    for &byte in &**text {
        state = usize::from(states[state * width + 1 + usize::from(kinds[usize::from(byte)])]);
    }

    states[state * width].into()
}

/// [`sharp_text_matches`] by the table of a pattern with few states, whose steps are shifts of a number.
#[expect(clippy::little_endian_bytes, reason = "the compiler writes the numbers so for every processor")]
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_matches_short(table: ManuallyDrop<Text>, text: ManuallyDrop<Text>) -> i64 {
    let Some((kinds, rows)) = table.split_at_checked(256) else {
        return 0;
    };
    let (rows, _) = rows.as_chunks::<8>();
    let [ends, rows @ ..] = rows else {
        return 0;
    };
    let mut state = 0u64;
    for &byte in &**text {
        state = u64::from_le_bytes(rows[usize::from(kinds[usize::from(byte)])]) >> (state & 63);
    }

    ((u64::from_le_bytes(*ends) >> (state & 63)) & 1).cast_signed()
}

/// Whether the text has characters and each is of the class, as a pattern writes it: 1 or 0, or null for a text that
/// is not UTF-8.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_is_each(text: ManuallyDrop<Text>, class: ManuallyDrop<Text>) -> MaybeInt {
    match crate::value::Chars::utf8(&*text) {
        Some(text) => MaybeInt { value: crate::letter::is_each(text, &class).into(), there: true },
        None => MaybeInt { value: 0, there: false },
    }
}

/// A `float` or null, as compiled code returns one.
#[repr(C)]
#[derive(Debug)]
pub struct MaybeFloat {
    pub value: f64,
    pub there: bool,
}

/// The `float` that digits with or without a point and an exponent write, after a `+` or a `-` or none. Null for any
/// other text and for a number past the ends of a `float`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_float_read(text: ManuallyDrop<Text>) -> MaybeFloat {
    let found = number::decimal(&text);

    MaybeFloat { value: found.unwrap_or_default(), there: found.is_some() }
}

/// The `int` with zeros before it, one for each digit it has fewer than `width`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_int_padded(value: i64, width: i64) -> Text {
    let mut held = itoa::Buffer::new();
    let written = held.format(value);
    let digits = if value < 0 { 1 } else { written.len() };
    let zeros = usize::try_from(width).unwrap_or(0).saturating_sub(digits);
    let mut text = [b'0'; 64];
    let Some(end) = text.get_mut(zeros..zeros + written.len()) else {
        return Text::new([&*vec![b'0'; zeros], written.as_bytes()].concat());
    };
    end.copy_from_slice(written.as_bytes());

    Text::copied(&text[..zeros + written.len()])
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_dechex(value: i64) -> Text {
    Text::new(math::dechex(value))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_time() -> i64 {
    clock::time()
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
    sharp_str_ends_with ends_with,
    sharp_str_starts_with starts_with,
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_str_contains(text: ManuallyDrop<Text>, part: ManuallyDrop<Text>) -> bool {
    text.find(&part).is_some()
}

fn starts_with(text: &[u8], start: &[u8]) -> bool {
    text.get(..start.len()).is_some_and(|first| are_same(first, start))
}

fn ends_with(text: &[u8], end: &[u8]) -> bool {
    text.len().checked_sub(end.len()).is_some_and(|at| are_same(&text[at..], end))
}

/// PHP's mbstring and string functions that `string`'s members run, each with the arguments they give it. The members
/// check their arguments before the call, so none of these meets an argument PHP refuses.
mod text {
    use std::cell::Cell;
    use std::cell::RefCell;
    use std::mem::ManuallyDrop;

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
    use crate::names::Words;
    use crate::network;
    use crate::normalizer;
    use crate::number;
    use crate::pack;
    use crate::pcre;
    use crate::secret;
    use crate::secret::Refusal;
    use crate::string;
    use crate::value;
    use crate::value::Key;
    use crate::value::Keyed;
    use crate::value::List;
    use crate::value::Slot;
    use crate::value::Text;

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
        let first = Mixed::of_slot(unsafe { &*first });
        // SAFETY: the caller's contract above.
        let second = Mixed::of_slot(unsafe { &*second });

        first.compare(&second) as i64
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

    /// The most bytes that pad a text without a search for its characters.
    const PADDING: usize = 64;

    fn texts<'text>(parts: impl IntoIterator<Item = &'text [u8]>) -> List<Text> {
        List::new(parts.into_iter().map(|part| Text::new(part.to_vec())).collect())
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

    /// Whether the places of the text's bytes are its characters'.
    fn is_plain(text: &Text, encoding: &[u8]) -> bool {
        encoding == b"UTF-8" && text.is_ascii()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strlen(text: Taken, encoding: Taken) -> i64 {
        if is_plain(&text, &encoding) {
            return text.len() as i64;
        }

        quietly(|warn| mbstring::mb_strlen::<Text>(&text, Some(&encoding), warn)).unwrap_or_default()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_substr(text: Taken, start: i64, count: i64, encoding: Taken) -> Text {
        if let (Ok(start), Ok(count)) = (usize::try_from(start), usize::try_from(count))
            && is_plain(&text, &encoding)
        {
            let rest = &text[start.min(text.len())..];

            return text.part(&rest[..count.min(rest.len())]);
        }

        Text::new(
            quietly(|warn| mbstring::mb_substr::<Text>(&text, start, Some(count), Some(&encoding), warn))
                .unwrap_or_default(),
        )
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strpos(text: Taken, needle: Taken, offset: i64, encoding: Taken) -> i64 {
        if let Ok(from) = usize::try_from(offset)
            && is_plain(&text, &encoding)
        {
            let found = text.get(from..).and_then(|rest| match &**needle {
                [byte] => string::find_near(rest, *byte),
                needle => string::find(rest, needle),
            });

            return found.map_or(-1, |at| (from + at) as i64);
        }
        let found = quietly(|warn| mbstring::mb_strpos::<Text>(&text, &needle, offset, Some(&encoding), warn));

        found.ok().flatten().unwrap_or(-1)
    }

    /// The position PHP gives, or -1 where it gives `false`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strrpos(text: Taken, needle: Taken, offset: i64, encoding: Taken) -> i64 {
        if let ([byte], 0) = (&**needle, offset)
            && is_plain(&text, &encoding)
        {
            return memchr::memrchr(*byte, &text).map_or(-1, |at| at as i64);
        }
        let found = quietly(|warn| mbstring::mb_strrpos(&text[..], &needle, offset, Some(&encoding), warn));

        found.ok().flatten().unwrap_or(-1)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_convert_case(text: Taken, mode: i64, encoding: Taken) -> Text {
        if mode == mbstring::MB_CASE_TITLE && is_plain(&text, &encoding) {
            let mut is_inside = false;

            return Text::changed(&text, |&byte| {
                let is_letter = byte.is_ascii_alphabetic();
                let changed = if is_letter { (byte | 0x20) ^ (u8::from(!is_inside) << 5) } else { byte };
                // The ASCII characters that a word goes on past.
                if !matches!(byte, b'\'' | b'.' | b':' | b'^' | b'`') {
                    is_inside = is_letter;
                }

                changed
            });
        }
        Text::new(quietly(|warn| mbstring::mb_convert_case(&text[..], mode, Some(&encoding), warn)).unwrap_or_default())
    }

    macro_rules! trims {
        ($($symbol:ident $function:ident $starts:literal $ends:literal,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, characters: ManuallyDrop<Option<Text>>) -> Text {
                let is_known = characters.as_ref().is_none_or(Text::is_ascii);
                if is_known && text.is_ascii() {
                    let kept = |byte: &u8| match &*characters {
                        Some(characters) => !characters.contains(byte),
                        None => !is_space(byte),
                    };
                    let from = if $starts { text.iter().position(kept).unwrap_or(text.len()) } else { 0 };
                    let rest = &text[from..];
                    let count = if $ends { rest.iter().rposition(kept).map_or(0, |last| last + 1) } else { rest.len() };

                    return text.part(&rest[..count]);
                }
                let characters = characters.as_ref().map(|characters| &**characters);

                Text::new(quietly(|warn| mbstring::$function(&text[..], characters, None, warn)).unwrap_or_default())
            }
        )* };
    }

    /// The bytes `mb_trim` drops from an ASCII text where no characters are named.
    fn is_space(byte: &u8) -> bool {
        matches!(byte, b' ' | b'\t'..=b'\r' | 0)
    }

    trims! {
        sharp_mb_trim mb_trim true true,
        sharp_mb_ltrim mb_ltrim true false,
        sharp_mb_rtrim mb_rtrim false true,
    }

    /// The change of each byte of an ASCII text, or none for another text.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strtolower(text: Taken, encoding: Taken) -> Text {
        (encoding.eq_ignore_ascii_case(b"UTF-8").then(|| text.cased(false)).flatten()).unwrap_or_else(|| {
            Text::new(quietly(|warn| mbstring::mb_strtolower(&text[..], Some(&encoding), warn)).unwrap_or_default())
        })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_strtoupper(text: Taken, encoding: Taken) -> Text {
        (encoding.eq_ignore_ascii_case(b"UTF-8").then(|| text.cased(true)).flatten()).unwrap_or_else(|| {
            Text::new(quietly(|warn| mbstring::mb_strtoupper(&text[..], Some(&encoding), warn)).unwrap_or_default())
        })
    }

    /// The text with its first character changed, by the change of each byte where it is ASCII.
    macro_rules! cased {
        ($($symbol:ident $function:ident $change:ident,)*) => { $(
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol(text: Taken, encoding: Taken) -> Text {
                if let [first, rest @ ..] = &**text
                    && is_plain(&text, &encoding)
                {
                    return Text::of_parts([&[first.$change()][..], rest].into_iter());
                }

                Text::new(quietly(|warn| mbstring::$function(&text[..], Some(&encoding), warn)).unwrap_or_default())
            }
        )* };
    }

    cased! {
        sharp_mb_ucfirst mb_ucfirst to_ascii_uppercase,
        sharp_mb_lcfirst mb_lcfirst to_ascii_lowercase,
    }

    /// The text after as many of the byte `padding` as make it `width` characters long.
    pub(crate) fn padded_before(text: &[u8], width: i64, padding: u8) -> Text {
        let side = mbstring::STR_PAD_LEFT;
        let padded = quietly(|warn| mbstring::mb_str_pad::<[u8]>(text, width, &[padding], side, Some(b"UTF-8"), warn));

        Text::new(padded.unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_pad(text: Taken, width: i64, pad: Taken, side: i64, encoding: Taken) -> Text {
        let longer = usize::try_from(width).unwrap_or_default().saturating_sub(text.len());
        let plain = text.is_ascii() && encoding.eq_ignore_ascii_case(b"UTF-8");
        if let ([byte], true, true, mbstring::STR_PAD_LEFT | mbstring::STR_PAD_RIGHT) =
            (&**pad, plain && pad.is_ascii(), longer <= PADDING, side)
        {
            let padding = &[*byte; PADDING][..longer];
            let parts = if side == mbstring::STR_PAD_LEFT { [padding, &text] } else { [&text, padding] };

            return Text::of_parts(parts.into_iter());
        }
        let padded = quietly(|warn| mbstring::mb_str_pad::<[u8]>(&text, width, &pad, side, Some(&encoding), warn));

        Text::new(padded.unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_mb_str_split(text: Taken, length: i64, encoding: Taken) -> List<Text> {
        split(&text, length, &encoding)
    }

    fn split(text: &Text, length: i64, encoding: &[u8]) -> List<Text> {
        if length == 1
            && encoding.eq_ignore_ascii_case(b"UTF-8")
            && let Some(characters) = crate::value::Chars::utf8(text)
        {
            return each_character(text, characters);
        }
        let parts = quietly(|warn| mbstring::mb_str_split(text, length, Some(encoding), warn));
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

    /// The characters of a text that is UTF-8. Those of one byte are the one text each thread has for it.
    fn each_character(text: &Text, characters: &str) -> List<Text> {
        if text.is_ascii() {
            return Text::list_of_bytes(text);
        }
        let mut made = Vec::with_capacity(text.len());
        let mut ends = [0; 4];
        for character in characters.chars() {
            if character.is_ascii() {
                made.extend(Text::of_each_byte(std::iter::once(character as u8), |character| character));
            } else {
                made.push(Text::copied(character.encode_utf8(&mut ends).as_bytes()));
            }
        }
        made.shrink_to_fit();

        List::new(made)
    }

    /// The characters of the text, last first.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_reversed(text: Taken) -> Text {
        if text.is_ascii() {
            let mut place = text.len();

            return Text::changed(&text, |_| {
                place -= 1;

                text[place]
            });
        }
        let characters = split(&text, 1, b"UTF-8");

        Text::of_parts(characters.iter().rev().map(|character| &**character))
    }

    /// The characters of the text in their order.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_sorted(text: Taken, descending: bool) -> Text {
        if text.is_ascii() {
            let mut few = [0; 32];
            let mut more = Vec::new();
            let sorted = if let Some(few) = few.get_mut(..text.len()) {
                few.copy_from_slice(&text);
                few
            } else {
                more.extend_from_slice(&text);
                &mut more
            };
            sorted.sort_unstable();
            if descending {
                sorted.reverse();
            }

            return Text::copied(sorted);
        }
        let characters = split(&text, 1, b"UTF-8");
        let sorted = super::sorted_by_texts(super::Source::whole(&characters, false), &characters, descending);

        Text::of_parts(sorted.iter().map(|character| &**character))
    }

    /// Where a walk over the characters of the text starts, or below 0 for one that has none.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_characters_from(text: Taken) -> i64 {
        if text.is_empty() { -1 } else { 0 }
    }

    /// The character of the text at `place`, as `mb_str_split` cuts it, and moves the place past it, or below 0 at the
    /// end.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_character(place: &mut i64, text: Taken) -> Text {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();
        let length = match rest.first() {
            Some(byte) if byte.is_ascii() => 1,
            Some(&byte) => mbstring::character_length(byte).min(rest.len()),
            None => 0,
        };
        *place = if length == rest.len() { -1 } else { *place + length as i64 };

        if let [byte] = rest[..length] { Text::of_byte(byte) } else { Text::cut(rest, length) }
    }

    /// As [`sharp_text_next_character`], which gives the character as one number: its bytes, the first of them lowest,
    /// and how many they are from bit 32 on.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_next(place: &mut i64, text: Taken) -> i64 {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();
        let length = rest.first().map_or(0, |&byte| mbstring::character_length(byte).min(rest.len()).min(4));
        *place = if length == rest.len() { -1 } else { *place + length as i64 };
        let bytes = rest[..length].iter().rev().fold(0, |bytes, &byte| (bytes << 8) | i64::from(byte));

        bytes | ((length as i64) << 32)
    }

    /// The number of the character at the place, counted in characters, or below 0 where the text has none there.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_at(text: Taken, at: i64) -> i64 {
        let Ok(mut left) = usize::try_from(at) else {
            return -1;
        };
        if text.is_ascii() {
            return text.get(left).map_or(-1, |&byte| i64::from(byte) | (1 << 32));
        }
        let mut place = if text.is_empty() { -1 } else { 0 };
        while place >= 0 {
            let letter = sharp_letter_next(&mut place, ManuallyDrop::new(Text::clone(&text)));
            if left == 0 {
                return letter;
            }
            left -= 1;
        }

        -1
    }

    /// The bytes of a character that is one number, and how many they are.
    fn letter(letter: i64) -> ([u8; 8], usize) {
        (value::word_bytes(letter.cast_unsigned() & 0xFFFF_FFFF), (letter >> 32) as usize)
    }

    /// The character that is one number, as a `string`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_text(character: i64) -> Text {
        match letter(character) {
            (bytes, 1) => Text::of_byte(bytes[0]),
            (bytes, length) => Text::copied(&bytes[..length]),
        }
    }

    /// The number of the character that the text is, or of none for an empty one.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_of(text: Text) -> i64 {
        let mut place = 0;

        if text.is_empty() { 0 } else { sharp_letter_next(&mut place, ManuallyDrop::new(text)) }
    }

    /// The number of the character that the text is, or one that no character has for null and a text of more bytes.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_of_short(text: ManuallyDrop<Option<Text>>) -> i64 {
        match &*text {
            Some(text) if text.len() <= 4 => value::word_of(text, 0) as i64 | ((text.len() as i64) << 32),
            _ => -1,
        }
    }

    /// As [`sharp_mb_strpos`], for a character that is one number.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_place(text: Taken, character: i64, offset: i64) -> i64 {
        if let (([byte, ..], 1), Ok(from)) = (letter(character), usize::try_from(offset))
            && text.is_ascii()
        {
            let found = text.get(from..).and_then(|rest| string::find_near(rest, byte));

            return found.map_or(-1, |at| (from + at) as i64);
        }
        let (bytes, length) = letter(character);
        let found = quietly(|warn| mbstring::mb_strpos::<Text>(&text, &bytes[..length], offset, Some(b"UTF-8"), warn));

        found.ok().flatten().unwrap_or(-1)
    }

    /// Whether the text has the character that is one number.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_is_in(text: Taken, character: i64) -> bool {
        match letter(character) {
            ([byte, ..], 1) => string::find_near(&text, byte).is_some(),
            (bytes, length) => string::find(&text, &bytes[..length]).is_some(),
        }
    }

    /// The character that is one number as often as `times`, from 0 to 255, says.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_repeat(character: i64, times: i64) -> Text {
        let mut text = Text::copied(b"");
        sharp_letter_append_times(&mut text, character, times);

        text
    }

    /// Adds a character that is one number at the end of the text as often as `times`, from 0 to 255, says.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_append_times(text: &mut Text, character: i64, times: i64) {
        let (bytes, length) = letter(character);
        let one = value::word(bytes);
        // As many whole characters as a word takes.
        let (word, whole) = match length {
            1 => (one * 0x0101_0101_0101_0101, 8),
            2 => (one * 0x0001_0001_0001_0001, 8),
            3 => (one | (one << 24), 6),
            _ => (one | (one << 32), 8),
        };
        let mut left = usize::try_from(times).unwrap_or(0) * length;
        while left > 0 {
            let size = left.min(whole);
            text.push_word(word & (u64::MAX >> (64 - 8 * size)), size);
            left -= size;
        }
    }

    /// As [`sharp_text_first_point`], of a character that is one number.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_point(character: i64) -> i64 {
        let (bytes, length) = letter(character);
        let bytes = &bytes[..length];
        if bytes.is_empty() || std::str::from_utf8(bytes).is_err() { -1 } else { point_of(bytes).0 }
    }

    /// Adds a character that is one number at the end of the text.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_letter_append(text: &mut Text, character: i64) {
        if character >> 32 != 1 || !text.takes_byte(character as u8) {
            append_letter(text, character);
        }
    }

    #[inline(never)]
    extern "C" fn append_letter(text: &mut Text, character: i64) {
        let (bytes, length) = letter(character);
        text.push_word(value::word(bytes), length);
    }

    /// Where a walk over the code points of the text starts, below 0 for a text that has none, and -2 for one that is
    /// not UTF-8.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_points_from(text: Taken) -> i64 {
        if crate::value::Chars::utf8(&*text).is_none() { -2 } else { sharp_text_characters_from(text) }
    }

    /// The code point of the character of a UTF-8 text at `place`, and moves the place past it, or below 0 at the end.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_point(place: &mut i64, text: Taken) -> i64 {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();
        let (point, length) = point_of(rest);
        *place = if length >= rest.len() { -1 } else { *place + length as i64 };

        point
    }

    /// The code point of the first character, or below 0 for a text that has none or is not UTF-8.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_first_point(text: Taken) -> i64 {
        match &text[..] {
            [byte] if byte.is_ascii() => i64::from(*byte),
            text if text.is_empty() || crate::value::Chars::utf8(text).is_none() => -1,
            text => point_of(text).0,
        }
    }

    /// The code point the UTF-8 text starts with, and how many bytes it takes.
    #[inline]
    fn point_of(text: &[u8]) -> (i64, usize) {
        let part = |at: usize| text.get(at).map_or(0, |byte| i64::from(byte & 0x3F));
        match text.first().copied().unwrap_or_default() {
            first @ 0..=0x7F => (i64::from(first), 1),
            first @ 0x80..=0xDF => ((i64::from(first & 0x1F) << 6) | part(1), 2),
            first @ 0xE0..=0xEF => ((i64::from(first & 0xF) << 12) | (part(1) << 6) | part(2), 3),
            first => ((i64::from(first & 7) << 18) | (part(1) << 12) | (part(2) << 6) | part(3), 4),
        }
    }

    /// The number of each character of the text, as [`sharp_letter_next`] gives it.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_letters(text: Taken) -> List<i64> {
        if text.is_ascii() {
            return List::beside(text.len(), text.iter().map(|&byte| i64::from(byte) | (1 << 32)));
        }
        let characters = split(&text, 1, b"UTF-8");

        List::beside(characters.len(), characters.iter().map(|character| sharp_letter_of(character.clone())))
    }

    /// The code point of each character, or null for a text that is not UTF-8.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_code_points(text: Taken) -> Option<List<i64>> {
        let characters = crate::value::Chars::utf8(&*text)?;
        if characters.is_ascii() {
            return Some(List::new(text.iter().map(|&byte| i64::from(byte)).collect()));
        }
        let mut points = Vec::with_capacity(characters.chars().count());
        points.extend(characters.chars().map(|character| i64::from(u32::from(character))));

        Some(List::new(points))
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
        if let Ok(byte) = u8::try_from(code)
            && byte.is_ascii()
            && encoding[..] == *b"UTF-8"
        {
            return Some(Text::of_byte(byte));
        }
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

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_repeat(text: Taken, times: i64) -> Text {
        if let ([byte], Ok(times @ 0..=1024)) = (&text[..], usize::try_from(times)) {
            return Text::filled(*byte, times);
        }
        Text::new(string::str_repeat(&text, times).unwrap_or_default())
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_trim_text(text: Taken) -> Text {
        Text::new(quietly(|warn| string::trim(&text, None, warn).to_vec()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_trim_characters(text: Taken, characters: Taken) -> Text {
        Text::new(quietly(|warn| string::trim(&text, Some(&characters), warn).to_vec()))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_ltrim_characters(text: Taken, characters: Taken) -> Text {
        Text::new(quietly(|warn| string::ltrim(&text, Some(&characters), warn).to_vec()))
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
        html::escaped(&text).map_or_else(|| Text::clone(&text), Text::new)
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

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_pack_ints(format: Taken, values: ManuallyDrop<List<i64>>) -> Text {
        if **format == *b"C*" {
            return Text::new(values.iter().map(|&value| value as u8).collect());
        }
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
        let parts = pieces.iter().enumerate().flat_map(|(at, piece)| {
            let before: &[u8] = if at == 0 { &[] } else { &separator };

            [before, &**piece]
        });

        Text::of_parts(parts)
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode_all(separator: Taken, text: Taken) -> List<Text> {
        sharp_explode(separator, text, i64::MAX)
    }

    /// The parts of the text between each `byte`.
    fn each_part(byte: u8, text: &[u8]) -> List<Text> {
        let parts = memchr::memchr_iter(byte, text).count() + 1;
        let mut from = 0;

        List::beside(
            parts,
            std::iter::repeat_with(|| {
                let rest = &text[from..];
                let length = first_of(byte, rest).unwrap_or(rest.len());
                from += length + 1;

                Text::cut(rest, length)
            })
            .take(parts),
        )
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_explode(separator: Taken, text: Taken, limit: i64) -> List<Text> {
        if let ([byte], i64::MAX) = (&**separator, limit) {
            return each_part(*byte, &text);
        }

        texts(string::explode(&separator, &text, limit).unwrap_or_default())
    }

    /// The text once nothing more goes to its end, with no room it does not use where it is short.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_fitted(text: Taken) -> Text {
        text.fitted()
    }

    /// How many parts the text has when it is cut at each `delimiter`.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_parts(text: Taken, delimiter: Taken) -> i64 {
        let found = match **delimiter {
            [byte] => memchr::memchr_iter(byte, &text).count(),
            _ => memchr::memmem::find_iter(&text, &**delimiter).count(),
        };

        found as i64 + 1
    }

    /// The part at `place` of the text cut at each `delimiter`, or null where it has none there.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_part(text: Taken, delimiter: Taken, place: i64) -> Option<Text> {
        let mut rest = &**text;
        for _ in 0..place {
            let found = found(&delimiter, rest)?;
            rest = &rest[found + delimiter.len()..];
        }

        Some(match found(&delimiter, rest) {
            Some(length) => Text::cut(rest, length),
            None => Text::copied(rest),
        })
    }

    /// Where the delimiter is in the text.
    #[inline]
    fn found(delimiter: &[u8], rest: &[u8]) -> Option<usize> {
        match *delimiter {
            [byte] => first_of(byte, rest),
            _ => memchr::memmem::find(rest, delimiter),
        }
    }

    /// The part of the text from `place` to the next `delimiter`, and moves the place past it, or below 0 at the end.
    /// `last` is the part before it, or null.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_part(
        place: &mut i64,
        text: Taken,
        delimiter: Taken,
        last: Option<Taken>,
    ) -> Text {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();

        cut(place, rest, found(&delimiter, rest).map(|at| (at, delimiter.len())), last.as_deref())
    }

    /// As [`sharp_text_next_part`], as a text that lies in the caller's room and names the bytes where they are.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_part_cut(
        room: &mut std::mem::MaybeUninit<value::CutRoom>,
        place: &mut i64,
        text: Taken,
        delimiter: Taken,
    ) {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();

        lay(room, place, rest, found(&delimiter, rest).map(|at| (at, delimiter.len())));
    }

    /// As [`sharp_text_next_line`], as a text that lies in the caller's room and names the bytes where they are.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_line_cut(
        room: &mut std::mem::MaybeUninit<value::CutRoom>,
        place: &mut i64,
        text: Taken,
    ) {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();

        lay(room, place, rest, line_end(rest));
    }

    /// Where the first line of `rest` ends and how long what ends it is.
    fn line_end(rest: &[u8]) -> Option<(usize, usize)> {
        let found = memchr::memchr2(b'\n', b'\r', rest);

        found.map(|at| (at, 1 + usize::from(rest[at..].starts_with(b"\r\n"))))
    }

    /// As [`cut`], into the caller's room.
    fn lay(
        room: &mut std::mem::MaybeUninit<value::CutRoom>,
        place: &mut i64,
        rest: &[u8],
        found: Option<(usize, usize)>,
    ) {
        let part = match found {
            Some((at, length)) => {
                *place += (at + length) as i64;

                &rest[..at]
            }
            None => {
                *place = -1;

                rest
            }
        };
        value::lay_part(room, part, 0);
    }

    /// Where the byte first is in the text.
    #[inline]
    fn first_of(byte: u8, rest: &[u8]) -> Option<usize> {
        match rest.first_chunk() {
            Some(whole) => near(byte, value::word(*whole)).or_else(|| memchr::memchr(byte, rest)),
            None => near_end(byte, rest),
        }
    }

    /// Where the byte is among the first 8. The parts of a text are mostly short, and a search of a long one takes
    /// longer to start.
    #[inline]
    fn near(byte: u8, word: u64) -> Option<usize> {
        const ONES: u64 = 0x0101_0101_0101_0101;

        let first = word ^ (ONES * u64::from(byte));
        let found = first.wrapping_sub(ONES) & !first & (ONES << 7);

        (found != 0).then(|| found.trailing_zeros() as usize / 8)
    }

    /// As [`near`], of a text that ends before its 8th byte.
    #[inline(never)]
    fn near_end(byte: u8, rest: &[u8]) -> Option<usize> {
        near(byte, value::word_of(rest, 0)).filter(|&at| at < rest.len())
    }

    /// The line of the text from `place`, and moves the place past where it ends, or below 0 at the end. `last` is the
    /// line before it, or null.
    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_text_next_line(place: &mut i64, text: Taken, last: Option<Taken>) -> Text {
        let rest = text.get(usize::try_from(*place).unwrap_or(usize::MAX)..).unwrap_or_default();

        cut(place, rest, line_end(rest), last.as_deref())
    }

    /// The bytes of `rest` before what was found, which gives where it is and its length, with `place` moved past both.
    /// The memory of `last` goes to it where nothing else holds that.
    #[inline]
    fn cut(place: &mut i64, rest: &[u8], found: Option<(usize, usize)>, last: Option<&Text>) -> Text {
        let Some((at, length)) = found else {
            *place = -1;

            return Text::copied(rest);
        };
        *place += (at + length) as i64;

        last.and_then(|last| last.again(rest, at)).unwrap_or_else(|| Text::cut(rest, at))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_str_replace(search: Taken, replace: Taken, subject: Taken) -> Text {
        let ([from], replace) = (&**search, &**replace) else {
            return Text::new(string::str_replace(&[&search], &[&replace], &subject));
        };
        if memchr::memchr(*from, &subject).is_none() {
            return Text::clone(&subject);
        }
        if let [to] = replace {
            return Text::changed(&subject, |byte| if byte == from { *to } else { *byte });
        }
        let parts = subject.split(|byte| byte == from).enumerate();

        Text::of_parts(parts.flat_map(|(place, part)| [if place == 0 { &[] } else { replace }, part]))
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
        let found = quietly(|warn| pcre::preg_test(&pattern, &subject, warn));

        found.map_or(-1, i64::from)
    }

    thread_local! {
        /// What the thread's last `sharp_preg_match_groups` or `sharp_preg_match_sets` matched, until it is taken.
        static GROUPS: Cell<Option<Keyed>> = const { Cell::new(None) };
        static SETS: Cell<Option<List<Keyed>>> = const { Cell::new(None) };
    }

    /// A match as PHP's `$matches` holds it: each group under its name and its number, then the last `(*MARK)` passed.
    fn matched(found: &pcre::Matches<'_>) -> Keyed {
        let text = |bytes: &[u8]| Mixed::String(Text::copied(bytes)).into_slot();
        let mut groups = Keyed::new(true);
        if found.mark.is_none() && found.groups.iter().all(|group| group.name.is_none()) {
            let each = |(number, group): (usize, &pcre::Group<'_>)| {
                (Key::Word(number as i64), text(group.value.unwrap_or_default()))
            };
            groups.fill(found.groups.iter().enumerate().map(each));

            return groups;
        }
        for (number, group) in (0..).zip(&found.groups) {
            let value = group.value.unwrap_or_default();
            if let Some(name) = &group.name {
                let name = Key::Text(Text::new(name.to_vec()));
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
        let found = quietly(|warn| pcre::preg_match_all(&pattern, &subject, warn));
        let sets = found.as_ref().map(|found| found.iter().map(matched).collect::<Vec<_>>()).unwrap_or_default();
        SETS.set(Some(List::new(sets)));

        found.map_or(-1, |found| i64::try_from(found.len()).unwrap_or(i64::MAX))
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn sharp_preg_sets() -> List<Keyed> {
        SETS.take().unwrap_or_else(|| List::new(Vec::new()))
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
        if escape.is_empty()
            && let Some(cells) = csv::plain(&text, delimiter, enclosure)
        {
            return List::new(cells);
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

/// The process's arguments, which `main` kept.
pub(crate) fn arguments() -> &'static [Vec<u8>] {
    ARGUMENTS.get().map_or(&[], Vec::as_slice)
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

/// A `List` whose values a new one takes in another order.
#[derive(Clone, Copy)]
struct Source<'list, T> {
    values: &'list List<T>,
    /// Whether no code reads the `List` after this. Its values then go over to the new one where no other holder reads
    /// them, so no value gets a holder or loses one.
    is_last: bool,
    /// How many values from the first on the new one takes at most.
    most: usize,
}

impl<'list, T> Source<'list, T> {
    const fn whole(values: &'list List<T>, is_last: bool) -> Self {
        Self { values, is_last, most: usize::MAX }
    }
}

/// The value of each place, one after another. No place is given twice.
fn placed<T>(from: Source<'_, T>, places: impl ExactSizeIterator<Item = usize>) -> List<T>
where
    T: Element + Clone,
{
    let values = from.values;
    let places = places.take(from.most);
    if from.is_last && values.holders() == 1 && places.len() == values.len() {
        // SAFETY: the list has a value at each place, and gives each away once, as it is empty right after.
        let moved = List::beside(places.len(), places.map(|place| unsafe { std::ptr::read(&raw const values[place]) }));
        // SAFETY: the new list holds each of the values, and no other holder reads this one.
        unsafe { values.gave_all() };

        return moved;
    }

    List::beside(places.len(), places.map(|place| values[place].clone()))
}

/// The functions that give a `List`'s values in a new `List`, last first.
macro_rules! list_reversed {
    ($($symbol:ident $element:ty, $is_last:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(values: ManuallyDrop<List<$element>>) -> List<$element> {
            placed(Source::whole(&values, $is_last), (0..values.len()).rev())
        }
    )* };
}

list_reversed! {
    sharp_list_reversed_words i64, false;
    sharp_list_reversed_bytes bool, false;
    sharp_list_reversed_references Reference, false;
    sharp_list_reversed_last_references Reference, true;
    sharp_list_reversed_twos Wide<2>, false;
    sharp_list_reversed_threes Wide<3>, false;
    sharp_list_reversed_fours Wide<4>, false;
}

/// `values` in the order of `keys`, one key each, as `compare` orders them. Values of equal keys keep their order.
fn sorted_by<T, K>(values: Source<'_, T>, keys: &[K], descending: bool, compare: impl Fn(&K, &K) -> Ordering) -> List<T>
where
    T: Element + Clone,
{
    let mut order: Vec<(&K, usize)> = keys.iter().zip(0..).collect();
    order.sort_by(|(left, _), (right, _)| if descending { compare(right, left) } else { compare(left, right) });

    placed(values, order.into_iter().map(|(_, place)| place))
}

/// The values in the order of `int` keys, one key each. Values of equal keys keep their order.
fn sorted_by_ints<T>(values: Source<'_, T>, keys: &[i64], descending: bool) -> List<T>
where
    T: Element + Clone,
{
    in_order(values, keys.len(), |place| keys[place], descending)
}

/// As [`sorted_by_ints`], for `float` keys.
fn sorted_by_floats<T>(values: Source<'_, T>, keys: &[f64], descending: bool) -> List<T>
where
    T: Element + Clone,
{
    if keys.iter().any(|key| key.is_nan()) {
        return sorted_by(values, keys, descending, floats);
    }
    // The bits of a `float` are in its order once a negative one's are turned, and both zeros are one key.
    #[expect(clippy::float_arithmetic, reason = "0.0 more makes a negative zero the other one")]
    let bits = |place: usize| {
        let bits = (keys[place] + 0.0).to_bits().cast_signed();

        bits ^ ((bits >> 63).cast_unsigned() >> 1).cast_signed()
    };

    in_order(values, keys.len(), bits, descending)
}

/// The first `count` values in the order of the key each place has.
fn in_order<T>(values: Source<'_, T>, count: usize, key: impl Fn(usize) -> i64, descending: bool) -> List<T>
where
    T: Element + Clone,
{
    let ends = |(least, most): (i64, i64), key: i64| (least.min(key), most.max(key));
    let (least, most) = (0..count).map(&key).fold((i64::MAX, i64::MIN), ends);
    let range = most.abs_diff(least);
    let above = |place: usize| if descending { most.abs_diff(key(place)) } else { key(place).abs_diff(least) };
    let digits = (u64::BITS - range.leading_zeros()).div_ceil(DIGIT) as usize;
    let takes_few = values.most < count / 8;
    if !takes_few && count >= digits * 512 && u32::try_from(count).is_ok() {
        return placed(values, by_digits(count, digits, above).into_iter().map(|place| place as usize));
    }
    let width = usize::BITS - count.leading_zeros();
    if range.leading_zeros() < width {
        let mut order: Vec<u128> = (0..count).map(|place| (u128::from(above(place)) << 64) | place as u128).collect();
        order.sort_unstable();

        return placed(values, order.into_iter().map(|held| held as u64 as usize));
    }
    // The key and the place are one number, so the numbers in order are the places in order, and equal keys keep theirs.
    let held = (0..count).map(|place| (above(place) << width) | place as u64);
    let below = (1u64 << width) - 1;
    let mut few = [0; FEW];
    if let Some(few) = few.get_mut(..count) {
        for (one, held) in few.iter_mut().zip(held) {
            *one = held;
        }
        few.sort_unstable();

        return placed(values, few.iter().map(|held| (held & below) as usize));
    }
    let mut order: Vec<u64> = held.collect();
    if takes_few {
        order.select_nth_unstable(values.most);
        order.truncate(values.most);
    }
    order.sort_unstable();

    placed(values, order.into_iter().map(|held| (held & below) as usize))
}

/// How many values are put in order with no memory of their own.
const FEW: usize = 16;

/// The bits of one digit of a key.
const DIGIT: u32 = 11;

/// The places in the order of their keys, which `digits` digits hold: a radix sort, which puts the places in the order
/// of one digit after another, the last one first, and keeps those of one digit as they were.
fn by_digits(count: usize, digits: usize, key: impl Fn(usize) -> u64) -> Vec<u32> {
    let each = 1usize << DIGIT;
    let digit = |key: u64, at: usize| (key >> (at as u32 * DIGIT)) as usize & (each - 1);
    let mut starts = vec![0u32; digits * each];
    for place in 0..count {
        let key = key(place);
        for (at, counts) in starts.chunks_exact_mut(each).enumerate() {
            counts[digit(key, at)] += 1;
        }
    }
    let mut order: Vec<u32> = (0..count as u32).collect();
    let mut next = vec![0u32; if digits == 0 { 0 } else { count }];
    for (at, starts) in starts.chunks_exact_mut(each).enumerate() {
        if starts[digit(key(0), at)] as usize == count {
            continue;
        }
        let mut before = 0;
        for start in &mut *starts {
            before += std::mem::replace(start, before);
        }
        for &place in &order {
            let start = &mut starts[digit(key(place as usize), at)];
            next[*start as usize] = place;
            *start += 1;
        }
        std::mem::swap(&mut order, &mut next);
    }

    order
}

/// As [`sorted_by_ints`], for `string` keys, which compares the eight bytes after what all of them begin with before
/// it reads any text.
fn sorted_by_texts<T>(values: Source<'_, T>, keys: &[Text], descending: bool) -> List<T>
where
    T: Element + Clone,
{
    let Some(first) = keys.first() else {
        return List::new(Vec::new());
    };
    let shared = keys.iter().fold(first.len(), |shared, key| {
        first[..shared].iter().zip(key.iter()).take_while(|(left, right)| left == right).count()
    });
    let begun = keys.iter().enumerate().map(|(place, key)| {
        let rest = &key[shared..];
        let mut start = [0; 8];
        let length = rest.len().min(8);
        start[..length].copy_from_slice(&rest[..length]);

        (value::word(start).swap_bytes(), place)
    });
    let compare = |left: &(u64, usize), right: &(u64, usize)| {
        left.0.cmp(&right.0).then_with(|| keys[left.1][shared..].cmp(&keys[right.1][shared..]))
    };
    let compare = |left: &(u64, usize), right: &(u64, usize)| {
        let compared = if descending { compare(right, left) } else { compare(left, right) };

        compared.then_with(|| left.1.cmp(&right.1))
    };
    let mut few = [(0, 0); FEW];
    if let Some(few) = few.get_mut(..keys.len()) {
        for (held, begun) in few.iter_mut().zip(begun) {
            *held = begun;
        }
        few.sort_unstable_by(compare);

        return placed(values, few.iter().map(|&(_, place)| place));
    }
    let mut order: Vec<(u64, usize)> = begun.collect();
    order.sort_unstable_by(compare);

    placed(values, order.into_iter().map(|(_, place)| place))
}

/// The numbers of a `List` in their order.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_sorted_ints(values: ManuallyDrop<List<i64>>, descending: bool) -> List<i64> {
    List::written(values.len(), |room| {
        let sorted = room.write_copy_of_slice(&values);
        sorted.sort_unstable();
        if descending {
            sorted.reverse();
        }

        sorted.len()
    })
}

/// The texts of a `List` in their order.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_sorted_texts(values: ManuallyDrop<List<Text>>, descending: bool) -> List<Text> {
    sorted_by_texts(Source::whole(&values, false), &values, descending)
}

/// The functions that give a `List`'s values in the order of the keys beside them.
macro_rules! list_sorted {
    ($($symbol:ident $element:ty, $key:ty, $sorted:expr, $is_last:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(
            values: ManuallyDrop<List<$element>>,
            keys: ManuallyDrop<List<$key>>,
            descending: bool,
        ) -> List<$element> {
            $sorted(Source::whole(&values, $is_last), &keys, descending)
        }
    )* };
}

/// The functions that give the first of a `List`'s objects in the order of the keys beside them, up to `most`.
macro_rules! list_first {
    ($($symbol:ident $key:ty, $sorted:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $symbol(
            values: ManuallyDrop<List<Reference>>,
            keys: ManuallyDrop<List<$key>>,
            descending: bool,
            most: usize,
        ) -> List<Reference> {
            $sorted(Source { values: &values, is_last: false, most }, &keys, descending)
        }
    )* };
}

list_first! {
    sharp_list_first_references_by_ints i64, sorted_by_ints;
    sharp_list_first_references_by_floats f64, sorted_by_floats;
    sharp_list_first_references_by_texts Text, sorted_by_texts;
    sharp_list_first_references_by_nullables Held, sorted_by_nullables;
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

fn sorted_by_nullables<T>(values: Source<'_, T>, keys: &[Held], descending: bool) -> List<T>
where
    T: Element + Clone,
{
    sorted_by(values, keys, descending, nullable)
}

list_sorted! {
    sharp_list_sorted_words_by_nullables i64, Held, sorted_by_nullables, false;
    sharp_list_sorted_bytes_by_nullables bool, Held, sorted_by_nullables, false;
    sharp_list_sorted_references_by_nullables Reference, Held, sorted_by_nullables, false;
    sharp_list_sorted_last_references_by_nullables Reference, Held, sorted_by_nullables, true;
    sharp_list_sorted_mixed_by_nullables Held, Held, sorted_by_nullables, false;
    sharp_list_sorted_last_mixed_by_nullables Held, Held, sorted_by_nullables, true;
    sharp_list_sorted_mixed_by_ints Held, i64, sorted_by_ints, false;
    sharp_list_sorted_last_mixed_by_ints Held, i64, sorted_by_ints, true;
    sharp_list_sorted_mixed_by_floats Held, f64, sorted_by_floats, false;
    sharp_list_sorted_last_mixed_by_floats Held, f64, sorted_by_floats, true;
    sharp_list_sorted_mixed_by_texts Held, Text, sorted_by_texts, false;
    sharp_list_sorted_last_mixed_by_texts Held, Text, sorted_by_texts, true;
    sharp_list_sorted_words_by_ints i64, i64, sorted_by_ints, false;
    sharp_list_sorted_bytes_by_ints bool, i64, sorted_by_ints, false;
    sharp_list_sorted_references_by_ints Reference, i64, sorted_by_ints, false;
    sharp_list_sorted_last_references_by_ints Reference, i64, sorted_by_ints, true;
    sharp_list_sorted_words_by_floats i64, f64, sorted_by_floats, false;
    sharp_list_sorted_bytes_by_floats bool, f64, sorted_by_floats, false;
    sharp_list_sorted_references_by_floats Reference, f64, sorted_by_floats, false;
    sharp_list_sorted_last_references_by_floats Reference, f64, sorted_by_floats, true;
    sharp_list_sorted_words_by_texts i64, Text, sorted_by_texts, false;
    sharp_list_sorted_bytes_by_texts bool, Text, sorted_by_texts, false;
    sharp_list_sorted_references_by_texts Reference, Text, sorted_by_texts, false;
    sharp_list_sorted_last_references_by_texts Reference, Text, sorted_by_texts, true;
    sharp_list_sorted_twos_by_ints Wide<2>, i64, sorted_by_ints, false;
    sharp_list_sorted_twos_by_floats Wide<2>, f64, sorted_by_floats, false;
    sharp_list_sorted_twos_by_texts Wide<2>, Text, sorted_by_texts, false;
    sharp_list_sorted_twos_by_nullables Wide<2>, Held, sorted_by_nullables, false;
    sharp_list_sorted_threes_by_ints Wide<3>, i64, sorted_by_ints, false;
    sharp_list_sorted_threes_by_floats Wide<3>, f64, sorted_by_floats, false;
    sharp_list_sorted_threes_by_texts Wide<3>, Text, sorted_by_texts, false;
    sharp_list_sorted_threes_by_nullables Wide<3>, Held, sorted_by_nullables, false;
    sharp_list_sorted_fours_by_ints Wide<4>, i64, sorted_by_ints, false;
    sharp_list_sorted_fours_by_floats Wide<4>, f64, sorted_by_floats, false;
    sharp_list_sorted_fours_by_texts Wide<4>, Text, sorted_by_texts, false;
    sharp_list_sorted_fours_by_nullables Wide<4>, Held, sorted_by_nullables, false;
}

/// The functions that change a `List`. Compiled code asks each only for an index the list has.
macro_rules! list_changes {
    ($($element:ty: $clear:ident $remove_at:ident $insert:ident $extend:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $clear(list: &mut List<$element>) {
            list.clear();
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
            List::copy_of(&values[start..start + length])
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $chunk(values: ManuallyDrop<List<$element>>, size: usize) -> List<List<$element>> {
            let runs = values.chunks(size).map(List::copy_of);

            List::new(runs.collect())
        }
    )* };
}

list_runs! {
    i64: sharp_list_set_words sharp_list_slice_words sharp_list_chunk_words,
    bool: sharp_list_set_bytes sharp_list_slice_bytes sharp_list_chunk_bytes,
    Reference: sharp_list_set_references sharp_list_slice_references sharp_list_chunk_references,
}

/// The functions that take a run of a `List` whose elements are the numbers of small objects.
macro_rules! list_slices {
    ($($element:ty: $slice:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $slice(values: ManuallyDrop<List<$element>>, start: usize, length: usize) -> List<$element> {
            List::copy_of(&values[start..start + length])
        }
    )* };
}

list_slices! {
    Wide<2>: sharp_list_slice_twos,
    Wide<3>: sharp_list_slice_threes,
    Wide<4>: sharp_list_slice_fours,
}

/// The functions that cut one run of a `List`'s values at a place, and move the place to the next run, or below 0 after
/// the last one. The compiled code asks for a run only where there is one, and passes the run before it, or null.
macro_rules! list_next_runs {
    ($($element:ty: $chunk:ident $window:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $chunk(
            place: &mut i64,
            values: ManuallyDrop<List<$element>>,
            size: usize,
            last: Option<ManuallyDrop<List<$element>>>,
        ) -> List<$element> {
            let rest = &values[*place as usize..];
            let run = &rest[..size.min(rest.len())];
            *place = if run.len() == rest.len() { -1 } else { *place + run.len() as i64 };

            List::again(last.as_deref(), run)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn $window(
            place: &mut i64,
            values: ManuallyDrop<List<$element>>,
            size: usize,
            last: Option<ManuallyDrop<List<$element>>>,
        ) -> List<$element> {
            let rest = &values[*place as usize..];
            *place = if size == rest.len() { -1 } else { *place + 1 };

            List::again(last.as_deref(), &rest[..size])
        }
    )* };
}

list_next_runs! {
    i64: sharp_list_next_chunk_words sharp_list_next_window_words,
    bool: sharp_list_next_chunk_bytes sharp_list_next_window_bytes,
    Reference: sharp_list_next_chunk_references sharp_list_next_window_references,
    Wide<2>: sharp_list_next_chunk_twos sharp_list_next_window_twos,
    Wide<3>: sharp_list_next_chunk_threes sharp_list_next_window_threes,
    Wide<4>: sharp_list_next_chunk_fours sharp_list_next_window_fours,
}

/// The functions that copy a `List` of numbers over `last`, the copy of the turn before or null, where only its local
/// holds it.
macro_rules! list_copies {
    ($($element:ty: $copy:ident,)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "C" fn $copy(
            list: ManuallyDrop<List<$element>>,
            last: Option<ManuallyDrop<List<$element>>>,
        ) -> List<$element> {
            // A local that is lent the list of another holds the same one.
            let last = last.filter(|last| last.as_ptr() != list.as_ptr());

            List::again(last.as_deref(), &list)
        }
    )* };
}

list_copies! {
    i64: sharp_list_copy_words,
    bool: sharp_list_copy_bytes,
}

/// The address of each value of the list, which stays the holder of them.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_addresses(values: ManuallyDrop<List<Reference>>) -> List<i64> {
    List::new(values.iter().map(Reference::address).collect())
}

/// The numbers of the list, each once, in the order they first stand in it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_list_distinct_words(values: ManuallyDrop<List<i64>>) -> List<i64> {
    let least = values.iter().copied().min().unwrap_or_default();
    let most = values.iter().copied().max().unwrap_or_default();
    // Numbers that lie close take one bit each.
    let near = most.checked_sub(least).and_then(|range| usize::try_from(range).ok());
    let near = near.filter(|&range| range / 64 <= values.len());
    if let Some(range) = near {
        let mut seen = vec![0u64; range / 64 + 1];
        let is_new = |value: &i64| {
            let place = (value - least) as usize;
            let bit = 1 << (place % 64);
            let is_new = seen[place / 64] & bit == 0;
            seen[place / 64] |= bit;

            is_new
        };

        return List::new(values.iter().copied().filter(is_new).collect());
    }
    let mut seen = hashbrown::HashSet::with_hasher(foldhash::fast::RandomState::default());

    List::new(values.iter().copied().filter(|&value| seen.insert(value)).collect())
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

/// `Internal.text`: `bytes` as UTF-8, each maximal sequence that is not UTF-8 replaced by U+FFFD.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_text_of_bytes(bytes: ManuallyDrop<Text>) -> Text {
    if crate::value::Chars::utf8(&*bytes).is_some() {
        return Text::clone(&bytes);
    }

    Text::new(String::from_utf8_lossy(&bytes).into_owned().into_bytes())
}
