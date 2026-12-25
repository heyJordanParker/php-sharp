//! The rows of the functions that ask the system: of streams, of other programs, of its log, and ext/iconv's.

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::given;
use super::int;
use super::stat_array;
use super::streamed;
use super::written;
use crate::file;
use crate::handlers;
use crate::iconv;
use crate::iconv::Failure;
use crate::ini;
use crate::mixed::Mixed;
use crate::names;

/// The most bytes of an encoding's name PHP takes.
const ENCODING_NAME: usize = 64;

pub(super) const SYSTEM: &[(&str, Function)] = &[
    ("fstat($stream)", |a| {
        let entries = streamed(a, "fstat", |open| open.fstat())?;

        Ok(entries.map_or(Mixed::Bool(false), |entries| stat_array(&entries)))
    }),
    ("stream_set_blocking($stream, bool $enable)", |a| {
        let blocking = at(a, 1).to_bool();

        Ok(Mixed::Bool(streamed(a, "stream_set_blocking", |open| open.stream_set_blocking(blocking))?))
    }),
    ("stream_isatty(mixed $stream)", |a| Ok(Mixed::Bool(streamed(a, "stream_isatty", |open| open.isatty())?))),
    ("stream_is_local(mixed $stream)", |a| {
        let local = match at(a, 0) {
            Mixed::Resource(_) => streamed(a, "stream_is_local", |_| true)?,
            value => {
                let path = bytes(value);
                !path.windows(3).any(|part| part == b"://") || path.to_ascii_lowercase().starts_with(b"file://")
            }
        };

        Ok(Mixed::Bool(local))
    }),
    ("stream_copy_to_stream($from, $to, ?int $length=, int $offset=)", copy),
    ("get_resource_type(mixed $resource)", |a| match at(a, 0) {
        Mixed::Resource(resource) => {
            let kind: &[u8] = if resource.is_open() { b"stream" } else { b"Unknown" };

            Ok(Mixed::text(kind))
        }
        other => {
            let given = names::type_name(other);
            let why = format!("get_resource_type(): Argument #1 ($resource) must be of type resource, {given} given");

            Err((b"TypeError", why))
        }
    }),
    ("get_resource_id(mixed $resource)", |a| match at(a, 0) {
        Mixed::Resource(resource) => Ok(Mixed::Int(resource.id())),
        other => {
            let given = names::type_name(other);
            let why = format!("get_resource_id(): Argument #1 ($resource) must be of type resource, {given} given");

            Err((b"TypeError", why))
        }
    }),
    ("error_log(string $message, int $message_type=, ?string $destination=, ?string $additional_headers=)", error_log),
    ("pcntl_alarm(int $seconds)", |a| {
        let seconds = u32::try_from(int(at(a, 0))).map_err(|_| {
            (b"ValueError".as_slice(), "pcntl_alarm(): Argument #1 ($seconds) must be between 0 and 4294967295".into())
        })?;
        // SAFETY: the call sets the process's one alarm and can't fail.
        let left = unsafe { libc::alarm(seconds) };

        Ok(Mixed::Int(i64::from(left)))
    }),
    ("iconv(string $from_encoding, string $to_encoding, string $string)", |a| {
        let (from, to) = (bytes(at(a, 0)), bytes(at(a, 1)));
        if too_long("iconv", &from) || too_long("iconv", &to) {
            return Ok(Mixed::Bool(false));
        }

        Ok(match iconv::convert(&bytes(at(a, 2)), &to, &from) {
            Ok(converted) => written(converted),
            Err(failure) => failed("iconv", failure, &to, &from),
        })
    }),
    ("iconv_strlen(string $string, ?string $encoding=)", |a| {
        let encoding =
            given(a, 1).filter(|value| !matches!(value, Mixed::Null)).map_or_else(|| b"UTF-8".to_vec(), bytes);
        if too_long("iconv_strlen", &encoding) {
            return Ok(Mixed::Bool(false));
        }

        Ok(match iconv::convert(&bytes(at(a, 0)), iconv::COUNTED, &encoding) {
            Ok(counted) => Mixed::Int(i64::try_from(counted.len() / 4).unwrap_or(i64::MAX)),
            Err(failure) => failed("iconv_strlen", failure, iconv::COUNTED, &encoding),
        })
    }),
];

fn too_long(function: &str, encoding: &[u8]) -> bool {
    let long = encoding.len() >= ENCODING_NAME;
    if long {
        names::warn(&format!(
            "{function}(): Encoding parameter exceeds the maximum allowed length of {ENCODING_NAME} characters"
        ));
    }

    long
}

/// _php_iconv_show_error, and the `false` PHP answers after it.
fn failed(function: &str, failure: Failure, to: &[u8], from: &[u8]) -> Mixed {
    let (level, why) = match failure {
        Failure::WrongEncoding => {
            let (to, from) = (String::from_utf8_lossy(to), String::from_utf8_lossy(from));
            (handlers::E_WARNING, format!("Wrong encoding, conversion from \"{from}\" to \"{to}\" is not allowed"))
        }
        Failure::Converter => (handlers::E_WARNING, "Cannot open converter".to_owned()),
        Failure::Incomplete => {
            (handlers::E_NOTICE, "Detected an incomplete multibyte character in input string".to_owned())
        }
        Failure::Illegal => (handlers::E_NOTICE, "Detected an illegal character in input string".to_owned()),
        Failure::Unknown => (handlers::E_NOTICE, "Unknown error".to_owned()),
    };
    names::raise_error(level, &format!("{function}(): {why}"));

    Mixed::Bool(false)
}

/// PHP's `stream_copy_to_stream`: the bytes it wrote.
fn copy(a: &[Mixed]) -> Given {
    let length = given(a, 2).filter(|value| !matches!(value, Mixed::Null)).map(int);
    let offset = a.get(3).map_or(0, int);
    let held = a.get(..2).unwrap_or_default();
    let Some((from, to)) = held.first().zip(held.get(1)) else {
        return Ok(Mixed::Bool(false));
    };
    let read = streamed(std::slice::from_ref(from), "stream_copy_to_stream", |open| {
        if offset > 0 && !open.fseek(offset, 0) {
            return None;
        }

        Some(match length.and_then(|length| usize::try_from(length).ok()) {
            Some(length) => open.read_up_to(length),
            None => open.stream_get_contents(),
        })
    })?;
    let Some(read) = read else {
        names::warn(&format!("stream_copy_to_stream(): Failed to seek to position {offset} in the stream"));

        return Ok(Mixed::Bool(false));
    };
    let count = streamed(std::slice::from_ref(to), "stream_copy_to_stream", |open| open.write_all(&read))?;

    Ok(count.map_or(Mixed::Bool(false), Mixed::Int))
}

/// PHP's `error_log` to the program's own log, or appended to a file.
fn error_log(a: &[Mixed]) -> Given {
    let message = bytes(at(a, 0));
    match a.get(1).map_or(0, int) {
        0 if ini::ini_get(b"error_log").is_none_or(|log| log.is_empty()) => {
            let mut line = message;
            line.push(b'\n');

            Ok(Mixed::Bool(file::log_to_standard_error(&line)))
        }
        3 => {
            let destination = given(a, 2).map(bytes).unwrap_or_default();

            Ok(Mixed::Bool(file::append(&destination, &message, &mut names::warn)))
        }
        _ => Err((b"Error", "error_log() to a log file of the settings or by mail is not answered yet".to_owned())),
    }
}
