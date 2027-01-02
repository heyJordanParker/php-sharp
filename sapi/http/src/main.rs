//! php-http serves a PHP# app over HTTP from inside the engine's process: `php-http <front controller> [--listen
//! <address>]`. The server is sharp/runtime/server's, and PHP's engine answers its requests: each worker thread keeps one
//! PHP context open for its life, and runs each request through http_sapi.c, which runs the front controller's `main` in
//! a scope of its own. Once every worker has run its start, which builds its app and every singleton its modules bind,
//! the server listens. A start that fails because a singleton can't be built prints its error and stops php-http before
//! it listens.

use std::ffi::{CStr, CString, OsStr, c_char, c_int, c_void};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::ptr::{null, null_mut};
use std::time::Duration;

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
    fn php_request_shutdown(dummy: *mut c_void);
    fn php_module_shutdown();
    fn sapi_shutdown();
    fn tsrm_shutdown();
    fn http_sapi_init(script: *const c_char) -> c_int;
    fn http_program_init(compiled: *const c_char);
    fn http_program_run(file: *const c_char) -> c_int;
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
    fn sharp_check_library();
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

/// The option of `php-http run` that starts the engine ahead of its file.
const WHEN_TOLD: &str = "--when-told";

const USAGE: &str = "usage: php-http <front controller> [--listen <address>]
       php-http run [--when-told] <file> [argument...]

`php-http run` runs <file>, a PHP# program or a PHP script, with its arguments, on the same engine and functions as the
web host, and exits with its exit code. The program's output goes to standard output. With `--when-told` the engine
starts at once, and runs <file> from the project's newest build once a line comes on standard input, which the program
then finds empty. It runs nothing when its input ends first, and its output ends as soon as the program does.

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

/// The project of a file the engine runs.
struct Project {
    /// Its `.sharp` folder.
    compiled: Option<PathBuf>,
    /// Its newest build.
    build: Option<PathBuf>,
    /// The extensions that build lists, which the engine loads as it starts.
    extensions: Vec<CString>,
}

impl Project {
    fn of(file: &Path) -> Self {
        let compiled = compiled_folder_above(file);
        let newest = compiled.as_ref().and_then(|compiled| sharp_server::newest_build(&compiled.join("generations")));
        let extensions = compiled.as_ref().zip(newest.as_ref()).map_or_else(Vec::new, |(compiled, (number, _))| {
            load_extensions(&compiled.join("generations").join(number.to_string()))
        });

        Self { compiled, build: newest.map(|(_, build)| build), extensions }
    }
}

/// Waits until a line comes on standard input, which the program then finds empty. Returns whether one came: the input
/// of a caller that has nothing to run ends without one.
fn is_told_to_run() -> std::io::Result<bool> {
    let told = std::io::stdin().read_line(&mut String::new())? > 0;
    replace(0, &std::fs::File::open("/dev/null")?)?;

    Ok(told)
}

/// Ends standard output and standard error, which the program is done with, so a caller that reads them to their end
/// needn't wait for the engine to free what it holds.
fn end_output() -> std::io::Result<()> {
    let nowhere = std::fs::File::options().write(true).open("/dev/null")?;
    replace(1, &nowhere)?;
    replace(2, &nowhere)
}

/// Makes the standard stream `descriptor` the open file `by`.
fn replace(descriptor: c_int, by: &std::fs::File) -> std::io::Result<()> {
    // SAFETY: both descriptors are open, and no other thread uses a standard stream meanwhile.
    if unsafe { libc::dup2(by.as_raw_fd(), descriptor) } < 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}

/// `php-http run <file> [argument...]`: runs the file as the engine's one request, with the program's arguments, and
/// returns its exit code. Its own path out of `main`: no generations, no listener, no workers.
fn run_program(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let mut file = arguments.next();
    let waits = file.as_deref() == Some(WHEN_TOLD);
    if waits {
        file = arguments.next();
    }
    let Some(file) = file else {
        eprintln!("usage: php-http run [{WHEN_TOLD}] <file> [argument...]");
        return ExitCode::from(2);
    };
    // A file the caller is still to write has no canonical path yet.
    let path = if waits { std::path::absolute(&file) } else { std::fs::canonicalize(&file) };
    let path = match path {
        Ok(path) => path,
        Err(error) => {
            eprintln!("php-http: {file}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let mut project = Project::of(&path);
    let names: Vec<*const c_char> = project.extensions.iter().map(|name| name.as_ptr()).collect();
    let file = path.to_string_lossy().into_owned();
    let arguments: Vec<String> = arguments.collect();
    let words: Vec<CString> = std::iter::once(&file).chain(&arguments).map(|word| text(word)).collect();
    let mut argv: Vec<*mut c_char> = words.iter().map(|word| word.as_ptr().cast_mut()).collect();
    argv.push(null_mut());
    let Ok(argc) = c_int::try_from(words.len()) else {
        eprintln!("php-http: too many arguments");
        return ExitCode::from(2);
    };
    let file = text(&file);
    let compiled_text = project.compiled.as_ref().map(|compiled| text(&compiled.to_string_lossy()));
    // SAFETY: the SAPI's callbacks and the extension names go in before the engine starts, once, on the main thread, and
    // the names, the words and argv live until the process exits.
    unsafe {
        http_program_init(compiled_text.as_ref().map_or(null(), |text| text.as_ptr()));
        http_extensions(names.as_ptr(), names.len());
        if php_embed_init(argc, argv.as_mut_ptr()) != 0 {
            eprintln!("php-http: the engine failed to start");
            return ExitCode::FAILURE;
        }
        http_fetch_init();
    }
    if waits {
        // SAFETY: the engine started on this thread, and nothing else runs on it.
        unsafe { sharp_check_library() };
        match is_told_to_run() {
            Ok(true) => {}
            Ok(false) => std::process::exit(0),
            Err(error) => {
                eprintln!("php-http: standard input: {error}");
                return ExitCode::FAILURE;
            }
        }
        let now = Project::of(&path);
        // Only a new engine loads other extensions than the ones it started with.
        if now.compiled != project.compiled || now.extensions != project.extensions {
            let error = std::env::current_exe().map_or_else(
                |error| error,
                |engine| std::process::Command::new(engine).arg("run").arg(&path).args(&arguments).exec(),
            );
            eprintln!("php-http: the engine failed to start again: {error}");
            return ExitCode::FAILURE;
        }
        project.build = now.build;
    }
    if let Some(build) = &project.build {
        Engine.take_build(build);
    }
    // SAFETY: the engine started on this thread, which runs the one request, and file lives past the call.
    let status = unsafe { http_program_run(file.as_ptr()) };
    // SAFETY: the engine's I/O thread takes the call from any thread, and waits for nothing past the milliseconds.
    unsafe { sharp_io_drain(10_000) };
    // SAFETY: php_embed_init started the engine and its one request on this thread, which ends each once, in the order
    // php_embed_shutdown does.
    unsafe { php_request_shutdown(null_mut()) };
    if waits && let Err(error) = end_output() {
        eprintln!("php-http: standard output: {error}");
    }
    // SAFETY: as above.
    unsafe {
        php_module_shutdown();
        sapi_shutdown();
        tsrm_shutdown();
    }

    std::process::exit(status)
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    if std::env::args().nth(1).as_deref() == Some("run") {
        return run_program(arguments.skip(1));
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
