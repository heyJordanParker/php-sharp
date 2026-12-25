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
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sharp_runtime::value::Reference;
use sharp_runtime::{budget, throw};
use sharp_server::{App, Request, Serving, Settings};

/// Answers a request, writing its response with [`sharp_response_write`], and the exception that left it to `thrown`.
type Handle = unsafe extern "C" fn(thrown: *mut Option<Reference>);

thread_local! {
    /// What the request this thread answers has written.
    static RESPONSE: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// Whether the request this thread answers ran past `request-timeout`, which the server's heartbeat sets.
    static ENDED: AtomicBool = const { AtomicBool::new(false) };
    /// Whether this thread is answering a request, and whether that request took the process past its memory budget.
    static ANSWERING: Cell<bool> = const { Cell::new(false) };
    static EXHAUSTED: Cell<bool> = const { Cell::new(false) };
    /// `request-timeout`'s seconds, which the log names.
    static SECONDS: Cell<i64> = const { Cell::new(0) };
}

/// How many threads answer a request that has to end, which the compiled program reads.
#[unsafe(export_name = "sharp_ending")]
pub static SHARP_ENDING: AtomicUsize = AtomicUsize::new(0);

/// Whether the request this thread answers has to end.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_request_ended() -> bool {
    ENDED.with(|ended| ended.load(Ordering::Relaxed))
}

/// Ends the request of the thread that `ended` belongs to, or clears what ended its last one.
fn set_ended(ended: &AtomicBool, value: bool) {
    if ended.swap(value, Ordering::Relaxed) == value {
        return;
    }
    if value {
        SHARP_ENDING.fetch_add(1, Ordering::Relaxed);
    } else {
        SHARP_ENDING.fetch_sub(1, Ordering::Relaxed);
    }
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
        ran(self.start)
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
        sharp_runtime::compiled::end_scopes();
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
