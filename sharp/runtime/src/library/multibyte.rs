//! The rows of ext/mbstring's functions.

use std::borrow::Cow;

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::given;
use super::int;
use super::written;
use crate::Warn;
use crate::iconv;
use crate::ini;
use crate::mbstring;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::value::Text;

/// `STR_PAD_RIGHT`, the side `mb_str_pad` pads where the call names none.
const PAD_RIGHT: i64 = 1;

pub(super) const MULTIBYTE: &[(&str, Function)] = &[
    ("iconv(string $from_encoding, string $to_encoding, string $string)", |a| {
        let (from, to) = (bytes(at(a, 0)), bytes(at(a, 1)));
        if too_long("iconv", &from) || too_long("iconv", &to) {
            return Ok(Mixed::Bool(false));
        }
        let converted = iconv::iconv(&from, &to, &bytes(at(a, 2)));

        Ok(converted.map_or_else(|failed| refused("iconv", failed, &from, &to), written))
    }),
    ("iconv_mime_decode(string $string, int $mode=, ?string $encoding=)", |a| {
        let encoding = iconv_encoding(a, 2);
        if too_long("iconv_mime_decode", &encoding) {
            return Ok(Mixed::Bool(false));
        }
        let decoded = iconv::iconv_mime_decode(&bytes(at(a, 0)), super::given(a, 1).map_or(0, int), &encoding);

        Ok(decoded.map_or_else(|failed| refused("iconv_mime_decode", failed, b"???", &encoding), written))
    }),
    ("iconv_strlen(string $string, ?string $encoding=)", |a| {
        let encoding = iconv_encoding(a, 1);
        if too_long("iconv_strlen", &encoding) {
            return Ok(Mixed::Bool(false));
        }
        let length = iconv::iconv_strlen(&bytes(at(a, 0)), &encoding);

        Ok(length.map_or_else(|failed| refused("iconv_strlen", failed, &encoding, b"UCS-4LE"), Mixed::Int))
    }),
    ("iconv_substr(string $string, int $offset, ?int $length=, ?string $encoding=)", |a| {
        let encoding = iconv_encoding(a, 3);
        if too_long("iconv_substr", &encoding) {
            return Ok(Mixed::Bool(false));
        }
        let length = super::given(a, 2).map(int);
        let part = iconv::iconv_substr(&bytes(at(a, 0)), int(at(a, 1)), length, &encoding);

        Ok(part.map_or_else(|failed| refused("iconv_substr", failed, &encoding, b"UCS-4LE"), written))
    }),
    ("mb_strlen(string $string, ?string $encoding=)", |a| {
        let encoding = encoding(a, 1);
        let length = mbstring::mb_strlen(bytes(at(a, 0)).as_slice(), encoding.as_deref(), &mut names::warn);

        Ok(Mixed::Int(length.map_err(thrown)?))
    }),
    ("mb_substr_count(string $haystack, string $needle, ?string $encoding=)", |a| {
        let (haystack, needle, encoding) = (bytes(at(a, 0)), bytes(at(a, 1)), encoding(a, 2));
        let count = mbstring::mb_substr_count(haystack.as_slice(), &needle, encoding.as_deref(), &mut names::warn);

        Ok(Mixed::Int(count.map_err(thrown)?))
    }),
    ("mb_str_split(string $string, int $length=, ?string $encoding=)", |a| {
        let (length, encoding) = (a.get(1).map_or(1, int), encoding(a, 2));
        let pieces = mbstring::mb_str_split(&bytes(at(a, 0)), length, encoding.as_deref(), &mut names::warn);

        Ok(Mixed::Array(pieces.map_err(thrown)?))
    }),
    ("mb_convert_case(string $string, int $mode, ?string $encoding=)", |a| {
        let encoding = encoding(a, 2);
        let cased = mbstring::mb_convert_case(&bytes(at(a, 0)), int(at(a, 1)), encoding.as_deref(), &mut names::warn);

        Ok(written(cased.map_err(thrown)?))
    }),
    ("mb_strtoupper(string $string, ?string $encoding=)", |a| {
        let cased = mbstring::mb_strtoupper(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(written(cased.map_err(thrown)?))
    }),
    ("mb_strtolower(string $string, ?string $encoding=)", |a| {
        let cased = mbstring::mb_strtolower(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(written(cased.map_err(thrown)?))
    }),
    ("mb_ucfirst(string $string, ?string $encoding=)", |a| {
        let cased = mbstring::mb_ucfirst(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(written(cased.map_err(thrown)?))
    }),
    ("mb_lcfirst(string $string, ?string $encoding=)", |a| {
        let cased = mbstring::mb_lcfirst(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(written(cased.map_err(thrown)?))
    }),
    ("mb_str_pad(string $string, int $length, string $pad_string=, int $pad_type=, ?string $encoding=)", |a| {
        let pad = a.get(2).map_or_else(|| b" ".to_vec(), bytes);
        let (side, encoding) = (a.get(3).map_or(PAD_RIGHT, int), encoding(a, 4));
        let text = bytes(at(a, 0));
        let padded =
            mbstring::mb_str_pad(text.as_slice(), int(at(a, 1)), &pad, side, encoding.as_deref(), &mut names::warn);

        Ok(written(padded.map_err(thrown)?))
    }),
    ("mb_strwidth(string $string, ?string $encoding=)", |a| {
        let width = mbstring::mb_strwidth(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(Mixed::Int(width.map_err(thrown)?))
    }),
    ("mb_strimwidth(string $string, int $start, int $width, string $trim_marker=, ?string $encoding=)", |a| {
        let marker = a.get(3).map_or_else(Vec::new, bytes);
        let (start, width, encoding) = (int(at(a, 1)), int(at(a, 2)), encoding(a, 4));
        let trimmed =
            mbstring::mb_strimwidth(&bytes(at(a, 0)), start, width, &marker, encoding.as_deref(), &mut names::warn);

        Ok(written(trimmed.map_err(thrown)?))
    }),
    ("mb_strcut(string $string, int $start, ?int $length=, ?string $encoding=)", |a| {
        let (start, length, encoding) = (int(at(a, 1)), given(a, 2).map(int), encoding(a, 3));
        let cut = mbstring::mb_strcut(&bytes(at(a, 0)), start, length, encoding.as_deref(), &mut names::warn);

        Ok(written(cut.map_err(thrown)?))
    }),
    ("mb_ord(string $string, ?string $encoding=)", |a| {
        let code = mbstring::mb_ord(&bytes(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(code.map_err(thrown)?.map_or(Mixed::Bool(false), Mixed::Int))
    }),
    ("mb_chr(int $codepoint, ?string $encoding=)", |a| {
        let character = mbstring::mb_chr(int(at(a, 0)), encoding(a, 1).as_deref(), &mut names::warn);

        Ok(character.map_err(thrown)?.map_or(Mixed::Bool(false), written))
    }),
    ("mb_scrub(string $string, ?string $encoding=)", |a| {
        // A `string` is passed as it is, with what it keeps of its bytes, and given back where it is valid.
        let held = match at(a, 0) {
            Mixed::String(text) => text.clone(),
            other => Text::new(bytes(other)),
        };
        let scrubbed = mbstring::mb_scrub(&held, encoding(a, 1).as_deref(), &mut names::warn).map_err(thrown)?;

        Ok(Mixed::String(match scrubbed {
            Cow::Borrowed(_) => held.clone(),
            Cow::Owned(changed) => Text::new(changed),
        }))
    }),
    ("mb_check_encoding(array|string|null $value=, ?string $encoding=)", |a| {
        let value = a.first().cloned().unwrap_or(Mixed::Null);
        let checked = mbstring::mb_check_encoding(&value, encoding(a, 1).as_deref(), &mut names::warn);

        Ok(Mixed::Bool(checked.map_err(thrown)?))
    }),
    ("mb_internal_encoding(?string $encoding=)", |a| {
        let Some(name) = encoding(a, 0) else {
            return Ok(Mixed::text(mbstring::mb_internal_encoding()));
        };
        mbstring::mb_set_internal_encoding(&name).map_err(thrown)?;

        Ok(Mixed::Bool(true))
    }),
    ("mb_language(?string $language=)", |a| {
        let Some(name) = given(a, 0).map(bytes) else {
            return Ok(Mixed::text(mbstring::mb_language().as_bytes()));
        };
        mbstring::mb_set_language(&name).map_err(thrown)?;

        Ok(Mixed::Bool(true))
    }),
    ("mb_http_output(?string $encoding=)", |a| {
        let Some(name) = given(a, 0).map(bytes) else {
            return Ok(Mixed::text(mbstring::mb_http_output()));
        };
        mbstring::mb_set_http_output(&name).map_err(thrown)?;

        Ok(Mixed::Bool(true))
    }),
    // A program run from a command line takes no request's input.
    ("mb_http_input(?string $type=)", |a| {
        let Some(kind) = given(a, 0).map(bytes) else {
            return Ok(mbstring::mb_http_input().map_or(Mixed::Bool(false), Mixed::text));
        };
        let unlisted = || {
            let why = "mb_http_input(): Argument #1 ($type) must be one of \"G\", \"P\", \"C\", \"S\", \"I\", or \"L\"";

            (b"ValueError".as_slice(), why.to_owned())
        };
        let [kind] = kind[..] else {
            return Err(unlisted());
        };

        match kind.to_ascii_uppercase() {
            b'G' | b'P' | b'C' | b'S' => Ok(Mixed::Bool(false)),
            b'I' => Ok(Mixed::Array(Array::list([Mixed::text(b"UTF-8")]))),
            b'L' => Ok(Mixed::text(b"UTF-8")),
            _ => Err(unlisted()),
        }
    }),
    (
        "mb_encode_mimeheader(string $string, ?string $charset=, ?string $transfer_encoding=, string $newline=, \
         int $indent=)",
        |a| {
            let charset = given(a, 1).map(bytes);
            let transfer = given(a, 2).map_or_else(Vec::new, bytes);
            let linefeed = a.get(3).map_or_else(|| b"\r\n".to_vec(), bytes);
            let indent = a.get(4).map_or(0, int);
            let text = bytes(at(a, 0));
            let warn = &mut names::warn;
            let header = mbstring::mb_encode_mimeheader(&text, charset.as_deref(), &transfer, &linefeed, indent, warn);

            header.map(written).map_err(thrown)
        },
    ),
    ("mb_decode_mimeheader(string $string)", |a| Ok(written(mbstring::mb_decode_mimeheader(&bytes(at(a, 0)))))),
    ("mb_substitute_character(string|int|null $substitute_character=)", |a| {
        let Some(substitute) = given(a, 0) else {
            return Ok(mbstring::mb_substitute_character());
        };
        mbstring::mb_set_substitute_character(substitute).map_err(thrown)?;

        Ok(Mixed::Bool(true))
    }),
    ("mb_preferred_mime_name(string $encoding)", |a| {
        let name = mbstring::mb_preferred_mime_name(&bytes(at(a, 0)), &mut names::warn).map_err(thrown)?;

        Ok(name.map_or(Mixed::Bool(false), Mixed::text))
    }),
    ("mb_list_encodings()", |_| Ok(Mixed::Array(mbstring::mb_list_encodings()))),
    ("mb_encoding_aliases(string $encoding)", |a| {
        let aliases = mbstring::mb_encoding_aliases(&bytes(at(a, 0)), &mut names::warn);

        Ok(Mixed::Array(aliases.map_err(thrown)?))
    }),
    ("mb_detect_encoding(string $string, array|string|null $encodings=, bool $strict=)", |a| {
        let strict = a.get(2).is_some_and(Mixed::to_bool);
        let found = mbstring::mb_detect_encoding(&bytes(at(a, 0)), given(a, 1), strict, &mut names::warn);

        Ok(found.map_err(thrown)?.map_or(Mixed::Bool(false), Mixed::text))
    }),
    ("mb_detect_order(array|string|null $encoding=)", |a| {
        let Some(order) = given(a, 0) else {
            return Ok(Mixed::Array(mbstring::mb_detect_order()));
        };
        mbstring::mb_set_detect_order(order, &mut names::warn).map_err(thrown)?;

        Ok(Mixed::Bool(true))
    }),
    ("mb_strpos(string $haystack, string $needle, int $offset=, ?string $encoding=)", |a| {
        positioned(a, mbstring::mb_strpos)
    }),
    ("mb_strrpos(string $haystack, string $needle, int $offset=, ?string $encoding=)", |a| {
        positioned(a, mbstring::mb_strrpos)
    }),
    ("mb_stripos(string $haystack, string $needle, int $offset=, ?string $encoding=)", |a| {
        positioned(a, mbstring::mb_stripos)
    }),
    ("mb_strripos(string $haystack, string $needle, int $offset=, ?string $encoding=)", |a| {
        positioned(a, mbstring::mb_strripos)
    }),
    ("mb_strstr(string $haystack, string $needle, bool $before_needle=, ?string $encoding=)", |a| {
        parted(a, mbstring::mb_strstr)
    }),
    ("mb_strrchr(string $haystack, string $needle, bool $before_needle=, ?string $encoding=)", |a| {
        parted(a, mbstring::mb_strrchr)
    }),
    ("mb_stristr(string $haystack, string $needle, bool $before_needle=, ?string $encoding=)", |a| {
        parted(a, mbstring::mb_stristr)
    }),
    ("mb_strrichr(string $haystack, string $needle, bool $before_needle=, ?string $encoding=)", |a| {
        parted(a, mbstring::mb_strrichr)
    }),
    ("mb_trim(string $string, ?string $characters=, ?string $encoding=)", |a| trimmed(a, mbstring::mb_trim)),
    ("mb_ltrim(string $string, ?string $characters=, ?string $encoding=)", |a| trimmed(a, mbstring::mb_ltrim)),
    ("mb_rtrim(string $string, ?string $characters=, ?string $encoding=)", |a| trimmed(a, mbstring::mb_rtrim)),
    ("mb_convert_encoding(array|string $string, string $to_encoding, array|string|null $from_encoding=)", converted),
];

type Position = fn(&[u8], &[u8], i64, Option<&[u8]>, &mut Warn<'_>) -> Result<Option<i64>, mbstring::ValueError>;
type Part = fn(&[u8], &[u8], bool, Option<&[u8]>, &mut Warn<'_>) -> Result<Option<Vec<u8>>, mbstring::ValueError>;
type Trim = fn(&[u8], Option<&[u8]>, Option<&[u8]>, &mut Warn<'_>) -> Result<Vec<u8>, mbstring::ValueError>;

fn positioned(a: &[Mixed], search: Position) -> Given {
    let (haystack, needle, offset) = (bytes(at(a, 0)), bytes(at(a, 1)), a.get(2).map_or(0, int));
    let found = search(&haystack, &needle, offset, encoding(a, 3).as_deref(), &mut names::warn).map_err(thrown)?;

    Ok(found.map_or(Mixed::Bool(false), Mixed::Int))
}

fn parted(a: &[Mixed], search: Part) -> Given {
    let (haystack, needle, before) = (bytes(at(a, 0)), bytes(at(a, 1)), a.get(2).is_some_and(Mixed::to_bool));
    let found = search(&haystack, &needle, before, encoding(a, 3).as_deref(), &mut names::warn).map_err(thrown)?;

    Ok(found.map_or(Mixed::Bool(false), written))
}

fn trimmed(a: &[Mixed], trim: Trim) -> Given {
    let characters = given(a, 1).map(bytes);
    let left = trim(&bytes(at(a, 0)), characters.as_deref(), encoding(a, 2).as_deref(), &mut names::warn);

    Ok(written(left.map_err(thrown)?))
}

/// PHP's `ValueError`, as a row throws it.
fn thrown(error: mbstring::ValueError) -> (&'static [u8], String) {
    (b"ValueError", error.0)
}

/// The encoding the argument at `place` names, or `None` for the internal one.
fn encoding(arguments: &[Mixed], place: usize) -> Option<Vec<u8>> {
    given(arguments, place).map(bytes)
}

fn converted(a: &[Mixed]) -> Given {
    let to = bytes(at(a, 1));
    let answer = mbstring::mb_convert_encoding(at(a, 0), &to, given(a, 2), &mut names::warn);

    Ok(answer.map_err(thrown)?.unwrap_or(Mixed::Bool(false)))
}

/// The encoding an iconv function was given, or else the first one the settings name, as PHP's picks it.
fn iconv_encoding(a: &[Mixed], place: usize) -> Vec<u8> {
    let given = super::given(a, place).map(bytes);

    let settings = [b"iconv.internal_encoding".as_slice(), b"internal_encoding", b"default_charset"];
    let named = || settings.into_iter().filter_map(ini::ini_get).find(|name| !name.is_empty());

    given.or_else(named).unwrap_or_default()
}

fn too_long(function: &str, encoding: &[u8]) -> bool {
    let long = encoding.len() >= 64;
    if long {
        let why = "Encoding parameter exceeds the maximum allowed length of 64 characters";
        names::warn(&format!("{function}(): {why}"));
    }

    long
}

/// Says why an iconv function gives `false`.
fn refused(function: &str, failed: iconv::Failed, from: &[u8], to: &[u8]) -> Mixed {
    let notice = |what: &str| {
        names::raise_error(crate::handlers::E_NOTICE, &format!("{function}(): Detected {what} in input string"));
    };
    match failed {
        iconv::Failed::Encoding => {
            let (from, to) = (String::from_utf8_lossy(from), String::from_utf8_lossy(to));
            let why = format!("Wrong encoding, conversion from \"{from}\" to \"{to}\" is not allowed");
            names::warn(&format!("{function}(): {why}"));
        }
        iconv::Failed::Illegal => notice("an illegal character"),
        iconv::Failed::Incomplete => notice("an incomplete multibyte character"),
        iconv::Failed::Malformed => names::warn(&format!("{function}(): Malformed string")),
    }

    Mixed::Bool(false)
}
