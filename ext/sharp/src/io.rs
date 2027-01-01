//! Spec section 34: the drivers behind `async`. One current-thread runtime on one I/O thread per process, started by
//! the first call, runs every pending call, so a request thread never blocks on I/O. A request thread starts an
//! exchange, waits on its pipe, and takes the answer when the I/O thread wrote it.
//!
//! A call crosses as one byte string: its driver's name and a line break, then what the driver reads. The answer is one
//! byte string too, or a failure's message.
//!
//! The runtime also exports the records `SystemLogger` hands it over OTLP, as OpenTelemetry's batch log record processor
//! does: a record goes onto a queue of 2,048 at most, without waiting, and the I/O thread sends the queue in batches of
//! 512 records, 5 s after a record reaches an empty queue or once 512 wait, so a process that logs nothing never wakes
//! it. Each export has 10 s, and retries a 429, 502, 503 or 504 within them. A record that finds the queue full is
//! dropped and counted, and the next export writes the count to standard error, as an export that failed writes its
//! failure, each as one JSON line in `SystemLogger`'s shape. The process's end sends what still waits, within 10 s, or
//! within the time `sharp_io_drain` names when php-http called it first.

use std::ffi::c_int;
use std::io::Write;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;

use bytes::Bytes;
use sharp_http::Call;
use sharp_http::HttpClient;
use tokio::runtime::Builder;
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::native::sharp_native_str;

struct Runtime {
    handle: Handle,
    /// Made by the first `http` call, since its native roots load the system's frameworks, which a child that
    /// `pcntl_fork` made of a process with threads can't load on macOS.
    client: std::sync::OnceLock<Result<Arc<HttpClient>, String>>,
    /// What ends the I/O thread's run, and the thread to wait for, which gives the runtime back, all taken by `stop`
    /// and by `pause`.
    stop: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    thread: Mutex<Option<thread::JoinHandle<tokio::runtime::Runtime>>>,
    /// The runtime while no thread runs it, from `pause` to `resume`.
    paused: Mutex<Option<tokio::runtime::Runtime>>,
    /// Where `SystemLogger`'s records go, and those that wait to.
    logs: Mutex<Logs>,
    /// Woken when the queue holds a full batch.
    batch_ready: tokio::sync::Notify,
}

/// The OTLP export `SystemLogger` configured, the encoded `LogRecord`s that wait for it, the records dropped since the
/// last export, and whether a task sends them.
#[derive(Default)]
struct Logs {
    export: Option<Arc<LogExport>>,
    records: Vec<Vec<u8>>,
    dropped: u64,
    exporting: bool,
}

/// The endpoint, the headers as `name: value` lines, and the `service.name` of an OTLP export.
#[derive(PartialEq, Eq)]
struct LogExport {
    endpoint: String,
    headers: String,
    service: String,
}

const LOG_QUEUE: usize = 2_048;
const LOG_BATCH: usize = 512;
const LOG_DELAY: Duration = Duration::from_secs(5);
const LOG_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether php-http sent the queued records at its stop already, so the process's end doesn't wait again.
static DRAINED: AtomicBool = AtomicBool::new(false);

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
            // A child inherits the handlers, so the process registers them once.
            static FORK_HANDLERS: std::sync::Once = std::sync::Once::new();
            FORK_HANDLERS.call_once(|| unsafe {
                libc::pthread_atfork(Some(pause_before_fork), Some(resume_after_fork), None);
            });
            *held = Some(started);
            started
        }
    };

    started.runtime.as_ref().map_err(String::as_str)
}

/// Sends the log records that still wait, within 10 s unless php-http sent them already, then stops the I/O thread this
/// process started, so every call it still runs ends before the process does.
extern "C" fn stop_at_exit() {
    if let Some(runtime) = own_runtime() {
        if !DRAINED.load(Ordering::SeqCst) {
            drain(runtime, LOG_TIMEOUT);
        }
        runtime.stop();
    }
}

/// The runtime this process started, when it runs one.
fn own_runtime() -> Option<&'static Runtime> {
    let held = *RUNTIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match held {
        Some(Started {
            process,
            runtime: Ok(runtime),
        }) if *process == std::process::id() => Some(runtime),
        _ => None,
    }
}

/// Stops the I/O thread before `fork`, as gRPC's fork support stops its own threads, so the child copies no running
/// thread, and keeps the runtime with every connection its I/O driver holds.
extern "C" fn pause_before_fork() {
    if let Some(runtime) = own_runtime() {
        runtime.pause();
    }
}

/// Runs the paused runtime on a new I/O thread in the parent after `fork`, with every connection it held. The child
/// starts its own runtime on its first call, as `runtime` does.
extern "C" fn resume_after_fork() {
    if let Some(runtime) = own_runtime() {
        runtime.resume();
    }
}

impl Runtime {
    fn client(&self) -> Result<&Arc<HttpClient>, String> {
        self.client
            .get_or_init(|| HttpClient::new().map(Arc::new))
            .as_ref()
            .map_err(String::clone)
    }

    /// Ends the I/O thread's run and waits for the thread, which gives the runtime back, or none when no thread runs.
    fn end_run(&self) -> Option<tokio::runtime::Runtime> {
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

        thread.and_then(|thread| thread.join().ok())
    }

    /// Ends the runtime and every call it still runs.
    fn stop(&self) {
        let paused = self
            .paused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(runtime) = self.end_run().or(paused) {
            runtime.shutdown_background();
        }
    }

    /// Ends the I/O thread's run and keeps the runtime, its tasks and its connections for `resume`.
    fn pause(&self) {
        if let Some(runtime) = self.end_run() {
            *self
                .paused
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(runtime);
        }
    }

    /// Runs the paused runtime on a new I/O thread.
    fn resume(&self) {
        let paused = self
            .paused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(runtime) = paused else {
            return;
        };
        let (stop, thread) = run_on_thread(runtime);
        *self
            .stop
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(stop);
        *self
            .thread
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = thread.ok();
    }
}

/// Runs `runtime` on its own I/O thread until the sender it gives sends, and gives the runtime back from the thread.
fn run_on_thread(
    runtime: tokio::runtime::Runtime,
) -> (
    tokio::sync::oneshot::Sender<()>,
    std::io::Result<thread::JoinHandle<tokio::runtime::Runtime>>,
) {
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let thread = thread::Builder::new()
        .name("sharp-io".to_owned())
        .spawn(move || {
            let _ = runtime.block_on(stopped);
            runtime
        });

    (stop, thread)
}

/// Builds the runtime on the calling thread, then hands it to its own I/O thread, so no thread waits for another to
/// start: on macOS a child that `pcntl_fork` made of a process with threads can't park a thread. `stop` drops every call
/// still pending, and waits for none.
fn start() -> Result<Runtime, String> {
    let runtime = Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|error| error.to_string())?;
    let handle = runtime.handle().clone();
    let (stop, thread) = run_on_thread(runtime);
    let thread = thread.map_err(|error| error.to_string())?;

    Ok(Runtime {
        handle,
        client: std::sync::OnceLock::new(),
        stop: Mutex::new(Some(stop)),
        thread: Mutex::new(Some(thread)),
        paused: Mutex::new(None),
        logs: Mutex::new(Logs::default()),
        batch_ready: tokio::sync::Notify::new(),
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
async fn run(runtime: &Runtime, payload: Vec<u8>) -> Result<Vec<u8>, String> {
    let Some(end) = payload.iter().position(|byte| *byte == b'\n') else {
        return Err("the call names no driver".to_owned());
    };
    if &payload[..end] == b"http" {
        let request = Bytes::from(payload).slice(end + 1..);

        return Ok(runtime.client()?.run(request).await);
    }
    let (driver, rest) = (&payload[..end], &payload[end + 1..]);
    match driver {
        b"sleep" => sleep(rest).await,
        b"signal" => signal(rest).await,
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

/// `signal`: the number of a signal, a line, then `wait` or `count`, as decimal numbers. The first request for a signal
/// starts counting its deliveries on this thread with `tokio::signal`, which takes the signal from its default action
/// for the rest of the process's life, so the program that asked ends itself once it has cleaned up. `wait` answers on
/// the next delivery, as Rust's `tokio::signal` waits, and `count` answers at once with the deliveries so far, so a loop
/// that can't wait beside its work reads whether one arrived. Each answers with the count.
async fn signal(payload: &[u8]) -> Result<Vec<u8>, String> {
    static COUNTS: std::sync::OnceLock<
        Mutex<std::collections::HashMap<i32, tokio::sync::watch::Sender<u64>>>,
    > = std::sync::OnceLock::new();
    let text = String::from_utf8_lossy(payload);
    let (number, ask) = text
        .trim()
        .split_once('\n')
        .ok_or_else(|| "the signal request names no answer".to_owned())?;
    let number: i32 = number
        .parse()
        .map_err(|_| "the signal is no number".to_owned())?;
    let mut count = {
        let mut counts = COUNTS
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match counts.get(&number) {
            Some(sender) => sender.subscribe(),
            None => {
                let mut delivered =
                    tokio::signal::unix::signal(tokio::signal::unix::SignalKind::from_raw(number))
                        .map_err(|error| format!("signal {number} can't be waited for: {error}"))?;
                let (sender, receiver) = tokio::sync::watch::channel(0_u64);
                let counter = sender.clone();
                tokio::spawn(async move {
                    while delivered.recv().await.is_some() {
                        counter.send_modify(|count| *count += 1);
                    }
                });
                counts.insert(number, sender);
                receiver
            }
        }
    };
    count.borrow_and_update();
    match ask {
        "wait" => count
            .changed()
            .await
            .map_err(|_| format!("signal {number} is no longer counted"))?,
        "count" => {}
        _ => {
            return Err(format!(
                "the signal request asks for {ask}, not wait or count"
            ));
        }
    }
    let delivered = *count.borrow();

    Ok(delivered.to_string().into_bytes())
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
        let owner = std::thread::current().id();
        let call = runtime
            .handle
            .spawn(crate::servers::OWNER.scope(owner, run(runtime, payload)));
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

/// What the database servers did for this thread's connections, as `servers::totals` writes it, after reading each. With
/// `running`, one a statement runs on is read through a second connection. Counting starts here.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_servers_used(switch_on: bool, running: bool) -> sharp_native_str {
    crate::servers::count(switch_on);
    let owner = std::thread::current().id();
    if let Some(runtime) = own_runtime() {
        // Waited for on a channel, not with `block_on`, which panics on a web server's thread, itself a runtime's.
        let (done, counted) = std::sync::mpsc::sync_channel(1);
        runtime.handle.spawn(async move {
            crate::postgres::count(owner, running).await;
            crate::mysql::count(owner, running).await;
            // The caller below waits until this arrives.
            let _ = done.send(());
        });
        // A count that panicked drops the sender, and the totals stay as they were.
        let _ = counted.recv();
    }

    crate::servers::totals(owner).into_bytes().into()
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

/// Runs the call `payload` holds, whose answer nothing reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_io_detach(payload: sharp_native_str) {
    if let Some(runtime) = own_runtime() {
        runtime
            .handle
            .spawn(run(runtime, unsafe { payload.bytes() }.to_vec()));
    }
}

fn lock_logs(runtime: &Runtime) -> std::sync::MutexGuard<'_, Logs> {
    runtime
        .logs
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Sets where `SystemLogger`'s records go: the OTLP endpoint, the headers as `name: value` lines, and the service's
/// name. Each worker thread's logger calls it with the same values, which change nothing. An empty endpoint names no
/// collector, so it exports nothing and starts no I/O thread. False when the I/O thread can't start.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_io_configure_log_export(
    endpoint: sharp_native_str,
    headers: sharp_native_str,
    service: sharp_native_str,
) -> bool {
    let text =
        |string: &sharp_native_str| String::from_utf8_lossy(unsafe { string.bytes() }).into_owned();
    let export = LogExport {
        endpoint: text(&endpoint),
        headers: text(&headers),
        service: text(&service),
    };
    if export.endpoint.is_empty() {
        return true;
    }
    let Ok(runtime) = runtime() else {
        return false;
    };
    let mut logs = lock_logs(runtime);
    if logs.export.as_deref() != Some(&export) {
        logs.export = Some(Arc::new(export));
    }

    true
}

/// Puts the encoded `LogRecord` `record` on the queue and returns at once. A full queue drops it and counts it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_io_export_log(record: sharp_native_str) {
    let Some(runtime) = own_runtime() else {
        return;
    };
    let mut logs = lock_logs(runtime);
    if logs.export.is_none() {
        return;
    }
    if logs.records.len() >= LOG_QUEUE {
        logs.dropped += 1;
        return;
    }
    logs.records.push(unsafe { record.bytes() }.to_vec());
    if logs.records.len() >= LOG_BATCH {
        runtime.batch_ready.notify_one();
    }
    if !logs.exporting {
        logs.exporting = true;
        runtime.handle.spawn(export_batches(runtime));
    }
}

/// Sends the log records that wait within `milliseconds`, which php-http gives as what is left of its
/// `shutdown-timeout`, at most 10 s, once its requests in flight end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_io_drain(milliseconds: u64) {
    DRAINED.store(true, Ordering::SeqCst);
    if let Some(runtime) = own_runtime() {
        drain(runtime, Duration::from_millis(milliseconds));
    }
}

/// Sends every record that waits, a batch at a time, and waits for them up to `limit`. An empty queue returns at once.
fn drain(runtime: &'static Runtime, limit: Duration) {
    {
        let logs = lock_logs(runtime);
        if logs.records.is_empty() && logs.dropped == 0 {
            return;
        }
    }
    let deadline = Instant::now() + limit;
    let (sent, done) = std::sync::mpsc::channel();
    runtime.handle.spawn(async move {
        while let Some((export, records, dropped)) = next_batch(runtime) {
            export_batch(runtime, &export, records, dropped, deadline).await;
            if Instant::now() >= deadline {
                break;
            }
        }
        let _ = sent.send(());
    });
    let _ = done.recv_timeout(limit);
}

/// The task that sends the queue: it waits 5 s, or until a batch is full, sends up to 512 records, and ends once the
/// queue is empty.
async fn export_batches(runtime: &'static Runtime) {
    loop {
        let _ = tokio::time::timeout(LOG_DELAY, runtime.batch_ready.notified()).await;
        if let Some((export, records, dropped)) = next_batch(runtime) {
            export_batch(
                runtime,
                &export,
                records,
                dropped,
                Instant::now() + LOG_TIMEOUT,
            )
            .await;
        }
        let mut logs = lock_logs(runtime);
        if logs.records.is_empty() {
            logs.exporting = false;
            return;
        }
    }
}

/// The export, up to 512 records off the front of the queue and the count dropped since the last batch, or none when
/// nothing waits.
fn next_batch(runtime: &Runtime) -> Option<(Arc<LogExport>, Vec<Vec<u8>>, u64)> {
    let mut logs = lock_logs(runtime);
    let export = logs.export.clone()?;
    if logs.records.is_empty() && logs.dropped == 0 {
        return None;
    }
    let count = logs.records.len().min(LOG_BATCH);
    let records = logs.records.drain(..count).collect();

    Some((export, records, std::mem::take(&mut logs.dropped)))
}

/// What ended an export that sent nothing: the status the endpoint answered, or the error of the call.
enum ExportFailure {
    Status(u16),
    Error(String),
}

/// Writes the count of `dropped` records, then POSTs `records` to the export's endpoint as one
/// `ExportLogsServiceRequest`, retrying a 429, 502, 503 or 504 with a doubling wait, or the one its `Retry-After`
/// names, until `deadline`. A failure writes its line to standard error.
async fn export_batch(
    runtime: &'static Runtime,
    export: &LogExport,
    records: Vec<Vec<u8>>,
    dropped: u64,
    deadline: Instant,
) {
    if dropped > 0 {
        write_log_line(
            "Warning",
            "OTLP log export dropped records: the queue was full",
            &format!("{{\"dropped\":{dropped}}}"),
        );
    }
    if records.is_empty() {
        return;
    }
    let body = Bytes::from(export_request(&export.service, &records));
    let mut wait = Duration::from_secs(1);
    let failure = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let client = match runtime.client() {
            Ok(client) => client,
            Err(error) => break ExportFailure::Error(error),
        };
        let mut headers = vec![(
            "Content-Type".to_owned(),
            "application/x-protobuf".to_owned(),
        )];
        headers.extend(
            export
                .headers
                .lines()
                .filter_map(|line| line.split_once(": "))
                .map(|(name, value)| (name.to_owned(), value.to_owned())),
        );
        let call = Call {
            method: "POST".to_owned(),
            url: export.endpoint.clone(),
            headers,
            body: body.clone(),
            timeout: Some(left.max(Duration::from_millis(1))),
            ..Call::default()
        };
        let answer = match client.send(call).await {
            Ok(answer) => answer,
            Err(error) => break ExportFailure::Error(error),
        };
        let status = answer.status;
        if (200..300).contains(&status) {
            return;
        }
        if ![429, 502, 503, 504].contains(&status) {
            break ExportFailure::Status(status);
        }
        // The wait its `Retry-After` names in seconds, if any.
        let retry_after = answer
            .headers
            .get("retry-after")
            .and_then(|value| value.to_str().ok()?.trim().parse().ok())
            .map(Duration::from_secs);
        let pause = retry_after.unwrap_or(wait);
        wait *= 2;
        if Instant::now() + pause >= deadline {
            break ExportFailure::Status(status);
        }
        tokio::time::sleep(pause).await;
    };
    let status = match failure {
        ExportFailure::Status(status) => status.to_string(),
        ExportFailure::Error(error) => json_string(&error),
    };
    write_log_line(
        "Error",
        "OTLP log export failed",
        &format!("{{\"records\":{},\"status\":{status}}}", records.len()),
    );
}

/// OTLP's `ExportLogsServiceRequest` of `records`, each an encoded `LogRecord`, under one `ResourceLogs` whose resource
/// carries `service.name`, and one `ScopeLogs`.
fn export_request(service: &str, records: &[Vec<u8>]) -> Vec<u8> {
    let name = [
        delimited(1, b"service.name"),
        delimited(2, &delimited(1, service.as_bytes())),
    ]
    .concat();
    let resource = delimited(1, &name);
    let scope: Vec<u8> = records
        .iter()
        .flat_map(|record| delimited(2, record))
        .collect();
    let resource_logs = [delimited(1, &resource), delimited(2, &scope)].concat();

    delimited(1, &resource_logs)
}

/// A protobuf length-delimited field.
fn delimited(field: u64, bytes: &[u8]) -> Vec<u8> {
    let mut encoded = varint(field << 3 | 2);
    encoded.extend(varint(bytes.len() as u64));
    encoded.extend_from_slice(bytes);

    encoded
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value > 0x7f {
        bytes.push((value & 0x7f) as u8 | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);

    bytes
}

/// Writes one line to standard error in `SystemLogger`'s shape: `timestamp`, `level`, `message`, `fields` and a null
/// `exception`. `fields` is a JSON object.
fn write_log_line(level: &str, message: &str, fields: &str) {
    let line = format!(
        "{{\"timestamp\":\"{}\",\"level\":\"{level}\",\"message\":\"{message}\",\"fields\":{fields},\"exception\":null}}\n",
        timestamp()
    );
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// `text` as a JSON string.
fn json_string(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            character if u32::from(character) < 0x20 => {
                quoted.push_str(&format!("\\u{:04x}", u32::from(character)));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');

    quoted
}

/// Now, as ISO 8601 in UTC with milliseconds, as `Instant.toString` writes it.
fn timestamp() -> String {
    let since = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    let seconds = since.as_secs();
    let (days, time) = (seconds / 86_400, seconds % 86_400);
    // The civil date of a day count, as Howard Hinnant's `civil_from_days` gives it.
    let shifted = days as i64 + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        time / 3_600,
        time % 3_600 / 60,
        time % 60,
        since.subsec_millis()
    )
}
