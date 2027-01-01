//! The rows of ext/filter's functions, and what ext/filter/filter.c does around each filter.

use crate::value::no_object_key;
use std::borrow::Cow;

use super::Function;
use super::Given;
use super::array_of;
use super::at;
use super::bytes;
use super::call;
use super::float;
use super::int;
use super::written;
use crate::filter;
use crate::html;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::pcre;
use crate::string;
use crate::value::Key;
use crate::value::Text;

const VALIDATE_INT: i64 = 0x101;
const VALIDATE_BOOL: i64 = 0x102;
const VALIDATE_FLOAT: i64 = 0x103;
const VALIDATE_REGEXP: i64 = 0x110;
const VALIDATE_URL: i64 = 0x111;
const VALIDATE_EMAIL: i64 = 0x112;
const VALIDATE_IP: i64 = 0x113;
const VALIDATE_MAC: i64 = 0x114;
const VALIDATE_DOMAIN: i64 = 0x115;
const SANITIZE_STRING: i64 = 0x201;
const SANITIZE_ENCODED: i64 = 0x202;
const SPECIAL_CHARS: i64 = 0x203;
const UNSAFE_RAW: i64 = 0x204;
const SANITIZE_EMAIL: i64 = 0x205;
const SANITIZE_URL: i64 = 0x206;
const NUMBER_INT: i64 = 0x207;
const NUMBER_FLOAT: i64 = 0x208;
const FULL_SPECIAL_CHARS: i64 = 0x20a;
const ADD_SLASHES: i64 = 0x20b;
const CALLBACK: i64 = 0x400;

/// Each filter's name, in the order `filter_list` gives them.
const NAMES: [(&str, i64); 21] = [
    ("int", VALIDATE_INT),
    ("boolean", VALIDATE_BOOL),
    ("float", VALIDATE_FLOAT),
    ("validate_regexp", VALIDATE_REGEXP),
    ("validate_domain", VALIDATE_DOMAIN),
    ("validate_url", VALIDATE_URL),
    ("validate_email", VALIDATE_EMAIL),
    ("validate_ip", VALIDATE_IP),
    ("validate_mac", VALIDATE_MAC),
    ("string", SANITIZE_STRING),
    ("stripped", SANITIZE_STRING),
    ("encoded", SANITIZE_ENCODED),
    ("special_chars", SPECIAL_CHARS),
    ("full_special_chars", FULL_SPECIAL_CHARS),
    ("unsafe_raw", UNSAFE_RAW),
    ("email", SANITIZE_EMAIL),
    ("url", SANITIZE_URL),
    ("number_int", NUMBER_INT),
    ("number_float", NUMBER_FLOAT),
    ("add_slashes", ADD_SLASHES),
    ("callback", CALLBACK),
];

const STRIP_LOW: i64 = 0x4;
const STRIP_HIGH: i64 = 0x8;
const ENCODE_LOW: i64 = 0x10;
const ENCODE_HIGH: i64 = 0x20;
const ENCODE_AMP: i64 = 0x40;
const NO_ENCODE_QUOTES: i64 = 0x80;
const EMPTY_STRING_NULL: i64 = 0x100;
const STRIP_BACKTICK: i64 = 0x200;
const ALLOW_FRACTION: i64 = 0x1000;
const ALLOW_SCIENTIFIC: i64 = 0x4000;
const PATH_REQUIRED: i64 = 0x0004_0000;
const QUERY_REQUIRED: i64 = 0x0008_0000;
/// `FILTER_FLAG_HOSTNAME`, and `FILTER_FLAG_EMAIL_UNICODE`.
const HOSTNAME: i64 = 0x0010_0000;
const REQUIRE_ARRAY: i64 = 0x0100_0000;
const REQUIRE_SCALAR: i64 = 0x0200_0000;
const FORCE_ARRAY: i64 = 0x0400_0000;
const NULL_ON_FAILURE: i64 = 0x0800_0000;
const THROW_ON_FAILURE: i64 = 0x1000_0000;

const FAILED: &[u8] = b"Filter\\FilterFailedException";

type Thrown = (&'static [u8], String);

pub(super) const FILTERING: &[(&str, Function)] = &[
    ("filter_var(mixed $value, int $filter=, array|int $options=)", filter_var),
    ("filter_var_array(array $array, array|int $options=, bool $add_empty=)", filter_var_array),
    ("filter_list()", |_| Ok(Mixed::Array(Array::list(NAMES.iter().map(|(name, _)| Mixed::text(name.as_bytes())))))),
    ("filter_id(string $name)", |a| {
        let wanted = bytes(at(a, 0));
        let found = NAMES.iter().find(|(name, _)| name.as_bytes() == wanted);

        Ok(found.map_or(Mixed::Bool(false), |&(_, id)| Mixed::Int(id)))
    }),
];

/// One call's filter, its flags and its `options`.
struct Asked {
    function: &'static str,
    filter: i64,
    flags: i64,
    options: Option<Mixed>,
}

impl Asked {
    /// php_filter_call: reads the `options` of a call over the filter and the flags it was given.
    fn new(function: &'static str, filter: Option<i64>, arguments: Option<&Mixed>, mut flags: i64) -> Self {
        let mut asked = Self { function, filter: filter.unwrap_or(UNSAFE_RAW), flags, options: None };
        let scalar_alone = |flags: i64| {
            if flags & (REQUIRE_ARRAY | FORCE_ARRAY) == 0 { flags | REQUIRE_SCALAR } else { flags }
        };
        match arguments {
            Some(Mixed::Array(arguments)) => {
                if let Some(filter) = entry(arguments, b"filter") {
                    asked.filter = int(&filter);
                }
                if let Some(options) = entry(arguments, b"options") {
                    if asked.filter == CALLBACK {
                        asked.options = Some(options);
                        flags = 0;
                    } else if matches!(options, Mixed::Array(_)) {
                        asked.options = Some(options);
                    }
                }
                if let Some(given) = entry(arguments, b"flags") {
                    flags = scalar_alone(int(&given));
                }
            }
            given => {
                let given = given.map_or(0, int);
                if filter.is_some() {
                    flags = scalar_alone(given);
                } else {
                    asked.filter = given;
                }
            }
        }
        asked.flags = flags;

        asked
    }

    fn option(&self, name: &[u8]) -> Option<Mixed> {
        match &self.options {
            Some(Mixed::Array(options)) => entry(options, name),
            _ => None,
        }
    }

    fn text_option(&self, name: &[u8]) -> Option<Vec<u8>> {
        match self.option(name) {
            Some(Mixed::String(text)) => Some(text.to_vec()),
            _ => None,
        }
    }

    /// What a value that fails validation answers.
    fn failed(&self) -> Mixed {
        if self.flags & (NULL_ON_FAILURE | THROW_ON_FAILURE) == 0 { Mixed::Bool(false) } else { Mixed::Null }
    }

    /// php_filter_call, on the value it is given.
    fn call(&self, value: &Mixed, argument: u32) -> Given {
        if self.flags & NULL_ON_FAILURE != 0 && self.flags & THROW_ON_FAILURE != 0 {
            let why = format!(
                "{}(): Argument #{argument} ($options) cannot use both FILTER_NULL_ON_FAILURE and \
                 FILTER_THROW_ON_FAILURE",
                self.function,
            );

            return Err((b"ValueError", why));
        }
        let refused = |why: String| {
            if self.flags & THROW_ON_FAILURE != 0 { Err((FAILED, why)) } else { Ok(self.failed()) }
        };
        match value {
            Mixed::Array(_) if self.flags & REQUIRE_SCALAR != 0 => {
                refused("filter validation failed: not a scalar value (got an array)".to_owned())
            }
            Mixed::Array(values) => self.each(values),
            value if self.flags & REQUIRE_ARRAY != 0 => {
                refused(format!("filter validation failed: not an array (got {})", names::type_name(value)))
            }
            value => {
                let answer = self.one(value)?;
                if self.flags & FORCE_ARRAY == 0 {
                    return Ok(answer);
                }

                Ok(Mixed::Array(Array::list([answer])))
            }
        }
    }

    fn each(&self, values: &Array) -> Given {
        let mut filtered = Array::new();
        for (key, value) in values.iter() {
            let answer = match &value {
                Mixed::Array(deeper) => self.each(deeper)?,
                value => self.one(value)?,
            };
            filtered.insert(key, answer);
        }

        Ok(Mixed::Array(filtered))
    }

    /// php_zval_filter: the value as a text, filtered, or the `default` option where it fails.
    fn one(&self, value: &Mixed) -> Given {
        let known = NAMES.iter().find(|(_, id)| *id == self.filter);
        let (name, filter) = known.copied().unwrap_or(("unsafe_raw", UNSAFE_RAW));
        let text = match value {
            Mixed::Object(_) => {
                let class = names::class_of(value, b"");
                if !names::has_method(&class, b"__toString") {
                    if self.flags & THROW_ON_FAILURE != 0 {
                        let class = String::from_utf8_lossy(&class);
                        let why =
                            format!("filter validation failed: object of type {class} has no __toString() method");

                        return Err((FAILED, why));
                    }

                    return Ok(self.or_default(self.failed()));
                }
                let method = Array::list([value.clone(), Mixed::text(b"__toString")]);

                bytes(&call(&Mixed::Array(method), Vec::new())?)
            }
            value => bytes(value),
        };
        let answer = match self.filtered(filter, &text)? {
            Some(answer) => answer,
            None if self.flags & THROW_ON_FAILURE != 0 => {
                let text = String::from_utf8_lossy(&text);
                let why = format!("filter validation failed: filter {name} not satisfied by '{text}'");

                return Err((FAILED, why));
            }
            None => self.failed(),
        };

        Ok(self.or_default(answer))
    }

    fn or_default(&self, answer: Mixed) -> Mixed {
        let failure = if self.flags & NULL_ON_FAILURE != 0 {
            matches!(answer, Mixed::Null)
        } else {
            matches!(answer, Mixed::Bool(false))
        };

        failure.then(|| self.option(b"default")).flatten().unwrap_or(answer)
    }

    /// What `filter` answers of `text`, or `None` where the text fails it.
    fn filtered(&self, filter: i64, text: &[u8]) -> Result<Option<Mixed>, Thrown> {
        let flags = self.flags;
        let kept = |valid: bool| valid.then(|| Mixed::text(text));
        let value_error = |why: &str| (b"ValueError".as_slice(), format!("{}(): {why}", self.function));

        Ok(match filter {
            VALIDATE_INT => filter::int(text, flags)
                .filter(|&found| {
                    self.option(b"min_range").is_none_or(|least| found >= int(&least))
                        && self.option(b"max_range").is_none_or(|most| found <= int(&most))
                })
                .map(Mixed::Int),
            VALIDATE_BOOL => filter::boolean(text).map(Mixed::Bool),
            VALIDATE_FLOAT => {
                let decimal = match self.text_option(b"decimal") {
                    Some(decimal) => match decimal[..] {
                        [decimal] => decimal,
                        _ => return Err(value_error("\"decimal\" option must be one character long")),
                    },
                    None => b'.',
                };
                let thousands = self.text_option(b"thousand");
                if thousands.as_ref().is_some_and(Vec::is_empty) {
                    return Err(value_error("\"thousand\" option must not be empty"));
                }
                filter::float(text, flags, decimal, thousands.as_deref().unwrap_or(b"',."))
                    .filter(|&found| {
                        self.option(b"min_range").is_none_or(|least| found >= float(&least))
                            && self.option(b"max_range").is_none_or(|most| found <= float(&most))
                    })
                    .map(Mixed::Float)
            }
            VALIDATE_REGEXP => {
                let Some(pattern) = self.text_option(b"regexp") else {
                    return Err(value_error("\"regexp\" option is missing"));
                };
                kept(pcre::preg_test(&pattern, text, &mut names::warn) == Ok(true))
            }
            VALIDATE_URL => {
                let (path, query) = (flags & PATH_REQUIRED != 0, flags & QUERY_REQUIRED != 0);
                kept(filter::url_holding(text, path, query))
            }
            VALIDATE_EMAIL if flags & HOSTNAME != 0 => kept(filter::unicode_email(text)),
            VALIDATE_EMAIL => kept(filter::email(text)),
            VALIDATE_IP => kept(filter::ip(text, flags)),
            VALIDATE_MAC => {
                let separator = match self.text_option(b"separator") {
                    Some(separator) => match separator[..] {
                        [separator] => Some(separator),
                        _ => return Err(value_error("\"separator\" option must be one character long")),
                    },
                    None => None,
                };
                kept(filter::mac(text, separator))
            }
            VALIDATE_DOMAIN if flags & HOSTNAME != 0 => kept(filter::hostname(text)),
            VALIDATE_DOMAIN => kept(filter::domain(text)),
            CALLBACK => {
                let callback = self.options.clone().unwrap_or(Mixed::Null);
                if !names::is_callable(&callback) {
                    let why = format!("{}(): Option must be a valid callback", self.function);

                    return Err((b"TypeError", why));
                }

                Some(call(&callback, vec![Mixed::text(text)])?)
            }
            _ => Some(sanitized(filter, flags, text)),
        })
    }
}

fn entry(array: &Array, name: &[u8]) -> Option<Mixed> {
    array.get(&Key::Text(Text::new(name.to_vec())))
}

/// The bytes `flags` strip from a text before it is encoded.
fn stripped(flags: i64, text: &[u8]) -> Cow<'_, [u8]> {
    if flags & (STRIP_LOW | STRIP_HIGH | STRIP_BACKTICK) == 0 {
        return Cow::Borrowed(text);
    }
    let held = |byte: &u8| {
        !(*byte >= 127 && flags & STRIP_HIGH != 0
            || *byte < 32 && flags & STRIP_LOW != 0
            || *byte == b'`' && flags & STRIP_BACKTICK != 0)
    };

    Cow::Owned(text.iter().copied().filter(held).collect())
}

/// sanitizing_filters.c.
fn sanitized(filter: i64, flags: i64, text: &[u8]) -> Mixed {
    let asked = |byte: u8| {
        byte == b'&' && flags & ENCODE_AMP != 0
            || byte < 32 && flags & ENCODE_LOW != 0
            || byte >= 127 && flags & ENCODE_HIGH != 0
    };
    let only = |held: &[u8]| {
        written(text.iter().copied().filter(|byte| byte.is_ascii_alphanumeric() || held.contains(byte)).collect())
    };
    let digits = |held: &[u8]| {
        written(text.iter().copied().filter(|byte| byte.is_ascii_digit() || held.contains(byte)).collect())
    };
    let emptied = |left: Vec<u8>| {
        if left.is_empty() && flags & EMPTY_STRING_NULL != 0 { Mixed::Null } else { written(left) }
    };

    match filter {
        SANITIZE_STRING => {
            let quotes = flags & NO_ENCODE_QUOTES == 0;
            let encoded =
                filter::entities(&stripped(flags, text), |byte| quotes && matches!(byte, b'\'' | b'"') || asked(byte));

            emptied(string::strip_tags(&encoded, None))
        }
        SANITIZE_ENCODED => written(filter::percent_encoded(&stripped(flags, text))),
        SPECIAL_CHARS => written(filter::entities(&stripped(flags, text), |byte| {
            matches!(byte, b'\'' | b'"' | b'<' | b'>' | b'&') || byte < 32 || byte >= 127 && flags & ENCODE_HIGH != 0
        })),
        FULL_SPECIAL_CHARS => {
            let quotes = if flags & NO_ENCODE_QUOTES == 0 { 3 } else { 0 };

            written(html::htmlentities(text, quotes, None, false, &mut names::warn).into_owned())
        }
        SANITIZE_EMAIL => only(b"!#$%&'*+-=?^_`{|}~@.[]"),
        SANITIZE_URL => only(b"$-_.+!*'(),{}|\\^~[]`<>#%\";/?:@&="),
        NUMBER_INT => digits(b"+-"),
        NUMBER_FLOAT => {
            let mut held = b"+-".to_vec();
            for (flag, bytes) in
                [(ALLOW_FRACTION, &b"."[..]), (filter::ALLOW_THOUSAND, b","), (ALLOW_SCIENTIFIC, b"eE")]
            {
                if flags & flag != 0 {
                    held.extend_from_slice(bytes);
                }
            }

            digits(&held)
        }
        ADD_SLASHES => written(string::addslashes(text)),
        _ if flags != 0 && !text.is_empty() => written(filter::entities(&stripped(flags, text), asked)),
        _ if flags & EMPTY_STRING_NULL != 0 && text.is_empty() => Mixed::Null,
        _ => Mixed::text(text),
    }
}

/// Whether a filter of this id is one PHP knows, with its warning where it isn't.
fn known(function: &str, filter: i64) -> bool {
    let known = NAMES.iter().any(|(_, id)| *id == filter);
    if !known {
        names::warn(&format!("{function}(): Unknown filter with ID {filter}"));
    }

    known
}

pub(super) fn filter_var(a: &[Mixed]) -> Given {
    let filter = a.get(1).map_or(UNSAFE_RAW, int);
    if !known("filter_var", filter) {
        return Ok(Mixed::Bool(false));
    }

    Asked::new("filter_var", Some(filter), a.get(2), REQUIRE_SCALAR).call(at(a, 0), 3)
}

fn filter_var_array(a: &[Mixed]) -> Given {
    let values = array_of(at(a, 0))?;
    let add_empty = a.get(2).is_none_or(Mixed::to_bool);
    let Some(Mixed::Array(definition)) = a.get(1) else {
        let filter = a.get(1).map_or(UNSAFE_RAW, int);
        if !known("filter_var_array", filter) {
            return Ok(Mixed::Bool(false));
        }

        return Asked { function: "filter_var_array", filter, flags: REQUIRE_ARRAY, options: None }.call(at(a, 0), 2);
    };
    let mut filtered = Array::new();
    for (key, wanted) in definition.iter() {
        let refused =
            |kind: &'static [u8], why: &str| Err((kind, format!("filter_var_array(): Argument #2 ($options) {why}")));
        match &key {
            Key::Word(_) => return refused(b"TypeError", "must contain only string keys"),
            Key::Text(name) if name.is_empty() => return refused(b"ValueError", "cannot contain empty keys"),
            Key::Text(_) => {}
            Key::Object(_) => no_object_key(),
        }
        let Some(value) = values.get(&key) else {
            if add_empty {
                filtered.insert(key, Mixed::Null);
            }
            continue;
        };
        if !matches!(wanted, Mixed::Array(_)) {
            known("filter_var_array", int(&wanted));
        }
        let asked = Asked::new("filter_var_array", None, Some(&wanted), REQUIRE_SCALAR);
        filtered.insert(key, asked.call(&value, 2)?);
    }

    Ok(Mixed::Array(filtered))
}
