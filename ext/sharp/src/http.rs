//! Spec section 34: the HTTP client behind `Http`, on hyper. One current-thread runtime on one I/O thread per process,
//! started by the first request, runs every pending call, so a request thread never blocks on I/O. A request thread
//! starts an exchange, waits on its pipe, and takes the answer when the I/O thread wrote it.
//!
//! The request and the answer each cross as one byte string. The request is its method, its URL, its time limit in
//! milliseconds (0 for none), each header as `name: value`, an empty line, and its body, each of the first lines ended
//! by a line break. The answer is its status, each header as `name: value`, an empty line, and its body.

use std::ffi::c_int;
use std::future::pending;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper_rustls::HttpsConnector;
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioExecutor;
use tokio::runtime::Builder;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::native::sharp_native_str;

type HttpClient = Client<HttpsConnector<HttpConnector>, Full<Bytes>>;

struct Runtime {
    handle: Handle,
    client: HttpClient,
}

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn runtime() -> Result<&'static Runtime, &'static str> {
    RUNTIME.get_or_init(start).as_ref().map_err(String::as_str)
}

fn start() -> Result<Runtime, String> {
    let (sender, receiver) = mpsc::channel();
    thread::Builder::new()
        .name("sharp-io".to_owned())
        .spawn(move || {
            let built = Builder::new_current_thread()
                .enable_io()
                .enable_time()
                .build()
                .map_err(|error| error.to_string())
                .and_then(|runtime| {
                    let connector = HttpsConnectorBuilder::new()
                        .with_native_roots()
                        .map_err(|error| error.to_string())?
                        .https_or_http()
                        .enable_http1()
                        .enable_http2()
                        .build();
                    let client = Client::builder(TokioExecutor::new()).build(connector);

                    Ok((runtime, client))
                });
            match built {
                Ok((runtime, client)) => {
                    let _ = sender.send(Ok((runtime.handle().clone(), client)));
                    runtime.block_on(pending::<()>());
                }
                Err(error) => {
                    let _ = sender.send(Err(error));
                }
            }
        })
        .map_err(|error| error.to_string())?;

    receiver
        .recv()
        .map_err(|error| error.to_string())?
        .map(|(handle, client)| Runtime { handle, client })
}

/// What an exchange holds: its answer once the I/O thread has it, the pipe that thread writes a byte to, and the handle
/// that stops the call.
pub struct Exchange {
    state: Mutex<State>,
}

struct State {
    answer: Option<Result<Vec<u8>, String>>,
    write_end: Option<c_int>,
    abort: Option<AbortHandle>,
}

impl Exchange {
    fn finish(&self, answer: Result<Vec<u8>, String>) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.answer = Some(answer);
        if let Some(write_end) = state.write_end.take() {
            unsafe {
                libc::write(write_end, [1_u8].as_ptr().cast(), 1);
                libc::close(write_end);
            }
        }
    }

    fn close(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(abort) = state.abort.take() {
            abort.abort();
        }
        if let Some(write_end) = state.write_end.take() {
            unsafe {
                libc::close(write_end);
            }
        }
    }
}

struct Parsed {
    method: String,
    url: String,
    timeout: Option<Duration>,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn parse(payload: &[u8]) -> Result<Parsed, String> {
    let mut rest = payload;
    let mut line = || -> Result<&[u8], String> {
        let end = rest
            .iter()
            .position(|byte| *byte == b'\n')
            .ok_or("the request is cut short")?;
        let (head, tail) = rest.split_at(end);
        rest = &tail[1..];

        Ok(head)
    };
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).map_err(|error| error.to_string());
    let method = text(line()?)?;
    let url = text(line()?)?;
    let milliseconds: u64 = text(line()?)?
        .parse()
        .map_err(|_| "the time limit is no number".to_owned())?;
    let mut headers = Vec::new();
    loop {
        let header = line()?;
        if header.is_empty() {
            break;
        }
        let header = text(header)?;
        let (name, value) = header.split_once(": ").ok_or("a header has no value")?;
        headers.push((name.to_owned(), value.to_owned()));
    }

    Ok(Parsed {
        method,
        url,
        timeout: (milliseconds > 0).then(|| Duration::from_millis(milliseconds)),
        headers,
        body: rest.to_vec(),
    })
}

async fn perform(client: &HttpClient, parsed: Parsed) -> Result<Vec<u8>, String> {
    let url = parsed.url.clone();
    perform_call(client, parsed)
        .await
        .map_err(|error| format!("Http.send: {url} failed: {error}"))
}

async fn perform_call(client: &HttpClient, parsed: Parsed) -> Result<Vec<u8>, String> {
    let mut request = hyper::Request::builder()
        .method(parsed.method.as_str())
        .uri(parsed.url.as_str());
    for (name, value) in &parsed.headers {
        request = request.header(name.as_str(), value.as_str());
    }
    let request = request
        .body(Full::new(Bytes::from(parsed.body)))
        .map_err(|error| error.to_string())?;
    let call = async {
        let response = client
            .request(request)
            .await
            .map_err(|error| describe(&error))?;
        let (head, body) = response.into_parts();
        let body = body
            .collect()
            .await
            .map_err(|error| describe(&error))?
            .to_bytes();
        let mut answer = format!("{}\n", head.status.as_u16()).into_bytes();
        for (name, value) in &head.headers {
            answer.extend_from_slice(name.as_str().as_bytes());
            answer.extend_from_slice(b": ");
            answer.extend_from_slice(value.as_bytes());
            answer.push(b'\n');
        }
        answer.push(b'\n');
        answer.extend_from_slice(&body);

        Ok(answer)
    };

    match parsed.timeout {
        Some(limit) => tokio::time::timeout(limit, call).await.unwrap_or_else(|_| {
            Err(format!(
                "Operation timed out after {} milliseconds",
                limit.as_millis()
            ))
        }),
        None => call.await,
    }
}

fn describe(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }

    text
}

/// Starts the exchange `payload` describes and gives the read end of the pipe the I/O thread writes a byte to when the
/// answer is there. The exchange is `sharp_http_finish`ed or `sharp_http_cancel`led, once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_http_start(
    payload: sharp_native_str,
    read_end: *mut c_int,
) -> *const Exchange {
    let mut pipe = [0 as c_int; 2];
    if unsafe { libc::pipe(pipe.as_mut_ptr()) } != 0 {
        unsafe { *read_end = -1 };

        return std::ptr::null();
    }
    for end in pipe {
        unsafe { libc::fcntl(end, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
    unsafe { *read_end = pipe[0] };
    let exchange = Arc::new(Exchange {
        state: Mutex::new(State {
            answer: None,
            write_end: Some(pipe[1]),
            abort: None,
        }),
    });
    let bytes = unsafe { payload.bytes() };
    let started = if let Some(command) = bytes.strip_prefix(b"redis\n") {
        let command = command.to_vec();
        runtime().map_err(str::to_owned).map(|runtime| {
            let task = Arc::clone(&exchange);
            runtime
                .handle
                .spawn(async move { task.finish(super::redis::run(&command).await) })
                .abort_handle()
        })
    } else {
        parse(bytes).and_then(|parsed| {
            let runtime = runtime().map_err(str::to_owned)?;
            let task = Arc::clone(&exchange);
            let join = runtime.handle.spawn(async move {
                let answer = perform(&runtime.client, parsed).await;
                task.finish(answer);
            });

            Ok(join.abort_handle())
        })
    };
    match started {
        Ok(abort) => {
            exchange
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .abort = Some(abort);
        }
        Err(error) => exchange.finish(Err(error)),
    }

    Arc::into_raw(exchange)
}

/// The answer of the exchange, whether it is one the server gave, and frees the exchange. A failure is its message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_http_finish(
    exchange: *const Exchange,
    ok: *mut bool,
) -> sharp_native_str {
    let exchange = unsafe { Arc::from_raw(exchange) };
    let answer = exchange
        .state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .answer
        .take()
        .unwrap_or_else(|| Err("the request has no answer".to_owned()));
    exchange.close();
    match answer {
        Ok(bytes) => {
            unsafe { *ok = true };
            bytes.into()
        }
        Err(message) => {
            unsafe { *ok = false };
            message.into()
        }
    }
}

/// Stops the exchange, which nothing reads the answer of, and frees it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_http_cancel(exchange: *const Exchange) {
    let exchange = unsafe { Arc::from_raw(exchange) };
    exchange.close();
}
