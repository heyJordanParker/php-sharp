//! php-http serves a PHP# app over HTTP from inside the engine's process: `php-http <front controller> [--listen
//! <address>]`. The server is sharp/runtime/server's, and PHP's engine answers its requests: each worker thread keeps one
//! PHP context open for its life, and runs each request through http_sapi.c, which runs the front controller's `main` in
//! a scope of its own. Once every worker has run its start, which builds its app and every singleton its modules bind,
//! the server listens. A start that fails because a singleton can't be built prints its error and stops php-http before
//! it listens.

use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use std::time::Duration;

mod tests;

use sharp_server::{App, Builds, Field, Request, Serving, Settings, Slice};

#[repr(C)]
struct HttpRequest {
    method: *const c_char,
    scheme: *const c_char,
    request_uri: Slice,
    query_string: Slice,
    host: Slice,
    server_protocol: *const c_char,
    remote_addr: *const c_char,
    remote_port: *const c_char,
    server_port: *const c_char,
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
    fn php_embed_shutdown();
    fn http_sapi_init(script: *const c_char) -> c_int;
    fn http_program_init(compiled: *const c_char);
    fn http_program_run(file: *const c_char) -> c_int;
    fn http_program_end();
    fn http_extensions(names: *const *const c_char, count: usize);
    fn http_engine_init(heap_hard_limit: usize);
    fn http_fetch_init();
    fn http_compiled_folder() -> *const c_char;
    fn http_worker_start(timeout_seconds: i64) -> bool;
    fn http_worker_singleton_failed() -> bool;
    fn http_worker_stop();
    fn http_worker_timer() -> *mut c_void;
    fn http_timer_reset();
    fn http_time_out(timer: *mut c_void);
    fn http_handle(request: *const HttpRequest, response: *mut HttpResponse) -> bool;
    fn http_response_free();
    fn http_take_build(r#ref: *const c_char, length: usize);
    fn zend_accel_restart_pending() -> bool;
    fn sharp_io_drain(milliseconds: u64);
    fn sharp_trust_generation(build: *const c_char, length: usize);
    fn sharp_keep_generation(build: Slice);
}

/// The bytes http_sapi.c passes as `pointer` and `length`.
///
/// # Safety
///
/// `pointer` holds `length` bytes for as long as the slice lives.
unsafe fn passed<'a>(pointer: *const u8, length: usize) -> &'a [u8] {
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts(pointer, length) }
}

/// http_sapi.c's flush, with the response's status, header lines and what the request wrote since its last flush. Gives
/// whether a write found the client gone.
#[unsafe(no_mangle)]
extern "C" fn http_connection_flush(
    status_code: c_int,
    headers: *const u8,
    headers_len: usize,
    body: *const u8,
    body_len: usize,
) -> bool {
    // SAFETY: http_sapi.c passes its buffers with their lengths, for the call alone.
    let (headers, body) = unsafe { (passed(headers, headers_len), passed(body, body_len)) };
    sharp_server::flush(status_code, headers, body)
}

/// http_sapi.c's `fastcgi_finish_request()`, with the response's status, header lines and what the request wrote since
/// its last flush.
#[unsafe(no_mangle)]
extern "C" fn http_connection_finish(
    status_code: c_int,
    headers: *const u8,
    headers_len: usize,
    body: *const u8,
    body_len: usize,
) {
    // SAFETY: http_sapi.c passes its buffers with their lengths, for the call alone.
    let (headers, body) = unsafe { (passed(headers, headers_len), passed(body, body_len)) };
    sharp_server::finish(status_code, headers, body);
}

/// http_sapi.c's `Sharp\Internal\rateLimit`.
#[unsafe(no_mangle)]
extern "C" fn http_rate_limit(
    key: *const u8,
    key_length: usize,
    permits: u64,
    permit_count: u64,
    window_ms: u64,
) -> u64 {
    // SAFETY: http_sapi.c passes the key's bytes with their length, for the call alone.
    let key = unsafe { passed(key, key_length) };
    sharp_server::rate_limit(key, permits, permit_count, Duration::from_millis(window_ms))
}

/// http_sapi.c's `Sharp\Internal\rateLimitReset`.
#[unsafe(no_mangle)]
extern "C" fn http_rate_limit_reset(key: *const u8, key_length: usize) {
    // SAFETY: http_sapi.c passes the key's bytes with their length, for the call alone.
    sharp_server::rate_limit_reset(unsafe { passed(key, key_length) });
}

/// PHP's engine as the app the server serves.
struct Engine;

impl App for Engine {
    fn start_worker(&self, timeout_seconds: i64) -> bool {
        // SAFETY: each runtime thread starts its own PHP context once. A start that fails, as a unit out of date or
        // refused makes it, or a singleton that can't be built, leaves the worker serving: its requests answer 500
        // until a start succeeds.
        unsafe { http_worker_start(timeout_seconds) };
        // SAFETY: the worker's thread started its PHP context in the call above.
        !unsafe { http_worker_singleton_failed() }
    }

    fn stop_worker(&self) {
        // SAFETY: each runtime thread ends the PHP request it holds on its own thread, as it stops.
        unsafe { http_worker_stop() };
    }

    fn timer(&self) -> usize {
        // SAFETY: the worker's thread started its PHP context, whose timer lives as long as the thread.
        unsafe { http_worker_timer() as usize }
    }

    fn reset_timer(&self) {
        // SAFETY: the worker resets its own timer, between two requests.
        unsafe { http_timer_reset() };
    }

    fn time_out(&self, timer: usize) {
        // SAFETY: the timer is a worker's, whose runtime lives while the server times it, and its request is in flight.
        unsafe { http_time_out(timer as *mut c_void) };
    }

    fn take_build(&self, build: &Path) {
        let build = build.as_os_str().as_bytes();
        // SAFETY: http_take_build reads the bytes for the call alone.
        unsafe { http_take_build(build.as_ptr().cast(), build.len()) };
    }

    fn cache_is_full(&self) -> bool {
        // SAFETY: the engine started before the server, and the flag is opcache's shared memory, which any thread reads.
        unsafe { zend_accel_restart_pending() }
    }

    fn handle(&self, request: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8])) {
        let call = HttpRequest {
            method: request.method.as_ptr(),
            scheme: request.scheme.as_ptr(),
            request_uri: Slice::of(request.uri),
            query_string: Slice::of(request.query),
            host: Slice::of(request.host),
            server_protocol: request.protocol.as_ptr(),
            remote_addr: request.remote_addr.as_ptr(),
            remote_port: request.remote_port.as_ptr(),
            server_port: request.server_port.as_ptr(),
            field_count: request.fields.len(),
            fields: request.fields.as_ptr(),
            content_type: Slice::of(request.content_type),
            body: Slice::of(request.body),
        };
        let mut result = HttpResponse { status: 0, headers: null(), headers_len: 0, body: null(), body_len: 0 };
        // SAFETY: `call`, the fields and the body it points into live until http_handle returns, on this worker's PHP
        // context. A worker whose PHP request fails to start answers 500 and starts it again on its next request.
        unsafe { http_handle(&raw const call, &raw mut result) };
        // SAFETY: http_handle points both at its response buffers, which hold their lengths until http_response_free.
        let (headers, rest) =
            unsafe { (passed(result.headers, result.headers_len), passed(result.body, result.body_len)) };
        end(result.status, headers, rest);
        // SAFETY: the response is written or queued above.
        unsafe { http_response_free() };
    }

    fn drain(&self, left: Duration) {
        // SAFETY: the engine's I/O thread takes the call from any thread, and waits for nothing past `left`.
        unsafe { sharp_io_drain(u64::try_from(left.as_millis()).unwrap_or(u64::MAX)) };
    }

    fn shut_down(&self) {
        // SAFETY: php_embed_init started the engine on this thread, and every thread that ran PHP has stopped.
        unsafe { php_embed_shutdown() };
    }
}

fn text(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

/// The extensions `extensions.json` of the build at `generation` lists, which php-http loads, or the five the image
/// holds when the build wrote none.
fn load_extensions(generation: &Path) -> Vec<CString> {
    #[derive(serde::Deserialize)]
    struct Extensions {
        load: Vec<String>,
    }
    let names = match sharp::generation_file(generation, Path::new("extensions.json")) {
        Ok(Some(bytes)) => match serde_json::from_slice::<Extensions>(&bytes) {
            Ok(extensions) => extensions.load,
            Err(error) => {
                eprintln!("php-http: {}: extensions.json: {error}", generation.display());
                Vec::new()
            }
        },
        _ => ["gd", "igbinary", "imagick", "pgsql", "redis"].map(str::to_owned).to_vec(),
    };

    names.into_iter().filter_map(|name| CString::new(name).ok()).collect()
}

const USAGE: &str = "usage: php-http <front controller> [--listen <address>]
       php-http run <file> [argument...]

`php-http run` runs <file>, a PHP# program or a PHP script, with its arguments, on the same engine and functions as the
web host, and exits with its exit code. The program's output goes to standard output.

Serves the PHP# app whose front controller is <front controller> over HTTP/1.1 on <address>, else on the listen of
composer.json's extra.sharp.server, 127.0.0.1:8080 by default, and over HTTPS alone with the certificate of its
certificate.
A GET or HEAD of a path that names a file under the project's `public/` gets that file when its extension is a web type,
such as .css, .js or .png. The project is the folder of the front controller's .sharp. Every other request runs the
front controller.
SIGTERM or SIGINT stops it: it accepts no new connection, lets each request in flight finish within [server]
shutdown-timeout, 30 s by default, then exits 0, or 1 when it cut one.";

/// The `.sharp` folder of the project that holds `file`, the nearest one above it whose `autoload.php` a build wrote.
fn compiled_folder_above(file: &Path) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .map(|folder| folder.join(".sharp"))
        .find(|compiled| compiled.join("autoload.php").is_file())
}

/// A program's compiled project: its `.sharp` folder, and the number and the path of the newest build in it.
struct Compiled {
    folder: PathBuf,
    build: Option<(u64, PathBuf)>,
}

impl Compiled {
    fn of(folder: PathBuf) -> Self {
        let build = sharp_server::newest_build(&folder.join("generations"));

        Self { folder, build }
    }

    fn extensions(&self) -> Vec<CString> {
        self.build.as_ref().map_or_else(Vec::new, |(number, _)| {
            load_extensions(&self.folder.join("generations").join(number.to_string()))
        })
    }
}

/// Starts the engine for one program, with the words of its command line and the extensions of its project. `false` once
/// it printed why it can't.
fn start_program_engine(compiled: Option<&Path>, extensions: Vec<CString>, words: Vec<CString>) -> bool {
    let names: Vec<*const c_char> = extensions.iter().map(|name| name.as_ptr()).collect();
    let mut argv: Vec<*mut c_char> = words.iter().map(|word| word.as_ptr().cast_mut()).collect();
    argv.push(null_mut());
    let Ok(argc) = c_int::try_from(words.len()) else {
        eprintln!("php-http: too many arguments");
        return false;
    };
    let compiled = compiled.map(|compiled| text(&compiled.to_string_lossy()));
    // SAFETY: the SAPI's callbacks and the extension names go in before the engine starts, once, on the main thread, and
    // the names, the words and argv live until the process exits.
    let started = unsafe {
        http_program_init(compiled.as_ref().map_or(null(), |text| text.as_ptr()));
        http_extensions(names.as_ptr(), names.len());
        let started = php_embed_init(argc, argv.as_mut_ptr()) == 0;
        if started {
            http_fetch_init();
        }

        started
    };
    if !started {
        eprintln!("php-http: the engine failed to start");
    }
    // The engine reads each of them until the process exits.
    std::mem::forget((extensions, names, words, argv));

    started
}

/// `php-http run <file> [argument...]`: runs the file as the engine's one request, with the program's arguments, and
/// returns its exit code. Its own path out of `main`: no generations, no listener, no workers.
fn run_program(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(file) = arguments.next() else {
        eprintln!("usage: php-http run <file> [argument...]");
        return ExitCode::from(2);
    };
    let file = match std::fs::canonicalize(&file) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("php-http: {file}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let compiled = compiled_folder_above(&file).map(Compiled::of);
    let file = file.to_string_lossy().into_owned();
    let words = std::iter::once(file.clone()).chain(arguments).map(|word| text(&word)).collect();
    let extensions = compiled.as_ref().map_or_else(Vec::new, Compiled::extensions);
    if !start_program_engine(compiled.as_ref().map(|compiled| compiled.folder.as_path()), extensions, words) {
        return ExitCode::FAILURE;
    }
    if let Some((_, build)) = compiled.as_ref().and_then(|compiled| compiled.build.as_ref()) {
        Engine.take_build(build);
    }
    let file = text(&file);
    // SAFETY: the engine started on this thread, which runs the one request, and file lives past the call.
    let status = unsafe { http_program_run(file.as_ptr()) };
    // SAFETY: the engine's I/O thread takes the call from any thread, and waits for nothing past the milliseconds.
    unsafe { sharp_io_drain(10_000) };
    // SAFETY: php_embed_init started the engine on this thread, and the request has ended.
    unsafe { php_embed_shutdown() };

    std::process::exit(status)
}

/// The `.sharp` folder of the project whose tests this process runs, and the extensions its engine loaded.
static TESTED: OnceLock<(PathBuf, Vec<CString>)> = OnceLock::new();

/// `php-http test <file> [argument...]`: runs the script of `sharp test` in the `.sharp` folder that holds it, in the
/// process tests.rs describes. It starts while `sharp` still builds, and its script waits for the build in
/// `http_wait_for_build`.
fn run_tests(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(file) = arguments.next() else {
        eprintln!("usage: php-http test <file> [argument...]");
        return ExitCode::from(2);
    };
    let started = tests::take_socket()
        .and_then(|()| std::fs::canonicalize(&file))
        .and_then(|file| compiled_folder_above(&file).ok_or_else(|| std::io::ErrorKind::NotFound.into()));
    let folder = match started {
        Ok(folder) => folder,
        Err(error) => {
            eprintln!("php-http: {file}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let words = std::iter::once(file.clone()).chain(arguments).map(|word| text(&word)).collect();
    let (folder, extensions) = TESTED.get_or_init(|| {
        let extensions = Compiled::of(folder.clone()).extensions();

        (folder, extensions)
    });
    if !start_program_engine(Some(folder), extensions.clone(), words) {
        return ExitCode::FAILURE;
    }
    // The library is the install's own, built with this engine and never changed, so none of its files is looked at.
    let library = std::env::current_exe().ok().and_then(|engine| Some(engine.parent()?.join("library/.sharp")));
    if let Some((folder, (_, build))) = library.and_then(|folder| Some((folder.clone(), Compiled::of(folder).build?))) {
        let build = text(&folder.join(build).to_string_lossy());
        // SAFETY: the engine started, and reads the bytes for the call alone.
        unsafe {
            sharp_trust_generation(build.as_ptr(), build.as_bytes().len());
            sharp_keep_generation(Slice::of(build.as_bytes()));
        }
    }
    let file = text(&file);
    // SAFETY: as in `run_program`. What ends here is a copy, or the process it is a copy of when the script failed before
    // any test, and each ends its own request.
    unsafe {
        let status = http_program_run(file.as_ptr());
        sharp_io_drain(10_000);
        http_program_end();
        libc::_exit(status)
    }
}

/// http_sapi.c's `Sharp\Internal\waitForBuild`: returns once `sharp` built the project, with the engine reading that build, and
/// gives the list of its tests, of `length` bytes, which stays until the process ends.
/// A build that lists other extensions than the one before it gets an engine of its own.
#[unsafe(no_mangle)]
extern "C" fn http_wait_for_build(length: &mut usize) -> *const u8 {
    let Some((folder, extensions)) = TESTED.get() else {
        return null();
    };
    let failed = |what: &str, error: std::io::Error| -> ! {
        eprintln!("php-http: {what}: {error}");
        // SAFETY: nothing of this process is left to end.
        unsafe { libc::_exit(1) }
    };
    match tests::wait_for_build() {
        Ok(true) => {}
        // `sharp` has no test to run. The engine holds nothing that outlives its process.
        // SAFETY: as above.
        Ok(false) => unsafe { libc::_exit(0) },
        Err(error) => failed("the socket of sharp test", error),
    }
    let compiled = Compiled::of(folder.clone());
    if compiled.extensions() != *extensions {
        failed("the engine can't start again", tests::start_again());
    }
    let tests = tests::take_tests().unwrap_or_else(|error| failed("the tests of sharp test", error));
    if let Some((_, build)) = &compiled.build {
        Engine.take_build(build);
        // This process and its copies read no other build.
        let build = folder.join(build);
        // SAFETY: the engine reads the bytes for the call alone.
        unsafe { sharp_keep_generation(Slice::of(build.as_os_str().as_bytes())) };
    }
    *length = tests.len();

    tests.leak().as_ptr()
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    if std::env::args().nth(1).as_deref() == Some("run") {
        return run_program(arguments.skip(1));
    }
    if std::env::args().nth(1).as_deref() == Some("test") {
        return run_tests(arguments.skip(1));
    }
    let usage = USAGE.lines().next().unwrap_or(USAGE);
    let (Some(script), listen) = (arguments.next(), arguments.next()) else {
        eprintln!("{usage}");
        return ExitCode::from(2);
    };
    if script == "--help" && listen.is_none() {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let listen = match (listen.as_deref(), arguments.next(), arguments.next()) {
        (None, None, None) => None,
        (Some("--listen"), Some(address), None) => Some(address),
        _ => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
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
    if unsafe { http_sapi_init(script_text.as_ptr()) } != 0 {
        eprintln!("php-http: no folder above {script} holds .sharp/autoload.php: run sharp build");
        return ExitCode::FAILURE;
    }
    // SAFETY: http_sapi_init found the project's .sharp folder, whose path lives as long as the process.
    let compiled = unsafe { CStr::from_ptr(http_compiled_folder()) };
    let generations = Path::new(OsStr::from_bytes(compiled.to_bytes())).join("generations");
    let running = sharp_server::newest_build(&generations);
    let newest =
        running.as_ref().map_or_else(|| generations.clone(), |(number, _)| generations.join(number.to_string()));
    let read = match sharp::generation_file(&newest, Path::new("server.json")) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err("the generation holds no such file".to_owned()),
        Err(error) => Err(error.to_string()),
    };
    let settings =
        match read.and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).map_err(|error| error.to_string())) {
            Ok(settings) => settings,
            Err(error) => {
                eprintln!("php-http: {}: server.json: {error}: run sharp build", newest.display());
                return ExitCode::FAILURE;
            }
        };
    // The first process runs no engine, and only starts and watches the workers, which run what follows.
    let address = listen.clone().unwrap_or_else(|| settings.listen.clone());
    match sharp_server::first_process(&address) {
        Some(Ok(code)) => return code,
        Some(Err(error)) => {
            eprintln!("php-http: {error}");
            return if error.kind() == std::io::ErrorKind::InvalidInput {
                ExitCode::from(2)
            } else {
                ExitCode::FAILURE
            };
        }
        None => {}
    }
    if let Err(error) = sharp_server::stop_on_signal() {
        eprintln!("php-http: the stop signals: {error}");
        return ExitCode::FAILURE;
    }
    let extensions = load_extensions(&newest);
    let names: Vec<*const c_char> = extensions.iter().map(|name| name.as_ptr()).collect();
    // SAFETY: the names live until main returns, past the engine's startup, which copies what it keeps.
    unsafe { http_extensions(names.as_ptr(), names.len()) };
    // SAFETY: the engine starts on the main thread, once, before any worker.
    unsafe {
        if php_embed_init(1, argv.as_mut_ptr()) != 0 {
            eprintln!("php-http: the engine failed to start");
            return ExitCode::FAILURE;
        }
        http_fetch_init();
        http_engine_init(settings.heap_hard_limit.unwrap_or(0));
    }
    if let Some((_, build)) = &running {
        Engine.take_build(build);
    }
    let public = Path::new(OsStr::from_bytes(compiled.to_bytes())).parent().map(|project| project.join("public"));
    let builds = Builds { generations, running: running.map(|(number, _)| number) };
    sharp_server::run(&Engine, settings, Serving { listen, public, builds: Some(builds) })
}
