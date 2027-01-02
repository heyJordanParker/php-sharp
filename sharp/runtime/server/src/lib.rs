//! The HTTP server of a PHP# app: HTTP/1.1, and HTTP/2 over TLS. An [`App`] answers its requests: php-http's runs each
//! on PHP's engine, and any Rust function of a [`Request`] that returns a [`Response`] is one. [`run`] serves it until a
//! stop signal. The app runs inline on the runtime's threads: each starts once and runs each request it polls. The
//! runtime has one thread more than CPUs and one permit to run the app per CPU, so one thread is always free to read
//! requests, write responses and refuse malformed ones. One thread outside the runtime accepts connections. Once every
//! worker has run its start, the first line of standard output is `Now listening on: http://<address>`, or `https://`
//! with a certificate, so port 0 serves on a free port the kernel picks and says which. A worker whose start fails to
//! build the app stops the server before it listens.
//!
//! Each runtime is one generation's: its threads run one build of `.sharp/generations` for their life. For each newer
//! build a compile publishes, the server starts a new generation on it, sends it every new connection once each of its
//! threads has run its start, and retires the old one: its connections end after their request in flight, and its
//! runtime stops once none is, ending each thread's PHP request. So no request waits for an app's build.
//!
//! The write path is uWebSockets': the thread that polls a connection owns it, parses its HTTP/1.1 with httparse, and
//! runs its requests. A request's writes join its buffer, which goes out as one non-blocking socket write when the app
//! flushes, when the buffer passes 16 KiB, and when the request ends. A response that never flushed goes out whole with
//! its length, and one whose first write went out early goes out in chunks. What the socket doesn't take waits for the
//! socket to be writable before the connection reads its next request.
//!
//! With `[server.certificate]`, every connection is HTTPS: TLS 1.2 or 1.3 with ALPN's `h2` then `http/1.1`, Kestrel's
//! `Http1AndHttp2` endpoint. A client that offers `h2` gets HTTP/2: each stream is its own request, run as HTTP/1.1's is,
//! and its response goes to the stream as the app flushes and as it ends. Any other client gets HTTP/1.1, whose transport
//! holds the handshake's rustls session, which is sans-I/O, so the same paths go through it: the connection reads TLS
//! records into it and parses its plaintext, and a worker's writes go into it as plaintext, then out to the socket as far
//! as the socket takes them. What the socket doesn't take stays in the session, which the connection drains before it
//! reads again. Cleartext connections are HTTP/1.1 alone.
//!
//! A GET or HEAD whose path names a regular file under the public folder, whose extension is in the content-type
//! table, gets that file, and every other request goes to the app. SIGTERM or SIGINT stops the server: it
//! accepts no new connection, closes each connection that waits for a request, lets each request in flight finish
//! within `[server] shutdown-timeout`, 30 s by default, then exits 0, or 1 when one was cut.

mod clock;
mod replace;
mod slice;

pub use replace::first_process;
pub use replace::run_replaceable;

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CStr, CString, OsStr, c_int};
use std::io::{Read, Write};
use std::mem::{ManuallyDrop, MaybeUninit};
use std::net::{IpAddr, SocketAddr};
use std::ops::Range;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::task::{Context, Poll};
use std::time::{Duration, Instant, UNIX_EPOCH};

use bytes::Bytes;
use corosensei::stack::DefaultStack;
use corosensei::{Coroutine, CoroutineResult, Yielder};
use h2::server::SendResponse;
use h2::{RecvStream, SendStream};
use http::StatusCode;
use rustls::ServerConnection;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Deserializer};
use socket2::{Domain, SockRef, Socket, Type};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::sync::{Notify, Semaphore};

/// How long a transfer may run below its data rate as it starts, Kestrel's `MinDataRate` grace period.
const DATA_RATE_GRACE: Duration = Duration::from_secs(5);

/// What the server serves with: the build's `server.json`, which `mago compile` writes from composer.json's
/// `extra.sharp.server` with each default filled in, as Kestrel's options: sizes in bytes, durations in seconds and data rates in bytes
/// a second.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Settings {
    /// The address the server listens on without `--listen`.
    pub listen: String,
    /// The largest request body, Kestrel's `MaxRequestBodySize`: past it, 413. It is the one limit on a body, as
    /// PHP's engine turns off its own `post_max_size`.
    max_request_body_size: usize,
    /// The most bytes a request's head holds, Kestrel's `MaxRequestHeadersTotalSize`: past it, 431.
    max_request_headers_total_size: usize,
    /// The most header fields a request's head holds, Kestrel's `MaxRequestHeaderCount`: past it, 431.
    max_request_header_count: usize,
    /// The most bytes a request line holds, its line break included, Kestrel's `MaxRequestLineSize`: past it, 414.
    max_request_line_size: usize,
    /// How long a connection with no request in progress stays open without a byte, Kestrel's `KeepAliveTimeout`. It
    /// closes, answering nothing.
    #[serde(deserialize_with = "seconds")]
    keep_alive_timeout: Duration,
    /// How long a request's head may take to arrive from its first byte, Kestrel's `RequestHeadersTimeout`: past it,
    /// 408.
    #[serde(deserialize_with = "seconds")]
    request_headers_timeout: Duration,
    /// The slowest a request's body may arrive, Kestrel's `MinRequestBodyDataRate`: slower, 408 on HTTP/1.1, and on
    /// HTTP/2 the connection ends.
    #[serde(deserialize_with = "data_rate")]
    min_request_body_data_rate: DataRate,
    /// The slowest a client may read a response, Kestrel's `MinResponseDataRate`: slower, its connection closes.
    #[serde(deserialize_with = "data_rate")]
    min_response_data_rate: DataRate,
    /// How long a request may run, Kestrel's `RequestTimeout`: past it, the request ends, and answers 504 when it sent
    /// nothing yet. None times no request.
    #[serde(deserialize_with = "optional_seconds")]
    request_timeout: Option<Duration>,
    /// How long the requests in flight at a stop may run before the server cuts them and exits 1, ASP.NET Core's
    /// `HostOptions.ShutdownTimeout`.
    #[serde(deserialize_with = "seconds")]
    shutdown_timeout: Duration,
    /// The memory every worker shares, in bytes, which takes the place of `memory_limit`: a request past it answers 500.
    /// None takes the app's share of the container's or the machine's memory.
    pub heap_hard_limit: Option<usize>,
    /// The addresses of the proxies the server trusts to forward a request, ASP.NET Core's `KnownProxies`.
    known_proxies: Vec<IpAddr>,
    /// The networks whose addresses the server trusts as it trusts `known_proxies`, ASP.NET Core's `KnownNetworks`.
    #[serde(deserialize_with = "networks")]
    known_networks: Vec<Network>,
    /// The most forwarded entries the server applies to a request, ASP.NET Core's `ForwardLimit`.
    forward_limit: usize,
    /// The certificate the server serves HTTPS with, Kestrel's endpoint `Certificate`: none serves plain HTTP.
    certificate: Option<Certificate>,
}

/// `[server.certificate]`'s PEM files, which `mago compile` writes as absolute paths: Kestrel's `Path` and `KeyPath`.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Certificate {
    /// The certificate chain, leaf first.
    path: PathBuf,
    /// Its private key.
    key_path: PathBuf,
}

/// The TLS configuration `certificate`'s files give, on ring's provider: TLS 1.2 and 1.3, ALPN's `h2` then `http/1.1`, and
/// no client certificate. Its error names the file that failed and why.
fn tls_config(certificate: &Certificate) -> Result<rustls::ServerConfig, String> {
    let failed = |file: &Path, error: &dyn std::fmt::Display| format!("{}: {error}", file.display());
    let chain = CertificateDer::pem_file_iter(&certificate.path)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|error| failed(&certificate.path, &error))?;
    let key =
        PrivateKeyDer::from_pem_file(&certificate.key_path).map_err(|error| failed(&certificate.key_path, &error))?;
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .and_then(|builder| builder.with_no_client_auth().with_single_cert(chain, key))
        .map_err(|error| failed(&certificate.path, &error))?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// A network `server.json` gives as an address and a prefix length, in CIDR form.
struct Network {
    address: IpAddr,
    length: u32,
}

impl Network {
    /// Whether `ip` is an address of the network: its first `length` bits equal the address's.
    fn contains(&self, ip: IpAddr) -> bool {
        let (network, ip, width) = match (self.address, ip) {
            (IpAddr::V4(network), IpAddr::V4(ip)) => (u128::from(network.to_bits()), u128::from(ip.to_bits()), 32),
            (IpAddr::V6(network), IpAddr::V6(ip)) => (network.to_bits(), ip.to_bits(), 128),
            _ => return false,
        };
        let host_bits = width - self.length;
        host_bits >= 128 || network >> host_bits == ip >> host_bits
    }
}

/// The networks `server.json` gives, each in CIDR form, which `mago compile` has checked.
fn networks<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Network>, D::Error> {
    let parse = |text: &str| {
        let (address, length) = text.split_once('/')?;
        let address: IpAddr = address.parse().ok()?;
        let length: u32 = length.parse().ok()?;
        (length <= if address.is_ipv4() { 32 } else { 128 }).then_some(Network { address, length })
    };
    Vec::<String>::deserialize(deserializer)?
        .iter()
        .map(|text| parse(text).ok_or_else(|| serde::de::Error::custom(format!("`{text}` is not a network"))))
        .collect()
}

/// What a request's `X-Forwarded-For` and `X-Forwarded-Proto` say its client is, when its peer is a proxy the server
/// trusts: none for what they leave to the connection.
#[derive(Default)]
struct Forwarded {
    address: Option<IpAddr>,
    secure: Option<bool>,
}

impl Settings {
    /// Whether `ip` is a known proxy, one of `known-proxies` or in one of `known-networks`.
    fn trusts(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.known_proxies.iter().any(|proxy| proxy.to_canonical() == ip)
            || self.known_networks.iter().any(|network| network.contains(ip))
    }

    /// What `X-Forwarded-For`'s and `X-Forwarded-Proto`'s `fields` say of a request from `peer`, as ASP.NET Core's
    /// `ForwardedHeadersMiddleware` reads them: each step takes the entries from the right, and applies them while the
    /// address just applied is a known proxy, at most `forward-limit` steps. A field that doesn't hold an address or a
    /// scheme leaves the connection's own.
    fn forwarded(&self, peer: IpAddr, addresses: &[&[u8]], schemes: &[&[u8]]) -> Forwarded {
        if addresses.is_empty() && schemes.is_empty() {
            return Forwarded::default();
        }
        let entries = |fields: &[&[u8]]| -> Vec<Vec<u8>> {
            fields
                .iter()
                .flat_map(|field| field.split(|byte| *byte == b','))
                .map(<[u8]>::trim_ascii)
                .map(<[u8]>::to_vec)
                .collect()
        };
        let (addresses, schemes) = (entries(addresses), entries(schemes));
        let steps = addresses.len().max(schemes.len()).min(self.forward_limit);
        let mut forwarded = Forwarded::default();
        let mut current = peer;
        for step in 0..steps {
            if !self.trusts(current) {
                break;
            }
            if let Some(entry) = addresses.len().checked_sub(step + 1).map(|index| &addresses[index]) {
                let Some(address) = forwarded_address(entry) else { return Forwarded::default() };
                forwarded.address = Some(address);
                current = address;
            }
            if let Some(entry) = schemes.len().checked_sub(step + 1).map(|index| &schemes[index]) {
                forwarded.secure = match entry.to_ascii_lowercase().as_slice() {
                    b"https" => Some(true),
                    b"http" => Some(false),
                    _ => return Forwarded::default(),
                };
            }
        }
        forwarded
    }
}

/// The address an `X-Forwarded-For` entry names: an address, or an address with a port, an IPv6 address in brackets.
fn forwarded_address(entry: &[u8]) -> Option<IpAddr> {
    let entry = std::str::from_utf8(entry).ok()?;
    if let Ok(address) = entry.parse::<IpAddr>() {
        return Some(address);
    }
    if let Ok(socket) = entry.parse::<SocketAddr>() {
        return Some(socket.ip());
    }
    entry.strip_prefix('[')?.strip_suffix(']')?.parse().ok()
}

/// A duration `server.json` gives in seconds.
fn seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Duration, D::Error> {
    u64::deserialize(deserializer).map(Duration::from_secs)
}

/// A duration `server.json` gives in seconds, or none.
fn optional_seconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Duration>, D::Error> {
    Option::<u64>::deserialize(deserializer).map(|seconds| seconds.map(Duration::from_secs))
}

/// A data rate `server.json` gives in bytes a second, with its grace.
fn data_rate<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DataRate, D::Error> {
    u64::deserialize(deserializer).map(|bytes_per_second| DataRate { bytes_per_second, grace: DATA_RATE_GRACE })
}

/// What answers the server's requests.
pub trait App: Send + Sync + 'static {
    /// Starts the calling worker thread, whose requests may each run `timeout_seconds`, 0 for no limit. False when the
    /// app can't be built, which stops a server that hasn't listened yet.
    fn start_worker(&self, _timeout_seconds: i64) -> bool {
        true
    }

    /// Builds what every thread of a generation shares, before its threads start. False when it can't be built, which
    /// stops a server that hasn't listened yet.
    fn start_app(&self) -> bool {
        true
    }

    /// Ends the calling worker thread.
    fn stop_worker(&self) {}

    /// The calling worker's request timer, which [`App::time_out`] takes.
    fn timer(&self) -> usize {
        0
    }

    /// Resets the calling worker's timer as a request starts.
    fn reset_timer(&self) {}

    /// Ends the request in flight of the worker whose `timer` this is, from another thread.
    fn time_out(&self, _timer: usize) {}

    /// Takes a newer build of `.sharp/generations`, before the workers that run it start.
    fn take_build(&self, _build: &Path) {}

    /// Whether the app's cache of compiled code has no room left until its process ends.
    fn cache_is_full(&self) -> bool {
        false
    }

    /// Starts or stops counting the process's instructions, as `SHARP_PERF_WINDOW` says, around each request of the
    /// window.
    fn count(&self, _counting: bool) {}

    /// Answers `request` on the calling worker, and gives `end` the status, the header lines, each `name: value` and a
    /// line break, and what of the body no [`flush`] sent.
    fn handle(&self, request: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8]));

    /// Whether a request may wait without holding its worker: `handle` then runs on a stack of its own, where it waits
    /// with [`wait`], and each worker runs its own loop, on which a connection stays.
    fn waits(&self) -> bool {
        false
    }

    /// Sends what the app still holds, within `left`, as the server stops.
    fn drain(&self, _left: Duration) {}

    /// Ends the app on the thread that called [`run`], once every worker has stopped.
    fn shut_down(&self) {}
}

/// What a Rust function answers a request with.
pub struct Response {
    pub status: u16,
    /// Each header line, `name: value`, with a line break between two.
    pub headers: Vec<u8>,
    pub body: Vec<u8>,
}

impl<F: Fn(&Request<'_>) -> Response + Send + Sync + 'static> App for F {
    fn handle(&self, request: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8])) {
        let response = self(request);
        end(c_int::from(response.status), &response.headers, &response.body);
    }
}

/// The requests sharp-perf counts, from `SHARP_PERF_WINDOW=<warmup>:<requests>`: the server skips `warmup` requests, then
/// starts and stops the app's counting around each of the next `requests`, from the read of a request's head to the end
/// of its response, so a worker's wait for the next one falls outside. A process without the variable pays one branch
/// a request.
struct Window {
    warmup: u64,
    requests: u64,
}

static WINDOW: OnceLock<Window> = OnceLock::new();
static SERVED: AtomicU64 = AtomicU64::new(0);

impl Window {
    /// The window `SHARP_PERF_WINDOW` names, none when it is unset.
    fn read() -> Result<Option<Window>, String> {
        std::env::var_os("SHARP_PERF_WINDOW").map(|value| Window::parse(&value.to_string_lossy())).transpose()
    }

    fn parse(value: &str) -> Result<Window, String> {
        let window = value.split_once(':').and_then(|(warmup, requests)| {
            Some(Window { warmup: warmup.parse().ok()?, requests: requests.parse().ok()? })
        });
        window.ok_or_else(|| format!("SHARP_PERF_WINDOW={value} is no <warmup>:<requests>, such as 200:3000"))
    }

    /// Starts the app's counting when this request is in the window, and says whether it did.
    fn open() -> bool {
        let Some(window) = WINDOW.get() else { return false };
        let served = SERVED.fetch_add(1, Ordering::Relaxed);
        let inside = served >= window.warmup && served - window.warmup < window.requests;
        if inside {
            app().count(true);
        }
        inside
    }

    /// Stops the counting `open` started.
    fn close(opened: bool) {
        if opened {
            app().count(false);
        }
    }
}

/// The app the server serves, which run sets before any worker starts.
static APP: OnceLock<&'static dyn App> = OnceLock::new();

fn app() -> &'static dyn App {
    *APP.get().expect("run sets the app before any worker starts")
}

/// The settings the server serves with, which main reads before it accepts a connection.
static SETTINGS: OnceLock<Settings> = OnceLock::new();

fn settings() -> &'static Settings {
    SETTINGS.get().expect("main reads the settings before the server accepts a connection")
}

/// A transfer's slowest rate, as Kestrel's `MinDataRate`: its bytes may arrive or leave slower only within its grace.
struct DataRate {
    bytes_per_second: u64,
    grace: Duration,
}

impl DataRate {
    /// When a transfer of `bytes` that started at `start` falls below the rate.
    fn deadline(&self, start: tokio::time::Instant, bytes: usize) -> tokio::time::Instant {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        start + self.grace.max(Duration::from_millis(bytes.saturating_mul(1000) / self.bytes_per_second))
    }
}

/// How often the heartbeat looks at each worker's request, Kestrel's heartbeat interval, so a request ends within this
/// of its `request-timeout`.
const HEARTBEAT: Duration = Duration::from_secs(1);

/// A worker the heartbeat times: when its request in flight started, and its app's request timer.
struct Worker {
    request_start: Mutex<Option<Instant>>,
    timer: usize,
}

impl Worker {
    /// Times the calling worker's request, which starts `now`.
    fn start(&self, now: Instant) {
        let mut request_start = lock(&self.request_start);
        app().reset_timer();
        *request_start = Some(now);
    }

    /// Ends the timing of the calling worker's request, after which the heartbeat leaves the worker alone.
    fn finish(&self) {
        *lock(&self.request_start) = None;
    }
}

/// What each generation's workers start with: the permits to run PHP, one per CPU, request-timeout's seconds, which the
/// error that ends a request past it names, 0 for none, and whether the heartbeat times their requests.
#[derive(Clone, Copy)]
struct Workers {
    permits: usize,
    timeout_seconds: i64,
    timed: bool,
}

/// The loops a generation's requests run on.
enum Loops {
    /// One runtime whose threads share its tasks.
    Shared(#[expect(dead_code, reason = "held for its drop")] tokio::runtime::Runtime),
    /// A runtime for each thread, for an app whose requests wait, so a request resumes on the thread it began on.
    Each(#[expect(dead_code, reason = "held for its drop")] Vec<Looping>),
}

/// One worker thread and its loop, which stops as this drops.
struct Looping {
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Looping {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Starts a worker thread on a loop of its own, and gives the loop's handle once the thread has run its start.
fn looping(generation: Weak<Generation>, workers: Workers) -> std::io::Result<(tokio::runtime::Handle, Looping)> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build()?;
    let handle = runtime.handle().clone();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let thread = std::thread::Builder::new().name("php-http-worker".to_owned()).spawn(move || {
        start_thread(&generation, workers);
        let _ = runtime.block_on(stopped);
        drop(runtime);
        app().stop_worker();
    })?;

    Ok((handle, Looping { stop: Some(stop), thread: Some(thread) }))
}

/// What each worker thread of `generation` runs as it starts.
fn start_thread(generation: &Weak<Generation>, workers: Workers) {
    slice::shorten();
    // A start that fails leaves the worker serving: its requests answer as the app does until a start succeeds.
    let built = app().start_worker(workers.timeout_seconds);
    let Some(generation) = generation.upgrade() else { return };
    if !built {
        generation.failed.fetch_add(1, Ordering::SeqCst);
    }
    if workers.timed {
        // The timer lives as long as its thread, which the heartbeat times only while its generation is in
        // GENERATIONS, before its runtime stops.
        let worker = Arc::new(Worker { request_start: Mutex::default(), timer: app().timer() });
        lock(&generation.workers).push(Arc::clone(&worker));
        WORKER.set(Some(worker));
    }
    generation.started.add_permits(1);
}

/// One build's workers: a runtime whose threads each run their PHP context on that build for their life, the permits to
/// run PHP on them, and the requests in flight on them.
struct Generation {
    /// The loops, until the generation retires and none of its requests is in flight.
    runtime: Mutex<Option<Loops>>,
    /// Each loop's handle: one for a shared runtime.
    handles: OnceLock<Vec<tokio::runtime::Handle>>,
    /// The connections spawned so far, which spreads them over the loops.
    spawned: AtomicUsize,
    /// The permits to run PHP, one fewer than the runtime's threads, so one thread is always outside PHP.
    php: Semaphore,
    /// How many connections it serves, from their spawn until they end, which a stop and a retirement wait on to reach 0.
    connections: AtomicUsize,
    /// Wakes a retirement's wait as its last connection ends.
    idle: Notify,
    /// Wakes each of its connections that waits for its next request once it retires or the server stops, which then
    /// ends.
    closing: Notify,
    /// Every worker the heartbeat times, which each worker joins as it starts when the settings give a
    /// `request-timeout`.
    workers: Mutex<Vec<Arc<Worker>>>,
    /// One permit for each thread that has run its start, failed or not.
    started: Semaphore,
    /// How many of its threads' starts failed, which the server reads once every thread has run its start.
    failed: AtomicUsize,
    threads: usize,
    /// Whether a newer generation took its place, after which its connections end as a stop ends them.
    retiring: AtomicBool,
}

impl Generation {
    /// A generation of `permits` permits to run PHP on `threads` threads, before its runtime starts.
    fn new(permits: usize, threads: usize) -> Arc<Self> {
        Arc::new(Self {
            runtime: Mutex::new(None),
            handles: OnceLock::new(),
            spawned: AtomicUsize::new(0),
            php: Semaphore::new(permits),
            connections: AtomicUsize::new(0),
            idle: Notify::new(),
            closing: Notify::new(),
            workers: Mutex::default(),
            started: Semaphore::new(0),
            failed: AtomicUsize::new(0),
            threads,
            retiring: AtomicBool::new(false),
        })
    }

    /// A generation on the build the server took last: its runtime of one thread more than `workers`' permits, each of
    /// which starts its PHP context on that build as it starts.
    fn start(workers: Workers) -> std::io::Result<Arc<Self>> {
        let built = app().start_app();
        if app().waits() {
            let generation = Self::new(workers.permits, workers.permits);
            generation.failed.fetch_add(usize::from(!built), Ordering::SeqCst);
            let (handles, loops) = (0..workers.permits)
                .map(|_| looping(Arc::downgrade(&generation), workers))
                .collect::<std::io::Result<(Vec<_>, Vec<_>)>>()?;
            let _ = generation.handles.set(handles);
            *lock(&generation.runtime) = Some(Loops::Each(loops));
            return Ok(generation);
        }
        let generation = Self::new(workers.permits, workers.permits + 1);
        generation.failed.fetch_add(usize::from(!built), Ordering::SeqCst);
        let starting = Arc::downgrade(&generation);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(generation.threads)
            .on_thread_start(move || start_thread(&starting, workers))
            .on_thread_stop(|| app().stop_worker())
            .enable_io()
            .enable_time()
            // A connection that yields after its response wakes behind every connection woken before it, never ahead of
            // them.
            .disable_lifo_slot()
            .enable_eager_driver_handoff()
            .build()?;
        let _ = generation.handles.set(vec![runtime.handle().clone()]);
        *lock(&generation.runtime) = Some(Loops::Shared(runtime));
        Ok(generation)
    }

    /// The handle the next connection is spawned through.
    fn handle(&self) -> Option<&tokio::runtime::Handle> {
        let handles = self.handles.get()?;

        handles.get(self.spawned.fetch_add(1, Ordering::Relaxed) % handles.len().max(1))
    }

    /// Whether its connections end: it retires, or the server stops.
    fn closing(&self) -> bool {
        self.retiring.load(Ordering::SeqCst) || STOPPING.load(Ordering::SeqCst)
    }

    /// Ends each of its connections that waits for its next request.
    fn close(&self) {
        self.closing.notify_waiters();
    }

    /// Whether the start of any of its threads failed, once each has run its start.
    fn failed(&self) -> bool {
        self.failed.load(Ordering::SeqCst) > 0
    }

    /// Waits until each of its threads has run its start, whether the start succeeded or failed.
    async fn started(&self) {
        let threads = u32::try_from(self.threads).unwrap_or(u32::MAX);
        if let Ok(permits) = self.started.acquire_many(threads).await {
            permits.forget();
        }
    }
}

/// Every generation that lives: the last is current and takes every new connection, and each before it retires.
static GENERATIONS: Mutex<Vec<Arc<Generation>>> = Mutex::new(Vec::new());

/// The threads that stop a retired generation's runtime, which the main thread joins before the engine shuts down.
static RETIRED: Mutex<Vec<std::thread::JoinHandle<()>>> = Mutex::new(Vec::new());

/// What one key of the rate limits has counted in its window, which ends `ends` and starts at the key's first request.
struct RateWindow {
    ends: Instant,
    count: u64,
}

/// The keys the rate limits hold before a take removes each key whose window has ended.
const RATE_LIMIT_KEYS: usize = 4096;

/// The rate limits of every worker thread: each key of `Sharp\Internal\rateLimit` and its window.
static RATE_LIMITS: LazyLock<Mutex<HashMap<Vec<u8>, RateWindow>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Spends `permit_count` of `key`'s `permits` in its window at `now`: 0 when the window has that many left, which it
/// counts, else the milliseconds, at least 1, until that window ends. A `permit_count` of 0 spends nothing: 0 while the
/// window has a permit left.
fn take_permit(
    windows: &mut HashMap<Vec<u8>, RateWindow>,
    now: Instant,
    key: &[u8],
    permits: u64,
    permit_count: u64,
    window: Duration,
) -> u64 {
    if windows.len() > RATE_LIMIT_KEYS {
        windows.retain(|_, held| held.ends > now);
    }
    let held = windows.entry(key.to_vec()).or_insert(RateWindow { ends: now + window, count: 0 });
    if held.ends <= now {
        *held = RateWindow { ends: now + window, count: 0 };
    }
    if held.count + permit_count.max(1) <= permits {
        held.count += permit_count;

        return 0;
    }

    u64::try_from((held.ends - now).as_nanos().div_ceil(1_000_000)).unwrap_or(u64::MAX).max(1)
}

/// `Sharp\Internal\rateLimit`, which counts a request against `key` in the process every worker thread shares, as
/// [`take_permit`] counts it.
pub fn rate_limit(key: &[u8], permits: u64, permit_count: u64, window: Duration) -> u64 {
    take_permit(&mut lock(&RATE_LIMITS), Instant::now(), key, permits, permit_count, window)
}

/// `Sharp\Internal\rateLimitReset`, which forgets `key`'s window, so its next request starts a new one.
pub fn rate_limit_reset(key: &[u8]) {
    lock(&RATE_LIMITS).remove(key);
}

/// The generation that takes every new connection.
fn current() -> Option<Arc<Generation>> {
    lock(&GENERATIONS).last().cloned()
}

/// Retires `generation`, which a newer one replaced: its connections end as a stop ends them, and once none is left, it
/// leaves GENERATIONS and its runtime stops on a thread of its own, since a runtime stops only outside every runtime,
/// ending each thread's PHP request.
async fn retire(generation: Arc<Generation>) {
    generation.retiring.store(true, Ordering::SeqCst);
    generation.close();
    while generation.connections.load(Ordering::SeqCst) > 0 {
        generation.idle.notified().await;
    }
    lock(&GENERATIONS).retain(|live| !Arc::ptr_eq(live, &generation));
    let runtime = lock(&generation.runtime).take();
    let stopping = std::thread::Builder::new().name("php-http-retire".to_owned()).spawn(move || drop(runtime));
    match stopping {
        Ok(stopping) => lock(&RETIRED).push(stopping),
        Err(error) => eprintln!("php-http: the thread that stops a retired generation: {error}"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Calls `time_out` with the timer of each of `workers` whose request started `timeout` or longer before `now`. A
/// worker's lock is held through the call, so its request can't end meanwhile.
fn time_out_overdue(workers: &[Arc<Worker>], now: Instant, timeout: Duration, mut time_out: impl FnMut(usize)) {
    for worker in workers {
        let request_start = lock(&worker.request_start);
        if request_start.is_some_and(|start| now.saturating_duration_since(start) >= timeout) {
            time_out(worker.timer);
        }
    }
}

/// Kestrel's heartbeat: one thread that wakes each HEARTBEAT and ends each request that ran `timeout`, whatever every
/// worker is busy with.
fn heartbeat(timeout: Duration) {
    loop {
        std::thread::sleep(HEARTBEAT);
        let now = Instant::now();
        for generation in lock(&GENERATIONS).iter() {
            time_out_overdue(&lock(&generation.workers), now, timeout, |timer| {
                app().time_out(timer);
            });
        }
    }
}

/// How often the server reads which build is the newest in `.sharp/generations`.
const BUILD_READ: Duration = Duration::from_secs(1);

/// The project's `public/`, canonical, whose files the server serves as themselves. A project with none serves no file.
static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Whether a stop signal arrived, after which each connection ends once its request does.
static STOPPING: AtomicBool = AtomicBool::new(false);

/// Whether a worker of a newer file took this process's place, after which its connections end once each has answered.
static RETIRING: AtomicBool = AtomicBool::new(false);

/// Ends the server's wait once a stop signal arrives, or a newer worker takes this one's place.
static STOP: Notify = Notify::const_new();

/// Wakes a stop's wait as a connection ends, which the mutex orders after the wait's last read of the connections.
static ENDED: (Mutex<()>, Condvar) = (Mutex::new(()), Condvar::new());

fn ended() -> MutexGuard<'static, ()> {
    ENDED.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One connection its generation serves, counted from its spawn until it ends.
struct Connected(Arc<Generation>);

impl Connected {
    fn new(generation: Arc<Generation>) -> Self {
        generation.connections.fetch_add(1, Ordering::SeqCst);
        Self(generation)
    }
}

impl Drop for Connected {
    fn drop(&mut self) {
        let left = self.0.connections.fetch_sub(1, Ordering::SeqCst) - 1;
        if left == 0 && self.0.retiring.load(Ordering::SeqCst) {
            self.0.idle.notify_one();
        }
        if STOPPING.load(Ordering::SeqCst) || RETIRING.load(Ordering::SeqCst) {
            let _ordered = ended();
            ENDED.1.notify_all();
        }
    }
}

/// A byte range of the request, laid out as C reads it.
#[repr(C)]
pub struct Slice {
    pub ptr: *const u8,
    pub len: usize,
}

impl Slice {
    pub fn of(bytes: &[u8]) -> Self {
        Self { ptr: bytes.as_ptr(), len: bytes.len() }
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the server makes each Slice from bytes that live as long as the request that holds it.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

/// One header field of the request's head, laid out as C reads it.
#[repr(C)]
pub struct Field {
    pub name: Slice,
    pub value: Slice,
}

/// One request as the app reads it.
pub struct Request<'a> {
    pub method: &'a CStr,
    /// `http` or `https`, as the connection or a trusted proxy says.
    pub scheme: &'static CStr,
    /// The path and query of the request's target.
    pub uri: &'a [u8],
    pub query: &'a [u8],
    pub host: &'a [u8],
    pub protocol: &'static CStr,
    pub remote_addr: &'a CStr,
    pub remote_port: &'a CStr,
    pub server_port: &'a CStr,
    pub fields: &'a [Field],
    /// The bytes an HTTP/1 request wrote `fields` in, or nothing for an HTTP/2 one.
    pub block: &'a [u8],
    /// The bytes of an HTTP/1 request up to its body, `block` the last of them, or nothing for an HTTP/2 one.
    pub head: &'a [u8],
    pub content_type: &'a [u8],
    pub body: &'a [u8],
}

/// The peer of one connection, and the port of the listener that accepted it, as `$_SERVER` holds them, and the
/// connection's local address and port, the authority of a request that names no `Host`.
#[derive(Clone)]
struct Peer {
    ip: IpAddr,
    remote_addr: CString,
    remote_port: CString,
    authority: CString,
    server_port: Arc<CStr>,
}

/// A connection's transport: its socket, and its TLS session when the server serves HTTPS, which every read and write of
/// the connection and of its requests goes through.
struct Transport {
    stream: TcpStream,
    tls: Option<Mutex<ServerConnection>>,
}

/// A tokio socket as `std::io` reads and writes it, each without waiting: `WouldBlock` when it isn't ready.
struct TryStream<'a>(&'a TcpStream);

impl Read for TryStream<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.0.try_read(buffer)
    }
}

impl Write for TryStream<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.try_write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Where the response the worker's current request writes goes.
enum Output {
    /// No request runs.
    None,
    /// HTTP/1.1 on the connection's transport, which outlives the request.
    Http1(*const Transport),
    /// The request's stream of an HTTP/2 connection.
    Http2(Http2Stream),
}

/// The stream of an HTTP/2 request: where its response's head goes, and where its body goes once the head went.
struct Http2Stream {
    response: SendResponse<Bytes>,
    body: Option<SendStream<Bytes>>,
}

/// The response the worker's current request writes: where it goes, how its head frames it, and on HTTP/1.1 the bytes
/// its socket hasn't taken yet, which the connection writes once the request ends.
struct Writing {
    output: Output,
    /// An HTTP/1.0 request, whose response goes out with no chunks, as HTTP/1.0 has none.
    old: bool,
    /// A HEAD request, whose response sends its head alone.
    head_only: bool,
    /// Whether the connection serves another request after this one.
    keep_alive: bool,
    /// Whether a flush sent the response's head before the request ended.
    head_sent: bool,
    /// The bytes the next write sends.
    out: Vec<u8>,
    /// The bytes an earlier write left unsent, which every later write goes behind. A TLS session keeps its own.
    queued: Vec<u8>,
    /// Whether the response's end stays queued, since the connection's next request is there already.
    holds: bool,
    /// Whether a write found the client gone, after which nothing more is written and the connection ends.
    gone: bool,
}

impl Writing {
    /// A response with nothing written yet, on no output.
    const fn new(old: bool, head_only: bool, keep_alive: bool) -> Self {
        Self {
            output: Output::None,
            old,
            head_only,
            keep_alive,
            head_sent: false,
            out: Vec::new(),
            queued: Vec::new(),
            holds: false,
            gone: false,
        }
    }
}

thread_local! {
    /// The worker's field array, cleared and refilled for each request it runs.
    static FIELDS: RefCell<Vec<Field>> = const { RefCell::new(Vec::new()) };
    static WRITING: RefCell<Writing> = const { RefCell::new(Writing::new(false, false, true)) };
    /// The start of the head the worker last wrote.
    static BEGUN: RefCell<Begun> = const { RefCell::new(Begun::new()) };
    /// The worker as the heartbeat times it, when the settings give a `request-timeout`.
    static WORKER: RefCell<Option<Arc<Worker>>> = const { RefCell::new(None) };
}

fn text(value: &str) -> CString {
    CString::new(value.replace('\0', "")).unwrap_or_default()
}

/// The request's method as a C string: a static one for each standard method, an owned one for any other.
fn method(method: &[u8]) -> Cow<'static, CStr> {
    Cow::Borrowed(match method {
        b"GET" => c"GET",
        b"POST" => c"POST",
        b"HEAD" => c"HEAD",
        b"PUT" => c"PUT",
        b"DELETE" => c"DELETE",
        b"PATCH" => c"PATCH",
        b"OPTIONS" => c"OPTIONS",
        b"CONNECT" => c"CONNECT",
        b"TRACE" => c"TRACE",
        _ => return Cow::Owned(text(std::str::from_utf8(method).unwrap_or_default())),
    })
}

/// The status the app gives, 500 for one outside 100 to 999.
fn status(status: c_int) -> StatusCode {
    u16::try_from(status)
        .ok()
        .and_then(|status| StatusCode::from_u16(status).ok())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

/// Whether a response of `status` has no body: a 1xx, 204 or 304 one.
fn bodiless(status: StatusCode) -> bool {
    status.is_informational() || status == StatusCode::NO_CONTENT || status == StatusCode::NOT_MODIFIED
}

/// The HTTP date of a second since 1970, as `Sun, 06 Nov 1994 08:49:37 GMT`.
fn http_date(since_1970: u64) -> String {
    let days = since_1970 / 86_400;
    let seconds = since_1970 % 86_400;
    // The civil date of a count of days since 1970-01-01, by Howard Hinnant's days_from_civil inverse.
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][usize::try_from(days % 7).unwrap_or(0)];
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = months[usize::try_from(month - 1).unwrap_or(0)];
    format!(
        "{weekday}, {day:02} {month} {year:04} {:02}:{:02}:{:02} GMT",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// The start of a response's head: its status line, the header lines the app gave and its `date`. Most responses of an
/// app start as the one before, so a worker keeps what it last wrote.
struct Begun {
    status: u16,
    old: bool,
    second: u64,
    /// The header lines as the app gave them.
    headers: Vec<u8>,
    lines: Vec<u8>,
    /// Whether the app ends the connection.
    closes: bool,
}

impl Begun {
    const fn new() -> Self {
        Self { status: 0, old: false, second: 0, headers: Vec::new(), lines: Vec::new(), closes: false }
    }

    /// Writes the start of this response, unless it starts as the last one did.
    fn with(&mut self, status: StatusCode, old: bool, headers: &[u8]) -> &Self {
        let second = clock::seconds();
        let same = self.second == second && self.status == status.as_u16() && self.old == old;
        if !same || self.headers != headers {
            (self.status, self.old, self.second) = (status.as_u16(), old, second);
            self.headers.clear();
            self.headers.extend_from_slice(headers);
            self.write(status);
        }

        self
    }

    fn write(&mut self, status: StatusCode) {
        let Self { headers, lines: out, .. } = self;
        out.clear();
        self.closes = false;
        out.extend_from_slice(if self.old { b"HTTP/1.0 " } else { b"HTTP/1.1 " });
        out.extend_from_slice(status.as_str().as_bytes());
        out.push(b' ');
        out.extend_from_slice(status.canonical_reason().unwrap_or("").as_bytes());
        out.extend_from_slice(b"\r\n");
        let mut dated = false;
        for (name, value) in fields(headers) {
            if name.eq_ignore_ascii_case(b"content-length") || name.eq_ignore_ascii_case(b"transfer-encoding") {
                continue;
            }
            if name.eq_ignore_ascii_case(b"connection") {
                self.closes |= has_token(value, b"close");
                continue;
            }
            dated |= name.eq_ignore_ascii_case(b"date");
            out.extend(name.iter().map(u8::to_ascii_lowercase));
            out.extend_from_slice(b": ");
            out.extend_from_slice(value);
            out.extend_from_slice(b"\r\n");
        }
        if !dated {
            out.extend_from_slice(b"date: ");
            out.extend_from_slice(http_date(self.second).as_bytes());
            out.extend_from_slice(b"\r\n");
        }
    }
}

/// How a response's head frames its body.
enum Framing {
    /// `content-length`, the body's whole length, known as the request ends.
    Length(usize),
    /// `transfer-encoding: chunked`, for a body that starts before the request ends.
    Chunked,
    /// No framing header: a bodiless status, or an HTTP/1.0 body the connection's end ends.
    None,
}

/// The bytes a header's name may hold, which RFC 9110 calls a token's.
const TOKEN: [bool; 256] = {
    let mut token = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        token[byte] = (byte as u8).is_ascii_alphanumeric()
            || matches!(
                byte as u8,
                b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*' | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~'
            );
        byte += 1;
    }

    token
};

/// Each header line the app gave whose name and value a header can hold, as its name and its value.
fn fields(headers: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    headers.split(|byte| *byte == b'\n').filter_map(|line| {
        let colon = line.iter().position(|byte| *byte == b':')?;
        let (name, value) = (&line[..colon], line[colon + 1..].trim_ascii_start());
        let token = |byte: &u8| TOKEN[usize::from(*byte)];
        let visible = |byte: &u8| *byte == b'\t' || (*byte >= b' ' && *byte != 0x7f);
        (!name.is_empty() && name.iter().all(token) && value.iter().all(visible)).then_some((name, value))
    })
}

/// The response's head: its status line, each header line the app gave whose name and value a header can hold, as
/// hyper sent them, lower-cased, a `date` unless the app sent one, its framing, and `connection` when it differs from
/// the version's default. The server owns the framing and the connection, so the app's own such headers are dropped,
/// and an app's `connection: close` ends the connection after the response.
fn head(writing: &mut Writing, status: StatusCode, headers: &[u8], framing: Framing) {
    let out = &mut writing.out;
    BEGUN.with_borrow_mut(|begun| {
        let begun = begun.with(status, writing.old, headers);
        out.extend_from_slice(&begun.lines);
        writing.keep_alive &= !begun.closes;
    });
    match framing {
        Framing::Length(length) => {
            out.extend_from_slice(b"content-length: ");
            out.extend_from_slice(itoa::Buffer::new().format(length).as_bytes());
            out.extend_from_slice(b"\r\n");
        }
        Framing::Chunked => out.extend_from_slice(b"transfer-encoding: chunked\r\n"),
        Framing::None => {}
    }
    if !writing.keep_alive {
        out.extend_from_slice(b"connection: close\r\n");
    } else if writing.old {
        out.extend_from_slice(b"connection: keep-alive\r\n");
    }
    out.extend_from_slice(b"\r\n");
}

/// One chunk of a chunked body, none for no bytes, which would end it.
fn chunk(out: &mut Vec<u8>, data: &[u8]) {
    if !data.is_empty() {
        out.extend_from_slice(format!("{:x}\r\n", data.len()).as_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
}

/// Writes the queued bytes, then `writing.out`, then `extra`, to the connection's socket with non-blocking writes, as
/// far as the socket takes them. What a full socket doesn't take stays queued, which the next send or the connection,
/// once the request ends, writes. Over TLS, `out` and `extra` go into the session, which writes its records as far as
/// the socket takes them and keeps the rest. A write that fails any other way finds the client gone: the rest is
/// dropped, nothing more is written, and the connection ends after the request.
fn send(writing: &mut Writing, extra: &[u8]) {
    let Writing { output, out, queued, holds, gone, keep_alive, .. } = writing;
    let Output::Http1(transport) = *output else { return };
    if *holds {
        queued.append(out);
        queued.extend_from_slice(extra);
        return;
    }
    if !*gone {
        // SAFETY: respond points the output at its connection's transport, which outlives the request.
        let transport = unsafe { &*transport };
        // SAFETY: the connection holds the socket open while its request runs, and ManuallyDrop never closes it.
        let mut stream = ManuallyDrop::new(unsafe { std::net::TcpStream::from_raw_fd(transport.stream.as_raw_fd()) });
        if let Some(session) = &transport.tls {
            let mut session = lock(session);
            *gone = [&out[..], extra].into_iter().any(|bytes| session.writer().write_all(bytes).is_err())
                || write_records(&mut session, &mut stream).is_none();
        } else {
            // What goes behind other bytes goes out in their write.
            let mut extra = extra;
            if !queued.is_empty() && extra.len() <= 64 * 1024 {
                queued.append(out);
                queued.extend_from_slice(std::mem::take(&mut extra));
            }
            let drained = write_some(&mut stream, queued);
            *gone = drained.is_none();
            queued.drain(..drained.unwrap_or(0));
            for bytes in [&out[..], extra] {
                if *gone {
                    break;
                }
                match if queued.is_empty() { write_some(&mut stream, bytes) } else { Some(0) } {
                    Some(written) => queued.extend_from_slice(&bytes[written..]),
                    None => *gone = true,
                }
            }
        }
    }
    if *gone {
        *keep_alive = false;
        queued.clear();
    }
    out.clear();
}

/// Writes the queued bytes alone, as far as the socket takes them.
fn write_queued(writing: &mut Writing) {
    let out = std::mem::take(&mut writing.out);
    send(writing, &[]);
    writing.out = out;
}

/// Writes `bytes` to `stream` until the socket is full, and gives how many it took, or `None` once a write fails any
/// other way.
fn write_some(stream: &mut std::net::TcpStream, bytes: &[u8]) -> Option<usize> {
    let mut written = 0;
    while written < bytes.len() {
        match stream.write(&bytes[written..]) {
            Ok(0) => break,
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => return None,
        }
    }
    Some(written)
}

/// Writes the TLS records `session` holds to `stream` until the socket is full, and gives how many bytes it took, or
/// `None` once a write fails any other way.
fn write_records(session: &mut ServerConnection, stream: &mut std::net::TcpStream) -> Option<usize> {
    let mut written = 0;
    while session.wants_write() {
        match session.write_tls(stream) {
            Ok(0) => break,
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
            Err(_) => return None,
        }
    }
    Some(written)
}

/// Sends what the request in flight wrote since its last flush, with the response's status and header lines: the
/// head on the first flush, framed for a body that goes on, then those bytes as one chunk, written to the socket at once.
/// Gives whether a write found the client gone.
pub fn flush(status_code: c_int, headers: &[u8], body: &[u8]) -> bool {
    WRITING.with(|writing| {
        let mut writing = writing.borrow_mut();
        let status = status(status_code);
        match writing.output {
            Output::None => return false,
            Output::Http2(_) => return http2_flush(&mut writing, status, headers, body),
            Output::Http1(_) => {}
        }
        let without_body = writing.head_only || bodiless(status);
        if !writing.head_sent {
            writing.head_sent = true;
            let framing = if without_body {
                Framing::None
            } else if writing.old {
                writing.keep_alive = false;
                Framing::None
            } else {
                Framing::Chunked
            };
            head(&mut writing, status, headers, framing);
        }
        if without_body {
            send(&mut writing, &[]);
        } else if writing.old {
            send(&mut writing, body);
        } else {
            chunk(&mut writing.out, body);
            send(&mut writing, &[]);
        }
        writing.gone
    })
}

/// The end of a response: after a flush, its last chunk and the chunked body's end, or for HTTP/1.0 the body's end,
/// which the socket's end of writing marks once the socket took every byte; else the whole response with its length,
/// in one write, or two for a body past 64 KiB, which goes out from the app's buffer uncopied. A response that
/// an earlier call ended already writes nothing more. PHP's `fastcgi_finish_request()` calls it while its request runs on.
pub fn finish(status_code: c_int, headers: &[u8], rest: &[u8]) {
    WRITING.with(|writing| {
        let mut writing = writing.borrow_mut();
        let status = status(status_code);
        match writing.output {
            Output::None => return,
            Output::Http2(_) => return http2_finish(&mut writing, status, headers, rest),
            Output::Http1(_) => {}
        }
        let without_body = writing.head_only || bodiless(status);
        if writing.head_sent {
            if !without_body && writing.old {
                writing.out.extend_from_slice(rest);
            } else if !without_body {
                chunk(&mut writing.out, rest);
                writing.out.extend_from_slice(b"0\r\n\r\n");
            }
            send(&mut writing, &[]);
            if let Output::Http1(transport) = writing.output
                && !without_body
                && writing.old
                && writing.queued.is_empty()
                && !writing.gone
            {
                // SAFETY: respond points the output at its connection's transport, which outlives the request.
                let transport = unsafe { &*transport };
                if transport.tls.is_none() {
                    let _ = SockRef::from(&transport.stream).shutdown(std::net::Shutdown::Write);
                }
            }
        } else {
            let framing = if bodiless(status) { Framing::None } else { Framing::Length(rest.len()) };
            head(&mut writing, status, headers, framing);
            if without_body {
                send(&mut writing, &[]);
            } else if rest.len() > 64 * 1024 {
                send(&mut writing, rest);
            } else {
                writing.out.extend_from_slice(rest);
                send(&mut writing, &[]);
            }
        }
        writing.output = Output::None;
    });
}

/// The HTTP/2 response's head: `status`, the app's header fields but the connection's own, which HTTP/2 has none of, a
/// `date` unless the app sent one, and `length` as its `content-length` when the body's length is known.
fn http2_head(status: StatusCode, headers: &[u8], length: Option<usize>) -> http::Response<()> {
    const CONNECTION_FIELDS: [&[u8]; 6] =
        [b"content-length", b"transfer-encoding", b"connection", b"keep-alive", b"upgrade", b"proxy-connection"];
    let mut response = http::Response::new(());
    *response.status_mut() = status;
    let sent = response.headers_mut();
    for (name, value) in fields(headers) {
        if CONNECTION_FIELDS.iter().any(|field| name.eq_ignore_ascii_case(field)) {
            continue;
        }
        if let (Ok(name), Ok(value)) = (http::HeaderName::from_bytes(name), http::HeaderValue::from_bytes(value)) {
            sent.append(name, value);
        }
    }
    if !sent.contains_key(http::header::DATE) {
        if let Ok(now) = http::HeaderValue::from_str(&http_date(clock::seconds())) {
            sent.insert(http::header::DATE, now);
        }
    }
    if let Some(length) = length {
        sent.insert(http::header::CONTENT_LENGTH, length.into());
    }
    response
}

/// An HTTP/2 stream's refusal: `status`, no body.
fn http2_refuse(response: &mut SendResponse<Bytes>, status: StatusCode) {
    let _ = response.send_response(http2_head(status, b"", Some(0)), true);
}

/// [`flush`] on an HTTP/2 stream: the response's head on the first flush, with no length, then what the request
/// wrote since as one data frame. Gives whether the stream is gone.
fn http2_flush(writing: &mut Writing, status: StatusCode, headers: &[u8], body: &[u8]) -> bool {
    let without_body = writing.head_only || bodiless(status);
    let Output::Http2(stream) = &mut writing.output else { return writing.gone };
    if !writing.head_sent {
        writing.head_sent = true;
        match stream.response.send_response(http2_head(status, headers, None), without_body) {
            Ok(body_stream) => stream.body = (!without_body).then_some(body_stream),
            Err(_) => writing.gone = true,
        }
    }
    if let Some(body_stream) = &mut stream.body
        && !body.is_empty()
        && body_stream.send_data(Bytes::copy_from_slice(body), false).is_err()
    {
        writing.gone = true;
    }
    writing.gone
}

/// The end of a response on an HTTP/2 stream: after a flush, its last data frame with the stream's end, else the whole
/// response, with its length.
fn http2_finish(writing: &mut Writing, status: StatusCode, headers: &[u8], rest: &[u8]) {
    let without_body = writing.head_only || bodiless(status);
    if let Output::Http2(stream) = &mut writing.output
        && !writing.gone
    {
        if writing.head_sent {
            if let Some(body_stream) = &mut stream.body {
                let _ = body_stream.send_data(Bytes::copy_from_slice(rest), true);
            }
        } else {
            let length = (!bodiless(status)).then_some(rest.len());
            let sent = stream.response.send_response(http2_head(status, headers, length), without_body);
            if let (Ok(mut body_stream), false) = (sent, without_body) {
                let _ = body_stream.send_data(Bytes::copy_from_slice(rest), true);
            }
        }
    }
    writing.output = Output::None;
}

/// A request's head, as offsets into the connection's buffer, which stays put while its body arrives after it.
struct Head {
    method: Range<usize>,
    target: Range<usize>,
    /// Each header field's name and value.
    fields: Vec<(Range<usize>, Range<usize>)>,
    /// The head's length, with its blank line.
    length: usize,
    /// The bytes of the fields, up to the head's end, or nothing where no later head is read by them.
    block: Vec<u8>,
    old: bool,
    body: Body,
    keep_alive: bool,
    continues: bool,
}

impl Head {
    /// That of a connection that read none yet.
    const fn new() -> Self {
        Self {
            method: 0..0,
            target: 0..0,
            fields: Vec::new(),
            length: 0,
            block: Vec::new(),
            old: false,
            body: Body::Length(0),
            keep_alive: true,
            continues: false,
        }
    }
}

/// How a request frames its body.
enum Body {
    Length(usize),
    Chunked,
}

/// What the bytes read so far hold.
enum Parsed {
    Complete,
    Partial,
    /// A head past `max-request-header-count` fields or `max-request-headers-total-size` bytes: 431.
    TooLarge,
    /// A request line past `max-request-line-size` bytes: 414.
    LineTooLong,
    /// A head httparse refuses, or one whose framing hyper refused: 400.
    Malformed,
}

/// Whether a comma-separated header value holds `token`, in any case.
fn has_token(value: &[u8], token: &[u8]) -> bool {
    value.split(|byte| *byte == b',').any(|part| part.trim_ascii().eq_ignore_ascii_case(token))
}

/// The header slots `parse` keeps on the stack, as many as `max-request-header-count` defaults to.
const HEADERS_ON_STACK: usize = 100;

/// Parses the head at the start of `buffer` into `head`, with hyper's limits and framing rules: a `Transfer-Encoding`
/// whose last coding isn't `chunked`, or one on HTTP/1.0, two different `Content-Length`s, two `Host`s, and an HTTP/1.1
/// head with no `Host` are malformed, and a
/// `Transfer-Encoding` beside a `Content-Length` frames the body and ends the connection after it.
fn parse(buffer: &[u8], head: &mut Head) -> Parsed {
    if parse_again(buffer, head) {
        return Parsed::Complete;
    }
    let settings = settings();
    if buffer.len() > settings.max_request_line_size
        && buffer.iter().position(|byte| *byte == b'\n').map_or(buffer.len(), |end| end + 1)
            > settings.max_request_line_size
    {
        return Parsed::LineTooLong;
    }
    let mut on_stack = [const { MaybeUninit::<httparse::Header>::uninit() }; HEADERS_ON_STACK];
    let mut on_heap = Vec::new();
    let slots = if settings.max_request_header_count <= HEADERS_ON_STACK {
        &mut on_stack[..settings.max_request_header_count]
    } else {
        on_heap.resize_with(settings.max_request_header_count, MaybeUninit::uninit);
        &mut on_heap[..]
    };
    let mut request = httparse::Request::new(&mut []);
    let length = match request.parse_with_uninit_headers(buffer, slots) {
        Ok(httparse::Status::Complete(length)) => length,
        Ok(httparse::Status::Partial) => {
            return if buffer.len() > settings.max_request_headers_total_size {
                Parsed::TooLarge
            } else {
                Parsed::Partial
            };
        }
        Err(httparse::Error::TooManyHeaders) => return Parsed::TooLarge,
        Err(_) => return Parsed::Malformed,
    };
    if length > settings.max_request_headers_total_size {
        return Parsed::TooLarge;
    }
    let base = buffer.as_ptr() as usize;
    let range = |part: &[u8]| {
        let start = part.as_ptr() as usize - base;
        start..start + part.len()
    };
    let (Some(method), Some(target), Some(version)) = (request.method, request.path, request.version) else {
        return Parsed::Malformed;
    };
    // What holds no byte past ASCII needs no look at each part.
    let is_ascii = buffer[..length].is_ascii();
    if !is_ascii && std::str::from_utf8(target.as_bytes()).is_err() {
        return Parsed::Malformed;
    }
    head.method = range(method.as_bytes());
    head.target = range(target.as_bytes());
    head.length = length;
    head.old = version == 0;
    head.fields.clear();
    let mut length = None;
    let mut chunked = None;
    let mut close = false;
    let mut keep_alive = false;
    let mut hosts = 0;
    head.continues = false;
    for header in request.headers.iter() {
        if !is_ascii && std::str::from_utf8(header.value).is_err() {
            return Parsed::Malformed;
        }
        head.fields.push((range(header.name.as_bytes()), range(header.value)));
        let name = header.name.as_bytes();
        if name.eq_ignore_ascii_case(b"host") {
            hosts += 1;
        } else if name.eq_ignore_ascii_case(b"content-length") {
            let Some(value) =
                std::str::from_utf8(header.value).ok().and_then(|value| value.trim().parse::<usize>().ok())
            else {
                return Parsed::Malformed;
            };
            if length.is_some_and(|known| known != value) {
                return Parsed::Malformed;
            }
            length = Some(value);
        } else if name.eq_ignore_ascii_case(b"transfer-encoding") {
            if head.old {
                return Parsed::Malformed;
            }
            let last = header.value.rsplit(|byte| *byte == b',').next().unwrap_or_default();
            chunked = Some(last.trim_ascii().eq_ignore_ascii_case(b"chunked"));
        } else if name.eq_ignore_ascii_case(b"connection") {
            close |= has_token(header.value, b"close");
            keep_alive |= has_token(header.value, b"keep-alive");
        } else if name.eq_ignore_ascii_case(b"expect") {
            head.continues = header.value.eq_ignore_ascii_case(b"100-continue");
        }
    }
    if hosts > 1 || (hosts == 0 && !head.old) {
        return Parsed::Malformed;
    }
    head.body = match (chunked, length) {
        (Some(false), _) => return Parsed::Malformed,
        (Some(true), length) => {
            close |= length.is_some();
            Body::Chunked
        }
        (None, length) => Body::Length(length.unwrap_or(0)),
    };
    head.keep_alive = !close && (!head.old || keep_alive);
    head.block.clear();
    let block = head.fields.first().map_or(head.length, |(name, _)| name.start)..head.length;
    if !head.old && block.len() <= MOST_KEPT {
        head.block.extend_from_slice(&buffer[block]);
    }
    Parsed::Complete
}

/// The most bytes of answers a connection holds for those of the requests behind them.
const MOST_HELD: usize = 16 * 1024;

/// The most bytes of fields a connection keeps, to read the next head by.
const MOST_KEPT: usize = 4096;

/// Parses the head at the start of `buffer` by the one before it on the connection, where the two differ in their request
/// line alone, as those of most clients do. It says whether it did, and leaves `head` as it was where it did not.
fn parse_again(buffer: &[u8], head: &mut Head) -> bool {
    /// What a target holds that needs no look by the parser.
    const PLAIN: [bool; 256] = {
        let mut plain = [false; 256];
        let others = b"-._~/?&=%+,:;@!$'()*[]";
        let mut at = 0;
        while at < 256 {
            plain[at] = (at as u8).is_ascii_alphanumeric();
            at += 1;
        }
        at = 0;
        while at < others.len() {
            plain[others[at] as usize] = true;
            at += 1;
        }

        plain
    };
    const END: &[u8] = b" HTTP/1.1\r\n";

    let Some(method) = METHODS.iter().find(|method| buffer.starts_with(method)).map(|method| method.len()) else {
        return false;
    };
    let Some(rest) = buffer.get(method..).and_then(|rest| rest.strip_prefix(b" ")) else { return false };
    let Some(length) = rest.iter().position(|byte| !PLAIN[usize::from(*byte)]) else { return false };
    let Some(block) = rest[length..].strip_prefix(END) else { return false };
    let line = buffer.len() - block.len();
    let whole = line + head.block.len();
    let settings = settings();
    if length == 0
        || head.block.is_empty()
        || !block.starts_with(&head.block)
        || line > settings.max_request_line_size
        || whole > settings.max_request_headers_total_size
    {
        return false;
    }
    let before = head.length - head.block.len();
    if before != line {
        for part in head.fields.iter_mut().flat_map(|(name, value)| [name, value]) {
            *part = part.start - before + line..part.end - before + line;
        }
    }
    head.method = 0..method;
    head.target = method + 1..method + 1 + length;
    head.length = whole;

    true
}

/// Where a chunked body's decoding stands: the offset of the next chunk's size line in the buffer, the body so far,
/// its length, which goes on counting past `max-request-body-size` once the body is dropped, and whether it ended.
struct Chunks {
    position: usize,
    body: Vec<u8>,
    length: usize,
    ended: bool,
}

/// Decodes the chunks `buffer` holds from `chunks.position`: false for a malformed chunk.
fn decode(buffer: &[u8], chunks: &mut Chunks) -> bool {
    loop {
        let rest = &buffer[chunks.position..];
        let Some(line) = rest.windows(2).position(|pair| pair == b"\r\n") else {
            return rest.len() <= 1024;
        };
        let size_text = rest[..line].split(|byte| *byte == b';').next().unwrap_or_default().trim_ascii();
        let Some(size) = std::str::from_utf8(size_text).ok().and_then(|size| usize::from_str_radix(size, 16).ok())
        else {
            return false;
        };
        if size == 0 {
            // The trailer's lines, which the body drops, then the blank line that ends it.
            let trailer = &rest[line + 2..];
            if trailer.starts_with(b"\r\n") {
                chunks.position += line + 4;
                chunks.ended = true;
                return true;
            }
            return match trailer.windows(4).position(|four| four == b"\r\n\r\n") {
                Some(end) => {
                    chunks.position += line + 2 + end + 4;
                    chunks.ended = true;
                    true
                }
                None => true,
            };
        }
        let data = line + 2;
        if rest.len() < data + size + 2 {
            return true;
        }
        if &rest[data + size..data + size + 2] != b"\r\n" {
            return false;
        }
        chunks.length += size;
        if chunks.length <= settings().max_request_body_size {
            chunks.body.extend_from_slice(&rest[data..data + size]);
        }
        chunks.position += data + size + 2;
    }
}

/// Reads what the transport holds into `buffer`, once it holds anything: 0 when the peer closed it. Over TLS, it reads
/// records into the session, writes what the session answers, as the handshake's messages, and gives its plaintext; a
/// peer that sends no TLS, or breaks it, gets the session's alert and an `InvalidData` error.
async fn read_more(transport: &Transport, buffer: &mut Vec<u8>) -> std::io::Result<usize> {
    let stream = &transport.stream;
    loop {
        let read = match &transport.tls {
            Some(session) => {
                let filled = buffer.len();
                buffer.resize(filled + 16 * 1024, 0);
                let read = lock(session).reader().read(&mut buffer[filled..]);
                buffer.truncate(filled + *read.as_ref().unwrap_or(&0));
                read
            }
            None => {
                buffer.reserve(16 * 1024);
                let room = buffer.capacity() - buffer.len();
                let read = stream.try_read_buf(buffer);
                // A read that leaves room took all there was. Saying so waits for the next bytes with no read that
                // finds none, as Tokio's own reads do: more that came since wakes the connection.
                if matches!(read, Ok(length) if length > 0 && length < room) {
                    let _ = stream
                        .try_io(tokio::io::Interest::READABLE, || Err::<(), _>(std::io::ErrorKind::WouldBlock.into()));
                }

                read
            }
        };
        match read {
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            read => return read,
        }
        let Some(session) = &transport.tls else {
            stream.readable().await?;
            continue;
        };
        write_session(stream, session, None).await?;
        stream.readable().await?;
        let received = lock(session).read_tls(&mut TryStream(stream));
        match received {
            Ok(0) => return Ok(0),
            Ok(_) => {
                let processed = lock(session).process_new_packets().map(|_| ());
                if let Err(error) = processed {
                    let _ = write_session(stream, session, None).await;
                    return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, error));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
}

/// Reads what the transport holds into `buffer`, as read_more does, unless `deadline` passes first: None then.
async fn read_by(
    transport: &Transport,
    buffer: &mut Vec<u8>,
    deadline: tokio::time::Instant,
    timer: &mut Timer,
) -> std::io::Result<Option<usize>> {
    let mut reading = std::pin::pin!(read_more(transport, buffer));

    std::future::poll_fn(|context| match reading.as_mut().poll(context) {
        Poll::Ready(read) => Poll::Ready(read.map(Some)),
        Poll::Pending => timer.poll(deadline, context).map(|()| Ok(None)),
    })
    .await
}

/// A connection's one timer. Most deadlines only move later, so it stays set for an earlier one, and is set again as
/// that one passes: a request then takes none of the timers' lock.
struct Timer(Pin<Box<tokio::time::Sleep>>);

impl Timer {
    fn new(deadline: tokio::time::Instant) -> Self {
        Self(Box::pin(tokio::time::sleep_until(deadline)))
    }

    /// Whether `deadline` passed. The task wakes once it does.
    fn poll(&mut self, deadline: tokio::time::Instant, context: &mut Context<'_>) -> Poll<()> {
        if self.0.deadline() > deadline {
            self.0.as_mut().reset(deadline);
        }
        while self.0.as_mut().poll(context).is_ready() {
            if self.0.deadline() >= deadline {
                return Poll::Ready(());
            }
            self.0.as_mut().reset(deadline);
        }

        Poll::Pending
    }
}

/// Writes all of `bytes`, waiting for the socket to take more, at `min-response-data-rate` or faster: a client that
/// reads slower gets a `TimedOut` error, which closes its connection. Over TLS, `bytes` go into the session, and the
/// session's records go out, with what a worker's writes left in it, each within the rate of the bytes written so far.
async fn write_all(transport: &Transport, bytes: &[u8]) -> std::io::Result<()> {
    let rate = &settings().min_response_data_rate;
    if let Some(session) = &transport.tls {
        lock(session).writer().write_all(bytes)?;
        return write_session(&transport.stream, session, Some(rate)).await;
    }
    let deadline = rate.deadline(tokio::time::Instant::now(), bytes.len());
    match tokio::time::timeout_at(deadline, write_each(&transport.stream, bytes)).await {
        Ok(written) => written,
        Err(_) => Err(std::io::ErrorKind::TimedOut.into()),
    }
}

/// Writes all of `bytes`, waiting for the socket to take more.
async fn write_each(stream: &TcpStream, mut bytes: &[u8]) -> std::io::Result<()> {
    while !bytes.is_empty() {
        stream.writable().await?;
        match stream.try_write(bytes) {
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Writes the TLS records `session` holds, waiting for the socket to take more: with `rate`, a peer that reads slower
/// than it, past its grace, gets a `TimedOut` error, as Kestrel's `MinResponseDataRate` counts the bytes written so far.
async fn write_session(
    stream: &TcpStream,
    session: &Mutex<ServerConnection>,
    rate: Option<&DataRate>,
) -> std::io::Result<()> {
    let start = tokio::time::Instant::now();
    let mut written = 0;
    loop {
        let wants = lock(session).wants_write();
        if !wants {
            return Ok(());
        }
        match rate {
            Some(rate) => tokio::time::timeout_at(rate.deadline(start, written), stream.writable())
                .await
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::TimedOut))??,
            None => stream.writable().await?,
        }
        let sent = lock(session).write_tls(&mut TryStream(stream));
        match sent {
            Ok(count) => written += count,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
}

/// The methods the front controller serves, `Sharp.Net.HttpMethod`'s cases. The server answers any other with 501, as
/// RFC 9110 has a server answer a method it doesn't implement.
const METHODS: [&[u8]; 7] = [b"GET", b"POST", b"PUT", b"PATCH", b"DELETE", b"HEAD", b"OPTIONS"];

/// The answer to a request the server refuses before the app runs: `status`, no body, and the connection's end.
fn refusal(status: StatusCode) -> Vec<u8> {
    let mut writing = Writing::new(false, false, false);
    head(&mut writing, status, b"", Framing::Length(0));
    writing.out
}

/// The path of a request's target: an origin-form target's own, an absolute-form one's after its authority, `/` for any
/// other, each with its query.
fn origin(target: &[u8]) -> &[u8] {
    if target.starts_with(b"/") {
        return target;
    }
    let after_scheme = target.windows(3).position(|three| three == b"://").map_or(target.len(), |at| at + 3);
    target[after_scheme..].iter().position(|byte| *byte == b'/').map_or(&b"/"[..], |at| &target[after_scheme + at..])
}

/// `bytes` with each `%` and two hex digits decoded to the byte they name.
fn percent_decoded(bytes: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::with_capacity(bytes.len());
    let hex = |at: usize| bytes.get(at).and_then(|byte| char::from(*byte).to_digit(16));
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                decoded.push(u8::try_from(high * 16 + low).unwrap_or_default());
                at += 3;
            }
            (byte, _, _) => {
                decoded.push(byte);
                at += 1;
            }
        }
    }
    decoded
}

/// The file the path of `target` names, with its `content-type`: the path percent-decoded, under the project's `public/`,
/// once it resolves to a regular file inside that folder, and both its name and what it resolves to have one.
fn file_of(target: &[u8]) -> Option<(PathBuf, &'static str)> {
    let folder = FOLDER.get()?;
    let path = target.split(|byte| *byte == b'?').next().unwrap_or_default();
    let relative = percent_decoded(path.strip_prefix(b"/")?);
    if relative.is_empty() || relative.ends_with(b"/") || relative.contains(&0) {
        return None;
    }
    let named = folder.join(OsStr::from_bytes(&relative));
    if !std::fs::metadata(&named).is_ok_and(|metadata| metadata.is_file()) {
        return None;
    }
    let file = std::fs::canonicalize(&named).ok()?;
    content_type(&named)?;
    let content_type = content_type(&file)?;
    file.starts_with(folder).then_some((file, content_type))
}

/// A file's `content-type`, by its extension, as the web's common types: none for any other extension, such as `.php`
/// and `.sharp`, or none at all, as a dotfile such as `.env` has, whose request the front controller answers.
fn content_type(file: &Path) -> Option<&'static str> {
    let extension = file.extension().and_then(OsStr::to_str)?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "csv" => "text/csv; charset=utf-8",
        "xml" => "application/xml",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "wasm" => "application/wasm",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// A file's header lines, its type and modified time, and its bytes. None when the file can't be read, which the front
/// controller then answers.
fn file_parts(file: &Path, content_type: &str) -> Option<(String, Vec<u8>)> {
    let mut handle = std::fs::File::open(file).ok()?;
    let modified = handle.metadata().and_then(|metadata| metadata.modified()).ok()?;
    let mut bytes = Vec::new();
    handle.read_to_end(&mut bytes).ok()?;
    let modified = modified.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs());
    Some((format!("content-type: {content_type}\nlast-modified: {}", http_date(modified)), bytes))
}

/// A file's HTTP/1.1 response: 200 with its type, length and modified time, and its bytes unless `request` is a HEAD.
/// None when the file can't be read, which the front controller then answers.
fn file_response(file: &Path, content_type: &str, request: &Head, head_only: bool) -> Option<Vec<u8>> {
    let (headers, bytes) = file_parts(file, content_type)?;
    let mut writing = Writing::new(request.old, head_only, request.keep_alive);
    head(&mut writing, StatusCode::OK, headers.as_bytes(), Framing::Length(bytes.len()));
    if !head_only {
        writing.out.extend_from_slice(&bytes);
    }
    Some(writing.out)
}

/// Refuses the connection's request with `status`, then reads what the peer already sent, without waiting, so the
/// close doesn't reset the connection before the peer reads the refusal.
async fn refuse(transport: &Transport, status: StatusCode) {
    if write_all(transport, &refusal(status)).await.is_ok() {
        drain(transport);
    }
}

/// Reads what the peer already sent. The room for it is on the stack of a refusal alone, as it would be on that of each
/// request in [`refuse`].
#[cold]
#[inline(never)]
fn drain(transport: &Transport) {
    let mut drained = [0; 16 * 1024];
    while matches!(transport.stream.try_read(&mut drained), Ok(read) if read > 0) {}
}

/// A request ready to run, as the connection that read it holds it.
struct Incoming<'a> {
    method: &'a [u8],
    /// The request target, whose path and query the app sees.
    target: &'a [u8],
    /// The bytes its header fields came in, where they came as one.
    block: &'a [u8],
    /// The bytes of an HTTP/1 request up to its body.
    head: &'a [u8],
    /// The authority an HTTP/2 request names, which a `host` field overrides as it does the connection's local address.
    authority: Option<&'a [u8]>,
    /// The protocol `$_SERVER` names: `HTTP/1.0`, `HTTP/1.1` or `HTTP/2`.
    protocol: &'static CStr,
    /// Whether the connection is TLS.
    secure: bool,
    /// An HTTP/1.0 request.
    old: bool,
    /// Whether the connection serves another request after this one.
    keep_alive: bool,
    /// The responses before this one that the connection holds, which go out with it or before it waits.
    held: Cell<Vec<u8>>,
    /// Whether this one is held as well.
    holds: bool,
    body: &'a [u8],
}

/// One request, run inline on the worker that polls its connection, its response written to `output` as the app flushes
/// and as it ends. `received` is its header fields, each as its name and its value.
fn respond<'a>(
    output: Output,
    incoming: &Incoming<'_>,
    peer: &Peer,
    received: impl Iterator<Item = (&'a [u8], &'a [u8])>,
) {
    WRITING.with(|writing| {
        let mut writing = writing.borrow_mut();
        writing.output = output;
        writing.old = incoming.old;
        writing.head_only = incoming.method == b"HEAD";
        writing.keep_alive = incoming.keep_alive;
        writing.head_sent = false;
        writing.gone = false;
        writing.queued = incoming.held.take();
    });
    // Taken, not borrowed: another request of this worker fills its own while this one waits.
    let mut fields = FIELDS.take();
    {
        fields.clear();
        let mut host = incoming.authority.unwrap_or(peer.authority.as_bytes());
        let mut content_type: &[u8] = b"";
        let (mut addresses, mut schemes): (Vec<&[u8]>, Vec<&[u8]>) = (Vec::new(), Vec::new());
        for (name, value) in received {
            if name.eq_ignore_ascii_case(b"host") {
                host = value;
            } else if name.eq_ignore_ascii_case(b"content-type") {
                content_type = value;
            } else if name.eq_ignore_ascii_case(b"x-forwarded-for") {
                addresses.push(value);
            } else if name.eq_ignore_ascii_case(b"x-forwarded-proto") {
                schemes.push(value);
            }
            fields.push(Field { name: Slice::of(name), value: Slice::of(value) });
        }
        let forwarded = settings().forwarded(peer.ip, &addresses, &schemes);
        let client = forwarded.address.map(|address| text(&address.to_string()));
        let secure = forwarded.secure.unwrap_or(incoming.secure);
        let target = origin(incoming.target);
        let query = target.iter().position(|byte| *byte == b'?').map_or(&b""[..], |at| &target[at + 1..]);
        let method = method(incoming.method);
        let request = Request {
            method: &method,
            scheme: if secure { c"https" } else { c"http" },
            uri: target,
            query,
            host,
            protocol: incoming.protocol,
            remote_addr: client.as_ref().unwrap_or(&peer.remote_addr),
            remote_port: &peer.remote_port,
            server_port: &peer.server_port,
            fields: &fields,
            block: incoming.block,
            head: incoming.head,
            content_type,
            body: incoming.body,
        };
        let worker = WORKER.with_borrow(Clone::clone);
        if let Some(worker) = &worker {
            worker.start(Instant::now());
        }
        app().handle(&request, &mut |status, headers, rest| {
            if let Some(worker) = &worker {
                worker.finish();
            }
            if incoming.holds {
                WRITING.with_borrow_mut(|writing| writing.holds = true);
            }
            finish(status, headers, rest);
            if incoming.holds {
                WRITING.with_borrow_mut(|writing| writing.holds = false);
            }
        });
        fields.clear();
    }
    FIELDS.replace(fields);
}

/// The stack of each request of an app that waits, as large as a thread's by default.
const STACK: usize = 2 * 1024 * 1024;

/// What a request waits for.
type Waited = Pin<Box<dyn Future<Output = ()>>>;

thread_local! {
    /// The running request's way back to its worker's loop.
    static YIELDER: Cell<*const Yielder<(), Waited>> = const { Cell::new(std::ptr::null()) };
    /// The stacks of requests that ended, for the next ones.
    static STACKS: RefCell<Vec<DefaultStack>> = const { RefCell::new(Vec::new()) };
}

/// Waits for `until` while the worker answers other requests. Only an app that [`App::waits`] calls it, from `handle`;
/// elsewhere it does nothing.
pub fn wait(until: impl Future<Output = ()> + 'static) {
    let yielder = YIELDER.replace(std::ptr::null());
    // SAFETY: the pointer is the running coroutine's own, which lives while its body runs.
    let Some(running) = (unsafe { yielder.as_ref() }) else { return };
    let mut writing = WRITING.replace(Writing::new(false, false, true));
    // What came before this response waits for nothing but the socket.
    if !writing.queued.is_empty() {
        write_queued(&mut writing);
    }
    running.suspend(Box::pin(until));
    WRITING.replace(writing);
    YIELDER.set(yielder);
}

/// A future its worker's thread alone polls.
struct Stays<F>(F);

// SAFETY: it is made only for an app that waits, whose connections each stay on one thread's own runtime.
unsafe impl<F> Send for Stays<F> {}

impl<F: Future> Future for Stays<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        // SAFETY: the field is pinned with the whole, and nothing moves it out.
        unsafe { self.map_unchecked_mut(|stays| &mut stays.0) }.poll(context)
    }
}

/// Runs `answer` on a stack of its own, and each thing it waits for on the worker's loop.
async fn waiting<'a>(answer: impl FnOnce() + 'a) {
    let answer: Box<dyn FnOnce() + 'a> = Box::new(answer);
    // SAFETY: the coroutine that holds what `answer` borrows lives only in this future, which `'a` outlives, and it is
    // reset as this future drops.
    let answer = unsafe { std::mem::transmute::<Box<dyn FnOnce() + 'a>, Box<dyn FnOnce()>>(answer) };
    let stack = match STACKS.with_borrow_mut(Vec::pop).map_or_else(|| DefaultStack::new(STACK), Ok) {
        Ok(stack) => stack,
        Err(error) => {
            eprintln!("php-http: a request's stack: {error}");
            return;
        }
    };
    let mut request = Suspendable(Some(Coroutine::with_stack(stack, move |yielder, ()| {
        YIELDER.set(yielder);
        answer();
        YIELDER.set(std::ptr::null());
    })));
    // The time each stretch counts from, which only a worker that the heartbeat times reads.
    let worker = WORKER.with_borrow(Clone::clone).map(|worker| (worker, Instant::now()));
    while let Some(coroutine) = &mut request.0 {
        if let Some((worker, started)) = &worker {
            worker.start(*started);
        }
        let resumed = coroutine.resume(());
        if let Some((worker, _)) = &worker {
            worker.finish();
        }
        match resumed {
            CoroutineResult::Yield(until) => until.await,
            CoroutineResult::Return(()) => {
                if let Some(ended) = request.0.take() {
                    STACKS.with_borrow_mut(|stacks| stacks.push(ended.into_stack()));
                }
            }
        }
    }
}

/// A request's coroutine while it lives. Dropped unfinished, it is left as it stands: its frames are compiled code,
/// which nothing unwinds.
struct Suspendable(Option<Coroutine<(), Waited, (), DefaultStack>>);

impl Drop for Suspendable {
    fn drop(&mut self) {
        if let Some(coroutine) = &mut self.0
            && coroutine.started()
            && !coroutine.done()
        {
            // SAFETY: the stack's frames are never run again, and what they hold is leaked.
            unsafe { coroutine.force_reset() };
        }
    }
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

/// Waits until `listener` has a connection to accept, or `wake` a byte.
fn await_connection(listener: &std::net::TcpListener, wake: &UnixStream) {
    let mut descriptors =
        [listener.as_raw_fd(), wake.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
    // SAFETY: poll reads and writes the two descriptors of the array, which are open.
    unsafe { libc::poll(descriptors.as_mut_ptr(), 2, -1) };
}

/// Accepts connections on its own thread, outside the runtime, until a byte arrives on `wake`, then drops the listener,
/// which refuses every later one. Each connection is spawned through the current generation's runtime, from outside it, so it
/// goes on that runtime's shared queue, where any idle thread of it takes it. With `tls`, each connection is HTTPS.
fn accept(listener: std::net::TcpListener, tls: Option<Arc<rustls::ServerConfig>>, wake: &UnixStream) {
    let port = listener.local_addr().map_or(0, |address| address.port());
    let server_port: Arc<CStr> = Arc::from(text(&port.to_string()).as_c_str());
    loop {
        if STOPPING.load(Ordering::SeqCst) || RETIRING.load(Ordering::SeqCst) {
            return;
        }
        let (stream, peer) = match listener.accept() {
            Ok(accepted) => accepted,
            Err(error) => {
                if error.kind() == std::io::ErrorKind::WouldBlock {
                    await_connection(&listener, wake);
                }
                continue;
            }
        };
        let _ = stream.set_nodelay(true);
        if stream.set_nonblocking(true).is_err() {
            continue;
        }
        let Ok(local) = stream.local_addr() else { continue };
        let peer = Peer {
            ip: peer.ip(),
            remote_addr: text(&peer.ip().to_string()),
            remote_port: text(&peer.port().to_string()),
            authority: text(&local.to_string()),
            server_port: Arc::clone(&server_port),
        };
        let tls = tls.clone();
        let Some(generation) = current() else { continue };
        let Some(runtime) = generation.handle().cloned() else { continue };
        let connected = Connected::new(generation);
        runtime.spawn(async move {
            let Ok(stream) = TcpStream::from_std(stream) else { return };
            let _ = connection(stream, tls, &peer, &connected.0).await;
            drop(connected);
        });
    }
}

/// A connection's TLS handshake. What it holds is no part of every other connection, and is made on no other's stack.
#[inline(never)]
fn handshake(config: Arc<rustls::ServerConfig>, stream: TcpStream) -> Pin<Box<tokio_rustls::Accept<TcpStream>>> {
    Box::pin(tokio_rustls::TlsAcceptor::from(config).accept(stream))
}

/// [`http2`], which is no part of every other connection as [`handshake`] is none.
#[inline(never)]
fn http2_boxed<'connection>(
    stream: tokio_rustls::server::TlsStream<TcpStream>,
    peer: &'connection Peer,
    generation: &'connection Arc<Generation>,
) -> Pin<Box<impl Future<Output = std::io::Result<()>> + 'connection>> {
    Box::pin(http2(stream, peer, generation))
}

/// Each HTTP/1.1 request of one connection, in order. Each request's body is collected whole before it runs, since the
/// engine reads a form body whole as the request starts: past `max-request-body-size` it gets 413 and the app never runs. The bytes a
/// response's writes left unsent go out before the next request is read. Each read waits until its stage's deadline:
/// `keep-alive-timeout` before a request's first byte, `request-headers-timeout` from that byte to the head's end, and
/// `min-request-body-data-rate` while the body arrives. With `tls`, the connection starts with a TLS handshake, which
/// completes within `keep-alive-timeout`: a client whose ALPN chose `h2` is served HTTP/2 by [`http2`], and any other
/// gets this loop over the handshake's session. Its requests run on `generation`. Once the server stops, it ends after the request
/// it answers, and at once when it waits for a request. Once only its generation retires, it ends after the request it
/// answers, at once when it waits for its next request, and after its first request when it has answered none.
async fn connection(
    stream: TcpStream,
    tls: Option<Arc<rustls::ServerConfig>>,
    peer: &Peer,
    generation: &Arc<Generation>,
) -> std::io::Result<()> {
    let transport = match tls {
        Some(config) => {
            let Ok(accepted) = tokio::time::timeout(settings().keep_alive_timeout, handshake(config, stream)).await
            else {
                return Ok(());
            };
            let accepted = accepted?;
            if accepted.get_ref().1.alpn_protocol() == Some(b"h2") {
                return http2_boxed(accepted, peer, generation).await;
            }
            let (stream, mut session) = accepted.into_inner();
            // A worker's writes stay in the session as Writing.queued holds them on a plain connection, until the
            // connection writes them.
            session.set_buffer_limit(None);
            Transport { stream, tls: Some(Mutex::new(session)) }
        }
        None => Transport { stream, tls: None },
    };
    let mut buffer = Vec::with_capacity(16 * 1024);
    let mut head = Head::new();
    // A client that sends its requests without waiting for each answer gets the answers of those that are there in one
    // write, as far as they wait for nothing: `held` is what was answered, and `next` the head that was read for it.
    let mut held = Vec::new();
    let mut next = Head::new();
    let mut is_known = false;
    let mut chunks = Chunks { position: 0, body: Vec::new(), length: 0, ended: false };
    let mut answered = false;
    let mut timer = Timer::new(tokio::time::Instant::now() + settings().keep_alive_timeout);
    // One wait for the connection's life, since each new one takes the lock that every worker's connections share. A
    // look at one takes it too, so once it knows the connection's task, it is looked at when the connections close.
    let mut closing = std::pin::pin!(generation.closing.notified());
    closing.as_mut().enable();
    let mut waits = false;
    loop {
        if buffer.is_empty() {
            let idle = tokio::time::Instant::from_std(clock::now()) + settings().keep_alive_timeout;
            if STOPPING.load(Ordering::SeqCst) || (answered && generation.closing()) {
                return Ok(());
            }
            let mut reading = std::pin::pin!(read_by(&transport, &mut buffer, idle, &mut timer));
            let read = std::future::poll_fn(|context| {
                while (!waits || generation.closing()) && closing.as_mut().poll(context).is_ready() {
                    if answered || STOPPING.load(Ordering::SeqCst) {
                        return std::task::Poll::Ready(None);
                    }
                    closing.set(generation.closing.notified());
                    closing.as_mut().enable();
                    waits = false;
                }
                waits = true;
                reading.as_mut().poll(context).map(Some)
            })
            .await;
            let Some(read) = read else { return Ok(()) };
            match read? {
                None | Some(0) => return Ok(()),
                Some(_) => {}
            }
        }
        let counted = Window::open();
        let mut head_deadline = None;
        while !std::mem::take(&mut is_known) {
            match parse(&buffer, &mut head) {
                Parsed::Complete => break,
                Parsed::Partial => {}
                Parsed::TooLarge => {
                    refuse(&transport, StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE).await;
                    return Ok(());
                }
                Parsed::LineTooLong => {
                    refuse(&transport, StatusCode::URI_TOO_LONG).await;
                    return Ok(());
                }
                Parsed::Malformed => {
                    refuse(&transport, StatusCode::BAD_REQUEST).await;
                    return Ok(());
                }
            }
            let deadline =
                *head_deadline.get_or_insert_with(|| tokio::time::Instant::now() + settings().request_headers_timeout);
            match read_by(&transport, &mut buffer, deadline, &mut timer).await? {
                None => {
                    refuse(&transport, StatusCode::REQUEST_TIMEOUT).await;
                    return Ok(());
                }
                Some(0) => return Ok(()),
                Some(_) => {}
            }
        }
        let too_large = matches!(head.body, Body::Length(length) if length > settings().max_request_body_size);
        if too_large {
            write_all(&transport, &refusal(StatusCode::PAYLOAD_TOO_LARGE)).await?;
            if head.continues {
                return Ok(());
            }
            // The body the peer is still sending, read and dropped, so the close doesn't reset the connection before
            // the peer reads the refusal.
            let Body::Length(length) = head.body else { return Ok(()) };
            let started = tokio::time::Instant::now();
            let mut drained = buffer.len().saturating_sub(head.length);
            let mut left = (head.length + length).saturating_sub(buffer.len());
            buffer.clear();
            while left > 0 {
                let deadline = settings().min_request_body_data_rate.deadline(started, drained);
                if !matches!(read_by(&transport, &mut buffer, deadline, &mut timer).await?, Some(read) if read > 0) {
                    return Ok(());
                }
                drained += buffer.len();
                left = left.saturating_sub(buffer.len());
                buffer.clear();
            }
            return Ok(());
        }
        let has_body = matches!(head.body, Body::Chunked) || matches!(head.body, Body::Length(length) if length > 0);
        if head.continues && has_body && !head.old {
            write_all(&transport, b"HTTP/1.1 100 Continue\r\n\r\n").await?;
        }
        let mut body_started = None;
        let consumed = match head.body {
            Body::Length(length) => {
                while buffer.len() < head.length + length {
                    let deadline = settings().min_request_body_data_rate.deadline(
                        *body_started.get_or_insert_with(tokio::time::Instant::now),
                        buffer.len() - head.length,
                    );
                    match read_by(&transport, &mut buffer, deadline, &mut timer).await? {
                        None => {
                            refuse(&transport, StatusCode::REQUEST_TIMEOUT).await;
                            return Ok(());
                        }
                        Some(0) => return Ok(()),
                        Some(_) => {}
                    }
                }
                head.length + length
            }
            Body::Chunked => {
                chunks.position = head.length;
                chunks.body.clear();
                chunks.length = 0;
                chunks.ended = false;
                loop {
                    if !decode(&buffer, &mut chunks) {
                        refuse(&transport, StatusCode::BAD_REQUEST).await;
                        return Ok(());
                    }
                    if chunks.ended {
                        break;
                    }
                    let deadline = settings().min_request_body_data_rate.deadline(
                        *body_started.get_or_insert_with(tokio::time::Instant::now),
                        buffer.len() - head.length,
                    );
                    match read_by(&transport, &mut buffer, deadline, &mut timer).await? {
                        None => {
                            refuse(&transport, StatusCode::REQUEST_TIMEOUT).await;
                            return Ok(());
                        }
                        Some(0) => return Ok(()),
                        Some(_) => {}
                    }
                }
                if chunks.length > settings().max_request_body_size {
                    write_all(&transport, &refusal(StatusCode::PAYLOAD_TOO_LARGE)).await?;
                    return Ok(());
                }
                chunks.position
            }
        };
        let body = match head.body {
            Body::Length(_) => &buffer[head.length..consumed],
            Body::Chunked => &chunks.body[..],
        };
        let method = &buffer[head.method.clone()];
        if method != b"GET" && !METHODS.contains(&method) {
            refuse(&transport, StatusCode::NOT_IMPLEMENTED).await;
            return Ok(());
        }
        let file =
            if method == b"GET" || method == b"HEAD" { file_of(origin(&buffer[head.target.clone()])) } else { None };
        let response =
            file.and_then(|(file, content_type)| file_response(&file, content_type, &head, method == b"HEAD"));
        let keep_alive = match response {
            Some(response) => {
                if !held.is_empty() {
                    write_all(&transport, &std::mem::take(&mut held)).await?;
                }
                write_all(&transport, &response).await?;
                head.keep_alive
            }
            None => {
                let rest = &buffer[consumed..];
                let holds = !rest.is_empty()
                    && app().waits()
                    && transport.tls.is_none()
                    && head.keep_alive
                    && !head.old
                    && held.len() < MOST_HELD
                    && matches!(parse(rest, &mut next), Parsed::Complete)
                    && matches!(next.body, Body::Length(0))
                    && !next.continues
                    && METHODS.contains(&&rest[next.method.clone()]);
                {
                    // A request that waits leaves its worker free, so no permit bounds how many are in flight.
                    let _permit = if app().waits() { None } else { generation.php.acquire().await.ok() };
                    let incoming = Incoming {
                        method,
                        target: &buffer[head.target.clone()],
                        block: &buffer[head.length - head.block.len()..head.length],
                        head: &buffer[..head.length],
                        authority: None,
                        protocol: if head.old { c"HTTP/1.0" } else { c"HTTP/1.1" },
                        secure: transport.tls.is_some(),
                        old: head.old,
                        keep_alive: head.keep_alive,
                        held: Cell::new(std::mem::take(&mut held)),
                        holds,
                        body,
                    };
                    let received =
                        head.fields.iter().map(|(name, value)| (&buffer[name.clone()], &buffer[value.clone()]));
                    let output = Output::Http1(&raw const transport);
                    if app().waits() {
                        Stays(waiting(|| respond(output, &incoming, peer, received))).await;
                    } else {
                        respond(output, &incoming, peer, received);
                    }
                }
                let (queued, keep_alive) = WRITING.with(|writing| {
                    let mut writing = writing.borrow_mut();
                    (std::mem::take(&mut writing.queued), writing.keep_alive)
                });
                is_known = holds && keep_alive && !generation.closing();
                if is_known {
                    held = queued;
                } else if !queued.is_empty() || transport.tls.is_some() {
                    write_all(&transport, &queued).await?;
                }
                keep_alive
            }
        };
        answered = true;
        Window::close(counted);
        if !is_known && (!keep_alive || generation.closing()) {
            return Ok(());
        }
        buffer.drain(..consumed);
        if is_known {
            std::mem::swap(&mut head, &mut next);
            continue;
        }
        // With nothing left to read, the wait for more lets the others run.
        if !buffer.is_empty() {
            tokio::task::yield_now().await;
        }
    }
}

/// A TLS stream whose writes keep `min-response-data-rate`, as Kestrel applies `MinResponseDataRate` to its HTTP/2
/// output: while the socket stays full, the writes since the last flush may take no longer than the rate allows past its
/// grace, else the write fails with `TimedOut`, which ends the connection.
struct Paced<S> {
    inner: S,
    rate: &'static DataRate,
    /// When the writes not flushed yet began, and how many bytes the socket took of them.
    writing: Option<(tokio::time::Instant, usize)>,
    timer: Pin<Box<tokio::time::Sleep>>,
}

impl<S> Paced<S> {
    fn new(inner: S, rate: &'static DataRate) -> Self {
        Self { inner, rate, writing: None, timer: Box::pin(tokio::time::sleep(Duration::ZERO)) }
    }

    /// `polled`, a write of `took` bytes or a flush of `inner`: ready as it is, or once it is pending past its
    /// deadline, a `TimedOut` error.
    fn paced<T>(
        &mut self,
        context: &mut Context<'_>,
        polled: Poll<std::io::Result<T>>,
        took: usize,
        flushed: bool,
    ) -> Poll<std::io::Result<T>> {
        let (start, taken) = *self.writing.get_or_insert((tokio::time::Instant::now(), 0));
        if polled.is_ready() {
            self.writing = (!flushed).then_some((start, taken + took));
            return polled;
        }
        self.timer.as_mut().reset(self.rate.deadline(start, taken));
        if self.timer.as_mut().poll(context).is_ready() {
            return Poll::Ready(Err(std::io::ErrorKind::TimedOut.into()));
        }
        Poll::Pending
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Paced<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_read(context, buffer)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Paced<S> {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<std::io::Result<usize>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.inner).poll_write(context, bytes);
        let took = if let Poll::Ready(Ok(took)) = &polled { *took } else { 0 };
        this.paced(context, polled, took, false)
    }

    fn poll_flush(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        let this = self.get_mut();
        let polled = Pin::new(&mut this.inner).poll_flush(context);
        this.paced(context, polled, 0, true)
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(context)
    }
}

/// The streams of one HTTP/2 connection that run, from their accept until they end, and the clock of the request bodies
/// they wait for.
#[derive(Default)]
struct Open {
    count: AtomicUsize,
    /// Wakes the connection as a stream ends, a stream starts to wait for its body, and a body frame arrives.
    changed: Notify,
    reading: Mutex<BodyReads>,
}

/// The streams of one HTTP/2 connection that wait for their request body, as Kestrel counts them for
/// `MinRequestBodyDataRate`: how many, since when the count rose from 0, and the body bytes that arrived since.
#[derive(Default)]
struct BodyReads {
    count: usize,
    started: Option<tokio::time::Instant>,
    bytes: usize,
}

impl Open {
    /// When the connection's request bodies fall below `rate`, or none while no stream waits for its body.
    fn body_deadline(&self, rate: &DataRate) -> Option<tokio::time::Instant> {
        let reads = lock(&self.reading);
        reads.started.map(|started| rate.deadline(started, reads.bytes))
    }
}

/// One stream of an HTTP/2 connection, counted in `Open` while it lives.
struct OpenStream(Arc<Open>);

/// One stream that waits for its request body, counted in the connection's `BodyReads` while it does.
struct BodyRead(Arc<Open>);

impl BodyRead {
    fn new(open: &Arc<Open>) -> Self {
        {
            let mut reads = lock(&open.reading);
            if reads.count == 0 {
                reads.started = Some(tokio::time::Instant::now());
                reads.bytes = 0;
            }
            reads.count += 1;
        }
        open.changed.notify_waiters();
        Self(Arc::clone(open))
    }

    /// Takes in a body frame of `length` bytes.
    fn received(&self, length: usize) {
        lock(&self.0.reading).bytes += length;
        self.0.changed.notify_waiters();
    }
}

impl Drop for BodyRead {
    fn drop(&mut self) {
        {
            let mut reads = lock(&self.0.reading);
            reads.count -= 1;
            if reads.count == 0 {
                reads.started = None;
            }
        }
        self.0.changed.notify_waiters();
    }
}

impl OpenStream {
    fn new(open: &Arc<Open>) -> Self {
        open.count.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(open))
    }
}

impl Drop for OpenStream {
    fn drop(&mut self) {
        self.0.count.fetch_sub(1, Ordering::SeqCst);
        self.0.changed.notify_waiters();
    }
}

/// An HTTP/2 connection's streams, each its own request, run as `connection` runs HTTP/1.1's, on its own task. The
/// connection takes Kestrel's `Http2Limits` defaults, and ends by a GOAWAY once no stream is open for `keep-alive-timeout`,
/// once the server stops, and once its generation retires: the streams in flight finish first. Its writes keep
/// `min-response-data-rate`.
async fn http2(
    tls: tokio_rustls::server::TlsStream<TcpStream>,
    peer: &Peer,
    generation: &Arc<Generation>,
) -> std::io::Result<()> {
    let headers_limit = u32::try_from(settings().max_request_headers_total_size).unwrap_or(u32::MAX);
    let handshake = h2::server::Builder::new()
        .max_concurrent_streams(100)
        .initial_window_size(768 * 1024)
        .initial_connection_window_size(1024 * 1024)
        .header_table_size(4096)
        .max_frame_size(16 * 1024)
        .max_header_list_size(headers_limit)
        .handshake::<_, Bytes>(Paced::new(tls, &settings().min_response_data_rate));
    let Ok(handshaken) = tokio::time::timeout(settings().keep_alive_timeout, handshake).await else { return Ok(()) };
    let mut connection = handshaken.map_err(std::io::Error::other)?;
    let peer = Arc::new(peer.clone());
    let open = Arc::new(Open::default());
    let mut closing = std::pin::pin!(generation.closing.notified());
    closing.as_mut().enable();
    let mut changed = std::pin::pin!(open.changed.notified());
    changed.as_mut().enable();
    let mut idle = std::pin::pin!(tokio::time::sleep(settings().keep_alive_timeout));
    let mut idling = true;
    let mut draining = false;
    let mut slow = std::pin::pin!(tokio::time::sleep(Duration::ZERO));
    let mut aborted = false;
    loop {
        let accepted = std::future::poll_fn(|context| {
            while changed.as_mut().poll(context).is_ready() {
                changed.set(open.changed.notified());
                changed.as_mut().enable();
            }
            while closing.as_mut().poll(context).is_ready() {
                closing.set(generation.closing.notified());
                closing.as_mut().enable();
            }
            if open.count.load(Ordering::SeqCst) > 0 {
                idling = false;
            } else if !idling {
                idling = true;
                idle.as_mut().reset(tokio::time::Instant::now() + settings().keep_alive_timeout);
            }
            if !draining && (generation.closing() || (idling && idle.as_mut().poll(context).is_ready())) {
                connection.graceful_shutdown();
                draining = true;
            }
            if !aborted && let Some(deadline) = open.body_deadline(&settings().min_request_body_data_rate) {
                slow.as_mut().reset(deadline);
                if slow.as_mut().poll(context).is_ready() {
                    connection.abrupt_shutdown(h2::Reason::INTERNAL_ERROR);
                    aborted = true;
                }
            }
            connection.poll_accept(context)
        })
        .await;
        match accepted {
            Some(Ok((request, response))) => {
                let stream = OpenStream::new(&open);
                tokio::spawn(http2_stream(request, response, Arc::clone(&peer), Arc::clone(generation), stream));
            }
            Some(Err(_)) | None => break,
        }
    }
    loop {
        let mut ended = std::pin::pin!(open.changed.notified());
        ended.as_mut().enable();
        if open.count.load(Ordering::SeqCst) == 0 {
            return Ok(());
        }
        ended.await;
    }
}

/// One HTTP/2 stream's request, as `connection` serves an HTTP/1.1 one: a method the front controller doesn't serve gets
/// 501, a body past `max-request-body-size` gets 413 and the app never runs, a GET or HEAD for a file under `public/`
/// gets the file, and every other request runs the front controller with its body whole.
async fn http2_stream(
    request: http::Request<RecvStream>,
    mut response: SendResponse<Bytes>,
    peer: Arc<Peer>,
    generation: Arc<Generation>,
    open: OpenStream,
) {
    let (parts, mut received) = request.into_parts();
    let method = parts.method.as_str().as_bytes();
    if !METHODS.contains(&method) {
        http2_refuse(&mut response, StatusCode::NOT_IMPLEMENTED);
        return;
    }
    let limit = settings().max_request_body_size;
    let declared =
        parts.headers.get(http::header::CONTENT_LENGTH).and_then(|length| length.to_str().ok()?.parse::<usize>().ok());
    if declared.is_some_and(|length| length > limit) {
        http2_refuse(&mut response, StatusCode::PAYLOAD_TOO_LARGE);
        return;
    }
    let mut body = Vec::new();
    {
        let timed = (!received.is_end_stream()).then(|| BodyRead::new(&open.0));
        while let Some(data) = received.data().await {
            let Ok(data) = data else { return };
            let _ = received.flow_control().release_capacity(data.len());
            if let Some(timed) = &timed {
                timed.received(data.len());
            }
            if data.len() > limit - body.len() {
                http2_refuse(&mut response, StatusCode::PAYLOAD_TOO_LARGE);
                return;
            }
            body.extend_from_slice(&data);
        }
    }
    let target = parts.uri.path_and_query().map_or("/", http::uri::PathAndQuery::as_str).as_bytes();
    let authority = parts.uri.authority().map(|authority| authority.as_str().as_bytes());
    let head_only = method == b"HEAD";
    let file = if method == b"GET" || head_only { file_of(origin(target)) } else { None };
    if let Some((headers, contents)) = file.and_then(|(file, content_type)| file_parts(&file, content_type)) {
        let head = http2_head(StatusCode::OK, headers.as_bytes(), Some(contents.len()));
        if let (Ok(mut stream), false) = (response.send_response(head, head_only), head_only) {
            let _ = stream.send_data(Bytes::from(contents), true);
        }
        return;
    }
    let incoming = Incoming {
        block: b"",
        head: b"",
        held: Cell::new(Vec::new()),
        holds: false,
        method,
        target,
        authority,
        protocol: c"HTTP/2",
        secure: true,
        old: false,
        keep_alive: true,
        body: &body,
    };
    let received = parts
        .headers
        .iter()
        .map(|(name, value)| (name.as_str().as_bytes(), value.as_bytes()))
        .chain(authority.map(|authority| (&b"host"[..], authority)));
    // A request that waits leaves its worker free, so no permit bounds how many are in flight.
    let _permit = if app().waits() { None } else { generation.php.acquire().await.ok() };
    let output = Output::Http2(Http2Stream { response, body: None });
    if app().waits() {
        Stays(waiting(|| respond(output, &incoming, &peer, received))).await;
    } else {
        respond(output, &incoming, &peer, received);
    }
}

/// The newest build of a project's `.sharp/generations` folder, `generations`: the highest number among its refs, and
/// the path of that ref below the `.sharp` folder. None while the folder holds no ref.
pub fn newest_build(generations: &Path) -> Option<(u64, PathBuf)> {
    let number = std::fs::read_dir(generations)
        .ok()?
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<u64>().ok())
        .max()?;

    Some((number, Path::new("generations").join(number.to_string())))
}

/// Reads the newest build of `generations` each BUILD_READ, and awaits `take` with each one whose number isn't
/// `running`, the number of the build the server runs, which it then runs. A build whose compile refused a file holds no
/// compiled file for it, so a request that loads that file gets its refusal, as the CLI does.
async fn follow_builds<Taken: Future<Output = ()>>(
    generations: PathBuf,
    mut running: Option<u64>,
    mut take: impl FnMut(PathBuf) -> Taken,
) {
    let mut reads = tokio::time::interval(BUILD_READ);
    reads.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        reads.tick().await;
        if let Some((number, build)) = newest_build(&generations).filter(|(number, _)| Some(*number) != running) {
            take(build).await;
            running = Some(number);
        }
    }
}

/// Starts a generation on `build`, once trusted, and makes it current once each of its threads has run its start,
/// whether the start succeeded or failed, so no request waits for its app's build. The generation it replaces retires.
async fn switch(build: PathBuf, workers: Workers) {
    // Workers started on a full cache would cache nothing, so a new process takes the build in their place.
    if move_from_full_cache() {
        return;
    }
    app().take_build(&build);
    let next = match Generation::start(workers) {
        Ok(next) => next,
        Err(error) => {
            eprintln!("php-http: {}: the workers' runtime failed to start: {error}", build.display());
            return;
        }
    };
    next.started().await;
    let replaced = {
        let mut live = lock(&GENERATIONS);
        let replaced = live.last().cloned();
        live.push(next);
        replaced
    };
    if let Some(replaced) = replaced {
        tokio::spawn(retire(replaced));
    }
    // Starting these workers may have filled the cache.
    move_from_full_cache();
}

/// Asks the first process for a new worker, which starts with an empty cache, when this one's is full. Returns whether
/// it did. A worker that stops asks for none, since its first process may be gone.
fn move_from_full_cache() -> bool {
    let full = app().cache_is_full() && !STOPPING.load(Ordering::SeqCst);
    if full {
        replace::ask_for_worker();
    }
    full
}

/// Closes every generation to new connections, so the server ends once those it serves are answered.
fn retire_process() {
    RETIRING.store(true, Ordering::SeqCst);
    for generation in lock(&GENERATIONS).iter() {
        generation.retiring.store(true, Ordering::SeqCst);
        generation.close();
    }
    STOP.notify_one();
}

/// The exit code a stopped server ends with: 0 once no connection is left, 1 once one still is `shutdown_timeout` after
/// the stop, which cuts it, and none before either.
fn stopped(connections: usize, since_stop: Duration, shutdown_timeout: Duration) -> Option<i32> {
    if connections == 0 {
        Some(0)
    } else if since_stop >= shutdown_timeout {
        Some(1)
    } else {
        None
    }
}

/// Waits up to `shutdown_timeout` for the connections every generation serves at the stop, `stop` the time it arrived,
/// and gives the exit code `stopped` gives.
fn finish_in_flight(stop: Instant, shutdown_timeout: Duration) -> i32 {
    let mut guard = ended();
    loop {
        let since_stop = stop.elapsed();
        let connections =
            lock(&GENERATIONS).iter().map(|generation| generation.connections.load(Ordering::SeqCst)).sum();
        if let Some(code) = stopped(connections, since_stop, shutdown_timeout) {
            return code;
        }
        guard = ENDED
            .1
            .wait_timeout(guard, shutdown_timeout.saturating_sub(since_stop))
            .map_or_else(|poisoned| poisoned.into_inner().0, |(guard, _)| guard);
    }
}

/// Grows the process's table of descriptors to hold a thousand. The kernel grows it in steps, and each step of a process
/// with threads waits milliseconds for every processor, which the workers' loops would each start behind.
fn make_room_for_descriptors() {
    // SAFETY: a copy of standard error at a number no descriptor has, closed at once. Where the limit is lower or
    // standard error is closed, it makes none, and close refuses it.
    unsafe { libc::close(libc::fcntl(2, libc::F_DUPFD_CLOEXEC, 1000)) };
}

/// Blocks SIGTERM and SIGINT on this thread, so every thread started after it blocks them too, and starts the one
/// thread that waits for either, which stops the server. A worker stops so too once its first process is gone. The
/// caller runs it before any other thread starts.
pub fn stop_on_signal() -> std::io::Result<()> {
    make_room_for_descriptors();
    let signals = replace::signals();
    // SAFETY: the set is initialized.
    let blocked = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, null_mut()) };
    if blocked != 0 {
        return Err(std::io::Error::from_raw_os_error(blocked));
    }
    std::thread::Builder::new().name("php-http-signal".to_owned()).spawn(move || {
        let mut signal = 0;
        // SAFETY: the set holds the signals every thread blocks, which sigwait takes off the pending set.
        while unsafe { libc::sigwait(&raw const signals, &raw mut signal) } != 0 {}
        loop {
            match signal {
                // Only the first process takes an ask for a new worker.
                libc::SIGUSR2 => {}
                libc::SIGUSR1 => retire_process(),
                _ => {
                    STOPPING.store(true, Ordering::SeqCst);
                    for generation in lock(&GENERATIONS).iter() {
                        generation.close();
                    }
                    STOP.notify_one();
                }
            }
            // A process that retires still stops at a stop signal.
            // SAFETY: as above.
            while unsafe { libc::sigwait(&raw const signals, &raw mut signal) } != 0 {}
        }
    })?;
    replace::stop_with_first_process()
}

/// The `.sharp/generations` folder the server takes newer builds from, and the number of the build it starts on.
pub struct Builds {
    pub generations: PathBuf,
    pub running: Option<u64>,
}

/// What the server serves beside its app and its settings.
pub struct Serving {
    /// The address to listen on, else the settings' `listen`.
    pub listen: Option<String>,
    /// The folder whose files the server serves as themselves.
    pub public: Option<PathBuf>,
    pub builds: Option<Builds>,
}

/// Serves `app` with `settings` until a signal [`stop_on_signal`] waits for, then exits the process: 0 once every request
/// in flight finished, 1 when one was cut. Returns only when it can't serve.
pub fn run(served: &'static dyn App, settings: Settings, serving: Serving) -> ExitCode {
    run_on(served, settings, serving, replace::inherited())
}

/// What a worker gets from the process that started it.
struct Inherited {
    listener: Option<std::net::TcpListener>,
    /// The pipe it writes to once it listens.
    ready: Option<OwnedFd>,
    /// Whether it prints its address, which the first worker alone does.
    announce: bool,
}

fn run_on(served: &'static dyn App, settings: Settings, serving: Serving, inherited: Inherited) -> ExitCode {
    let Serving { listen, public, builds } = serving;
    APP.get_or_init(|| served);
    let settings = SETTINGS.get_or_init(|| settings);
    match Window::read() {
        Ok(Some(window)) => {
            WINDOW.get_or_init(|| window);
        }
        Ok(None) => {}
        Err(error) => {
            eprintln!("php-http: {error}");
            return ExitCode::from(2);
        }
    }
    let address = listen.unwrap_or_else(|| settings.listen.clone());
    let Ok(address) = address.parse::<SocketAddr>() else {
        eprintln!("php-http: {address} is no address to listen on, such as 127.0.0.1:8080");
        return ExitCode::from(2);
    };
    if let Some(public) = public.and_then(|public| std::fs::canonicalize(public).ok()) {
        FOLDER.get_or_init(|| public);
    }
    let tls = match settings.certificate.as_ref().map(tls_config).transpose() {
        Ok(tls) => tls.map(Arc::new),
        Err(error) => {
            eprintln!("php-http: {error}");
            return ExitCode::FAILURE;
        }
    };
    let scheme = if tls.is_some() { "https" } else { "http" };
    let listener = match inherited.listener.map_or_else(|| listener(address), Ok) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("php-http: {address}: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(timeout) = settings.request_timeout {
        let started =
            std::thread::Builder::new().name("php-http-heartbeat".to_owned()).spawn(move || heartbeat(timeout));
        if let Err(error) = started {
            eprintln!("php-http: the heartbeat thread: {error}");
            return ExitCode::FAILURE;
        }
    }
    let timed = settings.request_timeout.is_some();
    // The limit a request past request-timeout's error names, 0 for none.
    let timeout_seconds =
        settings.request_timeout.map_or(0, |timeout| i64::try_from(timeout.as_secs()).unwrap_or(i64::MAX));
    // The app runs inline on each generation's threads. Its runtime has one thread more than the permits
    // to run it, so a thread is always free to read, write and refuse while every permit's request runs. The eager
    // driver handoff makes that free thread poll the I/O driver while the others run PHP.
    let permits = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let workers = Workers { permits, timeout_seconds, timed };
    let (Ok(first), Ok(control)) =
        (Generation::start(workers), tokio::runtime::Builder::new_current_thread().enable_time().build())
    else {
        eprintln!("php-http: the server's runtime failed to start");
        return ExitCode::FAILURE;
    };
    lock(&GENERATIONS).push(Arc::clone(&first));
    control.block_on(first.started());
    // A process that takes over from another serves its build's errors, as that one's switch would.
    if first.failed() && !(builds.is_some() && !inherited.announce) {
        eprintln!("php-http: the app failed to start, so php-http does not listen");
        drop(first);
        drop(control);
        shut_down();
        return ExitCode::FAILURE;
    }
    drop(first);
    let woken = UnixStream::pair().and_then(|pair| Ok((listener.local_addr()?, pair)));
    let (local, (mut wake, woken)) = match woken {
        Ok(woken) => woken,
        Err(error) => {
            eprintln!("php-http: {address}: {error}");
            return ExitCode::FAILURE;
        }
    };
    if inherited.announce {
        println!("Now listening on: {scheme}://{local}");
    }
    let accepting = std::thread::Builder::new().name("php-http-accept".to_owned()).spawn(move || {
        slice::shorten();
        accept(listener, tls, &woken);
    });
    let accepting = match accepting {
        Ok(accepting) => accepting,
        Err(error) => {
            eprintln!("php-http: the accept thread: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(ready) = inherited.ready {
        replace::tell_ready(ready);
    }
    // The follower and the wait for a stop run on the main thread, outside every generation, so retiring one never stops
    // them.
    control.block_on(async move {
        let switching = move |build| switch(build, workers);
        if let Some(Builds { generations, running }) = builds {
            tokio::spawn(follow_builds(generations, running, switching));
        }
        STOP.notified().await;
    });
    let _ = wake.write_all(&[1]);
    let _ = accepting.join();
    // A stop that let every request finish shuts the app down. A stop that cut a request exits at once. Either way
    // the log records the app's logger queued for OTLP go first, within what is left of `shutdown-timeout`, 10 s at
    // most.
    let stop = Instant::now();
    let code = finish_in_flight(stop, settings.shutdown_timeout);
    let left = settings.shutdown_timeout.saturating_sub(stop.elapsed()).min(Duration::from_secs(10));
    app().drain(left);
    if code == 0 {
        drop(control);
        shut_down();
    }
    std::process::exit(code)
}

/// Every generation's threads stop, each ending what it holds, then the app shuts down on this thread, where it started.
fn shut_down() {
    for generation in std::mem::take(&mut *lock(&GENERATIONS)) {
        let runtime = lock(&generation.runtime).take();
        drop(runtime);
    }
    for retired in std::mem::take(&mut *lock(&RETIRED)) {
        let _ = retired.join();
    }
    app().shut_down();
}

/// The connection's deadlines, each on tokio's paused clock, which a test advances by hand, so no test waits for real
/// seconds. The client is a plain non-blocking socket, whose reads never let the runtime move the clock itself.
#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `test` on a runtime whose clock moves only as the test advances it.
    fn paused(test: impl Future<Output = ()>) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build();
        runtime.expect("a runtime").block_on(test);
    }

    #[test]
    fn the_perf_window_is_a_warmup_and_a_count_of_requests() {
        let window = Window::parse("200:3000").expect("a window");
        assert_eq!((window.warmup, window.requests), (200, 3000));
        for value in ["200", "a:3", "200:", ""] {
            let error = Window::parse(value).err().expect("no window");
            assert!(error.contains("no <warmup>:<requests>"), "{error}");
        }
    }

    /// What `parse` says of a head, as the texts of its parts, or nothing where it is not whole.
    fn parsed(buffer: &[u8], head: &mut Head) -> Option<String> {
        if !matches!(parse(buffer, head), Parsed::Complete) {
            return None;
        }
        let text = |part: &Range<usize>| String::from_utf8_lossy(&buffer[part.clone()]).into_owned();
        let fields: Vec<String> =
            head.fields.iter().map(|(name, value)| format!("{}={}", text(name), text(value))).collect();
        let body = match head.body {
            Body::Length(length) => length.to_string(),
            Body::Chunked => "chunked".to_owned(),
        };

        Some(format!(
            "{} {} [{}] {} {body} {}",
            text(&head.method),
            text(&head.target),
            fields.join(", "),
            head.length,
            head.keep_alive
        ))
    }

    #[test]
    fn a_head_is_read_the_same_by_the_one_before_it_as_alone() {
        let block = "Host: a\r\nX-Long-Name: some value\r\n\r\n";
        let heads = [
            format!("GET / HTTP/1.1\r\n{block}"),
            format!("GET / HTTP/1.1\r\n{block}"),
            format!("DELETE /a/longer?path=1&b=%20 HTTP/1.1\r\n{block}GET /next HTTP/1.1\r\n{block}"),
            format!("GET /b HTTP/1.1\r\nHost: b\r\n\r\n"),
            format!("POST /b HTTP/1.1\r\nHost: b\r\nContent-Length: 3\r\n\r\nabc"),
            format!("POST /cd HTTP/1.1\r\nHost: b\r\nContent-Length: 3\r\n\r\nabc"),
            format!("GET /cd HTTP/1.1\r\nHost: b\r\nContent-Length: 3\r\n"),
            format!("GET /<odd>\u{e9} HTTP/1.1\r\nHost: b\r\nContent-Length: 3\r\n\r\n"),
            format!("GET /  HTTP/1.1\r\nHost: b\r\nContent-Length: 3\r\n\r\n"),
            format!("BREW /pot HTTP/1.1\r\nHost: b\r\n\r\n"),
            format!("GET /old HTTP/1.0\r\nHost: b\r\n\r\n"),
            format!("GET /new HTTP/1.1\r\nHost: b\r\n\r\n"),
            format!("GET /none HTTP/1.1\r\n\r\n"),
            format!("\r\nGET /led HTTP/1.1\r\nHost: b\r\n\r\n"),
            format!("GET /led HTTP/1.1\r\nHost: b\r\n\r\n"),
            format!("GET /end HTTP/1.1\r\nHost: b\r\nConnection: close\r\n\r\n"),
            format!("GET /end HTTP/1.1\r\nHost: b\r\nConnection: close\r\n\r\n"),
        ];

        SETTINGS.get_or_init(|| serde_json::from_str(DEFAULTS).expect("the default settings"));
        let mut kept = Head::new();
        for head in heads {
            assert_eq!(parsed(head.as_bytes(), &mut kept), parsed(head.as_bytes(), &mut Head::new()), "{head}");
        }
    }

    #[test]
    fn a_window_counts_its_permits_and_starts_again_once_it_ends() {
        let mut windows = HashMap::new();
        let start = Instant::now();
        let window = Duration::from_secs(60);

        let takes: Vec<u64> = (0..3).map(|_| take_permit(&mut windows, start, b"a", 2, 1, window)).collect();

        assert_eq!(takes, [0, 0, 60_000]);
        assert_eq!(take_permit(&mut windows, start + Duration::from_millis(59_999), b"a", 2, 1, window), 1);
        assert_eq!(take_permit(&mut windows, start + window, b"a", 2, 1, window), 0);
        assert_eq!(take_permit(&mut windows, start, b"b", 0, 1, window), 60_000);
    }

    #[test]
    fn a_take_of_no_permit_spends_none_and_waits_once_none_is_left() {
        let mut windows = HashMap::new();
        let start = Instant::now();
        let window = Duration::from_secs(60);

        let looks = [
            take_permit(&mut windows, start, b"a", 2, 0, window),
            take_permit(&mut windows, start, b"a", 2, 1, window),
            take_permit(&mut windows, start, b"a", 2, 0, window),
            take_permit(&mut windows, start, b"a", 2, 1, window),
            take_permit(&mut windows, start, b"a", 2, 0, window),
        ];

        assert_eq!(looks, [0, 0, 0, 0, 60_000]);
    }

    #[test]
    fn a_take_past_the_key_limit_removes_the_keys_whose_window_ended() {
        let mut windows = HashMap::new();
        let start = Instant::now();
        for key in 0..=RATE_LIMIT_KEYS {
            take_permit(&mut windows, start, key.to_string().as_bytes(), 1, 1, Duration::from_secs(1));
        }
        assert_eq!(windows.len(), RATE_LIMIT_KEYS + 1);

        take_permit(&mut windows, start + Duration::from_secs(2), b"new", 1, 1, Duration::from_secs(1));

        assert_eq!(windows.len(), 1);
    }

    /// The settings `mago compile` writes for a `[server]` table that sets none.
    const DEFAULTS: &str = r#"{"listen": "127.0.0.1:8080", "max-request-body-size": 30000000,
        "max-request-headers-total-size": 32768, "max-request-header-count": 100, "max-request-line-size": 8192,
        "keep-alive-timeout": 130, "request-headers-timeout": 30, "min-request-body-data-rate": 240,
        "min-response-data-rate": 240, "request-timeout": null, "shutdown-timeout": 30, "heap-hard-limit": null,
        "known-proxies": ["127.0.0.1", "::1"], "known-networks": [], "forward-limit": 1}"#;

    /// A connection `connection` serves with [`DEFAULTS`], and the client's end of it.
    fn connected() -> (std::net::TcpStream, tokio::task::JoinHandle<()>) {
        SETTINGS.get_or_init(|| serde_json::from_str(DEFAULTS).expect("the default settings"));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a listener");
        let client = std::net::TcpStream::connect(listener.local_addr().expect("its address")).expect("a connection");
        client.set_nonblocking(true).expect("a non-blocking client");
        let (server, _) = listener.accept().expect("the server's end");
        server.set_nonblocking(true).expect("a non-blocking server");
        let server = TcpStream::from_std(server).expect("the server's end on the runtime");
        let peer = Peer {
            ip: IpAddr::from([127, 0, 0, 1]),
            remote_addr: text("127.0.0.1"),
            remote_port: text("1"),
            authority: text("127.0.0.1:80"),
            server_port: Arc::from(c"80"),
        };
        let served = tokio::spawn(async move {
            let _ = connection(server, None, &peer, &Generation::new(1, 0)).await;
        });
        (client, served)
    }

    /// Moves the clock `seconds` ahead, then lets the server run what came due.
    async fn advance(seconds: u64) {
        tokio::time::advance(Duration::from_secs(seconds)).await;
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
    }

    /// What the server sent the client so far, and whether it closed the connection.
    fn received(client: &mut std::net::TcpStream) -> (String, bool) {
        let mut bytes = Vec::new();
        let mut chunk = [0; 16 * 1024];
        loop {
            match client.read(&mut chunk) {
                Ok(0) => return (String::from_utf8_lossy(&bytes).into_owned(), true),
                Ok(read) => bytes.extend_from_slice(&chunk[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    return (String::from_utf8_lossy(&bytes).into_owned(), false);
                }
                Err(_) => return (String::from_utf8_lossy(&bytes).into_owned(), true),
            }
        }
    }

    /// What the server sends until it closes the connection. The close can reach the client a moment after what the
    /// server wrote before it, so this waits for the close, up to 10 s.
    fn until_close(client: &mut std::net::TcpStream) -> String {
        client.set_nonblocking(false).expect("a blocking client");
        client.set_read_timeout(Some(Duration::from_secs(10))).expect("a limit on the wait");
        let mut bytes = Vec::new();
        client.read_to_end(&mut bytes).expect("the server closes the connection");
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn status_line(received: &str) -> &str {
        received.lines().next().unwrap_or_default()
    }

    /// The timers `time_out_overdue` fires `after` the start of worker 1's request, which worker 2 doesn't run.
    fn timed_out_after(after: Duration) -> Vec<usize> {
        let start = Instant::now();
        let running = Arc::new(Worker { request_start: Mutex::new(Some(start)), timer: 1 });
        let idle = Arc::new(Worker { request_start: Mutex::default(), timer: 2 });
        let mut fired = Vec::new();
        time_out_overdue(&[running, idle], start + after, Duration::from_secs(1), |timer| fired.push(timer));
        fired
    }

    fn greeting(request: &Request<'_>) -> Response {
        let body = [request.method.to_bytes(), b" ", request.uri, b" ", request.body].concat();
        Response { status: 201, headers: b"content-type: text/plain".to_vec(), body }
    }

    #[test]
    fn a_rust_function_answers_a_request() {
        paused(async {
            APP.get_or_init(|| &greeting);
            let (mut client, _served) = connected();
            client
                .write_all(b"POST /hi?n=1 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 4\r\n\r\nbody")
                .expect("the request is sent");
            advance(0).await;

            let (reply, closed) = received(&mut client);

            assert_eq!(status_line(&reply), "HTTP/1.1 201 Created");
            assert!(reply.contains("\r\ncontent-type: text/plain\r\n"), "{reply}");
            assert!(reply.ends_with("\r\n\r\nPOST /hi?n=1 body"), "{reply}");
            assert!(!closed);
        });
    }

    /// Set on the process `a_replaced_file_keeps_every_request` starts, whose workers and first process inherit it.
    const REPLACEABLE: &str = "SHARP_TEST_REPLACEABLE";

    fn processes(_: &Request<'_>) -> Response {
        // SAFETY: getppid only reads.
        let parent = unsafe { libc::getppid() };
        let body = format!("{} {parent}", std::process::id()).into_bytes();
        Response { status: 200, headers: Vec::new(), body }
    }

    /// Not a test of its own: the app `a_replaced_file_keeps_every_request` runs from a copy of this binary.
    #[test]
    fn serves_as_a_replaceable_app() {
        if std::env::var_os(REPLACEABLE).is_some() {
            let settings = serde_json::from_str(
                &DEFAULTS.replace("\"min-request-body-data-rate\": 240", "\"min-request-body-data-rate\": 1"),
            );
            let serving = Serving { listen: Some("127.0.0.1:0".to_owned()), public: None, builds: None };
            run_replaceable(&processes, settings.expect("the settings"), serving);
        }
    }

    /// A GET on a connection of its own: its status line, and the worker and first process that answered.
    fn answered(mut client: std::net::TcpStream) -> (String, u32, u32) {
        let mut reply = String::new();
        client.read_to_string(&mut reply).expect("the whole reply");
        let body = reply.split_once("\r\n\r\n").unwrap_or_default().1;
        let mut ids = body.split(' ').map(|id| id.parse().unwrap_or(0));
        (status_line(&reply).to_owned(), ids.next().unwrap_or(0), ids.next().unwrap_or(0))
    }

    /// Opens a connection and sends `bytes`.
    fn sent(address: &str, bytes: &[u8]) -> std::net::TcpStream {
        let mut client = std::net::TcpStream::connect(address).expect("the server accepts the connection");
        client.set_read_timeout(Some(Duration::from_secs(60))).expect("a read timeout");
        client.write_all(bytes).expect("the request is sent");
        client
    }

    fn get(address: &str) -> (String, u32, u32) {
        answered(sent(address, b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"))
    }

    /// Set, to the folder of its builds, on the process `a_save_as_a_worker_starts_is_served` starts.
    const FILLS: &str = "SHARP_TEST_FILLS";

    /// An app whose cache is full in its first worker alone, as one that worker's first request filled.
    struct Fills;

    impl App for Fills {
        fn cache_is_full(&self) -> bool {
            std::env::var_os("SHARP_OLDER").is_none()
        }

        fn handle(&self, _: &Request<'_>, end: &mut dyn FnMut(c_int, &[u8], &[u8])) {
            end(200, b"", if self.cache_is_full() { b"full" } else { b"empty" });
        }
    }

    /// Not a test of its own: the app `a_save_as_a_worker_starts_is_served` runs.
    #[test]
    fn serves_as_an_app_whose_cache_fills() {
        if let Some(generations) = std::env::var_os(FILLS) {
            let builds = Builds { generations: generations.into(), running: None };
            let serving = Serving { listen: Some("127.0.0.1:0".to_owned()), public: None, builds: Some(builds) };
            run_replaceable(&Fills, serde_json::from_str(DEFAULTS).expect("the settings"), serving);
        }
    }

    /// Starts `file` as the app of the test `name`, with `variable` set, and returns it, its standard output, which
    /// stays open while it runs, and the address it listens on.
    fn serving(
        file: &Path,
        name: &str,
        variable: (&str, &std::ffi::OsStr),
    ) -> (std::process::Child, std::io::BufReader<std::process::ChildStdout>, String) {
        let mut command = std::process::Command::new(file);
        command
            .args(["--exact", name, "--nocapture", "--test-threads", "1"])
            .env(variable.0, variable.1)
            .stdout(std::process::Stdio::piped());
        // SAFETY: pthread_sigmask is safe to call between fork and exec.
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, || {
                let signals = replace::signals();
                libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, null_mut());
                Ok(())
            });
        }
        let mut app = command.spawn().expect("the app starts");
        let mut output = std::io::BufReader::new(app.stdout.take().expect("the app's standard output"));
        let address = loop {
            let mut line = String::new();
            assert_ne!(std::io::BufRead::read_line(&mut output, &mut line).expect("a line"), 0, "the app listens");
            if let Some((_, url)) = line.split_once("Now listening on: http://") {
                break url.trim_end().to_owned();
            }
        };
        (app, output, address)
    }

    /// Its first worker's cache is full as it starts, so it asks for a new one as soon as it listens.
    #[test]
    fn a_save_as_a_worker_starts_is_served() {
        let generations = std::env::temp_dir().join(format!("sharp-fills-{}", std::process::id()));
        std::fs::create_dir_all(generations.join("1")).expect("a build");
        let binary = std::env::current_exe().expect("this binary");

        let (mut app, _output, address) =
            serving(&binary, "tests::serves_as_an_app_whose_cache_fills", (FILLS, generations.as_os_str()));

        let ceiling = Instant::now() + Duration::from_secs(2);
        let body = || {
            let mut reply = String::new();
            let request = b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
            sent(&address, request).read_to_string(&mut reply).expect("the whole reply");
            reply.split_once("\r\n\r\n").unwrap_or_default().1.to_owned()
        };
        let mut served = body();
        while served != "empty" && Instant::now() < ceiling {
            std::thread::park_timeout(Duration::from_millis(10));
            served = body();
        }
        app.kill().expect("the first process is killed");
        app.wait().expect("the first process ends");
        let _ = std::fs::remove_dir_all(&generations);
        assert_eq!(served, "empty", "a new worker listens within 2 s");
    }

    #[test]
    fn a_killed_first_process_leaves_no_worker() {
        let binary = std::env::current_exe().expect("this binary");
        let (mut app, _output, address) =
            serving(&binary, "tests::serves_as_a_replaceable_app", (REPLACEABLE, "1".as_ref()));
        let worker = libc::pid_t::try_from(get(&address).1).expect("a process ID");

        app.kill().expect("the first process is killed");
        app.wait().expect("the first process ends");

        let ceiling = Instant::now() + Duration::from_secs(30);
        // SAFETY: signal 0 sends nothing, and asks only whether the process is there.
        while unsafe { libc::kill(worker, 0) } == 0 {
            assert!(Instant::now() < ceiling, "the worker ends within shutdown-timeout");
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }

    /// Copies `from` to `to` in a child process, as a deploy writes a new file. The test process never opens `to` for
    /// writing, so no thread of a sibling test can fork a child that inherits that descriptor, which would make
    /// starting `to` fail with "Text file busy" until the child execs.
    fn copied(from: &Path, to: &Path) {
        let status = std::process::Command::new("cp").arg(from).arg(to).status().expect("cp starts");
        assert!(status.success(), "cp copies {} to {}", from.display(), to.display());
    }

    #[test]
    fn a_replaced_file_keeps_every_request() {
        // 1,000 connections are past the 256 files macOS lets a process open by default, which its children inherit.
        // SAFETY: getrlimit and setrlimit read and write the struct alone.
        unsafe {
            let mut files: libc::rlimit = std::mem::zeroed();
            libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut files);
            files.rlim_cur = files.rlim_max.min(4096);
            libc::setrlimit(libc::RLIMIT_NOFILE, &raw const files);
        }
        let folder = std::env::temp_dir().join(format!("sharp-replace-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the app's folder");
        let file = folder.join("app");
        let binary = std::env::current_exe().expect("this binary");
        copied(&binary, &file);
        let (mut app, _output, address) =
            serving(&file, "tests::serves_as_a_replaceable_app", (REPLACEABLE, "1".as_ref()));
        let (status, before, first) = get(&address);
        assert_eq!((status.as_str(), first), ("HTTP/1.1 200 OK", app.id()));
        let head = format!(
            "POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 2004\r\n\r\n{}",
            "x".repeat(2000)
        );
        let open: Vec<_> = (0..1000).map(|_| sent(&address, head.as_bytes())).collect();
        // The kernel hands connections out in order, so once this one is answered the worker holds all 1,000.
        assert_eq!(get(&address).1, before);

        copied(&binary, &folder.join("new"));
        std::fs::rename(folder.join("new"), &file).expect("the file is replaced");
        let ceiling = Instant::now() + Duration::from_secs(30);
        let after = loop {
            let (status, worker, parent) = get(&address);
            assert_eq!((status.as_str(), parent), ("HTTP/1.1 200 OK", app.id()));
            if worker != before {
                break worker;
            }
            assert!(Instant::now() < ceiling, "a worker of the new file serves within 30 s");
        };
        let replies: Vec<_> = open
            .into_iter()
            .map(|mut client| {
                client.write_all(b"body").expect("the rest of the request is sent");
                let (status, worker, _) = answered(client);
                (status, worker)
            })
            .collect();

        assert_eq!(replies, vec![("HTTP/1.1 200 OK".to_owned(), before); 1000]);
        let old = libc::pid_t::try_from(before).expect("a process ID");
        // SAFETY: signal 0 sends nothing, and asks only whether the process is there.
        while unsafe { libc::kill(old, 0) } == 0 {
            assert!(Instant::now() < ceiling, "the old worker ends once it answered its requests");
            std::thread::park_timeout(Duration::from_millis(10));
        }
        assert_eq!(get(&address).1, after);
        // SAFETY: the first process is this test's child, which nothing has waited for.
        unsafe { libc::kill(libc::pid_t::try_from(app.id()).expect("a process ID"), libc::SIGTERM) };
        assert!(app.wait().expect("the first process ends").success());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_request_is_timed_out_once_it_ran_its_request_timeout() {
        let fired =
            [Duration::from_millis(999), Duration::from_secs(1), Duration::from_millis(1001)].map(timed_out_after);

        assert_eq!(fired, [vec![], vec![1], vec![1]]);
    }

    #[test]
    fn an_idle_connection_closes_after_130_seconds() {
        paused(async {
            let (mut client, _served) = connected();
            advance(0).await;

            advance(129).await;
            let before = received(&mut client);
            advance(2).await;
            let after = until_close(&mut client);

            assert_eq!(before, (String::new(), false));
            assert_eq!(after, "");
        });
    }

    #[test]
    fn a_head_not_complete_after_30_seconds_answers_408() {
        paused(async {
            let (mut client, _served) = connected();
            client.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n").expect("half a head is sent");
            advance(0).await;

            advance(29).await;
            let before = received(&mut client);
            advance(2).await;
            let after = until_close(&mut client);

            assert_eq!(before, (String::new(), false));
            assert_eq!(status_line(&after), "HTTP/1.1 408 Request Timeout");
        });
    }

    /// 2,400 bytes of a 100,000-byte body are 240 bytes a second for 10 s.
    #[test]
    fn a_body_slower_than_240_bytes_a_second_answers_408() {
        paused(async {
            let (mut client, _served) = connected();
            let head = "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100000\r\n\r\n";
            client.write_all(format!("{head}{}", "x".repeat(2400)).as_bytes()).expect("the start of a body is sent");
            advance(0).await;

            advance(9).await;
            let before = received(&mut client);
            advance(2).await;
            let after = until_close(&mut client);

            assert_eq!(before, (String::new(), false));
            assert_eq!(status_line(&after), "HTTP/1.1 408 Request Timeout");
        });
    }

    /// A 32 MiB file, past what the sockets' buffers hold, sent to a client that reads none of it: 240 bytes a second
    /// of it take 139,810 s.
    #[test]
    fn a_reader_slower_than_240_bytes_a_second_is_closed() {
        let folder = std::env::temp_dir().join(format!("php-http-slow-reader-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the served folder");
        std::fs::write(folder.join("large.txt"), vec![b'y'; 32 * 1024 * 1024]).expect("the served file");
        FOLDER.set(folder.canonicalize().expect("the served folder")).expect("no other test serves files");
        paused(async {
            let (mut client, served) = connected();
            client.write_all(b"GET /large.txt HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("the request is sent");
            advance(0).await;

            advance(139_800).await;
            let open_before = !served.is_finished();
            advance(20).await;
            let open_after = !served.is_finished();

            assert_eq!((open_before, open_after), (true, false));
        });
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// An HTTP/2 connection's writes to a client that reads none of them: the socket takes 1,024 bytes, and 240 bytes a
    /// second of them take 4.3 s, inside the grace of 5 s.
    #[test]
    fn an_http2_reader_slower_than_240_bytes_a_second_times_out_the_connections_writes() {
        paused(async {
            SETTINGS.get_or_init(|| serde_json::from_str(DEFAULTS).expect("the default settings"));
            let (server, _client) = tokio::io::duplex(1024);
            let mut paced = Paced::new(server, &settings().min_response_data_rate);
            let writing =
                tokio::spawn(async move { tokio::io::AsyncWriteExt::write_all(&mut paced, &[0; 1 << 20]).await });
            advance(0).await;

            advance(4).await;
            let open_before = !writing.is_finished();
            advance(2).await;
            let open_after = !writing.is_finished();
            let error = writing.await.expect("the writing task").map_err(|error| error.kind());

            assert_eq!((open_before, open_after, error), (true, false, Err(std::io::ErrorKind::TimedOut)));
        });
    }

    /// Writes the ref of build `number`, naming the root tree `root`, as a compile publishes one.
    fn publish(generations: &Path, number: u64, root: &str) {
        std::fs::write(generations.join(number.to_string()), root).expect("the new ref");
    }

    #[test]
    fn a_published_build_is_taken_at_the_next_read() {
        let folder = std::env::temp_dir().join(format!("php-http-builds-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("the folder");
        let generations = folder.join("generations");
        std::fs::create_dir_all(&generations).expect("the generations folder");
        publish(&generations, 1, &"1".repeat(64));
        let taken: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build();
        let runtime = runtime.expect("a runtime on a paused clock");

        let seen = runtime.block_on(async {
            let taking = Arc::clone(&taken);
            let follow = follow_builds(generations.clone(), Some(1), move |build: PathBuf| {
                taking.lock().expect("the builds taken").push(build);
                std::future::ready(())
            });
            tokio::spawn(follow);
            let mut seen = Vec::new();
            let after = |advance: Duration| {
                let taken = Arc::clone(&taken);
                async move {
                    tokio::time::advance(advance).await;
                    tokio::task::yield_now().await;
                    taken.lock().expect("the builds taken").clone()
                }
            };
            seen.push(after(Duration::ZERO).await);
            publish(&generations, 2, &"2".repeat(64));
            seen.push(after(BUILD_READ - Duration::from_millis(1)).await);
            seen.push(after(Duration::from_millis(1)).await);
            seen.push(after(BUILD_READ).await);
            seen
        });
        let _ = std::fs::remove_dir_all(&folder);

        let second = vec![PathBuf::from("generations/2")];
        assert_eq!(seen, [vec![], vec![], second.clone(), second]);
    }
}
