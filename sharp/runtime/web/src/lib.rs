//! The library a native PHP# web program links: sharp/runtime and its HTTP server. The program's `main` calls
//! [`sharp_serve`] with the function that answers each request.
//!
//! A request past `request-timeout` ends where the program next looks: each function and each turn of a loop reads
//! [`SHARP_ENDING`], and asks [`sharp_request_ended`] once it isn't 0. A request that allocates while the process holds
//! more than `heap-hard-limit` ends the same way.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use sharp_runtime::ending::{ENDED, set_ended, sharp_request_ended};
use sharp_runtime::value::Reference;
use sharp_runtime::{budget, compiled, console, database, throw, waits};
use sharp_server::{App, Request, Serving, Settings};

/// Answers a request, writing its response with [`sharp_response_write`], and the exception that left it to `thrown`.
type Handle = unsafe extern "C" fn(thrown: *mut Option<Reference>);

thread_local! {
    /// What the request this thread answers has written.
    static RESPONSE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// Whether this thread is answering a request, and whether that request took the process past its memory budget.
    static ANSWERING: Cell<bool> = const { Cell::new(false) };
    static EXHAUSTED: Cell<bool> = const { Cell::new(false) };
    /// `request-timeout`'s seconds, which the log names.
    static SECONDS: Cell<i64> = const { Cell::new(0) };
    /// When the request that runs passes `request-timeout`.
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Adds `length` bytes at `text` to the response.
///
/// # Safety
///
/// `text` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_write(text: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    RESPONSE.with_borrow_mut(|response| response.extend_from_slice(text));
}

/// Adds `value` to the response in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_write_int(value: i64) {
    RESPONSE.with_borrow_mut(|response| response.extend_from_slice(value.to_string().as_bytes()));
}

/// Ends the request this thread answers, which allocated past the memory budget. It runs inside an allocation.
fn exhausted() {
    if ANSWERING.get() {
        EXHAUSTED.set(true);
        ENDED.with(|ended| set_ended(ended, true));
    }
}

/// What this thread keeps for the request it answers, taken off it while that request waits.
struct Kept {
    response: Vec<u8>,
    answering: bool,
    exhausted: bool,
    ended: bool,
    scopes: compiled::Scopes,
    buffers: Vec<Vec<u8>>,
}

impl Kept {
    fn take() -> Self {
        let ended = ENDED.with(|ended| {
            let was = ended.load(Ordering::Relaxed);
            set_ended(ended, false);

            was
        });

        Self {
            response: RESPONSE.take(),
            answering: ANSWERING.replace(false),
            exhausted: EXHAUSTED.replace(false),
            ended,
            scopes: compiled::take_scopes(),
            buffers: console::take_buffers(),
        }
    }

    fn put_back(self) {
        RESPONSE.set(self.response);
        ANSWERING.set(self.answering);
        EXHAUSTED.set(self.exhausted);
        ENDED.with(|ended| set_ended(ended, self.ended));
        compiled::put_scopes(self.scopes);
        console::put_buffers(self.buffers);
    }
}

/// Waits for a database call or `longest`, while this thread answers other requests. A request past `request-timeout`
/// ends here.
fn pause(longest: Option<Duration>) {
    let left = DEADLINE.get().map(|deadline| deadline.saturating_duration_since(Instant::now()));
    let longest = match (longest, left) {
        (Some(longest), Some(left)) => Some(longest.min(left)),
        (longest, left) => longest.or(left),
    };
    let (kept, deadline) = (Kept::take(), DEADLINE.get());
    sharp_server::wait(database::waited(longest));
    kept.put_back();
    DEADLINE.set(deadline);
    if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
        ENDED.with(|ended| set_ended(ended, true));
    }
}

/// Serves the program's `handle` until a stop signal, and gives the exit code `main` returns. `--listen <address>`
/// takes the place of the settings' address.
///
/// # Safety
///
/// `arguments` points at `count` strings that end in zero, `settings` at the `length` bytes of the program's
/// `server.json`, and `handle`, `start` and `stop` each write an exception or nothing to their `thrown`. `start` and
/// `stop` run on each thread that answers requests, as it starts and as it ends.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_serve(
    count: c_int,
    arguments: *const *const c_char,
    settings: *const u8,
    length: usize,
    handle: Handle,
    start: Handle,
    stop: Handle,
) -> c_int {
    // SAFETY: the caller's contract above.
    let arguments: Vec<&CStr> = (0..usize::try_from(count).unwrap_or(0))
        .map(|index| unsafe { CStr::from_ptr(*arguments.add(index)) })
        .collect();
    let listen = match arguments.get(1..).unwrap_or_default() {
        [] => None,
        [flag, address] if flag.to_bytes() == b"--listen" => {
            Some(std::ffi::OsStr::from_bytes(address.to_bytes()).to_string_lossy().into_owned())
        }
        _ => {
            eprintln!("error: this program takes --listen <address> and nothing else.");
            return 2;
        }
    };
    // SAFETY: the caller's contract above.
    let settings = unsafe { std::slice::from_raw_parts(settings, length) };
    let settings: Settings = match serde_json::from_slice(settings) {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("error: the program's server settings: {error}");
            return 1;
        }
    };
    let serving = Serving { listen, public: None, builds: None };
    let limit = settings.heap_hard_limit.filter(|limit| *limit > 0).unwrap_or_else(budget::share);
    budget::limit_to(limit, exhausted);
    c_int::from(
        sharp_server::run_replaceable(Box::leak(Box::new(Program { handle, start, stop, limit })), settings, serving)
            != ExitCode::SUCCESS,
    )
}

/// The compiled program, as the server's app.
struct Program {
    handle: Handle,
    start: Handle,
    stop: Handle,
    limit: usize,
}

/// Runs what a thread runs as it starts or ends, and says whether nothing left it, after writing what did.
fn ran(run: Handle) -> bool {
    let mut thrown = None;
    // SAFETY: `sharp_serve`'s caller gives a function that writes its exception to `thrown`.
    unsafe { run(&raw mut thrown) };
    let Some(exception) = thrown else {
        return true;
    };
    // SAFETY: the function writes an exception and nothing else there.
    eprintln!("error: {}", unsafe { throw::describe(&exception) });

    false
}

/// The problem details a request past `request-timeout` answers with, and those a failed one does, as ASP.NET Core's
/// exception handler writes them.
const GATEWAY_TIMEOUT: &[u8] =
    br#"{"type":"https://tools.ietf.org/html/rfc9110#section-15.6.5","title":"Gateway Timeout","status":504}"#;
const INTERNAL_ERROR: &[u8] = br#"{"type":"https://tools.ietf.org/html/rfc9110#section-15.6.1","title":"An error occurred while processing your request.","status":500}"#;
const PROBLEM: &[u8] = b"content-type: application/problem+json\n";

impl App for Program {
    fn start_worker(&self, timeout_seconds: i64) -> bool {
        SECONDS.set(timeout_seconds);
        waits::pause_with(pause);
        ran(self.start)
    }

    fn waits(&self) -> bool {
        true
    }

    fn stop_worker(&self) {
        ran(self.stop);
    }

    fn timer(&self) -> usize {
        ENDED.with(|ended| std::ptr::from_ref(ended) as usize)
    }

    fn reset_timer(&self) {
        ENDED.with(|ended| set_ended(ended, false));
    }

    fn time_out(&self, timer: usize) {
        // SAFETY: `timer` gave this address of a thread's flag, and the heartbeat times a thread only while it lives.
        set_ended(unsafe { &*(timer as *const AtomicBool) }, true);
    }

    fn handle(&self, _request: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8])) {
        let mut thrown = None;
        RESPONSE.with_borrow_mut(Vec::clear);
        compiled::end_scopes();
        let seconds = u64::try_from(SECONDS.get()).ok().filter(|seconds| *seconds > 0);
        DEADLINE.set(seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds)));
        sharp_runtime::statics::forget();
        ANSWERING.set(true);
        // SAFETY: `sharp_serve`'s caller gives a `handle` that writes its exception to `thrown`.
        unsafe { (self.handle)(&raw mut thrown) };
        ANSWERING.set(false);
        let body = RESPONSE.take();
        if EXHAUSTED.replace(false) {
            ENDED.with(|ended| set_ended(ended, false));
            eprintln!("error: Allowed memory size of {} bytes exhausted", self.limit);
            return end(500, PROBLEM, INTERNAL_ERROR);
        }
        if sharp_request_ended() {
            let seconds = SECONDS.get();
            let plural = if seconds == 1 { "" } else { "s" };
            eprintln!("error: Maximum execution time of {seconds} second{plural} exceeded");
            return end(504, PROBLEM, GATEWAY_TIMEOUT);
        }
        let Some(exception) = thrown else {
            return end(200, b"content-type: text/html; charset=UTF-8\n", &body);
        };
        // SAFETY: `handle` writes an exception and nothing else there.
        eprintln!("error: {}", unsafe { throw::describe(&exception) });
        end(500, PROBLEM, INTERNAL_ERROR);
    }
}
