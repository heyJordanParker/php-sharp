//! The request a thread answers, and the head of its response, as the native `SystemHttpResponseFeature` reaches them.
//!
//! Each call here runs while [`crate::Program`] answers the request, which outlives them all.

use std::cell::Cell;
use std::cell::RefCell;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::thread::LocalKey;
use std::time::Instant;
use std::time::SystemTime;

use sharp_runtime::console;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::names::Words;
use sharp_runtime::routing;
use sharp_runtime::upload;
use sharp_runtime::value::Slot;
use sharp_runtime::value::Text;
use sharp_server::Request;

thread_local! {
    static REQUEST: Cell<Option<NonNull<Request<'static>>>> = const { Cell::new(None) };
    static STARTED: Cell<Started> = const { Cell::new(Started::Never) };
    static HEAD: RefCell<Head> = const { RefCell::new(Head::new()) };
    static METHOD: Cell<Option<Text>> = const { Cell::new(None) };
    static ADDRESS: Cell<Option<Text>> = const { Cell::new(None) };
    static HOST: Cell<Option<Text>> = const { Cell::new(None) };
    /// The bytes that header fields came in, and the lines made of them, which the next request often has too.
    static LINES: RefCell<Option<(Vec<u8>, Text)>> = const { RefCell::new(None) };
    /// The last request that [`Same`] can tell again. A thread that ends leaves it, as what it holds may be gone by then.
    static SAME: RefCell<ManuallyDrop<Option<(Same, Mixed)>>> = const { RefCell::new(ManuallyDrop::new(None)) };
}

/// All that the program's `HttpRequest` is made of, for a request that sends nothing but its head.
struct Same {
    head: Vec<u8>,
    remote_addr: Vec<u8>,
    is_secure: bool,
}

impl Same {
    fn of(request: &Request<'_>) -> Option<Self> {
        let Request { method, body, head, host, .. } = request;
        // An HTTP/2 request has no head, and a host that none names is the connection's own address.
        let is_whole = (method.to_bytes() == b"GET" || method.to_bytes() == b"HEAD")
            && body.is_empty()
            && head.as_ptr_range().contains(&host.as_ptr())
            && head.len() <= MOST_LINES;

        is_whole.then(|| Self {
            head: head.to_vec(),
            remote_addr: request.remote_addr.to_bytes().to_vec(),
            is_secure: is_secure(request),
        })
    }

    fn is(&self, request: &Request<'_>) -> bool {
        self.head == request.head
            && self.is_secure == is_secure(request)
            && self.remote_addr == request.remote_addr.to_bytes()
            && request.body.is_empty()
    }
}

fn is_secure(request: &Request<'_>) -> bool {
    request.scheme.count_bytes() == c"https".count_bytes()
}

/// When a request came in: by the clock its deadline is read on, until the program asks for the time of day.
#[derive(Clone, Copy)]
enum Started {
    Never,
    At(Instant),
    On(SystemTime),
}

/// The most bytes of room for header lines that a thread keeps.
const MOST_LINES: usize = 4096;

const HTML: &[u8] = b"content-type: text/html; charset=UTF-8\n";

/// The status and the header lines of the response that is being written.
pub(crate) struct Head {
    status: i64,
    /// Each header as `name: value` and a line break.
    headers: Vec<u8>,
    /// Whether one of them is a `content-type`.
    is_typed: bool,
}

impl Head {
    const fn new() -> Self {
        Self { status: 200, headers: Vec::new(), is_typed: false }
    }

    /// Starts the next response in the same room.
    fn clear(&mut self) {
        self.headers.clear();
        (self.status, self.is_typed) = (200, false);
    }

    pub(crate) fn status(&self) -> i32 {
        i32::try_from(self.status).unwrap_or(200)
    }

    /// The header lines, with the content type a response has when its code names none.
    pub(crate) fn lines(mut self) -> Vec<u8> {
        if !self.is_typed {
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
    started: Started,
    head: Head,
    posted: Option<upload::Posted>,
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

/// Starts the response to `request`, which came `now`, which stays where it is until [`end`], and reads the form a `POST` sends.
///
/// # Errors
///
/// Gives the status of a request whose upload failed, which `main` doesn't run for.
pub(crate) fn begin(request: &Request<'_>, now: Instant) -> Result<(), i32> {
    REQUEST.set(Some(NonNull::from(request).cast()));
    STARTED.set(Started::At(now));
    HEAD.with_borrow_mut(Head::clear);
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

/// Keeps the room of the header lines that [`Head::lines`] gave, for the next response of this thread.
pub(crate) fn keep_lines(mut lines: Vec<u8>) {
    if lines.capacity() > MOST_LINES {
        return;
    }
    lines.clear();
    HEAD.with_borrow_mut(|head| {
        if head.headers.capacity() == 0 {
            head.headers = lines;
        }
    });
}

/// What `read` gives of the request this thread answers, or nothing outside a request.
pub(crate) fn read<T: Default>(read: impl FnOnce(&Request<'_>) -> T) -> T {
    // SAFETY: `begin` holds the pointer only while the request it points at lives.
    REQUEST.get().map(|request| read(unsafe { request.as_ref() })).unwrap_or_default()
}

/// When the request this thread answers came in.
pub(crate) fn started() -> SystemTime {
    let on = match STARTED.get() {
        Started::Never => SystemTime::UNIX_EPOCH,
        Started::At(at) => SystemTime::now().checked_sub(at.elapsed()).unwrap_or(SystemTime::UNIX_EPOCH),
        Started::On(on) => on,
    };
    STARTED.set(Started::On(on));

    on
}

fn text(bytes: impl for<'request> FnOnce(&'request Request<'_>) -> &'request [u8]) -> Text {
    read(|request| Some(Text::of(bytes(request)))).unwrap_or_else(|| Text::of(b""))
}

/// As [`text`], for what most requests of a thread have in common. It keeps the last one, and gives that again.
fn common(
    last: &'static LocalKey<Cell<Option<Text>>>,
    bytes: impl for<'request> FnOnce(&'request Request<'_>) -> &'request [u8],
) -> Text {
    last.with(|last| {
        let found = read(|request| {
            let bytes = bytes(request);

            last.take().filter(|last| **last == *bytes).or_else(|| Some(Text::of(bytes)))
        });
        last.set(found.clone());

        found.unwrap_or_else(|| Text::of(b""))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_method() -> Text {
    common(&METHOD, |request| request.method.to_bytes())
}

/// `<scheme>://<host><path and query>`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_url() -> Text {
    read(|request| Some(Text::of_parts(&[request.scheme.to_bytes(), b"://", request.host, request.uri])))
        .unwrap_or_else(|| Text::of(b""))
}

/// Each header as a line of its name in lower case, a colon and its value, as `HttpHeaders` reads them. A name comes
/// once: the fields of one name are joined by ", ", and the Cookie fields by "; " (RFC 9113 section 8.2.3).
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_headers() -> Words {
    let known = read(|request| {
        LINES.with_borrow(|known| {
            let (block, lines) = known.as_ref()?;

            (!request.block.is_empty() && *block == *request.block).then(|| lines.clone())
        })
    });
    if let Some(lines) = known {
        return Words::new(Mixed::String(lines));
    }
    let (block, lines) = read(|request| {
        let length = request.fields.iter().map(|field| field.name.bytes().len() + field.value.bytes().len() + 2).sum();
        let mut lines = Vec::with_capacity(length);
        for (index, field) in request.fields.iter().enumerate() {
            let name = field.name.bytes();
            let same = |other: &&sharp_server::Field| other.name.bytes().eq_ignore_ascii_case(name);
            if request.fields[..index].iter().any(|other| same(&other)) {
                continue;
            }
            let start = lines.len();
            lines.extend_from_slice(name);
            lines[start..].make_ascii_lowercase();
            lines.push(b':');
            lines.extend_from_slice(field.value.bytes());
            let between: &[u8] = if name.eq_ignore_ascii_case(b"cookie") { b"; " } else { b", " };
            for other in request.fields[index + 1..].iter().filter(same) {
                lines.extend_from_slice(between);
                lines.extend_from_slice(other.value.bytes());
            }
            lines.push(b'\n');
        }

        (request.block.to_vec(), lines)
    });
    let lines = Text::new(lines);
    if !block.is_empty() && block.len() <= MOST_LINES {
        LINES.set(Some((block, lines.clone())));
    }

    Words::new(Mixed::String(lines))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_body() -> Text {
    text(|request| request.body)
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_remote_address() -> Text {
    common(&ADDRESS, |request| request.remote_addr.to_bytes())
}

/// The host the client named without its port: an IPv6 literal keeps its brackets.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_host() -> Text {
    common(&HOST, |request| {
        let host = request.host;
        let end = if host.first() == Some(&b'[') {
            host.iter().position(|&byte| byte == b']').map(|at| at + 1)
        } else {
            host.iter().position(|&byte| byte == b':')
        };

        &host[..end.unwrap_or(host.len())]
    })
}

/// The `HttpRequest` the program made of an equal request that this thread answered last, or null.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_kept() -> Words {
    let kept = SAME.with_borrow(|same| {
        let (same, made) = same.as_ref()?;

        read(|request| same.is(request)).then(|| made.clone())
    });

    Words::new(kept.unwrap_or(Mixed::Null))
}

/// Keeps the `HttpRequest` the program made of this thread's request.
///
/// # Safety
///
/// `made` points at a value of any type compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_keep_request(made: *const Slot) -> bool {
    if let Some(same) = read(Same::of) {
        // SAFETY: the caller's contract above.
        let made = Mixed::of_slot(unsafe { &*made });
        // The one before goes once its place is no longer borrowed, since its free may run code.
        let before = SAME.replace(ManuallyDrop::new(Some((same, made))));
        drop(ManuallyDrop::into_inner(before));
    }

    true
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_status(code: i64) -> bool {
    HEAD.with_borrow_mut(|head| head.status = code);

    true
}

/// Adds a header. A `content-type` takes the place of the one before it, and a `location` makes a status that is no
/// redirect 302, as PHP's `header` does.
///
/// # Safety
///
/// `name` and `value` are `string`s compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_header(name: ManuallyDrop<Text>, value: ManuallyDrop<Text>) -> bool {
    HEAD.with_borrow_mut(|head| {
        // The library writes names in lower case, which are told apart at once.
        let is = |known: &[u8]| name.len() == known.len() && (name[..] == *known || name.eq_ignore_ascii_case(known));
        if is(b"content-type") && std::mem::replace(&mut head.is_typed, true) {
            let mut kept = Vec::new();
            for line in head.headers.split_inclusive(|&byte| byte == b'\n') {
                if !names(line, b"content-type") {
                    kept.extend_from_slice(line);
                }
            }
            head.headers = kept;
        }
        if is(b"location") && head.status != 201 && !(300..400).contains(&head.status) {
            head.status = 302;
        }
        let length = name.len() + value.len() + 3;
        if head.headers.capacity() - head.headers.len() < length {
            // Room for the few headers that most responses have.
            head.headers.reserve(length.max(256));
        }
        for part in [&name[..], b": ", &value[..], b"\n"] {
            head.headers.extend_from_slice(part);
        }
    });

    true
}

/// # Safety
///
/// `data` is a `string` compiled code holds during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_bytes(data: ManuallyDrop<Text>) -> bool {
    console::write(|output| std::io::Write::write_all(output, &data));

    true
}

/// Sends what the response holds so far, and the head with the first of it.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_flush() -> bool {
    send(sharp_server::flush);

    true
}

/// Ends the response, whose request runs on, as PHP's `fastcgi_finish_request` does.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_finish() -> bool {
    send(|status, headers, body| {
        sharp_server::finish(status, headers, body);
        false
    });

    true
}

fn send(send: impl FnOnce(i32, &[u8], &[u8]) -> bool) {
    let (status, headers) = HEAD.with_borrow(|head| {
        let copy = Head { headers: head.headers.clone(), ..*head };

        (copy.status(), copy.lines())
    });
    let body = console::take_page();
    console::begin_page();
    send(status, &headers, &body);
}
