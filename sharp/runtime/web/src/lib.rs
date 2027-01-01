//! The library a native PHP# web program links: sharp/runtime and its HTTP server. The program's `main` calls
//! [`sharp_serve`] with the function that answers each request.
//!
//! A request past `request-timeout` ends where the program next looks: each function and each turn of a loop reads
//! [`SHARP_ENDING`], and asks [`sharp_request_ended`] once it isn't 0. A request that allocates while the process holds
//! more than `heap-hard-limit` ends the same way.

use std::cell::Cell;
use std::ffi::{CStr, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// The interpreter's functions, which a program that evals calls.
use mago_native as _;
use sharp_runtime::ending::{ENDED, exiting, serve, set_ended, set_exiting, sharp_request_ended};
use sharp_runtime::value::Reference;
use sharp_runtime::{compiled, console, database, handlers, heap, owners, statics, throw, waits};
use sharp_server::{App, Request, Serving, Settings};

mod request;
mod superglobals;

/// Answers a request, writing its response with [`sharp_response_write`], and the exception that left it to `thrown`.
type Handle = unsafe extern "C" fn(thrown: *mut Option<Reference>);

thread_local! {
    /// Whether this thread is answering a request, and whether that request took the process past its memory budget.
    static ANSWERING: Cell<bool> = const { Cell::new(false) };
    static EXHAUSTED: Cell<bool> = const { Cell::new(false) };
    /// `request-timeout`'s seconds, which the log names.
    static SECONDS: Cell<i64> = const { Cell::new(0) };
    /// When the request that runs passes `request-timeout`.
    static DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Adds `length` bytes at `text` to the response, as PHP's `echo` does: into an output buffer that is open.
///
/// # Safety
///
/// `text` points at `length` bytes that stay unchanged during the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_response_write(text: *const u8, length: usize) {
    // SAFETY: the caller's contract above.
    let text = unsafe { std::slice::from_raw_parts(text, length) };
    console::write(|output| output.write_all(text));
}

/// Adds `value` to the response in decimal.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_response_write_int(value: i64) {
    console::write(|output| write!(output, "{value}"));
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
    answering: bool,
    exhausted: bool,
    ended: bool,
    exiting: bool,
    scopes: compiled::Scopes,
    output: console::Output,
    handlers: handlers::Handlers,
    statics: statics::Statics,
    request: request::Held,
    chain: u64,
}

impl Kept {
    fn take() -> Self {
        let ended = ENDED.with(|ended| {
            let was = ended.load(Ordering::Relaxed);
            set_ended(ended, false);

            was
        });
        let was_exiting = exiting();
        set_exiting(false);

        Self {
            answering: ANSWERING.replace(false),
            exhausted: EXHAUSTED.replace(false),
            ended,
            exiting: was_exiting,
            scopes: compiled::take_scopes(),
            output: console::take_output(),
            handlers: handlers::take(),
            statics: statics::take(),
            request: request::take(),
            chain: owners::take_chain(),
        }
    }

    fn put_back(self) {
        ANSWERING.set(self.answering);
        EXHAUSTED.set(self.exhausted);
        ENDED.with(|ended| set_ended(ended, self.ended));
        set_exiting(self.exiting);
        compiled::put_scopes(self.scopes);
        console::put_output(self.output);
        handlers::put(self.handlers);
        statics::put(self.statics);
        request::put(self.request);
        owners::put_chain(self.chain);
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

/// Serves the program's `handle` until a stop signal, and gives the exit code `main` returns. `--listen <address>`, or
/// `--urls <url>` as `sharp run` takes it, takes the place of the settings' address. The files it serves as themselves are
/// those of the project's `public/`.
///
/// # Safety
///
/// `arguments` points at `count` strings that end in zero, `settings` at the `length` bytes of the program's
/// `server.json`, and `handle`, `start` and `stop` each write an exception or nothing to their `thrown`. `start` and
/// `stop` run once, as the app starts, before any thread takes a request, and as it ends.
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
    let listen = match listen_address(arguments.get(1..).unwrap_or_default()) {
        Ok(listen) => listen,
        Err(message) => {
            eprintln!("error: {message}");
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
    let public = std::env::current_exe().ok().as_deref().and_then(project_folder).map(|folder| folder.join("public"));
    let serving = Serving { listen, public, builds: None };
    let limit = settings.heap_hard_limit.filter(|limit| *limit > 0).unwrap_or_else(heap::share);
    heap::limit_to(limit, exhausted);
    serve();
    statics::answer_superglobals(superglobals::first_of);
    c_int::from(
        sharp_server::run_replaceable(Box::leak(Box::new(Program { handle, start, stop, limit })), settings, serving)
            != ExitCode::SUCCESS,
    )
}

/// The address the program's `flags` give in place of the settings', or what is wrong with them.
fn listen_address(flags: &[&CStr]) -> Result<Option<String>, String> {
    let text = |value: &CStr| std::ffi::OsStr::from_bytes(value.to_bytes()).to_string_lossy().into_owned();
    match flags {
        [] => Ok(None),
        [flag, address] if flag.to_bytes() == b"--listen" => Ok(Some(text(address))),
        [flag, url] if flag.to_bytes() == b"--urls" => {
            let url = text(url);
            let address = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).unwrap_or(&url);
            let address = address.trim_end_matches('/');
            if address.is_empty() || address.contains([';', ',', '/']) {
                return Err(format!("--urls takes one URL, as http://127.0.0.1:8080, not {url}."));
            }

            Ok(Some(address.to_owned()))
        }
        _ => Err("this program takes --listen <address> or --urls <url>, and nothing else.".to_owned()),
    }
}

/// The folder of the project whose program is `executable`: the one that holds its `bin/`, and else, for a file copied out
/// of the project, the folder it is in.
fn project_folder(executable: &Path) -> Option<&Path> {
    let folder = executable.parent()?;
    let bin = [Some(folder), folder.parent()].into_iter().flatten().find(|held| held.ends_with("bin"));

    bin.map_or(Some(folder), Path::parent)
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
    fn start_app(&self) -> bool {
        ran(self.start)
    }

    fn start_worker(&self, timeout_seconds: i64) -> bool {
        SECONDS.set(timeout_seconds);
        waits::pause_with(pause);
        true
    }

    fn waits(&self) -> bool {
        true
    }

    fn shut_down(&self) {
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

    fn handle(&self, request: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8])) {
        let mut thrown = None;
        console::begin_page();
        compiled::end_scopes();
        let seconds = u64::try_from(SECONDS.get()).ok().filter(|seconds| *seconds > 0);
        DEADLINE.set(seconds.map(|seconds| Instant::now() + Duration::from_secs(seconds)));
        statics::forget();
        if let Err(status) = request::begin(request) {
            request::end();
            drop(console::take_page());
            if status == 500 {
                eprintln!("error: the request's uploaded files could not be kept: the temporary folder is unusable");
                return end(500, PROBLEM, INTERNAL_ERROR);
            }

            return end(status, &request::take_head().lines(), &[]);
        }
        ANSWERING.set(true);
        // SAFETY: `sharp_serve`'s caller gives a `handle` that writes its exception to `thrown`.
        unsafe { (self.handle)(&raw mut thrown) };
        ANSWERING.set(false);
        // What ends a request after `exit` is not an exception, and holds nothing to let go.
        let left = exiting();
        if left {
            std::mem::forget(thrown.take());
        }
        let (exhausted, timed_out) = (EXHAUSTED.replace(false), sharp_request_ended());
        ENDED.with(|ended| set_ended(ended, false));
        // PHP runs the shutdown functions of each request as it ends, with `exit` or without.
        set_exiting(false);
        // PHP runs no `__destruct` after a fatal error.
        if thrown.is_some() || exhausted || timed_out {
            sharp_runtime::destructors::forget();
        }
        sharp_runtime::handlers::sharp_shutdown();
        sharp_runtime::throw::sharp_thrown();
        owners::end_chain();
        statics::forget();
        set_exiting(false);
        let head = request::take_head();
        let flushed = request::flushed();
        request::end();
        let body = console::take_page();
        if exhausted {
            eprintln!("error: Allowed memory size of {} bytes exhausted", self.limit);
            return end(500, PROBLEM, INTERNAL_ERROR);
        }
        if timed_out {
            let seconds = SECONDS.get();
            let plural = if seconds == 1 { "" } else { "s" };
            eprintln!("error: Maximum execution time of {seconds} second{plural} exceeded");
            return end(504, PROBLEM, GATEWAY_TIMEOUT);
        }
        let Some(exception) = thrown else {
            // As php-http: a request that `exit` ended before it sent anything answers 500.
            if left && !flushed && body.is_empty() {
                return end(500, PROBLEM, INTERNAL_ERROR);
            }

            return end(head.status(), &head.lines(), &body);
        };
        // SAFETY: `handle` writes an exception and nothing else there.
        eprintln!("error: {}", unsafe { throw::describe(&exception) });
        end(500, PROBLEM, INTERNAL_ERROR);
    }
}
