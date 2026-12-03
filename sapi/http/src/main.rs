//! php-http serves a PHP# app over HTTP/1.1 from inside the engine's process: `php-http <front controller> [--listen
//! <address>]`. Each of the runtime's worker threads, one per CPU, keeps one PHP request open, and runs each HTTP request
//! it polls inline, through http_sapi.c, which runs the front controller's `main` in a scope of its own. Once it accepts
//! connections, its first line of standard output is `Now listening on: http://<address>`, so `--listen 127.0.0.1:0`
//! serves on a free port the kernel picks and says which.

use std::ffi::{CStr, CString, c_char, c_int};
use std::net::SocketAddr;
use std::process::ExitCode;
use std::ptr::null_mut;
use std::sync::Arc;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::header::{HeaderName, HeaderValue};
use hyper::http::request::Parts;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Version};
use hyper_util::rt::TokioIo;
use socket2::{Domain, Socket, Type};

// libphp calls ext/sharp's Rust functions, which this rlib holds.
use sharp as _;

/// The address the server listens on without `--listen`.
const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

/// The largest request body the server takes, in bytes. It is the one limit on a body, as http_sapi.c's INI defaults
/// turn off `post_max_size`.
const MAX_BODY: usize = 30_000_000;

/// A byte range of the request, as http_sapi.c's `http_bytes`.
#[repr(C)]
struct Slice {
    ptr: *const u8,
    len: usize,
}

impl Slice {
    fn of(bytes: &[u8]) -> Self {
        Self { ptr: bytes.as_ptr(), len: bytes.len() }
    }
}

/// One header field as hyper holds it, as http_sapi.c's `http_field`.
#[repr(C)]
struct Field {
    name: Slice,
    value: Slice,
}

#[repr(C)]
struct HttpRequest {
    method: *const c_char,
    request_uri: Slice,
    query_string: Slice,
    host: Slice,
    server_protocol: *const c_char,
    remote_addr: *const c_char,
    remote_port: *const c_char,
    field_count: usize,
    fields: *const Field,
    content_type: Slice,
    body: Slice,
}

#[repr(C)]
struct HttpResponse {
    status: c_int,
    headers: *const u8,
    headers_len: usize,
    body: *const u8,
    body_len: usize,
}

unsafe extern "C" {
    fn php_embed_init(argc: c_int, argv: *mut *mut c_char) -> c_int;
    fn http_sapi_init(script: *const c_char) -> c_int;
    fn http_engine_init();
    fn http_worker_start() -> c_int;
    fn http_handle(request: *const HttpRequest, response: *mut HttpResponse) -> c_int;
    fn http_response_free();
}

/// The peer of one connection, as `$_SERVER` holds it.
struct Peer {
    remote_addr: CString,
    remote_port: CString,
}

thread_local! {
    /// The worker's field array, cleared and refilled for each request it runs.
    static FIELDS: std::cell::RefCell<Vec<Field>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn text(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

/// The request's method as a C string: a static one for each standard method, an owned one for any other.
fn method(method: &Method) -> std::borrow::Cow<'static, CStr> {
    std::borrow::Cow::Borrowed(match *method {
        Method::GET => c"GET",
        Method::POST => c"POST",
        Method::HEAD => c"HEAD",
        Method::PUT => c"PUT",
        Method::DELETE => c"DELETE",
        Method::PATCH => c"PATCH",
        Method::OPTIONS => c"OPTIONS",
        Method::CONNECT => c"CONNECT",
        Method::TRACE => c"TRACE",
        _ => return std::borrow::Cow::Owned(text(method.as_str())),
    })
}

/// The response `http_handle` left: its status, 500 for one outside 100 to 999, each header line, and its body.
fn response(result: &HttpResponse) -> Response<Full<Bytes>> {
    // SAFETY: http_handle points both at its response buffers, which hold their lengths until http_response_free.
    let (headers, body) = unsafe {
        (
            std::slice::from_raw_parts(result.headers, result.headers_len),
            Bytes::copy_from_slice(std::slice::from_raw_parts(result.body, result.body_len)),
        )
    };
    let mut response = Response::new(Full::new(body));
    *response.status_mut() = u16::try_from(result.status)
        .ok()
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for line in headers.split(|byte| *byte == b'\n') {
        let Some(colon) = line.iter().position(|byte| *byte == b':') else { continue };
        if let (Ok(name), Ok(value)) =
            (HeaderName::from_bytes(&line[..colon]), HeaderValue::from_bytes(line[colon + 1..].trim_ascii_start()))
        {
            response.headers_mut().append(name, value);
        }
    }
    response
}

/// One request with its collected body, run on the worker that polls its connection, inline.
fn respond(peer: &Peer, request: &Parts, body: &[u8]) -> Response<Full<Bytes>> {
    FIELDS.with(|cell| {
        let mut fields = cell.borrow_mut();
        fields.clear();
        fields.extend(request.headers.iter().map(|(name, value)| Field {
            name: Slice::of(name.as_str().as_bytes()),
            value: Slice::of(value.as_bytes()),
        }));
        let method = method(&request.method);
        let uri = &request.uri;
        let host = request.headers.get(hyper::header::HOST).map_or(&b""[..], HeaderValue::as_bytes);
        let content_type = request.headers.get(hyper::header::CONTENT_TYPE).map_or(&b""[..], HeaderValue::as_bytes);
        let call = HttpRequest {
            method: method.as_ptr(),
            request_uri: Slice::of(uri.path_and_query().map_or("/", |path| path.as_str()).as_bytes()),
            query_string: Slice::of(uri.query().unwrap_or("").as_bytes()),
            host: Slice::of(host),
            server_protocol: if request.version == Version::HTTP_10 {
                c"HTTP/1.0".as_ptr()
            } else {
                c"HTTP/1.1".as_ptr()
            },
            remote_addr: peer.remote_addr.as_ptr(),
            remote_port: peer.remote_port.as_ptr(),
            field_count: fields.len(),
            fields: fields.as_ptr(),
            content_type: Slice::of(content_type),
            body: Slice::of(body),
        };
        let mut result =
            HttpResponse { status: 0, headers: std::ptr::null(), headers_len: 0, body: std::ptr::null(), body_len: 0 };
        // SAFETY: `call`, the fields and the body it points into live until http_handle returns, on this worker's PHP
        // context.
        let handled = unsafe { http_handle(&raw const call, &raw mut result) };
        let built = response(&result);
        // SAFETY: the response is copied out above.
        unsafe { http_response_free() };
        fields.clear();
        assert_eq!(handled, 0, "the worker's PHP request failed to start again");
        built
    })
}

/// The answer to a request whose body is past MAX_BODY: 413 Payload Too Large, with no body.
fn too_large() -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::new()));
    *response.status_mut() = StatusCode::PAYLOAD_TOO_LARGE;
    response
}

/// The socket the server accepts connections on, which it binds before any worker starts.
fn listener(address: SocketAddr) -> std::io::Result<std::net::TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(1024)?;
    Ok(socket.into())
}

async fn serve(listener: tokio::net::TcpListener) {
    loop {
        let Ok((stream, peer)) = listener.accept().await else { continue };
        let _ = stream.set_nodelay(true);
        let peer =
            Arc::new(Peer { remote_addr: text(&peer.ip().to_string()), remote_port: text(&peer.port().to_string()) });
        tokio::spawn(async move {
            // Each request's body is collected whole before it runs, since the engine reads a form body whole as the
            // request starts. Past MAX_BODY it gets 413 and the app never runs. A body that fails to arrive ends the
            // connection with no response.
            let service = service_fn(move |request: Request<Incoming>| {
                let peer = Arc::clone(&peer);
                async move {
                    let (parts, body) = request.into_parts();
                    match Limited::new(body, MAX_BODY).collect().await {
                        Ok(collected) => Ok(respond(&peer, &parts, &collected.to_bytes())),
                        Err(error) if error.is::<LengthLimitError>() => Ok(too_large()),
                        Err(error) => Err(std::io::Error::other(error)),
                    }
                }
            });
            let _ = http1::Builder::new().serve_connection(TokioIo::new(stream), service).await;
        });
    }
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let usage = "usage: php-http <front controller> [--listen <address>]";
    let (Some(script), listen) = (arguments.next(), arguments.next()) else {
        eprintln!("{usage}");
        return ExitCode::from(2);
    };
    let address = match (listen.as_deref(), arguments.next(), arguments.next()) {
        (None, None, None) => DEFAULT_LISTEN.to_owned(),
        (Some("--listen"), Some(address), None) => address,
        _ => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    let Ok(address) = address.parse::<SocketAddr>() else {
        eprintln!("php-http: {address} is no address to listen on, such as {DEFAULT_LISTEN}");
        return ExitCode::from(2);
    };
    let script = match std::fs::canonicalize(&script) {
        Ok(script) => script.to_string_lossy().into_owned(),
        Err(error) => {
            eprintln!("php-http: {script}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let name = text("php-http");
    let mut argv = [name.into_raw(), null_mut()];
    let script_text = text(&script);
    // SAFETY: the SAPI's callbacks go in before the engine starts, on the main thread, once.
    unsafe {
        if http_sapi_init(script_text.as_ptr()) != 0 {
            eprintln!("php-http: no folder above {script} holds .sharp/autoload.php: run vendor/bin/mago compile");
            return ExitCode::FAILURE;
        }
        if php_embed_init(1, argv.as_mut_ptr()) != 0 {
            eprintln!("php-http: the engine failed to start");
            return ExitCode::FAILURE;
        }
        http_engine_init();
    }
    let listener = match listener(address) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("php-http: {address}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .on_thread_start(|| {
            // SAFETY: each runtime thread starts its own PHP context once.
            assert_eq!(unsafe { http_worker_start() }, 0, "the worker's PHP request failed to start");
        })
        .enable_io()
        .build();
    let Ok(runtime) = runtime else {
        eprintln!("php-http: the server's runtime failed to start");
        return ExitCode::FAILURE;
    };
    let served = runtime.block_on(async move {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        println!("Now listening on: http://{}", listener.local_addr()?);
        serve(listener).await;
        Ok::<(), std::io::Error>(())
    });
    if let Err(error) = served {
        eprintln!("php-http: {address}: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
