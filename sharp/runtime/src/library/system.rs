//! The rows of the functions that ask the system: of streams, of other programs and of its log.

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
use crate::ini;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
#[cfg(not(target_arch = "wasm32"))]
use crate::resource::Resource;
#[cfg(not(target_arch = "wasm32"))]
use crate::socket;
#[cfg(not(target_arch = "wasm32"))]
use crate::syslog;
use crate::value::Key;
use crate::value::Text;

pub(super) const SYSTEM: &[(&str, Function)] = &[
    #[cfg(not(target_arch = "wasm32"))]
    ("openlog(string $prefix, int $flags, int $facility)", |a| {
        syslog::openlog(&bytes(at(a, 0)), int(at(a, 1)), int(at(a, 2)));

        Ok(Mixed::Bool(true))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("syslog(int $priority, string $message)", |a| {
        syslog::syslog(int(at(a, 0)), &bytes(at(a, 1)));

        Ok(Mixed::Bool(true))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("closelog()", |_| {
        syslog::closelog();

        Ok(Mixed::Bool(true))
    }),
    ("error_get_last()", |_| Ok(handlers::error_get_last().map_or(Mixed::Null, last_error))),
    ("error_clear_last()", |_| {
        handlers::error_clear_last();

        Ok(Mixed::Null)
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("proc_close($process)", |a| {
        let closed = process(a, "proc_close")?.close_process();

        closed.map(Mixed::Int).ok_or_else(|| not_a_process("proc_close"))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("proc_terminate($process, int $signal=)", |a| {
        let signal = a.get(1).map_or(i64::from(libc::SIGTERM), int);
        let sent = process(a, "proc_terminate")?.with_process(|held| held.proc_terminate(signal));

        sent.map(Mixed::Bool).ok_or_else(|| not_a_process("proc_terminate"))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("proc_get_status($process)", |a| {
        let status = process(a, "proc_get_status")?.with_process(|held| held.proc_get_status());
        let status = status.ok_or_else(|| not_a_process("proc_get_status"))?;
        let mut told = Array::new();
        for (name, value) in [
            ("command", written(status.command)),
            ("pid", Mixed::Int(status.pid)),
            ("cached", Mixed::Bool(status.cached)),
            ("running", Mixed::Bool(status.running)),
            ("signaled", Mixed::Bool(status.signaled)),
            ("stopped", Mixed::Bool(status.stopped)),
            ("exitcode", Mixed::Int(status.exitcode)),
            ("termsig", Mixed::Int(status.termsig)),
            ("stopsig", Mixed::Int(status.stopsig)),
        ] {
            told.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
        }

        Ok(Mixed::Array(told))
    }),
    ("fstat($stream)", |a| {
        let entries = streamed(a, "fstat", |open| open.fstat())?;

        Ok(entries.map_or(Mixed::Bool(false), |entries| stat_array(&entries)))
    }),
    ("stream_set_blocking($stream, bool $enable)", |a| {
        let blocking = at(a, 1).to_bool();

        Ok(Mixed::Bool(streamed(a, "stream_set_blocking", |open| open.stream_set_blocking(blocking))?))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("stream_socket_shutdown($stream, int $mode)", |a| {
        let how = match int(at(a, 1)) {
            0 => libc::SHUT_RD,
            1 => libc::SHUT_WR,
            2 => libc::SHUT_RDWR,
            _ => {
                let why = "stream_socket_shutdown(): Argument #2 ($mode) must be one of STREAM_SHUT_RD, \
                           STREAM_SHUT_WR, or STREAM_SHUT_RDWR";

                return Err((b"ValueError", why.to_owned()));
            }
        };

        Ok(Mixed::Bool(streamed(a, "stream_socket_shutdown", |open| open.shutdown(how))?))
    }),
    #[cfg(not(target_arch = "wasm32"))]
    ("stream_socket_get_name($socket, bool $remote)", |a| {
        let remote = at(a, 1).to_bool();
        let name = streamed(a, "stream_socket_get_name", |open| socket::name(open, remote))?;

        Ok(name.map_or(Mixed::Bool(false), written))
    }),
    ("stream_get_meta_data($stream)", |a| {
        Ok(Mixed::Array(streamed(a, "stream_get_meta_data", |open| open.stream_get_meta_data())?))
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
        Mixed::Resource(resource) => Ok(Mixed::text(resource.kind().as_bytes())),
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
    #[cfg(not(target_arch = "wasm32"))]
    ("pcntl_alarm(int $seconds)", |a| {
        let seconds = u32::try_from(int(at(a, 0))).map_err(|_| {
            (b"ValueError".as_slice(), "pcntl_alarm(): Argument #1 ($seconds) must be between 0 and 4294967295".into())
        })?;
        // SAFETY: the call sets the process's one alarm and can't fail.
        let left = unsafe { libc::alarm(seconds) };

        Ok(Mixed::Int(i64::from(left)))
    }),
];

fn last_error(error: handlers::Reported) -> Mixed {
    let mut told = Array::new();
    for (name, value) in [
        ("type", Mixed::Int(error.level)),
        ("message", written(error.message)),
        ("file", written(error.file)),
        ("line", Mixed::Int(error.line)),
    ] {
        told.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
    }

    Mixed::Array(told)
}

/// The resource a `proc_` function was given.
#[cfg(not(target_arch = "wasm32"))]
fn process<'call>(a: &'call [Mixed], function: &str) -> Result<&'call Resource, (&'static [u8], String)> {
    match at(a, 0) {
        Mixed::Resource(resource) => Ok(resource),
        other => {
            let given = names::type_name(other);
            let why = format!("{function}(): Argument #1 ($process) must be of type resource, {given} given");

            Err((b"TypeError", why))
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn not_a_process(function: &str) -> (&'static [u8], String) {
    (b"TypeError", format!("{function}(): supplied resource is not a valid process resource"))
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
