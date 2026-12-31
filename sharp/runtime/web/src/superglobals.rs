//! What the superglobals of package code start as while a request is answered, each from the request's own bytes, as
//! PHP's engine fills them for `sharp`'s server.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::time::SystemTime;

use sharp_runtime::base64::base64_decode;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::mixed::key_of;
use sharp_runtime::upload;
use sharp_runtime::url;
use sharp_runtime::value::Text;
use sharp_server::Request;

use crate::request;

pub(crate) fn first_of(name: &[u8]) -> Option<Mixed> {
    request::read(|request| {
        let variables = match name {
            b"$_GET" => query(request),
            b"$_POST" => upload::posted_fields(),
            b"$_COOKIE" => cookies(request),
            b"$_FILES" => upload::posted_files(),
            // With no `request_order`, a later source replaces a name of an earlier one.
            b"$_REQUEST" => {
                let mut all = query(request);
                merge(&mut all, &upload::posted_fields());
                merge(&mut all, &cookies(request));
                all
            }
            b"$_SERVER" => server(request),
            _ => return None,
        };

        Some(Mixed::Array(variables))
    })
}

fn query(request: &Request<'_>) -> Array {
    url::parse_str(request.query, &mut sharp_runtime::names::warn)
}

fn cookies(request: &Request<'_>) -> Array {
    url::cookies(&joined(request, b"cookie", b"; "), &mut sharp_runtime::names::warn)
}

/// The values of every header field of the name.
fn joined(request: &Request<'_>, name: &[u8], between: &[u8]) -> Vec<u8> {
    let mut values = Vec::new();
    let fields = request.fields.iter().filter(|field| field.name.bytes().eq_ignore_ascii_case(name));
    for (at, field) in fields.enumerate() {
        if at > 0 {
            values.extend_from_slice(between);
        }
        values.extend_from_slice(field.value.bytes());
    }

    values
}

/// `php_autoglobal_merge`.
fn merge(into: &mut Array, from: &Array) {
    for (key, value) in from {
        match (into.get(&key), value) {
            (Some(Mixed::Array(mut held)), Mixed::Array(new)) => {
                merge(&mut held, &new);
                into.insert(key, Mixed::Array(held));
            }
            (_, value) => into.insert(key, value),
        }
    }
}

fn set(variables: &mut Array, name: &[u8], value: Mixed) {
    variables.insert(key_of(&Text::new(name.to_vec())), value);
}

/// `$_SERVER` holds this request's values alone, in the order the engine's server registers them.
fn server(request: &Request<'_>) -> Array {
    let mut server = Array::new();
    let name_end = request.host.iter().rposition(|&byte| byte == b':').unwrap_or(request.host.len());
    let program = std::env::current_exe().unwrap_or_default();
    let script = [b"/".as_slice(), program.file_name().map_or(&[][..], OsStr::as_bytes)].concat();
    for (name, value) in [
        (b"REQUEST_METHOD".as_slice(), request.method.to_bytes()),
        (b"REQUEST_URI", request.uri),
        (b"QUERY_STRING", request.query),
        (b"SERVER_PROTOCOL", request.protocol.to_bytes()),
        (b"REMOTE_ADDR", request.remote_addr.to_bytes()),
        (b"REMOTE_PORT", request.remote_port.to_bytes()),
        (b"SERVER_PORT", request.server_port.to_bytes()),
        (b"SERVER_NAME", &request.host[..name_end]),
        (b"SCRIPT_FILENAME", program.as_os_str().as_bytes()),
        (b"SCRIPT_NAME", &script),
        (b"SERVER_SOFTWARE", b"php-http"),
    ] {
        set(&mut server, name, Mixed::text(value));
    }
    let authorization = request.fields.iter().find(|field| field.name.bytes().eq_ignore_ascii_case(b"authorization"));
    let authorization = authorization.map_or(&[][..], |field| field.value.bytes());
    let basic = basic(authorization);
    let digest = authorization.split_at_checked(7).filter(|(scheme, _)| scheme.eq_ignore_ascii_case(b"digest "));
    if basic.is_some() {
        set(&mut server, b"AUTH_TYPE", Mixed::text(b"Basic"));
    } else if digest.is_some() {
        set(&mut server, b"AUTH_TYPE", Mixed::text(b"Digest"));
    }
    for (index, field) in request.fields.iter().enumerate() {
        let name = field.name.bytes();
        let same = |other: &sharp_server::Field| other.name.bytes().eq_ignore_ascii_case(name);
        if name.len() + 6 > 256 || request.fields[..index].iter().any(same) {
            continue;
        }
        let mut key = b"HTTP_".to_vec();
        key.extend(name.iter().map(|&byte| if byte == b'-' { b'_' } else { byte.to_ascii_uppercase() }));
        url::register(&mut server, key, Mixed::text(&joined(request, name, b", ")));
    }
    if let Some((user, password)) = basic {
        set(&mut server, b"PHP_AUTH_USER", Mixed::text(&user));
        if !password.is_empty() {
            set(&mut server, b"PHP_AUTH_PW", Mixed::text(&password));
        }
    } else if let Some((_, digest)) = digest {
        set(&mut server, b"PHP_AUTH_DIGEST", Mixed::text(digest));
    }
    let since = request::started().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    set(&mut server, b"REQUEST_TIME_FLOAT", Mixed::Float(since.as_secs_f64()));
    set(&mut server, b"REQUEST_TIME", Mixed::Int(i64::try_from(since.as_secs()).unwrap_or_default()));

    server
}

/// The user and the password of a `Basic` authorization.
fn basic(authorization: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let (scheme, credentials) = authorization.split_at_checked(6)?;
    let decoded = base64_decode(scheme.eq_ignore_ascii_case(b"basic ").then_some(credentials)?)?;
    let colon = decoded.iter().position(|&byte| byte == b':')?;

    Some((decoded[..colon].to_vec(), decoded[colon + 1..].to_vec()))
}
