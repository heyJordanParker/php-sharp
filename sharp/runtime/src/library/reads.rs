//! How a function that a text calls reads its arguments and gives its value, and the ones compiled code calls by no name.

use std::borrow::Cow;
use std::cell::Cell;

use crate::Scalar;
use crate::json;
use crate::json::JsonError;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::mixed::key_of;
use crate::mixed::text_of;
use crate::names;
use crate::number;
use crate::url;
use crate::value::Key;
use crate::value::Text;

pub(super) const JSON_OBJECT_AS_ARRAY: i64 = 1;
pub(super) const JSON_THROW_ON_ERROR: i64 = 1 << 22;

thread_local! {
    /// Why the last JSON call that did not throw failed, for `json_last_error`.
    pub(super) static JSON_FAILED: Cell<Option<JsonError>> = const { Cell::new(None) };
}

/// What a function gives: its value, or the class PHP throws and why.
pub(super) type Refusal = (&'static [u8], String);
pub(super) type Given = Result<Mixed, Refusal>;

/// A function as a text calls it.
pub(super) type Function = fn(&[Mixed]) -> Given;

/// The argument at the place, which a function reads only where the table says it is given.
pub(super) fn at(arguments: &[Mixed], place: usize) -> &Mixed {
    arguments.get(place).unwrap_or(&Mixed::Null)
}

pub(super) fn written(bytes: Vec<u8>) -> Mixed {
    Mixed::String(Text::new(bytes))
}

pub(super) fn bytes(value: &Mixed) -> Vec<u8> {
    text_of(value, &mut names::warn)
}

pub(super) fn int(value: &Mixed) -> i64 {
    match value {
        Mixed::Int(value) => *value,
        Mixed::Float(value) => *value as i64,
        Mixed::String(text) => number::intval(text, 10),
        other => i64::from(other.to_bool()),
    }
}

pub(super) fn float(value: &Mixed) -> f64 {
    match value {
        Mixed::Float(value) => *value,
        Mixed::String(text) => Scalar::String(text).to_float(),
        other => int(other) as f64,
    }
}

pub(super) fn array_of(value: &Mixed) -> Result<Array, (&'static [u8], String)> {
    // Compiled code passes a `Map` and a `Set` as themselves.
    match value.clone().received() {
        Mixed::Array(array) => Ok(array),
        other => {
            let why = format!("An argument must be of type array, {} given", String::from_utf8_lossy(other.gettype()));

            Err((b"TypeError", why))
        }
    }
}

pub(super) fn key(value: &Mixed) -> Key {
    match value {
        Mixed::String(text) => key_of(text),
        Mixed::Null => key_of(&Text::new(Vec::new())),
        other => Key::Word(int(other)),
    }
}

/// The argument at the place, when the call gives one that is not null.
pub(super) fn given(arguments: &[Mixed], place: usize) -> Option<&Mixed> {
    arguments.get(place).filter(|held| !matches!(held, Mixed::Null))
}

/// The flags of a JSON call, refused where one is none of `answered`.
pub(super) fn json_flags(arguments: &[Mixed], place: usize, function: &str, answered: i64) -> Result<i64, Refusal> {
    let flags = arguments.get(place).map_or(0, int);
    if flags & !(answered | JSON_THROW_ON_ERROR) != 0 {
        return Err((b"Error", format!("{function}() with the flags {flags} is not answered yet")));
    }

    Ok(flags)
}

/// PHP's `$depth`, which is above 0.
pub(super) fn json_depth(arguments: &[Mixed], place: usize, function: &str) -> Result<usize, Refusal> {
    let depth = arguments.get(place).map_or(512, int);
    let why = format!("{function}(): Argument #{} ($depth) must be greater than 0", place + 1);

    usize::try_from(depth).ok().filter(|&depth| depth > 0).ok_or((b"ValueError", why))
}

/// Gives what a JSON call gave, and on failure either throws PHP's `JsonException` or gives `failed` and keeps why
/// for `json_last_error`.
pub(super) fn json_given(given: Result<Mixed, JsonError>, flags: i64, failed: Mixed) -> Given {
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

pub(super) fn json_decode(arguments: &[Mixed]) -> Given {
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

pub(super) fn parse_url(arguments: &[Mixed]) -> Given {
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

/// PHP's `parse_url` of the whole URL, as compiled code calls it.
pub(crate) fn parsed_url(url: &Text) -> Mixed {
    parse_url(&[Mixed::String(url.clone())]).unwrap_or(Mixed::Bool(false))
}

/// Calls what PHP takes as a callable, and takes what it gives.
pub(super) fn call(callable: &Mixed, arguments: Vec<Mixed>) -> Given {
    returned(names::call_value(callable, arguments))
}

/// What a call of a value gave, where it was callable and threw nothing.
pub(super) fn returned(given: Option<Mixed>) -> Given {
    let Some(returned) = given else {
        return Err((b"TypeError", "A value of this type is not callable".to_owned()));
    };
    if crate::throw::throwing() {
        return Err((b"Error", String::new()));
    }

    Ok(returned)
}
