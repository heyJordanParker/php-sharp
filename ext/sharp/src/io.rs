//! Spec section 34: the drivers behind `async`. One current-thread runtime on one I/O thread per process, started by
//! the first call, runs every pending call, so a request thread never blocks on I/O. A request thread starts an
//! exchange, waits on its pipe, and takes the answer when the I/O thread wrote it.
//!
//! A call crosses as one byte string: its driver's name and a line break, then what the driver reads. The answer is one
//! byte string too, or a failure's message.

use std::ffi::c_int;
use std::sync::Arc;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use tokio::runtime::Builder;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::http;
use super::native::sharp_native_str;

struct Runtime {
    handle: Handle,
    /// Made by the first `http` call, since its native roots load the system's frameworks, which a child that
    /// `pcntl_fork` made of a process with threads can't load on macOS.
    client: std::sync::OnceLock<Result<http::HttpClient, String>>,
    /// What ends the I/O thread's runtime, and the thread to wait for, both taken by `stop`.
    stop: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    thread: Mutex<Option<thread::JoinHandle<()>>>,
}

/// The runtime a process started.
struct Started {
    process: u32,
    runtime: Result<Runtime, String>,
}

/// The runtime of this process, by the process that started it: a child `pcntl_fork` makes holds no I/O thread, so it
/// starts its own, and keeps its parent's in `INHERITED`, since it can't stop that one and must not lose it.
static RUNTIME: Mutex<Option<&'static Started>> = Mutex::new(None);
static INHERITED: Mutex<Vec<&'static Started>> = Mutex::new(Vec::new());

fn runtime() -> Result<&'static Runtime, &'static str> {
    let process = std::process::id();
    let mut held = RUNTIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let started = match *held {
        Some(started) if started.process == process => started,
        inherited => {
            if let Some(inherited) = inherited {
                INHERITED
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(inherited);
            }
            let started: &'static Started = Box::leak(Box::new(Started {
                process,
                runtime: start(),
            }));
            // Every end of the process runs it: a script's end, a fatal error, and a forked child's exit.
            unsafe { libc::atexit(stop_at_exit) };
            *held = Some(started);
            started
        }
    };

    started.runtime.as_ref().map_err(String::as_str)
}

/// Stops the I/O thread this process started, so every call it still runs ends before the process does.
extern "C" fn stop_at_exit() {
    let held = *RUNTIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(Started {
        process,
        runtime: Ok(runtime),
        ..
    }) = held
        && *process == std::process::id()
    {
        runtime.stop();
    }
}

impl Runtime {
    fn stop(&self) {
        let stop = self
            .stop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(stop) = stop {
            let _ = stop.send(());
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// Builds the runtime on the calling thread, then hands it to its own I/O thread, so no thread waits for another to
/// start: on macOS a child that `pcntl_fork` made of a process with threads can't park a thread. The thread drops every
/// call still pending once `stop` ends it, and waits for none.
fn start() -> Result<Runtime, String> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| error.to_string())?;
    let handle = runtime.handle().clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let thread = thread::Builder::new()
        .name("sharp-io".to_owned())
        .spawn(move || {
            let _ = runtime.block_on(stopped);
            runtime.shutdown_background();
        })
        .map_err(|error| error.to_string())?;

    Ok(Runtime {
        handle,
        client: std::sync::OnceLock::new(),
        stop: Mutex::new(Some(stop)),
        thread: Mutex::new(Some(thread)),
    })
}

/// What an exchange holds: its answer once the I/O thread has it, the pipe that thread writes a byte to and the request
/// thread waits on, and the handle that stops the call. Finishing or cancelling the exchange closes both ends.
pub struct Exchange {
    state: Mutex<State>,
}

struct State {
    answer: Option<Result<Vec<u8>, String>>,
    write_end: Option<c_int>,
    read_end: Option<c_int>,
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
        for end in [state.write_end.take(), state.read_end.take()]
            .into_iter()
            .flatten()
        {
            unsafe {
                libc::close(end);
            }
        }
    }
}

/// Runs the call `payload` holds in the driver it names.
async fn run(
    client: &std::sync::OnceLock<Result<http::HttpClient, String>>,
    payload: Vec<u8>,
) -> Result<Vec<u8>, String> {
    let Some(end) = payload.iter().position(|byte| *byte == b'\n') else {
        return Err("the call names no driver".to_owned());
    };
    let (driver, rest) = (&payload[..end], &payload[end + 1..]);
    match driver {
        b"http" => {
            http::run(
                client
                    .get_or_init(http::client)
                    .as_ref()
                    .map_err(String::clone)?,
                rest,
            )
            .await
        }
        b"sleep" => sleep(rest).await,
        b"files" => super::files::run(rest).await,
        b"mail" => super::mail::run(rest).await,
        b"mysql" => super::mysql::run(rest).await,
        b"process" => super::process::run(rest).await,
        b"redis" => super::redis::run(rest).await,
        b"postgres" => super::postgres::run(rest).await,
        b"sqlite" => super::sqlite::run(rest).await,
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
            read_end: Some(pipe[0]),
            abort: None,
        }),
    });
    let started = Ok::<_, String>(unsafe { payload.bytes() }.to_vec()).and_then(|payload| {
        let runtime = runtime().map_err(str::to_owned)?;
        let task = Arc::clone(&exchange);
        // A call that panics answers with the panic's message, so the request thread that waits on its pipe ends.
        let call = runtime.handle.spawn(run(&runtime.client, payload));
        let abort = call.abort_handle();
        runtime.handle.spawn(async move {
            let answer = match call.await {
                Ok(answer) => answer,
                Err(stopped) if stopped.is_panic() => {
                    let payload = stopped.into_panic();
                    Err(payload
                        .downcast_ref::<String>()
                        .cloned()
                        .or_else(|| {
                            payload
                                .downcast_ref::<&str>()
                                .map(|text| (*text).to_owned())
                        })
                        .unwrap_or_else(|| "the call panicked".to_owned()))
                }
                Err(_) => return,
            };
            task.finish(answer);
        });

        Ok(abort)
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
