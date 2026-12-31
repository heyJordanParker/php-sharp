//! The request a thread answers, and the head of its response, as the native `SystemHttpResponseFeature` reaches them.
//!
//! Each call here runs while [`crate::Program`] answers the request, which outlives them all.

use std::cell::Cell;
use std::cell::RefCell;
use std::ptr::NonNull;
use std::time::SystemTime;

use sharp_runtime::console;
use sharp_runtime::routing;
use sharp_runtime::upload;
use sharp_runtime::value::Text;
use sharp_server::Request;

thread_local! {
    static REQUEST: Cell<Option<NonNull<Request<'static>>>> = const { Cell::new(None) };
    static STARTED: Cell<SystemTime> = const { Cell::new(SystemTime::UNIX_EPOCH) };
    static HEAD: RefCell<Head> = const { RefCell::new(Head::new()) };
}

const HTML: &[u8] = b"content-type: text/html; charset=UTF-8\n";

/// The status and the header lines of the response that is being written.
pub(crate) struct Head {
    status: i64,
    /// Each header as `name: value` and a line break.
    headers: Vec<u8>,
}

impl Head {
    const fn new() -> Self {
        Self { status: 200, headers: Vec::new() }
    }

    pub(crate) fn status(&self) -> i32 {
        i32::try_from(self.status).unwrap_or(200)
    }

    /// The header lines, with the content type a response has when its code names none.
    pub(crate) fn lines(mut self) -> Vec<u8> {
        if !self.headers.split(|&byte| byte == b'\n').any(|line| names(line, b"content-type")) {
            self.headers.extend_from_slice(HTML);
        }

        self.headers
    }
}

fn names(line: &[u8], name: &[u8]) -> bool {
    line.get(name.len()) == Some(&b':') && line[..name.len()].eq_ignore_ascii_case(name)
}

/// What a waiting request takes off its thread.
pub(crate) struct Held {
    request: Option<NonNull<Request<'static>>>,
    started: SystemTime,
    head: Head,
    posted: upload::Posted,
    routed: routing::Routed,
}

pub(crate) fn take() -> Held {
    Held {
        request: REQUEST.take(),
        started: STARTED.get(),
        head: take_head(),
        posted: upload::take(),
        routed: routing::take(),
    }
}

pub(crate) fn put(held: Held) {
    REQUEST.set(held.request);
    STARTED.set(held.started);
    HEAD.set(held.head);
    upload::put(held.posted);
    routing::put(held.routed);
}

/// Starts the response to `request`, which stays where it is until [`end`], and reads the form a `POST` sends.
///
/// # Errors
///
/// Gives the status of a request whose upload failed, which `main` doesn't run for.
pub(crate) fn begin(request: &Request<'_>) -> Result<(), i32> {
    REQUEST.set(Some(NonNull::from(request).cast()));
    STARTED.set(SystemTime::now());
    drop(take_head());
    let content_type = request.fields.iter().find(|field| field.name.bytes().eq_ignore_ascii_case(b"content-type"));
    match content_type {
        Some(field) if request.method.to_bytes() == b"POST" => upload::read(field.value.bytes(), request.body),
        _ => Ok(()),
    }
}

pub(crate) fn end() {
    REQUEST.set(None);
    upload::end();
    routing::end();
}

pub(crate) fn take_head() -> Head {
    HEAD.replace(Head::new())
}

/// What `read` gives of the request this thread answers, or nothing outside a request.
pub(crate) fn read<T: Default>(read: impl FnOnce(&Request<'_>) -> T) -> T {
    // SAFETY: `begin` holds the pointer only while the request it points at lives.
    REQUEST.get().map(|request| read(unsafe { request.as_ref() })).unwrap_or_default()
}

/// When the request this thread answers came in.
pub(crate) fn started() -> SystemTime {
    STARTED.get()
}

fn text(bytes: impl FnOnce(&Request<'_>) -> Vec<u8>) -> Text {
    Text::new(read(bytes))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_method() -> Text {
    text(|request| request.method.to_bytes().to_vec())
}

/// `<scheme>://<host><path and query>`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_url() -> Text {
    text(|request| [request.scheme.to_bytes(), b"://", request.host, request.uri].concat())
}

/// Each header as `name:value` and a line break, with a lower-case name that comes once: the fields of one name are
/// joined by ", ", and the Cookie fields by "; " (RFC 9113 section 8.2.3).
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_headers() -> Text {
    text(|request| {
        let mut lines = Vec::new();
        for (index, field) in request.fields.iter().enumerate() {
            let name = field.name.bytes();
            let same = |other: &sharp_server::Field| other.name.bytes().eq_ignore_ascii_case(name);
            if request.fields[..index].iter().any(same) {
                continue;
            }
            lines.extend(name.iter().map(u8::to_ascii_lowercase));
            lines.push(b':');
            let between: &[u8] = if name.eq_ignore_ascii_case(b"cookie") { b"; " } else { b", " };
            for (at, other) in request.fields[index..].iter().filter(|other| same(other)).enumerate() {
                if at > 0 {
                    lines.extend_from_slice(between);
                }
                lines.extend_from_slice(other.value.bytes());
            }
            lines.push(b'\n');
        }

        lines
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_body() -> Text {
    text(|request| request.body.to_vec())
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_remote_address() -> Text {
    text(|request| request.remote_addr.to_bytes().to_vec())
}

/// The host the client named without its port: an IPv6 literal keeps its brackets.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_host() -> Text {
    text(|request| {
        let host = request.host;
        let end = if host.first() == Some(&b'[') {
            host.iter().position(|&byte| byte == b']').map(|at| at + 1)
        } else {
            host.iter().position(|&byte| byte == b':')
        };

        host[..end.unwrap_or(host.len())].to_vec()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_status(code: i64) {
    HEAD.with_borrow_mut(|head| head.status = code);
}

/// Adds a header. A `content-type` takes the place of the one before it, and a `location` makes a status that is no
/// redirect 302, as PHP's `header` does.
///
/// # Safety
///
/// `name` and `value` are `string`s compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_header(
    name: std::mem::ManuallyDrop<Text>,
    value: std::mem::ManuallyDrop<Text>,
) {
    HEAD.with_borrow_mut(|head| {
        if name.eq_ignore_ascii_case(b"content-type") {
            let mut kept = Vec::new();
            for line in head.headers.split_inclusive(|&byte| byte == b'\n') {
                if !names(line, b"content-type") {
                    kept.extend_from_slice(line);
                }
            }
            head.headers = kept;
        }
        if name.eq_ignore_ascii_case(b"location") && head.status != 201 && !(300..400).contains(&head.status) {
            head.status = 302;
        }
        for part in [&name[..], b": ", &value[..], b"\n"] {
            head.headers.extend_from_slice(part);
        }
    });
}

/// # Safety
///
/// `data` is a `string` compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_bytes(data: std::mem::ManuallyDrop<Text>) {
    console::write(|output| std::io::Write::write_all(output, &data));
}

/// Sends what the response holds so far, and the head with the first of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_flush() {
    send(sharp_server::flush);
}

/// Ends the response, whose request runs on, as PHP's `fastcgi_finish_request` does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_finish() {
    send(|status, headers, body| {
        sharp_server::finish(status, headers, body);
        false
    });
}

fn send(send: impl FnOnce(i32, &[u8], &[u8]) -> bool) {
    let (status, headers) = HEAD.with_borrow(|head| {
        let copy = Head { status: head.status, headers: head.headers.clone() };

        (copy.status(), copy.lines())
    });
    let body = console::take_page();
    console::begin_page();
    send(status, &headers, &body);
}
