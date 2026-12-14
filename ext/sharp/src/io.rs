//! Spec section 34: the drivers behind `async`. One current-thread runtime on one I/O thread per process, started by
//! the first call, runs every pending call, so a request thread never blocks on I/O. A request thread starts an
//! exchange, waits on its pipe, and takes the answer when the I/O thread wrote it.
//!
//! A call crosses as one byte string: its driver's name and a line break, then what the driver reads. The answer is one
//! byte string too, or a failure's message.

use std::ffi::c_int;
use std::future::pending;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::http;
use super::native::sharp_native_str;

struct Runtime {
    handle: Handle,
    client: http::HttpClient,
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
                .and_then(|runtime| Ok((runtime, http::client()?)));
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

/// Runs the call `payload` holds in the driver it names.
async fn run(client: &http::HttpClient, payload: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some(end) = payload.iter().position(|byte| *byte == b'\n') else {
        return Err("the call names no driver".to_owned());
    };
    let (driver, rest) = (&payload[..end], &payload[end + 1..]);
    match driver {
        b"http" => http::run(client, rest).await,
        b"sleep" => sleep(rest).await,
        _ => Err(format!(
            "no driver is named {}",
            String::from_utf8_lossy(driver)
        )),
    }
}

/// `sleep`: the milliseconds to wait, as a decimal number.
async fn sleep(payload: &[u8]) -> Result<Vec<u8>, String> {
    let milliseconds: u64 = String::from_utf8_lossy(payload)
        .trim()
        .parse()
        .map_err(|_| "the time to sleep is no number".to_owned())?;
    tokio::time::sleep(Duration::from_millis(milliseconds)).await;

    Ok(Vec::new())
}

/// Starts the call `payload` holds and gives the read end of the pipe the I/O thread writes a byte to when the
/// answer is there. The exchange is `sharp_io_finish`ed or `sharp_io_cancel`led, once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_io_start(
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
    let started = Ok::<_, String>(unsafe { payload.bytes() }.to_vec()).and_then(|payload| {
        let runtime = runtime().map_err(str::to_owned)?;
        let task = Arc::clone(&exchange);
        let join = runtime.handle.spawn(async move {
            let answer = run(&runtime.client, payload).await;
            task.finish(answer);
        });

        Ok(join.abort_handle())
    });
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
pub unsafe extern "C" fn sharp_io_finish(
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
pub unsafe extern "C" fn sharp_io_cancel(exchange: *const Exchange) {
    let exchange = unsafe { Arc::from_raw(exchange) };
    exchange.close();
}
