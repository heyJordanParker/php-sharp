//! The rows of ext/intl's functions, which the table holds only where the program links ICU.

use std::ffi::CString;

use super::Function;
use super::Given;
use super::Refusal;
use super::array_of;
use super::at;
use super::bytes;
use super::float;
use super::given;
use super::int;
use super::writers::Writer;
use super::written;
use crate::classes::locale::default_locale;
use crate::compiled::key_value;
use crate::date::default_zone;
use crate::grapheme;
use crate::grapheme::Counted;
use crate::grapheme::Search;
use crate::icu;
use crate::icu::Form;
use crate::icu::Icu;
use crate::icu::Value;
use crate::idn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::value::Key;
use crate::value::Text;

pub(super) const INTL: &[(&str, Function)] = &[
    ("grapheme_strpos(string $haystack, string $needle, int $offset=, path $locale=)", |a| {
        position(a, "grapheme_strpos", false, false)
    }),
    ("grapheme_stripos(string $haystack, string $needle, int $offset=, path $locale=)", |a| {
        position(a, "grapheme_stripos", true, false)
    }),
    ("grapheme_strrpos(string $haystack, string $needle, int $offset=, path $locale=)", |a| {
        position(a, "grapheme_strrpos", false, true)
    }),
    ("grapheme_strripos(string $haystack, string $needle, int $offset=, path $locale=)", |a| {
        position(a, "grapheme_strripos", true, true)
    }),
    ("grapheme_strstr(string $haystack, string $needle, bool $beforeNeedle=, path $locale=)", |a| {
        strstr(a, "grapheme_strstr", false)
    }),
    ("grapheme_stristr(string $haystack, string $needle, bool $beforeNeedle=, path $locale=)", |a| {
        strstr(a, "grapheme_stristr", true)
    }),
    ("grapheme_strlen(string $string)", |a| {
        let icu = here("grapheme_strlen")?;
        let length = grapheme::strlen(icu, &bytes(at(a, 0)));

        answered("grapheme_strlen", length.map(|length| Mixed::Int(length as i64)), Mixed::Null)
    }),
    ("grapheme_substr(string $string, int $offset, ?int $length=, path $locale=)", |a| {
        let icu = here("grapheme_substr")?;
        let start = int(at(a, 1));
        let length = given(a, 2).map(int);
        for (position, parameter, value) in [(2, "offset", Some(start)), (3, "length", length)] {
            if value.is_some_and(|value| i32::try_from(value).is_err()) {
                return Err(refused("grapheme_substr", position, parameter, "is too large"));
            }
        }
        let part = grapheme::substr(icu, &bytes(at(a, 0)), start, length);
        if matches!(part, Ok(None)) {
            icu::set_error(1, Some("grapheme_substr(): invalid parameters".to_owned()));
        }

        answered("grapheme_substr", part.map(|part| part.map_or(Mixed::Bool(false), written)), Mixed::Bool(false))
    }),
    ("grapheme_str_split(string $string, int $length=)", |a| {
        let icu = here("grapheme_str_split")?;
        let length = a.get(1).map_or(1, int);
        if length <= 0 || length > i64::from(u32::MAX / 4) {
            let why = format!("must be greater than 0 and less than or equal to {}", u32::MAX / 4);

            return Err(refused("grapheme_str_split", 2, "length", &why));
        }
        let text = bytes(at(a, 0));
        let pieces = grapheme::str_split(icu, &text, usize::try_from(length).unwrap_or(usize::MAX));
        let listed =
            pieces.map(|pieces| Mixed::Array(Array::list(pieces.into_iter().map(|piece| written(piece.to_vec())))));

        answered("grapheme_str_split", listed, Mixed::Bool(false))
    }),
    (
        "grapheme_levenshtein(string $string1, string $string2, int $insertion_cost=, int $replacement_cost=, \
         int $deletion_cost=, path $locale=)",
        |a| {
            let icu = here("grapheme_levenshtein")?;
            let mut costs = [1; 3];
            let names = ["insertion_cost", "replacement_cost", "deletion_cost"];
            for ((cost, name), place) in costs.iter_mut().zip(names).zip(2..) {
                *cost = a.get(place).map_or(1, int);
                if *cost <= 0 || *cost > i64::from(u32::MAX / 4) {
                    let why = format!("must be greater than 0 and less than or equal to {}", u32::MAX / 4);

                    return Err(refused("grapheme_levenshtein", place + 1, name, &why));
                }
            }
            let (first, second) = (bytes(at(a, 0)), bytes(at(a, 1)));
            let locale = a.get(5).map(bytes).unwrap_or_default();
            let distance = grapheme::levenshtein(icu, &first, &second, costs, &locale);

            answered("grapheme_levenshtein", distance.map(Mixed::Int), Mixed::Bool(false))
        },
    ),
    ("locale_lookup(array $languageTag, path $locale, bool $canonicalize=, ?string $defaultLocale=)", locale_lookup),
    ("msgfmt_format_message(string $locale, string $pattern, array $values)", msgfmt_format_message),
    ("normalizer_normalize(string $string, int $form=)", |a| {
        let (icu, form) = asked(a, "normalizer_normalize")?;
        let text = bytes(at(a, 0));
        // ASCII is in every form that keeps its case.
        if form != Form::NfkcCasefold && text.is_ascii() {
            return Ok(written(text));
        }
        let Ok(units) = icu.utf16(&text).inspect_err(|&status| {
            failed(status, "normalizer_normalize", "Error converting input string to UTF-16");
        }) else {
            return Ok(Mixed::Bool(false));
        };
        let normalized = icu.normalized(form, &units).and_then(|units| icu.utf8(&units));
        Ok(normalized.map_or_else(
            |status| {
                failed(status, "normalizer_normalize", "Error normalizing string");

                Mixed::Bool(false)
            },
            written,
        ))
    }),
    ("normalizer_is_normalized(string $string, int $form=)", |a| {
        let (icu, form) = asked(a, "normalizer_is_normalized")?;
        let text = bytes(at(a, 0));
        if form != Form::NfkcCasefold && text.is_ascii() {
            return Ok(Mixed::Bool(true));
        }
        let Ok(units) = icu.utf16(&text).inspect_err(|&status| {
            failed(status, "normalizer_is_normalized", "Error converting string to UTF-16.");
        }) else {
            return Ok(Mixed::Bool(false));
        };
        let answer = icu.is_normalized(form, &units).unwrap_or_else(|status| {
            let why = "Error testing if string is the given normalization form.";
            failed(status, "normalizer_is_normalized", why);

            false
        });

        Ok(Mixed::Bool(answer))
    }),
    ("intl_get_error_code()", |_| Ok(Mixed::Int(i64::from(icu::last_error().0)))),
    ("intl_get_error_message()", |_| {
        let (status, message) = icu::last_error();
        let name = icu::linked().map(|icu| icu.error_name(status)).unwrap_or_default();

        Ok(written(message.map_or_else(|| name.clone(), |message| format!("{message}: {name}")).into_bytes()))
    }),
    ("intl_is_failure(int $errorCode)", |a| Ok(Mixed::Bool(int(at(a, 0)) > 0))),
    ("intl_error_name(int $errorCode)", |a| {
        let status = i32::try_from(int(at(a, 0))).unwrap_or(i32::MAX);

        Ok(written(icu::linked().map(|icu| icu.error_name(status)).unwrap_or_default().into_bytes()))
    }),
];

/// ICU and the form a normalizer function was asked for, with intl's last error forgotten as each of its functions
/// forgets it.
fn asked(a: &[Mixed], function: &str) -> Result<(&'static Icu, Form), (&'static [u8], String)> {
    icu::set_error(icu::ZERO_ERROR, None);
    let Some(icu) = icu::linked() else {
        return Err((b"Error", format!("Call to undefined function {function}()")));
    };
    let Some(form) = Form::of(a.get(1).map_or(0x10, int)) else {
        let why = format!("{function}(): Argument #2 ($form) must be a a valid normalization form");

        return Err((b"ValueError", why));
    };

    Ok((icu, form))
}

fn failed(status: icu::Status, function: &str, message: &str) {
    icu::set_error(status, Some(format!("{function}(): {message}")));
}

/// The rows of those that write an argument. The compiler reads them where it links no ICU too, to pass the argument.
pub(super) const WRITERS: &[(&str, Writer)] = &[
    ("grapheme_extract(string $haystack, int $size, int $type=, int $offset=, &$next=)", extract),
    ("idn_to_ascii(string $domain, int $flags=, int $variant=, &$idna_info=)", |a| domain(a, "idn_to_ascii", true)),
    ("idn_to_utf8(string $domain, int $flags=, int $variant=, &$idna_info=)", |a| domain(a, "idn_to_utf8", false)),
];

/// ICU, where the program links it.
fn here(function: &str) -> Result<&'static Icu, Refusal> {
    icu::linked().ok_or_else(|| (b"Error".as_slice(), format!("Call to undefined function {function}()")))
}

fn refused(function: &str, position: usize, parameter: &str, why: &str) -> Refusal {
    (b"ValueError", format!("{function}(): Argument #{position} (${parameter}) {why}"))
}

/// The answer, or what the function gives where ICU refuses, which intl keeps as its last error.
fn answered(function: &str, answer: Result<Mixed, grapheme::Failed>, otherwise: Mixed) -> Given {
    match answer {
        Ok(value) => Ok(value),
        Err(grapheme::Failed::Outside) => {
            Err(refused(function, 3, "offset", "must be contained in argument #1 ($haystack)"))
        }
        Err(grapheme::Failed::Icu(status, message)) => {
            failed(status, function, message);

            Ok(otherwise)
        }
    }
}

fn position(a: &[Mixed], function: &str, ignore_case: bool, last: bool) -> Given {
    let icu = here(function)?;
    let locale = a.get(3).map(bytes).unwrap_or_default();
    let how = Search { ignore_case, last, locale: &locale };
    let offset = a.get(2).map_or(0, int);
    let found = grapheme::position(icu, &bytes(at(a, 0)), &bytes(at(a, 1)), offset, how);
    let found = found.map(|found| found.map_or(Mixed::Bool(false), |found| Mixed::Int(found as i64)));

    answered(function, found, Mixed::Bool(false))
}

fn strstr(a: &[Mixed], function: &str, ignore_case: bool) -> Given {
    let icu = here(function)?;
    let locale = a.get(3).map(bytes).unwrap_or_default();
    let how = Search { ignore_case, last: false, locale: &locale };
    let (haystack, needle) = (bytes(at(a, 0)), bytes(at(a, 1)));
    let before = a.get(2).is_some_and(Mixed::to_bool);
    let part = grapheme::strstr(icu, &haystack, &needle, before, how);
    let part = part.map(|part| part.map_or(Mixed::Bool(false), |part| written(part.to_vec())));

    answered(function, part, Mixed::Bool(false))
}

fn told(a: &mut [Mixed], place: usize, value: Mixed) {
    if let Some(held) = a.get_mut(place) {
        *held = value;
    }
}

fn extract(a: &mut [Mixed]) -> Given {
    let icu = here("grapheme_extract")?;
    let text = bytes(at(a, 0));
    let size = int(at(a, 1));
    let kind = a.get(2).map_or(0, int);
    let mut start = a.get(3).map_or(0, int);
    if start < 0 {
        start += text.len() as i64;
    }
    told(a, 4, Mixed::Int(start));
    let counted = match kind {
        0 => Counted::Graphemes,
        1 => Counted::Bytes,
        2 => Counted::Characters,
        _ => {
            let why = "must be one of GRAPHEME_EXTR_COUNT, GRAPHEME_EXTR_MAXBYTES, or GRAPHEME_EXTR_MAXCHARS";

            return Err(refused("grapheme_extract", 3, "type", why));
        }
    };
    let outside = |message: &str| {
        icu::set_error(1, Some(format!("grapheme_extract(): {message}")));

        Ok(Mixed::Bool(false))
    };
    let Some(mut from) = usize::try_from(start).ok().filter(|&from| from < text.len() && i32::try_from(from).is_ok())
    else {
        return outside("start not contained in string");
    };
    if size < 0 {
        return Err(refused("grapheme_extract", 2, "size", "must be greater than or equal to 0"));
    }
    if i32::try_from(size).is_err() {
        return Err(refused("grapheme_extract", 2, "size", "is too large"));
    }
    if size == 0 {
        return Ok(written(Vec::new()));
    }
    // A start inside a character moves on to the next one.
    while text.get(from).is_some_and(|byte| !matches!(byte, 0x00..=0x7F | 0xC2..=0xF4)) {
        from += 1;
    }
    if from >= text.len() {
        return outside("grapheme_extract: invalid input string");
    }
    let rest = &text[from..];
    match grapheme::extract(icu, rest, usize::try_from(size).unwrap_or_default(), counted) {
        Ok(taken) => {
            told(a, 4, Mixed::Int((from + taken) as i64));

            Ok(written(rest[..taken].to_vec()))
        }
        failure => answered("grapheme_extract", failure.map(|_| Mixed::Null), Mixed::Bool(false)),
    }
}

/// `idn_to_ascii` or `idn_to_utf8`, which writes what it found of the domain.
fn domain(a: &mut [Mixed], function: &str, ascii: bool) -> Given {
    icu::set_error(icu::ZERO_ERROR, None);
    let icu = here(function)?;
    let domain = bytes(at(a, 0));
    if domain.is_empty() {
        return Err(refused(function, 1, "domain", "must not be empty"));
    }
    if a.get(2).is_some_and(|variant| int(variant) != 1) {
        return Err(refused(function, 2, "flags", "must be INTL_IDNA_VARIANT_UTS46"));
    }
    told(a, 3, Mixed::Array(Array::default()));
    let converted = match idn::converted(icu, &domain, a.get(1).map_or(0, int), ascii) {
        Ok(converted) => converted,
        Err(idn::Failed::TooLong) => return Ok(Mixed::Bool(false)),
        Err(idn::Failed::Icu(status, message)) => {
            failed(status, function, message);

            return Ok(Mixed::Bool(false));
        }
    };
    icu::set_error(converted.status, None);
    let mut found = Array::default();
    for (name, value) in [
        ("result", written(converted.result.clone())),
        ("isTransitionalDifferent", Mixed::Bool(converted.transitional_differs)),
        ("errors", Mixed::Int(i64::from(converted.errors))),
    ] {
        found.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
    }
    told(a, 3, Mixed::Array(found));

    Ok(if converted.errors == 0 { written(converted.result) } else { Mixed::Bool(false) })
}

/// `msgfmt_format_message`, ICU's MessageFormat of the pattern over the values, each by its key.
fn msgfmt_format_message(a: &[Mixed]) -> Given {
    const FUNCTION: &str = "msgfmt_format_message";
    let icu = here(FUNCTION)?;
    icu::set_error(icu::ZERO_ERROR, None);
    let mut locale = bytes(at(a, 0));
    if locale.is_empty() {
        locale = default_locale();
    }
    let pattern = bytes(at(a, 1));
    let mut values = Vec::new();
    for (key, value) in array_of(at(a, 2))?.entries() {
        let name = bytes(&key_value(&key));
        let value: &Mixed = &value;
        if matches!(value, Mixed::Array(_) | Mixed::Map(_) | Mixed::Set(_) | Mixed::Object(_) | Mixed::Resource(_)) {
            failed(icu::ILLEGAL_ARGUMENT_ERROR, FUNCTION, "No strategy to convert the value");

            return Ok(Mixed::Bool(false));
        }
        let (whole, number, text) = (int(value), float(value), bytes(value));
        values.push(Value { name, whole, number, text });
    }
    let not_utf8 = |text: &[u8]| std::str::from_utf8(text).is_err();
    if not_utf8(&pattern) || values.iter().any(|value| not_utf8(&value.name) || not_utf8(&value.text)) {
        failed(icu::INVALID_CHAR_FOUND, FUNCTION, "Invalid UTF-8 data in argument key or value");

        return Ok(Mixed::Bool(false));
    }
    match icu.format(&locale, &default_zone(), &pattern, &values) {
        Ok(message) => Ok(written(message)),
        Err(status) => {
            failed(status, FUNCTION, "Formatting message failed");

            Ok(Mixed::Bool(false))
        }
    }
}

/// The longest locale ext/intl takes, `INTL_MAX_LOCALE_LEN`.
const LONGEST_LOCALE: usize = 156;

/// `locale_lookup`, RFC 4647's lookup of a language range among tags.
fn locale_lookup(a: &[Mixed]) -> Given {
    let icu = here("locale_lookup")?;
    icu::set_error(icu::ZERO_ERROR, None);
    let fallback = given(a, 3).map(bytes);
    let mut range = bytes(at(a, 1));
    if range.is_empty() {
        range = fallback.clone().unwrap_or_else(default_locale);
    }
    let illegal = |why: &str| {
        icu::set_error(1, Some(format!("locale_lookup(): {why}")));

        Ok(Mixed::Null)
    };
    if range.len() > LONGEST_LOCALE {
        return illegal(&format!("Locale string too long, should be no longer than {LONGEST_LOCALE} characters"));
    }
    let tags = array_of(at(a, 0))?;
    if tags.is_empty() {
        return Ok(written(fallback.unwrap_or_default()));
    }
    // Each tag as it is matched, lowercased with `_` for `-`, beside the tag as it was given.
    let mut held = Vec::new();
    for (_, value) in tags.iter() {
        let refused = |kind: &'static [u8], why: &str| {
            Err((kind, format!("locale_lookup(): Argument #1 ($languageTag) must {why}")))
        };
        let Mixed::String(tag) = value else {
            return refused(b"TypeError", "only contain string values");
        };
        if tag.contains(&0) {
            return refused(b"ValueError", "not contain any null bytes");
        }
        if tag.is_empty() {
            return illegal("unable to canonicalize lang_tag");
        }
        held.push((matched(&tag), tag.to_vec()));
    }
    let canonical = a.get(2).is_some_and(Mixed::to_bool);
    if canonical {
        for (tag, _) in &mut held {
            let Some(found) = canonicalized(icu, tag) else {
                return illegal("unable to canonicalize lang_tag");
            };
            *tag = matched(&found);
        }
        let Some(found) = canonicalized(icu, &range) else {
            return illegal("unable to canonicalize loc_range");
        };
        range = found;
    }
    if range.is_empty() {
        return illegal("unable to canonicalize lang_tag");
    }
    let range = matched(&range);
    let mut end = range.len();
    let found = loop {
        if let Some((tag, original)) = held.iter().find(|(tag, _)| *tag == range[..end]) {
            break Some(if canonical { tag.clone() } else { original.clone() });
        }
        let Some(shorter) = shorter(&range, end) else {
            break None;
        };
        end = shorter;
    };

    Ok(written(found.filter(|found| !found.is_empty()).or(fallback).unwrap_or_default()))
}

fn matched(tag: &[u8]) -> Vec<u8> {
    tag.iter().map(|&byte| if byte == b'-' { b'_' } else { byte.to_ascii_lowercase() }).collect()
}

/// Where the next shorter range ends, `getStrrtokenPos`: at the separator before, or before a singleton's.
fn shorter(range: &[u8], end: usize) -> Option<usize> {
    let separates = |byte: u8| byte == b'_' || byte == b'-';
    let at = (0..end).rev().find(|&at| separates(range[at]) || range[at] == b'@')?;
    let cut = if at >= 2 && separates(range[at - 2]) { at - 2 } else { at };

    (cut >= 1).then_some(cut)
}

/// `uloc_canonicalize` of the locale, or nothing where ICU gives none.
fn canonicalized(icu: &Icu, locale: &[u8]) -> Option<Vec<u8>> {
    if locale.len() > LONGEST_LOCALE {
        return None;
    }
    let locale = CString::new(locale).ok()?;
    let mut out = vec![0u8; 512];
    loop {
        let mut status = icu::ZERO_ERROR;
        // SAFETY: ICU reads the NUL-terminated locale, and writes at most the capacity into `out`.
        let length = unsafe {
            let capacity = i32::try_from(out.len()).unwrap_or(i32::MAX);
            (icu.canonicalize)(locale.as_ptr(), out.as_mut_ptr().cast(), capacity, &raw mut status)
        };
        let length = usize::try_from(length).ok()?;
        if status == icu::BUFFER_OVERFLOW_ERROR {
            out.resize(length + 1, 0);
            continue;
        }
        if status > 0 || length == 0 {
            return None;
        }
        out.truncate(length);

        return Some(out);
    }
}
