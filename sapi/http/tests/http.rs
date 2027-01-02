//! php-http on the PHP# suite's front controller, Zend/tests/sharp/HttpServer/Front.sharp, which sharp/bin/test compiles
//! before it runs these, over real HTTP/1.1, and over HTTPS on projects of their own. `PHP_HTTP` names the php-http
//! binary under test. Each request's `do` parameter names what the front controller does, and its scoped Visit writes
//! "disposed" to the log as the request's scope ends.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Once, OnceLock, mpsc};
use std::time::{Duration, Instant, UNIX_EPOCH};

use bytes::Bytes;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};

/// The problem details a failed request answers with status 500.
const PROBLEM_500: &str = r#"{"type":"https://tools.ietf.org/html/rfc9110#section-15.6.1","title":"An error occurred while processing your request.","status":500}"#;

/// The problem details a request past `request-timeout` answers with status 504.
const PROBLEM_504: &str =
    r#"{"type":"https://tools.ietf.org/html/rfc9110#section-15.6.5","title":"Gateway Timeout","status":504}"#;

/// A php-http process, stopped when the test ends, and the lines it wrote to standard output and stderr so far.
struct Server {
    child: Child,
    address: String,
    stdout: Arc<Mutex<Vec<String>>>,
    stderr: Arc<Mutex<String>>,
}

/// What a request got back.
#[derive(Debug)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
    bytes: Vec<u8>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(header, _)| header.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

impl Server {
    /// php-http on the suite's front controller.
    fn start() -> Self {
        Self::serving(Path::new(FRONT), &[])
    }

    /// php-http on the front controller `front`, with `variables` set, on a free port it binds itself, once it accepts
    /// connections: the address of the `Now listening on:` line, which comes within 30 s, the time a debug engine takes
    /// to start, after only what the apps it starts write to standard output.
    fn serving(front: &Path, variables: &[(&str, &str)]) -> Self {
        let binary = std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test");
        let child = Command::new(binary)
            .arg(front)
            .args(["--listen", "127.0.0.1:0"])
            .envs(variables.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("php-http starts");
        let mut server = Self { child, address: String::new(), stdout: Arc::default(), stderr: Arc::default() };
        let mut errors = BufReader::new(server.child.stderr.take().expect("php-http's standard error"));
        let written = Arc::clone(&server.stderr);
        std::thread::spawn(move || {
            let mut line = String::new();
            while errors.read_line(&mut line).is_ok_and(|read| read > 0) {
                written.lock().expect("the stderr buffer").push_str(&line);
                line.clear();
            }
        });
        let mut output = BufReader::new(server.child.stdout.take().expect("php-http's standard output"));
        let (sender, receiver) = mpsc::channel();
        let lines = Arc::clone(&server.stdout);
        std::thread::spawn(move || {
            let mut line = String::new();
            while output.read_line(&mut line).is_ok_and(|read| read > 0) {
                let line = std::mem::take(&mut line);
                let listening = line.starts_with("Now listening on: ").then(|| line.clone());
                lines.lock().expect("the stdout lines").push(line);
                if let Some(listening) = listening {
                    let _ = sender.send(listening);
                }
            }
        });
        let line = receiver.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|error| {
            let stderr = server.stderr.lock().expect("the stderr buffer").clone();
            // A start that hangs has printed nothing, so its threads' stacks are all that says where. macOS has
            // `sample` for them.
            let stacks = Command::new("sample").args([&server.child.id().to_string(), "3"]).output().map_or_else(
                |error| format!("no stacks: {error}"),
                |sample| String::from_utf8_lossy(&sample.stdout).into_owned(),
            );
            panic!("php-http printed its address within 30 s: {error}\n{stderr}\n{stacks}")
        });
        let url = line.trim_end().strip_prefix("Now listening on: ");
        let address = url.and_then(|url| url.split_once("://")).map(|(_, address)| address);
        server.address =
            address.unwrap_or_else(|| panic!("php-http's first line names its address: {line:?}")).to_owned();
        server
    }

    /// Whether php-http writes `text` to stderr within 10 s, polled each 10 ms.
    fn writes_to_stderr(&self, text: &str) -> bool {
        let ceiling = Instant::now() + Duration::from_secs(10);
        while Instant::now() < ceiling {
            if self.stderr.lock().expect("the stderr buffer").contains(text) {
                return true;
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
        false
    }

    /// The lines php-http wrote to standard output so far, each without its line break.
    fn output(&self) -> Vec<String> {
        self.stdout.lock().expect("the stdout lines").iter().map(|line| line.trim_end().to_owned()).collect()
    }

    /// One GET of `target` with `headers`, on a connection of its own.
    fn get(&self, target: &str, headers: &[(&str, &str)]) -> Reply {
        request(&mut self.connection(), "GET", target, headers, &[])
    }

    /// One POST of `body` as `content_type` to `target`, on a connection of its own.
    fn post(&self, target: &str, content_type: &str, body: &[u8]) -> Reply {
        request(&mut self.connection(), "POST", target, &[("Content-Type", content_type)], body)
    }

    /// GETs of each of `targets` in turn, on one connection, which one worker serves while it stays open.
    fn get_each(&self, targets: &[&str]) -> Vec<Reply> {
        let mut stream = self.connection();
        targets.iter().map(|target| request(&mut stream, "GET", target, &[], &[])).collect()
    }

    fn connection(&self) -> TcpStream {
        let stream = TcpStream::connect(&self.address).expect("php-http accepts the connection");
        stream.set_read_timeout(Some(Duration::from_secs(60))).expect("a read timeout");
        stream
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The suite's front controller, and the one whose app routes its requests.
const FRONT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Front.sharp");
const ROUTED: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Routed.sharp");

/// The server of `front` with `variables` that the tests with this starting state share, started by the first of them.
/// Those tests only send requests and read replies. It lives as long as the test binary, which ends it as it exits.
fn shared(front: &Path, variables: &[(&str, &str)]) -> &'static Server {
    static SERVERS: LazyLock<Mutex<HashMap<String, &'static OnceLock<Server>>>> = LazyLock::new(Default::default);
    let key = format!("{} {variables:?}", front.display());
    let server = *SERVERS.lock().expect("the shared servers").entry(key).or_insert_with(|| Box::leak(Box::default()));
    server.get_or_init(|| {
        let server = Server::serving(front, variables);
        at_exit().processes.push(server.child.id());
        server
    })
}

/// The shared server of the suite's front controller.
fn front() -> &'static Server {
    shared(Path::new(FRONT), &[])
}

/// The shared servers' processes, and the files and folders they serve from.
struct AtExit {
    processes: Vec<u32>,
    paths: Vec<PathBuf>,
}

/// What the test binary ends and removes as it exits, since no static is dropped.
fn at_exit() -> MutexGuard<'static, AtExit> {
    static AT_EXIT: Mutex<AtExit> = Mutex::new(AtExit { processes: Vec::new(), paths: Vec::new() });
    static REGISTERED: Once = Once::new();

    extern "C" fn end() {
        let Ok(mut left) = AT_EXIT.lock() else { return };
        for process in left.processes.drain(..).filter_map(|process| libc::pid_t::try_from(process).ok()) {
            // SAFETY: `process` is a child of this process that nothing else waits for, so its ID names it still.
            unsafe {
                libc::kill(process, libc::SIGKILL);
                libc::waitpid(process, std::ptr::null_mut(), 0);
            }
        }
        for path in left.paths.drain(..) {
            let _ = std::fs::remove_dir_all(&path).or_else(|_| std::fs::remove_file(&path));
        }
    }

    REGISTERED.call_once(|| {
        // SAFETY: `end` takes no argument and doesn't unwind.
        assert_eq!(unsafe { libc::atexit(end) }, 0, "the exit handler that ends the shared servers is registered");
    });
    AT_EXIT.lock().expect("what the test binary ends as it exits")
}

fn request(
    stream: &mut (impl Read + Write),
    method: &str,
    target: &str,
    headers: &[(&str, &str)],
    body: &[u8],
) -> Reply {
    let mut text = format!("{method} {target} HTTP/1.1\r\n");
    if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("host")) {
        text.push_str("Host: localhost\r\n");
    }
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() {
        text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    text.push_str("\r\n");
    stream.write_all(text.as_bytes()).expect("the request is sent");
    stream.write_all(body).expect("the request's body is sent");

    read_reply(&mut BufReader::new(stream))
}

/// The status line and the header lines of one reply.
fn read_head(reader: &mut impl BufRead) -> (u16, Vec<(String, String)>) {
    let mut line = String::new();
    reader.read_line(&mut line).expect("the status line arrives");
    let status = line
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("a status line, not {line:?}"));
    let mut headers = Vec::new();
    loop {
        line.clear();
        reader.read_line(&mut line).expect("a header line arrives");
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':').expect("a header line holds a colon");
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    (status, headers)
}

/// One reply: its head, then its body, by its `Content-Length`, by its chunks, or else up to the connection's end. A 1xx,
/// 204 or 304 reply has no body.
fn read_reply(reader: &mut impl BufRead) -> Reply {
    let (status, headers) = read_head(reader);
    let mut reply = Reply { status, headers, body: String::new(), bytes: Vec::new() };
    let mut body = Vec::new();
    let bodiless = (100..200).contains(&status) || status == 204 || status == 304;
    if bodiless {
        return reply;
    }
    if reply.header("transfer-encoding") == Some("chunked") {
        while let Some(chunk) = read_chunk(reader) {
            body.extend(chunk);
        }
    } else if let Some(length) = reply.header("content-length") {
        body.resize(length.parse().expect("Content-Length is a number"), 0);
        reader.read_exact(&mut body).expect("the body arrives");
    } else {
        reader.read_to_end(&mut body).expect("the body arrives up to the connection's end");
    }
    reply.body = String::from_utf8(body.clone()).unwrap_or_default();
    reply.bytes = body;
    reply
}

/// The next chunk of a chunked body, none at its last.
fn read_chunk(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = String::new();
    reader.read_line(&mut line).expect("a chunk's size line arrives");
    let size = usize::from_str_radix(line.trim_end(), 16).unwrap_or_else(|_| panic!("a chunk's size, not {line:?}"));
    if size == 0 {
        line.clear();
        reader.read_line(&mut line).expect("the chunked body's last line arrives");
        assert_eq!(line, "\r\n", "the chunked body ends with no trailer");
        return None;
    }
    let mut chunk = vec![0; size + 2];
    reader.read_exact(&mut chunk).expect("the chunk arrives");
    assert_eq!(&chunk[size..], b"\r\n", "a chunk ends its line");
    chunk.truncate(size);
    Some(chunk)
}

/// Writes `bytes` on a new connection, and gives back the connection's reader.
fn send(server: &Server, bytes: &[u8]) -> BufReader<TcpStream> {
    let mut stream = server.connection();
    stream.write_all(bytes).expect("the request is sent");
    BufReader::new(stream)
}

/// A FIFO in a folder of its own, which a `hold` or `finish` request reads until the test ends its hold.
struct Fifo {
    folder: PathBuf,
    path: PathBuf,
}

impl Fifo {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("php-http-fifo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).expect("the FIFO's folder");
        let path = folder.join("hold");
        assert!(Command::new("mkfifo").arg(&path).status().expect("mkfifo runs").success(), "{}", path.display());
        Self { folder, path }
    }

    /// Ends the hold of the request that reads the FIFO: opened for writing and closed, it gives that request's read
    /// its end. The open waits for the request to open the FIFO for reading, on a thread of its own, so a php-http that
    /// ended first leaves the test to fail on its reads instead of waiting on the open.
    fn release(&self) {
        let path = self.path.clone();
        std::thread::spawn(move || drop(std::fs::OpenOptions::new().write(true).open(path)));
    }
}

impl Drop for Fifo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A `hold` request on a new connection, read up to its `held` chunk, so it runs on a worker until `fifo` is released.
fn held(server: &Server, fifo: &Fifo) -> BufReader<TcpStream> {
    let head = format!("GET /?do=hold&fifo={} HTTP/1.1\r\nHost: localhost\r\n\r\n", fifo.path.display());
    let mut reader = send(server, head.as_bytes());
    let (status, _) = read_head(&mut reader);
    assert_eq!(status, 200);
    assert_eq!(read_chunk(&mut reader).as_deref(), Some(&b"held\n"[..]));
    reader
}

/// Whether the server closed the connection: the next read finds its end, or its reset when the server closed it with
/// bytes of the request still unread.
fn closed(reader: &mut BufReader<TcpStream>) -> bool {
    match reader.read(&mut [0; 1]) {
        Ok(read) => read == 0,
        Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
    }
}

/// The folder of the PHP# package a release installs in vendor/heyjordanparker/php-sharp-composer.
const LIBRARY: &str = "vendor/heyjordanparker/php-sharp-composer";

/// An application of a test's own in the system's temporary folder, removed when the test ends, as
/// Zend/tests/sharp/program.inc's program_project writes one: the PHP# package as a release installs it, its sources and
/// the compiled files sharp/bin/build-mago compiles into sharp/composer/.sharp, a Composer loader serving `App\` from
/// app/, and the test's files. `TEST_SHARP_EXECUTABLE` names the mago that compiles it.
struct Project {
    root: PathBuf,
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("php-http-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("the project's folder");
        let project = Self { root: root.canonicalize().expect("the project's folder") };
        let package = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sharp/composer"));
        for folder in ["library", ".sharp/objects", ".sharp/generations"] {
            copy_folder(&package.join(folder), &project.root.join(LIBRARY).join(folder));
        }
        for file in [".sharp/library.codex", "autoload.php", "native.php"] {
            std::fs::copy(package.join(file), project.root.join(LIBRARY).join(file)).expect("the package's file");
        }
        project.write(&format!("{LIBRARY}/composer.json"), r#"{"name": "heyjordanparker/php-sharp-composer"}"#);
        project.write("composer.json", "{\"type\": \"project\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n");
        project.write("vendor/composer/autoload_sharp.php", "<?php return [];");
        project.write("vendor/composer/autoload_sharp_exports.php", "<?php\n\ndeclare(strict_types=1);\n");
        // A dev version names no release, so mago compiles against it.
        project.write(
            "vendor/composer/installed.json",
            r#"{"packages": [{"name": "heyjordanparker/php-sharp-composer", "version": "9.9.x-dev"}]}"#,
        );
        project.write(
            "vendor/composer/autoload_psr4.php",
            "<?php\n\nreturn [\n    'App\\\\' => [dirname(__DIR__, 2) . '/app'],\n    \
             'Sharp\\\\' => [dirname(__DIR__) . '/heyjordanparker/php-sharp-composer/library/Sharp'],\n];\n",
        );
        // Composer's loader as the PHP# package's autoload.php reads it, and the version Composer reports the package at.
        project.write("vendor/composer/autoload_real.php", COMPOSER_LOADER);
        project.write(
            "vendor/autoload.php",
            "<?php\n\nrequire_once __DIR__ . '/composer/autoload_real.php';\n\
             require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
        );
        for (path, contents) in files {
            project.write(path, contents);
        }
        project.compile();
        project
    }

    /// Writes the project's `composer.json` with `server`, lines of `key = value` and an optional
    /// `[server.certificate]` table, as its `extra.sharp.server`.
    fn server(&self, server: &str) {
        let mut settings = serde_json::Map::new();
        let mut certificate = serde_json::Map::new();
        let mut in_certificate = false;
        for line in server.lines().map(str::trim).filter(|line| !line.is_empty()) {
            if line == "[server.certificate]" {
                in_certificate = true;
                continue;
            }
            let (key, value) = line.split_once(" = ").expect("a `key = value` line");
            let value = serde_json::from_str(value).expect("a JSON value");
            let table = if in_certificate { &mut certificate } else { &mut settings };
            table.insert(key.to_owned(), value);
        }
        if !certificate.is_empty() {
            settings.insert("certificate".to_owned(), serde_json::Value::Object(certificate));
        }
        let manifest = serde_json::json!({
            "type": "project",
            "autoload": {"psr-4": {"App\\": "app/"}},
            "extra": {"sharp": {"server": settings}},
        });
        self.write("composer.json", &manifest.to_string());
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().expect("a file's folder")).expect("the file's folder");
        std::fs::write(path, contents).expect("the file is written");
    }

    /// `mago compile` of the project, which succeeds.
    fn compile(&self) {
        let output = self.mago_compile();
        assert!(
            output.status.success(),
            "mago compile succeeds: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// `mago compile` of the project, which refuses a file.
    fn compile_refused(&self) {
        let output = self.mago_compile();
        assert_eq!(
            output.status.code(),
            Some(1),
            "mago compile refuses a file: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn mago_compile(&self) -> std::process::Output {
        let mago = std::env::var("TEST_SHARP_EXECUTABLE").expect("TEST_SHARP_EXECUTABLE names the mago that compiles");
        Command::new(mago)
            .args(["--no-version-check", "--colors", "never", "--workspace"])
            .arg(&self.root)
            .arg("build")
            .output()
            .expect("mago runs")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Copies each file under `from` to the same path under `to`, through the links it holds.
fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("the copy's folder");
    for entry in std::fs::read_dir(from).expect("the folder is read") {
        let path = entry.expect("a folder entry").path();
        let target = to.join(path.file_name().expect("an entry's name"));
        if std::fs::metadata(&path).expect("an entry's metadata").is_dir() {
            copy_folder(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("the file is copied");
        }
    }
}

const COMPOSER_LOADER: &str = r"<?php

namespace Composer\Autoload {
    final class ClassLoader
    {
        private static array $loaders = [];

        private function __construct(private array $prefixes)
        {
        }

        public static function register(string $vendor): void
        {
            self::$loaders[$vendor] = new self(require __DIR__ . '/autoload_psr4.php');
        }

        public static function getRegisteredLoaders(): array
        {
            return self::$loaders;
        }

        public function isClassMapAuthoritative(): bool
        {
            return false;
        }

        public function getPrefixesPsr4(): array
        {
            return $this->prefixes;
        }

        public function getFallbackDirsPsr4(): array
        {
            return [];
        }
    }
}

namespace Composer {
    final class InstalledVersions
    {
        public static function isInstalled(string $packageName): bool
        {
            return $packageName === 'heyjordanparker/php-sharp-composer';
        }

        public static function getPrettyVersion(string $packageName): string
        {
            return '9.9.x-dev';
        }
    }
}

namespace {
    Composer\Autoload\ClassLoader::register(dirname(__DIR__));
}
";

/// The interface the greeting projects' front controller implements, so its file loads this one.
const HOME: &str = "namespace App;\n\npublic class Home : Greets\n{\n    public string greeting() => \"Hello from Home\";\n\n    public void main() { }\n}\n";

const GREETS: &str = "namespace App;\n\ninternal interface Greets\n{\n    string greeting();\n}\n";

/// A front controller that answers each request with `greeting`.
fn greeting_index(greeting: &str) -> String {
    format!(
        "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web : Greets\n{{\n    \
         public string greeting() => \"{greeting}\";\n\n    \
         public void main(HttpContext context)\n    {{\n        context.response.write(this.greeting());\n    }}\n}}\n"
    )
}

/// What `poll` gives once `done` holds of it, polled each 100 ms within 2 s, or what it gave last.
fn within_two_seconds<T>(mut poll: impl FnMut() -> T, done: impl Fn(&T) -> bool) -> T {
    let ceiling = Instant::now() + Duration::from_secs(2);
    let mut polled = poll();
    while Instant::now() < ceiling && !done(&polled) {
        // A thread a poll starts unparks this one as it ends, so it parks until the next poll's time comes.
        let next = Instant::now() + Duration::from_millis(100);
        while let Some(left) = next.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
            std::thread::park_timeout(left);
        }
        polled = poll();
    }
    polled
}

#[test]
fn a_worker_that_cannot_start_answers_500_and_serves_after_a_good_compile() {
    let project = Project::new("cannot-start", &[("app/Greets.sharp", GREETS), ("app/Home.sharp", HOME)]);
    // The front controller is written after the last compile, so the build holds no compiled file of it.
    project.write("app/Web.sharp", &greeting_index("Hello from Index"));
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let refused = server.get("/", &[]);
    project.compile();
    let served = within_two_seconds(|| server.get("/", &[]), |served| served.status == 200);

    assert_eq!((refused.status, refused.body.as_str()), (500, PROBLEM_500));
    assert_eq!((served.status, served.body.as_str()), (200, "Hello from Index"));
}

/// Each worker builds its app's singletons as the app starts, so a singleton whose binding throws stops php-http with
/// the error before it listens.
#[test]
fn a_singleton_that_fails_to_build_stops_php_http_before_it_listens() {
    let failing = "namespace App;\n\npublic class Failing\n{\n    \
                   public static Failing make()\n    {\n        throw new IOException(\"the service failed to build\");\n    }\n}\n";
    let web = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
               public Web(Failing failing) { }\n\n    \
               public void main(HttpContext context)\n    {\n        context.response.write(\"served\");\n    }\n}\n";
    let project = Project::new(
        "failing-singleton",
        &[
            ("app/Module.sharp", "namespace App;\n\nmodule\n{\n    singleton Failing = Failing.make();\n}\n"),
            ("app/Failing.sharp", failing),
            ("app/Web.sharp", web),
        ],
    );
    let binary = std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test");
    let ended = Command::new(binary)
        .arg(project.root.join("app/Web.sharp"))
        .args(["--listen", "127.0.0.1:0"])
        .output()
        .expect("php-http runs");
    let stdout = String::from_utf8_lossy(&ended.stdout);
    let stderr = String::from_utf8_lossy(&ended.stderr);

    assert!(!ended.status.success(), "{stdout}");
    assert!(!stdout.contains("Now listening on:"), "{stdout}");
    assert!(
        stderr.contains("The singleton App\\Failing can't be built, so the app can't start: Sharp\\IOException: the service failed to build"),
        "{stderr}"
    );
}

/// The PHP functions a slow app's singleton calls.
const SLOW_PHP: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
                        [Import(\"file_put_contents\")]\n    internal static int|bool put(string file, string data);\n\n    \
                        [Import(\"usleep\")]\n    internal static void pause(int microseconds);\n}\n";

/// The module of a slow app, which binds its one singleton.
const SLOW_MODULE: &str = "namespace App;\n\nmodule\n{\n    singleton Slow = Slow.make();\n}\n";

/// A slow app's front controller, which answers with its singleton's answer.
const SLOW_INDEX: &str = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
                          public Web(private Slow slow) { }\n\n    \
                          public void main(HttpContext context)\n    {\n        \
                          context.response.write(this.slow.answer);\n    }\n}\n";

/// A singleton that builds in 0.2 s, then writes `line` to standard output, and answers `answer`.
fn slow_singleton(line: &str, answer: &str) -> String {
    format!(
        "namespace App;\n\npublic class Slow\n{{\n    public Slow(internal string answer {{ get; }}) {{ }}\n\n    \
         public static Slow make()\n    {{\n        Php.pause(200000);\n        \
         Php.put(\"php://stdout\", \"{line}\\n\");\n\n        return new Slow(\"{answer}\");\n    }}\n}}\n"
    )
}

/// A project whose app's singleton builds in 0.2 s, writes `built` to standard output, and answers `generation 1`.
fn slow_project(name: &str) -> Project {
    Project::new(
        name,
        &[
            ("app/Php.sharp", SLOW_PHP),
            ("app/Module.sharp", SLOW_MODULE),
            ("app/Slow.sharp", &slow_singleton("built", "generation 1")),
            ("app/Web.sharp", SLOW_INDEX),
        ],
    )
}

/// The threads php-http runs PHP on: one per CPU, and one more.
fn worker_threads() -> usize {
    std::thread::available_parallelism().map_or(1, std::num::NonZero::get) + 1
}

/// Spec section 27: each worker builds its app before php-http says it is listening, so a request sent as soon as
/// `Now listening on:` prints waits for no build.
#[test]
fn a_worker_builds_its_app_before_php_http_says_it_is_listening() {
    let project = slow_project("built-before-listening");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let listening = server.output().len() - 1;

    let served = server.get("/", &[]);
    let output = server.output();

    assert_eq!((served.status, served.body.as_str()), (200, "generation 1"));
    assert_eq!(output[..listening], vec!["built"; worker_threads()], "{output:?}");
    assert_eq!(output[listening + 1..], Vec::<String>::new(), "{output:?}");
}

/// Spec section 33: each worker builds the singletons its front controller reaches before php-http says it is
/// listening, through a transient service too, so the singleton's line prints before `Now listening on:` with no
/// request.
#[test]
fn a_worker_builds_a_singleton_its_front_controller_reaches_through_a_transient_before_it_listens() {
    let boot = "namespace App;\n\npublic class Boot\n{\n    public Boot(Slow slow) { }\n}\n";
    let web = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
               public Web(Boot boot) { }\n\n    \
               public void main(HttpContext context)\n    {\n        context.response.write(\"served\");\n    }\n}\n";
    let module = "namespace App;\n\nmodule\n{\n    singleton Slow = Slow.make();\n    \
                  transient Boot(Slow slow) = new Boot(slow);\n}\n";
    let project = Project::new(
        "singleton-through-a-transient",
        &[
            ("app/Php.sharp", SLOW_PHP),
            ("app/Module.sharp", module),
            ("app/Slow.sharp", &slow_singleton("built", "unused")),
            ("app/Boot.sharp", boot),
            ("app/Web.sharp", web),
        ],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let output = server.output();
    let listening = output.len() - 1;

    assert_eq!(output[..listening], vec!["built"; worker_threads()], "{output:?}");
}

/// Spec section 32: a host builds every singleton its front controller reaches when it starts. A courier the front
/// controller takes, whose build throws, stops php-http before it says it is listening, and its error names the
/// singleton and the `ArgumentException`.
#[test]
fn a_singleton_that_cannot_be_built_stops_php_http_before_it_listens() {
    let project = Project::new(
        "singleton-fails-to-start",
        &[
            (
                "app/Module.sharp",
                "namespace App;\n\nimport App.Delivery.Courier;\n\nmodule\n{\n    \
                 singleton Courier = Courier.read();\n}\n",
            ),
            (
                "app/Delivery/Courier.sharp",
                "namespace App.Delivery;\n\npublic class Courier\n{\n    public static Courier read()\n    {\n        \
                 throw new ArgumentException(\"Courier: the courier level is not set\");\n    }\n}\n",
            ),
            (
                "app/Web.sharp",
                "namespace App;\n\nimport App.Delivery.Courier;\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
                 public Web(Courier courier) { }\n\n    \
                 public void main(HttpContext context)\n    {\n        context.response.write(\"served\");\n    }\n}\n",
            ),
        ],
    );

    let printed = stops_before_listening(&project.root.join("app/Web.sharp"), &[]);

    assert!(printed.contains("The singleton") && printed.contains("ArgumentException"), "{printed}");
}

/// Reads `stream` to its end on a thread of its own.
fn drain(mut stream: impl std::io::Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).expect("php-http's stream");
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// php-http on the front controller `front`, with `variables` set, which exits within 30 s before it says it is
/// listening: what it printed to standard output and standard error.
fn stops_before_listening(front: &Path, variables: &[(&str, &str)]) -> String {
    let binary = std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test");
    let mut child = Command::new(binary)
        .arg(front)
        .args(["--listen", "127.0.0.1:0"])
        .envs(variables.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("php-http starts");
    // Both streams are read while php-http runs: a pipe can hold less than a failed start prints, as one of a user who
    // already holds many does, and php-http then waits in its write.
    let out = drain(child.stdout.take().expect("piped stdout"));
    let err = drain(child.stderr.take().expect("piped stderr"));
    let ceiling = Instant::now() + Duration::from_secs(30);
    while child.try_wait().expect("php-http's status").is_none() && Instant::now() < ceiling {
        std::thread::park_timeout(Duration::from_millis(50));
    }
    let stopped = child.try_wait().expect("php-http's status").is_some();
    if !stopped {
        child.kill().expect("php-http stops");
    }
    let status = child.wait().expect("php-http's status");
    let printed = format!("{}{}", out.join().expect("php-http's output"), err.join().expect("php-http's errors"));

    assert!(stopped, "php-http still runs 30 s after it started: {printed}");
    assert!(!status.success(), "{printed}");
    assert!(!printed.contains("Now listening on"), "{printed}");

    printed
}

/// Spec section 27: a compile's new generation gets workers of its own, each of which builds its app before a request
/// reaches it: by the first reply from generation 2, every one of its workers has written `built 2`. A request that
/// reaches generation 1 meanwhile is served by it.
#[test]
fn a_new_generation_is_built_before_a_request_reaches_it() {
    let project = slow_project("new-generation");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    project.write("app/Slow.sharp", &slow_singleton("built 2", "generation 2"));
    project.compile();
    let served = within_two_seconds(|| server.get("/", &[]), |reply| reply.body == "generation 2");
    let built = server.output().iter().filter(|line| *line == "built 2").count();

    assert_eq!((served.status, served.body.as_str()), (200, "generation 2"));
    assert_eq!(built, worker_threads(), "{:?}", server.output());
}

/// A connection that generation 1 accepted gets its answer from generation 1 even when its request arrives after
/// generation 2 took every new connection, and then closes.
#[test]
fn a_connection_accepted_before_a_new_generation_gets_its_answer() {
    let project = slow_project("accepted-before");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let mut stream = server.connection();

    project.write("app/Slow.sharp", &slow_singleton("built 2", "generation 2"));
    project.compile();
    let built = within_two_seconds(
        || server.output().iter().filter(|line| *line == "built 2").count(),
        |built| *built == worker_threads(),
    );
    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("the request is sent");
    let mut reader = BufReader::new(stream);
    let served = read_reply(&mut reader);

    assert_eq!(built, worker_threads(), "{:?}", server.output());
    assert_eq!((served.status, served.body.as_str()), (200, "generation 1"));
    assert!(closed(&mut reader), "the connection stays open");
}

/// Plain PHP that returns one large array, as a framework's cached configuration does.
fn cached_array(save: usize) -> String {
    let mut text = String::from("<?php\n\nreturn [\n");
    for field in 0..20000 {
        text.push_str(&format!(
            "    'field-{field}-{save}' => ['name' => 'field {field}', 'rules' => ['required']],\n"
        ));
    }
    text.push_str("];\n");
    text
}

/// php-http on a 32 MB opcache, over a front controller that answers `<save> <process> <restart pending>`, compiled
/// with `server`, its `extra.sharp.server`. Each [`save`] rewrites a large plain PHP file, so opcache holds each old
/// copy until it restarts, which it can't while a worker keeps its request open.
fn full_opcache(name: &str, server: &str) -> (Project, Server) {
    let probe = "<?php\n\nnamespace App;\n\nfinal class Probe\n{\n    public static function state(): string\n    {\n        \
                 require __DIR__ . '/../cache.php';\n        $status = opcache_get_status(false);\n\n        \
                 return getmypid() . ' ' . (int) $status['restart_pending'];\n    }\n}\n";
    let project = Project::new(name, &[("app/Probe.php", probe), ("app/Web.sharp", &answering_save(0))]);
    project.write("cache.php", &cached_array(0));
    project.write(
        "vendor/autoload.php",
        "<?php\n\nrequire_once dirname(__DIR__) . '/app/Probe.php';\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    project.write(
        "ini/opcache.ini",
        "opcache.enable_cli=1\nopcache.memory_consumption=32\nopcache.file_update_protection=0\nopcache.jit=disable\n",
    );
    project.server(server);
    project.compile();
    let ini = project.root.join("ini");
    let server = Server::serving(
        &project.root.join("app/Web.sharp"),
        &[("PHP_INI_SCAN_DIR", ini.to_str().expect("a UTF-8 path"))],
    );
    (project, server)
}

fn answering_save(number: usize) -> String {
    format!(
        "namespace App;\n\nimport Sharp.Net.HttpContext;\n\nextern Probe uses any;\n\npublic class Web\n{{\n    \
         public void main(HttpContext context)\n    {{\n        context.response.write(`{number} ${{Probe.state()}}`);\n    \
         }}\n}}\n"
    )
}

/// Makes save `number` of a [`full_opcache`] project, and returns the body that serves it, within 2 s.
fn save(project: &Project, server: &Server, number: usize) -> String {
    project.write("cache.php", &cached_array(number));
    let modified = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + number as u64);
    std::fs::File::options()
        .write(true)
        .open(project.root.join("cache.php"))
        .and_then(|file| file.set_modified(modified))
        .expect("the file's time");
    project.write("app/Web.sharp", &answering_save(number));
    project.compile();
    let served = within_two_seconds(
        || server.get("/", &[]),
        |reply| reply.status != 200 || reply.body.starts_with(&format!("{number} ")),
    );
    assert_eq!(served.status, 200, "save {number}: {}", server.stderr.lock().expect("the stderr buffer"));
    assert!(served.body.starts_with(&format!("{number} ")), "save {number}: {}", served.body);
    served.body
}

/// The process a [`full_opcache`] project's `body` names.
fn process(body: &str) -> String {
    body.split(' ').nth(1).expect("the process").to_owned()
}

/// php-http moves to a new process when opcache is full, so opcache takes files again, and each request meanwhile is
/// answered.
#[test]
fn saves_that_fill_opcache_move_the_server_to_a_new_process() {
    let (project, server) = full_opcache("full-opcache", "");
    let mut last = server.get("/", &[]).body;
    let mut processes = vec![process(&last)];

    for number in 1..=12 {
        last = save(&project, &server, number);
        if !processes.contains(&process(&last)) {
            processes.push(process(&last));
        }
    }

    assert!(processes.len() > 1, "one process served all 12 saves: {last}");
    // The requests after the last switch can fill opcache, which the next save moves from.
    project.write("app/Web.sharp", &answering_save(13));
    project.compile();
    let moved = within_two_seconds(|| server.get("/", &[]).body, |body| body.ends_with(" 0"));
    assert!(moved.ends_with(" 0"), "opcache waits for its restart: {moved}");
}

/// A connection that sends half a request's head keeps the process the server moves from draining. Each save is served
/// all the same, the move of the process that took its place included.
#[test]
fn a_save_while_a_request_holds_the_old_process_is_served() {
    let (project, server) = full_opcache("held-opcache", "request-headers-timeout = 300\nshutdown-timeout = 300\n");
    let _held = send(&server, b"GET / HTTP/1.1\r\nHost: localhost\r\n");
    let mut processes = vec![process(&server.get("/", &[]).body)];
    let mut number = 0;

    while processes.len() < 3 {
        number += 1;
        assert!(number <= 30, "30 saves moved the server {} times", processes.len() - 1);
        let body = save(&project, &server, number);
        if !processes.contains(&process(&body)) {
            processes.push(process(&body));
        }
    }
    save(&project, &server, number + 1);
}

/// Plain PHP that installs an exception handler, which writes its line to stderr, then throws while the project's
/// `failing` file exists, as a framework's bootstrapper does on each boot.
const BOOT: &str = r"<?php

namespace App;

final class Boot
{
    public static function make(): int
    {
        set_exception_handler(static function (\Throwable $e): void {
            file_put_contents('php://stderr', '[boot] the handler runs: ' . $e->getMessage() . PHP_EOL);
        });
        if (file_exists(dirname(__DIR__) . '/failing')) {
            throw new \RuntimeException('boot failed');
        }
        return 1;
    }
}
";

/// A singleton built from what `Boot::make` returns.
const BOOTED: &str = "namespace App;\n\nextern Boot uses any;\n\ninternal class Booted\n{\n    \
                      internal int value { get; }\n\n    internal Booted(int value)\n    {\n        this.value = value;\n    }\n\n    \
                      internal static Booted make()\n    {\n        return new Booted(Boot.make());\n    }\n}\n";

const BOOTED_MODULE: &str = "namespace App;\n\nmodule\n{\n    transient Booted = Booted.make();\n}\n";

/// A front controller that answers `booted <value> <build>`.
fn booted_index(build: &str) -> String {
    format!(
        "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public Web(private Booted booted) {{ }}\n\n    \
         public void main(HttpContext context)\n    {{\n        \
         context.response.write(`booted ${{this.booted.value}} {build}`);\n    }}\n}}\n"
    )
}

/// A build whose service binding installs an exception handler and then throws fails as a build: the handler reports
/// the throw, each request answers 500, and php-http serves again once a good compile lands.
#[test]
fn a_service_build_that_installs_a_handler_and_throws_answers_500_and_serves_after_a_good_compile() {
    let project = Project::new(
        "handler-throws",
        &[
            ("app/Boot.php", BOOT),
            ("app/Booted.sharp", BOOTED),
            ("app/Module.sharp", BOOTED_MODULE),
            ("app/Web.sharp", &booted_index("good")),
        ],
    );
    // The test projects' Composer loader serves only compiled PHP# classes, so app/Boot.php loads through a loader of
    // its own, as Composer's PSR-4 loader would load it.
    project.write(
        "vendor/autoload.php",
        "<?php\n\nspl_autoload_register(static function (string $class): void {\n    \
         $file = dirname(__DIR__) . '/app/' . substr($class, 4) . '.php';\n    \
         if (str_starts_with($class, 'App\\\\') && is_file($file)) {\n        require $file;\n    }\n});\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let good = server.get("/", &[]);
    project.write("failing", "");
    project.write("app/Web.sharp", &booted_index("throwing"));
    project.compile();
    let throwing = within_two_seconds(|| server.get("/", &[]), |throwing| throwing.status == 500);
    let handled = server.writes_to_stderr("[boot] the handler runs: boot failed");
    std::fs::remove_file(project.root.join("failing")).expect("the failing file is removed");
    project.write("app/Web.sharp", &booted_index("fixed"));
    project.compile();
    let fixed = within_two_seconds(|| server.get("/", &[]), |fixed| fixed.body == "booted 1 fixed");

    assert_eq!(
        (good.status, good.body.as_str()),
        (200, "booted 1 good"),
        "{}",
        server.stderr.lock().expect("the stderr buffer")
    );
    assert_eq!((throwing.status, throwing.body.as_str()), (500, PROBLEM_500));
    assert!(handled, "{}", server.stderr.lock().expect("the stderr buffer"));
    assert_eq!((fixed.status, fixed.body.as_str()), (200, "booted 1 fixed"));
}

/// The PHP functions the front controller of `project_serving_with` calls.
const PHP: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
                   [Import(\"set_time_limit\")]\n    internal static bool limit(int seconds);\n\n    \
                   [Import(\"microtime\")]\n    internal static string|float now(bool asFloat);\n}\n";

/// A front controller that answers "Hello". With `?spin` it loops 5 s first, and with `?limit` it calls
/// `set_time_limit(1)` and loops 2 s, then answers what the call returned.
const SPINNING: &str = r#"namespace App;

import Sharp.Interop.PhpGlobals;
import Sharp.Interop.Superglobal;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private PhpGlobals globals) { }

    public void main(HttpContext context)
    {
        if (this.globals.read(Superglobal.Get, "limit") is string) {
            const limited = Php.limit(1) ? "true" : "false";
            this.spin(2.0);
            context.response.write(`set_time_limit ${limited}`);
        } else {
            if (this.globals.read(Superglobal.Get, "spin") is string) {
                this.spin(5.0);
            }
            context.response.write("Hello");
        }
    }

    // Loops until `seconds` of wall time passed.
    private void spin(float seconds)
    {
        const start = this.now();
        let elapsed = 0.0;
        while (elapsed < seconds) {
            elapsed = this.now() - start;
        }
    }

    private float now() => Php.now(true) is float time ? time : 0.0;
}
"#;

/// A project whose front controller is SPINNING, compiled with `server`, its `extra.sharp.server`.
fn project_serving_with(name: &str, server: &str) -> Project {
    let project = Project::new(name, &[("app/Php.sharp", PHP), ("app/Web.sharp", SPINNING)]);
    project.server(server);
    project.compile();
    project
}

/// A project whose front controller's `main` runs `statement`, compiled with `server`, its
/// `extra.sharp.server`.
fn project_running(name: &str, statement: &str, server: &str) -> Project {
    let index = format!(
        "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public void main(HttpContext context)\n    {{\n        {statement}\n    }}\n}}\n"
    );
    let project = Project::new(name, &[("app/Web.sharp", &index)]);
    project.server(server);
    project.compile();
    project
}

/// The test certificate, for 127.0.0.1 and localhost until 2126, and its key.
const CERTIFICATE: &str = include_str!("fixtures/site.pem");
const KEY: &str = include_str!("fixtures/site.key");

/// A project whose front controller's `main` runs `statement`, served over HTTPS with the test certificate, which its
/// `[server.certificate]` names by paths relative to the project.
fn https_project(name: &str, statement: &str) -> Project {
    https_project_with(name, statement, "")
}

/// https_project with `limits`, keys of its `extra.sharp.server`, set beside its certificate.
fn https_project_with(name: &str, statement: &str, limits: &str) -> Project {
    let project = project_running(
        name,
        statement,
        &format!("{limits}\n[server.certificate]\npath = \"certs/site.pem\"\nkey-path = \"certs/site.key\"\n"),
    );
    project.write("certs/site.pem", CERTIFICATE);
    project.write("certs/site.key", KEY);
    project
}

/// The shared server of an HTTPS project whose `main` runs `statement`, which `project` holds for the test binary.
fn shared_https(project: &'static LazyLock<Project>) -> &'static Server {
    shared(&project.root.join("app/Web.sharp"), &[])
}

/// An HTTPS project for a shared server, removed as the test binary exits.
fn kept_https_project(name: &str, statement: &str) -> Project {
    let project = https_project(name, statement);
    at_exit().paths.push(project.root.clone());
    project
}

/// The shared HTTPS server that answers `Hello`.
fn https_hello() -> &'static Server {
    static PROJECT: LazyLock<Project> =
        LazyLock::new(|| kept_https_project("https-hello", "context.response.write(\"Hello\");"));
    shared_https(&PROJECT)
}

/// The shared HTTPS server that answers each request's url.
fn https_url() -> &'static Server {
    static PROJECT: LazyLock<Project> =
        LazyLock::new(|| kept_https_project("https-url", "context.response.write(context.request.url);"));
    shared_https(&PROJECT)
}

/// A TLS client configuration that trusts the test certificate alone and offers `protocols` by ALPN.
fn tls_client_config(protocols: &[&[u8]]) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_slice_iter(CERTIFICATE.as_bytes()) {
        roots.add(certificate.expect("the test certificate")).expect("the test certificate is trusted");
    }
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("TLS 1.2 and 1.3")
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = protocols.iter().map(|protocol| protocol.to_vec()).collect();
    Arc::new(config)
}

/// A TLS connection to `server` that trusts the test certificate alone, for 127.0.0.1, and offers HTTP/1.1 alone.
fn tls_connection(server: &Server) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let name = ServerName::try_from("127.0.0.1").expect("an IP address");
    let client = rustls::ClientConnection::new(tls_client_config(&[b"http/1.1"]), name).expect("a TLS client");
    rustls::StreamOwned::new(client, server.connection())
}

fn http2_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime")
}

/// An HTTP/2 connection over TLS to `server`, which offers ALPN `h2` then `http/1.1` and trusts the test certificate
/// alone, once php-http has chosen `h2`: the client that sends requests, and the connection, which runs its frames and
/// ends with the server's GOAWAY.
async fn http2_connect(
    server: &Server,
) -> (h2::client::SendRequest<Bytes>, h2::client::Connection<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>) {
    let stream = tokio::net::TcpStream::connect(&server.address).await.expect("php-http accepts the connection");
    let name = ServerName::try_from("127.0.0.1").expect("an IP address");
    let connector = tokio_rustls::TlsConnector::from(tls_client_config(&[b"h2", b"http/1.1"]));
    let tls = connector.connect(name, stream).await.expect("the TLS handshake completes");
    assert_eq!(tls.get_ref().1.alpn_protocol(), Some(&b"h2"[..]), "php-http chose h2 by ALPN");
    h2::client::handshake(tls).await.expect("the HTTP/2 handshake completes")
}

/// An HTTP/2 client over TLS to `server`, whose connection runs on its own task.
async fn http2_client(server: &Server) -> h2::client::SendRequest<Bytes> {
    let (client, connection) = http2_connect(server).await;
    tokio::spawn(connection);
    client
}

/// One request on an HTTP/2 `client`, its `body` sent in the frames the stream's window grants, and its response once
/// its head arrives. A body the server stopped reading, as it does after a refusal, is sent no further.
async fn http2_send(
    client: &h2::client::SendRequest<Bytes>,
    method: &str,
    target: &str,
    body: &[u8],
) -> http::Response<h2::RecvStream> {
    let mut builder = http::Request::builder().method(method).uri(format!("https://localhost{target}"));
    if !body.is_empty() {
        builder = builder.header("content-length", body.len());
    }
    let request = builder.body(()).expect("a request");
    let mut ready = client.clone().ready().await.expect("the connection takes a stream");
    let (response, mut stream) = ready.send_request(request, body.is_empty()).expect("the request is sent");
    let mut remaining = Bytes::copy_from_slice(body);
    while !remaining.is_empty() {
        stream.reserve_capacity(remaining.len());
        let Some(Ok(granted)) = std::future::poll_fn(|context| stream.poll_capacity(context)).await else { break };
        let chunk = remaining.split_to(granted.min(remaining.len()));
        if stream.send_data(chunk, remaining.is_empty()).is_err() {
            break;
        }
    }
    response.await.expect("a response")
}

/// What a response's body holds, read to its end, each frame's window released once read.
async fn http2_body(response: http::Response<h2::RecvStream>) -> Vec<u8> {
    let mut body = response.into_body();
    let mut bytes = Vec::new();
    while let Some(data) = body.data().await {
        let data = data.expect("a data frame");
        body.flow_control().release_capacity(data.len()).expect("the window is released");
        bytes.extend_from_slice(&data);
    }
    bytes
}

#[test]
fn an_https_request_is_served_with_the_configured_certificate() {
    let server = https_hello();

    let reply = request(&mut tls_connection(&server), "GET", "/", &[], &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "Hello"));
}

/// Spec section 27: over HTTPS, the url of the request's `HttpContext` names the https scheme.
#[test]
fn an_https_requests_url_has_the_https_scheme() {
    let server = https_url();

    let reply = request(&mut tls_connection(&server), "GET", "/orders?id=7", &[], &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "https://localhost/orders?id=7"));
}

/// The client address a request's handler sees, for a request from this machine, which php-http's peers are, sent with
/// `forwarded` as its `X-Forwarded-For`, on a server whose `extra.sharp.server` is `server`.
fn client_address(name: &str, server: &str, forwarded: &str) -> String {
    let project = project_running(name, "context.response.write(context.request.remoteAddress);", server);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let reply = server.get("/", &[("X-Forwarded-For", forwarded)]);
    assert_eq!(reply.status, 200);
    reply.body
}

/// ASP.NET Core's `ForwardedHeadersOptions`: a request from a known proxy takes `X-Forwarded-For`'s last address as its
/// client's, and a proxy php-http names takes the place of the default loopback ones.
#[test]
fn a_request_from_a_known_proxy_has_the_client_address_x_forwarded_for_names() {
    let named = client_address("proxy-named", "known-proxies = [\"127.0.0.1\"]\n", "203.0.113.7");
    let by_default = client_address("proxy-default", "", "203.0.113.7");
    let by_network =
        client_address("proxy-network", "known-proxies = []\nknown-networks = [\"127.0.0.0/8\"]\n", "203.0.113.7");

    assert_eq!(
        (named.as_str(), by_default.as_str(), by_network.as_str()),
        ("203.0.113.7", "203.0.113.7", "203.0.113.7")
    );
}

#[test]
fn a_request_from_a_peer_that_is_no_known_proxy_keeps_its_own_address() {
    let unknown = client_address("proxy-unknown", "known-proxies = [\"10.0.0.5\"]\n", "203.0.113.7");
    let none = client_address("proxy-none", "known-proxies = []\n", "203.0.113.7");

    assert_eq!((unknown.as_str(), none.as_str()), ("127.0.0.1", "127.0.0.1"));
}

#[test]
fn a_forwarded_address_that_is_malformed_leaves_the_peers_address() {
    assert_eq!(client_address("proxy-malformed", "", "not-an-address"), "127.0.0.1");
}

/// `forward-limit` counts each entry php-http applies, each known proxy it passes over costing one.
#[test]
fn forward_limit_counts_the_known_proxies_a_request_passes_over() {
    let proxies = "known-proxies = [\"127.0.0.1\", \"10.0.0.5\"]\n";
    let forwarded = "203.0.113.7, 10.0.0.5";
    let one = client_address("limit-one", proxies, forwarded);
    let two = client_address("limit-two", &format!("{proxies}forward-limit = 2\n"), forwarded);

    assert_eq!((one.as_str(), two.as_str()), ("10.0.0.5", "203.0.113.7"));
}

#[test]
fn a_request_from_a_known_proxy_has_the_scheme_x_forwarded_proto_names() {
    let project = project_running("proxy-proto", "context.response.write(context.request.url);", "");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let unknown = project_running(
        "proxy-proto-unknown",
        "context.response.write(context.request.url);",
        "known-proxies = [\"10.0.0.5\"]\n",
    );
    let other = Server::serving(&unknown.root.join("app/Web.sharp"), &[]);

    let forwarded = server.get("/orders", &[("X-Forwarded-Proto", "https")]);
    let ignored = other.get("/orders", &[("X-Forwarded-Proto", "https")]);

    assert!(forwarded.body.starts_with("https://"), "{}", forwarded.body);
    assert!(ignored.body.starts_with("http://"), "{}", ignored.body);
}

/// Spec section 34: a front controller whose `main` is `async` awaits an `Http` call to an HTTPS server whose certificate
/// the client trusts through `SSL_CERT_FILE`, and writes what the call answered.
#[test]
fn an_async_handler_awaits_an_https_call_through_php_http() {
    let upstream_project = https_project("async-upstream", "context.response.write(\"ada\");");
    let upstream = Server::serving(&upstream_project.root.join("app/Web.sharp"), &[]);
    let port = upstream.address.rsplit(':').next().expect("the upstream's port");
    let index = format!(
        "namespace App;\n\nimport Sharp.Net.Http;\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public Web(private Http http) {{}}\n\n    public async void main(HttpContext context)\n    {{\n        \
         const response = await this.http.get(\"https://localhost:{port}/\");\n        \
         context.response.write(`profile ${{response.body.toText()}}`);\n    }}\n}}\n"
    );
    let project = Project::new("async-front", &[("app/Web.sharp", &index)]);
    project.compile();
    let certificate = upstream_project.root.join("certs/site.pem");
    let certificate = certificate.to_str().expect("the certificate's path");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[("SSL_CERT_FILE", certificate)]);

    let reply = server.get("/", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "profile ada"));
}

/// Spec section 34: a dashboard handler that awaits three upstream calls through `Async.parallel` runs them at once, as
/// each of the three starts before any of them ends, and gives each call's result at its own place.
#[test]
fn a_dashboard_handler_awaits_three_slow_calls_at_once_through_parallel() {
    let upstream = "namespace App;\n\nimport Sharp.IO.Console;\nimport Sharp.Net.HttpContext;\nimport Sharp.Time.Clock;\nimport Sharp.Time.Duration;\n\n\
                    public class Web\n{\n    public Web(private Clock clock, private Console console) {}\n\n    public async void main(HttpContext context)\n    {\n        \
                    this.console.writeLine(`hit ${context.request.url}`);\n        await this.clock.sleep(Duration.ofMilliseconds(300));\n        \
                    this.console.writeLine(`done ${context.request.url}`);\n        \
                    context.response.write(context.request.url);\n    }\n}\n";
    let upstream_project = https_project("parallel-upstream", "");
    upstream_project.write("app/Web.sharp", upstream);
    upstream_project.compile();
    let upstream = Server::serving(&upstream_project.root.join("app/Web.sharp"), &[]);
    let port = upstream.address.rsplit(':').next().expect("the upstream's port");
    let index = format!(
        "namespace App;\n\nimport Sharp.Net.Http;\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public Web(private Http http) {{}}\n\n    public async void main(HttpContext context)\n    {{\n        \
         const results = await Async.parallel(\n            this.fetch(\"/users\"),\n            \
         this.fetch(\"/orders\"),\n            this.fetch(\"/stock\")\n        );\n        \
         context.response.write(`${{results[0]}} ${{results[1]}} ${{results[2]}}`);\n    }}\n\n    \
         private async string fetch(string path)\n    {{\n        \
         const response = await this.http.get(`https://localhost:{port}${{path}}`);\n\n        \
         return response.body.toText();\n    }}\n}}\n"
    );
    let project = Project::new("parallel-front", &[("app/Web.sharp", &index)]);
    project.compile();
    let certificate = upstream_project.root.join("certs/site.pem");
    let certificate = certificate.to_str().expect("the certificate's path");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[("SSL_CERT_FILE", certificate)]);

    let reply = server.get("/", &[]);

    let site = format!("https://localhost:{port}");
    assert_eq!((reply.status, reply.body), (200, format!("{site}/users {site}/orders {site}/stock")));
    let written = || upstream.stderr.lock().expect("the stderr buffer").clone();
    let written =
        within_two_seconds(written, |written| written.lines().filter(|line| line.starts_with("done ")).count() >= 3);
    let calls: Vec<&str> =
        written.lines().filter(|line| line.starts_with("hit ") || line.starts_with("done ")).collect();
    assert!(
        calls.len() >= 6 && calls[..3].iter().all(|line| line.starts_with("hit ")),
        "the calls ran one after another: {written}"
    );
}

/// Spec section 34: a `synchronized` page cache that hands each URL its own `synchronized` slot fetches two URLs at once,
/// as both calls start before either ends, and fetches a URL asked twice once, as the second call waits for the first's
/// turn and reads its page.
#[test]
fn a_synchronized_page_cache_fetches_two_urls_at_once_and_one_url_once() {
    let upstream = "namespace App;\n\nimport Sharp.IO.Console;\nimport Sharp.Net.HttpContext;\nimport Sharp.Time.Clock;\nimport Sharp.Time.Duration;\n\n\
                    public class Web\n{\n    public Web(private Clock clock, private Console console) {}\n\n    public async void main(HttpContext context)\n    {\n        \
                    this.console.writeLine(`hit ${context.request.url}`);\n        await this.clock.sleep(Duration.ofMilliseconds(300));\n        \
                    this.console.writeLine(`done ${context.request.url}`);\n        \
                    context.response.write(context.request.url);\n    }\n}\n";
    let upstream_project = https_project("cache-upstream", "");
    upstream_project.write("app/Web.sharp", upstream);
    upstream_project.compile();
    let upstream = Server::serving(&upstream_project.root.join("app/Web.sharp"), &[]);
    let port = upstream.address.rsplit(':').next().expect("the upstream's port");
    let front = format!(
        "namespace App;\n\nimport Sharp.Net.Http;\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public Web(private Http http) {{}}\n\n    public async void main(HttpContext context)\n    {{\n        \
         const cache = new PageCache(this.http);\n        const pages = await Async.parallel(\n            \
         cache.slot(\"https://localhost:{port}/a\").get(),\n            cache.slot(\"https://localhost:{port}/b\").get(),\n            \
         cache.slot(\"https://localhost:{port}/a\").get()\n        );\n        \
         context.response.write(`${{pages[0]}} ${{pages[1]}} ${{pages[2]}}`);\n    }}\n}}\n"
    );
    let cache = "namespace App;\n\nimport Sharp.Net.Http;\n\ninternal synchronized final class PageCache\n{\n    \
                 private Map<string, PageSlot> slots = [:];\n\n    public PageCache(private Http http) {}\n\n    \
                 internal PageSlot slot(string url)\n    {\n        if (this.slots.get(url) is PageSlot known) {\n            \
                 return known;\n        }\n        const created = new PageSlot(this.http, url);\n        \
                 this.slots.set(url, created);\n\n        return created;\n    }\n}\n";
    let slot = "namespace App;\n\nimport Sharp.Net.Http;\n\ninternal synchronized final class PageSlot\n{\n    \
                private string? page = null;\n\n    public PageSlot(private Http http, private string url) {}\n\n    \
                internal async string get()\n    {\n        if (this.page is string known) {\n            return known;\n        }\n        \
                const fetched = (await this.http.get(this.url)).body.toText();\n        this.page = fetched;\n\n        \
                return fetched;\n    }\n}\n";
    let project = Project::new(
        "cache-front",
        &[("app/Web.sharp", &front), ("app/PageCache.sharp", cache), ("app/PageSlot.sharp", slot)],
    );
    project.compile();
    let certificate = upstream_project.root.join("certs/site.pem");
    let certificate = certificate.to_str().expect("the certificate's path");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[("SSL_CERT_FILE", certificate)]);

    let reply = server.get("/", &[]);

    let site = format!("https://localhost:{port}");
    let written = || upstream.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!((reply.status, reply.body), (200, format!("{site}/a {site}/b {site}/a")));
    let written =
        within_two_seconds(written, |written| written.lines().filter(|line| line.starts_with("done ")).count() >= 2);
    let calls: Vec<&str> =
        written.lines().filter(|line| line.starts_with("hit ") || line.starts_with("done ")).collect();
    assert_eq!(calls.iter().filter(|line| **line == format!("hit {site}/a")).count(), 1, "{written}");
    assert_eq!(calls.iter().filter(|line| **line == format!("hit {site}/b")).count(), 1, "{written}");
    assert!(calls[..2].iter().all(|line| line.starts_with("hit ")), "the two calls ran one after the other: {written}");
}

/// Spec section 29: a request that runs a plain PHP file through `PhpGlobals.include` ends its worker's PHP request after
/// it answers, so the next request on that worker declares the file's class again, as PHP-FPM's every request does.
#[test]
fn a_request_after_one_that_included_a_php_file_declaring_a_class_answers_200() {
    let project = Project::new("include-class", &[]);
    project.write("legacy/site.php", "<?php\n\nclass LegacySite\n{\n}\n");
    let legacy = project.root.join("legacy/site.php");
    let index = format!(
        "namespace App;\n\nimport Sharp.Interop.PhpGlobals;\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public Web(private PhpGlobals globals) {{ }}\n\n    public void main(HttpContext context)\n    {{\n        \
         this.globals.include(\"{}\");\n        context.response.write(\"Hello\");\n    }}\n}}\n",
        legacy.display()
    );
    project.write("app/Web.sharp", &index);
    project.compile();
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let replies = server.get_each(&["/", "/", "/"]);

    for reply in &replies {
        assert_eq!((reply.status, reply.body.as_str()), (200, "Hello"), "{reply:?}");
    }
}

/// A front controller that prints "logged", then answers with its request's url.
const ECHOING: &str = r#"namespace App;

import Sharp.IO.Console;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private Console console) { }

    public void main(HttpContext context)
    {
        this.console.writeLine("logged");
        context.response.write(context.request.url);
    }
}
"#;

/// Spec section 27: a front controller's `main` reads its request from `context.request` and answers only through
/// `context.response`, and what it prints goes to the server's log, never the response.
#[test]
fn a_front_controller_answers_through_its_http_context_and_prints_to_the_log() {
    let project = Project::new("context", &[("app/Web.sharp", ECHOING)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let head = format!("GET /orders?id=7 HTTP/1.1\r\nHost: {}\r\n\r\n", server.address);
    let reply = read_reply(&mut send(&server, head.as_bytes()));

    assert_eq!(reply.status, 200);
    assert!(reply.body.starts_with("http://127.0.0.1:"), "{}", reply.body);
    assert_eq!(reply.body, format!("http://{}/orders?id=7", server.address));
    assert!(server.writes_to_stderr("logged"), "{}", server.stderr.lock().expect("the stderr buffer"));
}

/// RFC 9112 section 3.3: an HTTP/1.0 request with no `Host` field reaches the front controller with the server's own
/// address as its url's authority, so `Url.parse` takes it.
#[test]
fn an_http_1_0_request_without_a_host_has_the_servers_address_in_its_url() {
    let project = Project::new("no-host", &[("app/Web.sharp", ECHOING)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let reply = read_reply(&mut send(&server, b"GET /orders?id=7 HTTP/1.0\r\n\r\n"));

    assert_eq!((reply.status, reply.body), (200, format!("http://{}/orders?id=7", server.address)));
}

/// RFC 9110: a method with no `HttpMethod` case, such as PROPFIND, gets 501 with no body, and the front controller
/// never runs: only the GET after it prints to the log.
#[test]
fn a_method_with_no_http_method_case_gets_501_before_the_app_runs() {
    let project = Project::new("propfind", &[("app/Web.sharp", ECHOING)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let refused = read_reply(&mut send(&server, b"PROPFIND / HTTP/1.1\r\nHost: localhost\r\n\r\n"));
    let served = server.get("/", &[]);

    assert_eq!((refused.status, refused.body.as_str()), (501, ""));
    assert_eq!(served.status, 200);
    assert!(server.writes_to_stderr("logged"), "{}", server.stderr.lock().expect("the stderr buffer"));
    assert_eq!(server.stderr.lock().expect("the stderr buffer").matches("logged").count(), 1);
}

#[test]
fn a_plain_request_to_an_https_endpoint_gets_no_response() {
    let server = https_hello();
    let mut stream = server.connection();

    stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("the request is sent");
    let mut received = Vec::new();
    let _ = stream.read_to_end(&mut received);

    assert!(!received.starts_with(b"HTTP/"), "{}", String::from_utf8_lossy(&received));
}

#[test]
fn a_large_response_over_https_arrives_whole() {
    let project = https_project("https-large", "context.response.write(\"\".padEnd(10000000, \"0123456789\"));");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let reply = request(&mut tls_connection(&server), "GET", "/", &[], &[]);

    assert_eq!(reply.status, 200);
    assert!(reply.body == "0123456789".repeat(1_000_000), "a body of {} bytes", reply.body.len());
}

#[test]
fn a_client_offering_h2_over_tls_gets_http2() {
    let server = https_hello();

    let (status, version, body) = http2_runtime().block_on(async {
        let response = http2_send(&http2_client(&server).await, "GET", "/", &[]).await;
        let (status, version) = (response.status().as_u16(), response.version());
        (status, version, http2_body(response).await)
    });

    assert_eq!((status, version, body.as_slice()), (200, http::Version::HTTP_2, &b"Hello"[..]));
}

#[test]
fn two_streams_on_one_connection_each_get_their_own_response() {
    let server = https_url();

    let bodies = http2_runtime().block_on(async {
        let client = http2_client(&server).await;
        let streams = ["/first", "/second"].map(|target| {
            let client = client.clone();
            tokio::spawn(async move { http2_body(http2_send(&client, "GET", target, &[]).await).await })
        });
        let mut bodies = Vec::new();
        for stream in streams {
            bodies.push(String::from_utf8(stream.await.expect("the stream's task")).expect("a UTF-8 body"));
        }
        bodies
    });

    assert_eq!(bodies, ["https://localhost/first", "https://localhost/second"]);
}

#[test]
fn a_request_body_past_the_stream_window_arrives_whole() {
    let project = https_project_with(
        "h2-body",
        "context.response.write(context.request.body?.toText() ?? \"-\");",
        "max-request-body-size = 3000000\n",
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let body = "0123456789abcdef".repeat(2 * 1024 * 1024 / 16);

    let (whole, refused) = http2_runtime().block_on(async {
        let client = http2_client(&server).await;
        let whole = http2_send(&client, "POST", "/", body.as_bytes()).await;
        let whole = (whole.status().as_u16(), http2_body(whole).await);
        let refused = http2_send(&client, "POST", "/", &vec![b'a'; 3_000_001]).await;
        (whole, refused.status().as_u16())
    });

    assert_eq!(whole.0, 200);
    assert!(whole.1 == body.as_bytes(), "a body of {} bytes", whole.1.len());
    assert_eq!(refused, 413);
}

/// The front controller writes "first\n", flushes, sleeps 1 s and writes "second\n": the flushed text arrives in a frame
/// that doesn't end the stream, and the rest follows.
#[test]
fn a_flushed_response_streams_on_http2() {
    let php = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
               [Import(\"sleep\")]\n    internal static int sleep(int seconds);\n}\n";
    let index = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
                 public void main(HttpContext context)\n    {\n        context.response.write(\"first\\n\");\n        \
                 context.response.flush();\n        Php.sleep(1);\n        context.response.write(\"second\\n\");\n    }\n}\n";
    let project = Project::new("h2-flush", &[("app/Php.sharp", php), ("app/Web.sharp", index)]);
    project.server("[server.certificate]\npath = \"certs/site.pem\"\nkey-path = \"certs/site.key\"\n");
    project.write("certs/site.pem", CERTIFICATE);
    project.write("certs/site.key", KEY);
    project.compile();
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let (first, first_ended, rest) = http2_runtime().block_on(async {
        let response = http2_send(&http2_client(&server).await, "GET", "/", &[]).await;
        let mut body = response.into_body();
        let first = body.data().await.expect("a first frame").expect("a data frame");
        let first_ended = body.is_end_stream();
        let mut rest = Vec::new();
        while let Some(data) = body.data().await {
            rest.extend_from_slice(&data.expect("a data frame"));
        }
        (first, first_ended, rest)
    });

    assert_eq!((&first[..], first_ended, rest.as_slice()), (&b"first\n"[..], false, &b"second\n"[..]));
}

/// Kestrel's `MinRequestBodyDataRate` on HTTP/2: a stream whose body arrives at 1 byte a second, below 240 bytes a
/// second once the 5 s grace is past, ends the connection by a GOAWAY with `INTERNAL_ERROR`, where it would stay open.
/// Each second the client waits for the connection to end, and sends its next byte when it hasn't.
#[test]
fn an_http2_body_slower_than_the_minimum_rate_ends_the_connection() {
    let server = https_hello();

    let ended = http2_runtime().block_on(async {
        let (client, connection) = http2_connect(&server).await;
        let mut connection = tokio::spawn(connection);
        let request = http::Request::builder()
            .method("POST")
            .uri("https://localhost/")
            .header("content-length", 1000)
            .body(())
            .expect("a request");
        let mut ready = client.ready().await.expect("the connection takes a stream");
        let (_response, mut stream) = ready.send_request(request, false).expect("the request is sent");
        let limit = Instant::now() + Duration::from_secs(5 + 2);
        loop {
            stream.reserve_capacity(1);
            let granted = std::future::poll_fn(|context| stream.poll_capacity(context)).await;
            let sent = matches!(granted, Some(Ok(_))) && stream.send_data(Bytes::from_static(b"a"), false).is_ok();
            if let Ok(joined) = tokio::time::timeout(Duration::from_secs(1), &mut connection).await {
                break Some(joined.expect("the connection's task"));
            }
            if !sent || Instant::now() >= limit {
                break None;
            }
        }
    });

    let ended = ended.expect("the connection ends within the grace and 2 s, with a byte a second sent");
    let error = ended.expect_err("the connection ends with the server's GOAWAY");
    assert!(error.is_go_away() && error.reason() == Some(h2::Reason::INTERNAL_ERROR), "{error}");
}

#[test]
fn a_server_table_sets_the_limits_php_http_serves_with() {
    let project = project_serving_with("request-line", "max-request-line-size = 100\n");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let long = server.get(&format!("/?{}", "a".repeat(200)), &[]);
    let short = server.get("/", &[]);

    assert_eq!(long.status, 414);
    assert_eq!((short.status, short.body.as_str()), (200, "Hello"));
}

/// The table's address is the port Unix keeps for root, which php-http can't take, so it serves only on the flag's.
#[test]
fn the_listen_flag_overrides_the_server_table_s_listen() {
    let project = project_serving_with("listen", "listen = \"127.0.0.1:1\"\n");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let served = server.get("/", &[]);

    assert_ne!(server.address, "127.0.0.1:1");
    assert_eq!((served.status, served.body.as_str()), (200, "Hello"));
}

/// Plain PHP that calls an `async` member inside a running call chain, and ends the request there as the target asks.
/// `shutdown` registers a shutdown function that calls the member again after the fatal error. `hold` and `leave` keep
/// their worker until the test ends the hold, before the call and inside it.
const ENDS_IN_A_CALL: &str = r"<?php

namespace App;

final class Legacy
{
    private static \Sharp\Net\HttpContext $context;

    public static function call(Work $work, \Sharp\Net\HttpContext $context): string
    {
        self::$context = $context;
        if (isset($_GET['hold'])) {
            file_get_contents((string) $_GET['hold']);
        }
        if (isset($_GET['shutdown'])) {
            register_shutdown_function(static function () use ($work): void {
                unset($_GET['fatal'], $_GET['shutdown']);
                error_log('after the fatal error: ' . trim($work->run()));
            });
        }

        return $work->run();
    }

    /** How the front controller calls the member: `timeout`, `parallel`, or `plain` with neither. */
    public static function is(string $way): bool
    {
        return self::way() === $way;
    }

    private static function way(): string
    {
        return (string) ($_GET['way'] ?? '');
    }

    public static function log(string $line): void
    {
        error_log($line . ' ' . self::way() . '.');
    }

    public static function end(): string
    {
        if (isset($_GET['leave'])) {
            file_get_contents((string) $_GET['leave']);
            // The write that finds the client gone ends the request.
            try {
                for ($written = 0; $written < 200; $written++) {
                    self::$context->response->write(str_repeat('x', 65536));
                    self::$context->response->flush();
                }
                error_log('the request ran on');
            } finally {
                self::log('plain finally, aborted ' . connection_aborted());
            }
        }
        if (isset($_GET['fatal'])) {
            trigger_error('a fatal error inside the call', E_USER_ERROR);
        }
        if (isset($_GET['spin'])) {
            while (true) {
            }
        }
        if (isset($_GET['memory'])) {
            $held = [];
            while (true) {
                $held[] = str_repeat('x', 1 << 20);
            }
        }
        // Reads the values the running chains hold, which walks the calls they block.
        \Sharp\Internal\scopeValue('nothing');
        echo 'done';

        return 'done';
    }
}
";

/// The app whose front controller runs ENDS_IN_A_CALL, compiled with `server`, its `extra.sharp.server`.
fn project_ending_in_a_call(name: &str, server: &str) -> Project {
    let web = r#"namespace App;

import Sharp.Net.HttpContext;
import Sharp.Time.Clock;
import Sharp.Time.Duration;

public class Web
{
    public Web(private Work work, private Clock clock) {}

    public async void main(HttpContext context)
    {
        if (!Legacy.is("plain")) {
            context.response.onCompleted(async () => {
                Legacy.log("callback");
            });
        }

        try {
            using held = new Held();

            if (Legacy.is("timeout")) {
                (await this.clock.timeout(Duration.ofSeconds(60), this.work.outer(context))).unwrap();
            } else if (Legacy.is("parallel")) {
                await Async.parallel(this.work.outer(context), this.work.beside());
            } else {
                await this.work.outer(context);
            }

            Legacy.log("ran on");
        } finally {
            await this.clock.sleep(Duration.ofMilliseconds(1));
            Legacy.log("finally");
        }
    }
}
"#;
    let work = "namespace App;\n\nimport Sharp.Net.HttpContext;\nimport Sharp.Time.Clock;\nimport Sharp.Time.Duration;\n\n\
                extern Legacy uses none;\n\ninternal class Work\n{\n    internal Work(private Clock clock) {}\n\n    \
                internal async string run()\n    {\n        await this.clock.sleep(Duration.ofMilliseconds(1));\n\n        \
                return Legacy.end();\n    }\n\n    internal async string outer(HttpContext context)\n    {\n        \
                await this.clock.sleep(Duration.ofMilliseconds(1));\n\n        return Legacy.call(this, context);\n    }\n\n    \
                internal async string beside()\n    {\n        try {\n            await this.clock.sleep(Duration.ofSeconds(60));\n\n            \
                return \"beside\";\n        } finally {\n            Legacy.log(\"beside finally\");\n        }\n    }\n}\n";
    let held = "namespace App;\n\ninternal class Held : Disposable\n{\n    public void dispose()\n    {\n        \
                Legacy.log(\"disposed\");\n    }\n}\n";
    let module = "namespace App;\n\nimport Sharp.Time.Clock;\n\nmodule\n{\n    \
                  transient Work(Clock clock) = new Work(clock);\n}\n";
    let project = Project::new(
        name,
        &[
            ("app/Legacy.php", ENDS_IN_A_CALL),
            ("app/Web.sharp", web),
            ("app/Held.sharp", held),
            ("app/Work.sharp", work),
            ("app/Module.sharp", module),
        ],
    );
    project.write(
        "vendor/autoload.php",
        "<?php\n\nrequire_once dirname(__DIR__) . '/app/Legacy.php';\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    project.server(server);
    project.compile();
    project
}

/// A client can leave while its request writes inside a plain PHP call of an `async` member. The write stops the
/// request as a `timeout` stops a call: each `finally` runs and each `using` value is disposed, in the member's plain
/// PHP and in every call that runs, and neither a `timeout` nor `Async.parallel` around the write takes the stop for its
/// own end. The next requests, which make the same call, are all answered.
#[test]
fn a_client_that_leaves_inside_a_call_of_an_async_member_leaves_the_next_requests_answered() {
    let project = project_ending_in_a_call("leaves-in-a-call", "");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    // A request for each worker that runs PHP, all running at once, each on its thread until its writer is dropped.
    let start = |parameter: &str| -> Vec<_> {
        (0..workers)
            .map(|worker| {
                let fifo = Fifo::new(&format!("{}-in-a-call-{worker}", parameter.replace(['=', '&'], "-")));
                let head = format!("GET /?{parameter}={} HTTP/1.1\r\nHost: localhost\r\n\r\n", fifo.path.display());
                let client = send(&server, head.as_bytes());
                // The open returns once the request reads the FIFO.
                let (opened, writer) = mpsc::channel();
                let path = fifo.path.clone();
                std::thread::spawn(move || opened.send(std::fs::OpenOptions::new().write(true).open(path)));
                let writer = writer.recv_timeout(Duration::from_secs(30)).expect("the request reads within 30 s");
                (client, writer.expect("the FIFO opens"), fifo)
            })
            .collect()
    };
    let ways = ["plain", "timeout", "parallel"];
    for way in ways {
        for (client, writer, _fifo) in start(&format!("way={way}&leave")) {
            drop(client);
            drop(writer);
        }
    }

    let answered: Vec<u16> = start("hold")
        .into_iter()
        .map(|(mut client, writer, _fifo)| {
            drop(writer);
            read_reply(&mut client).status
        })
        .collect();

    let written = server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!(answered, vec![200; workers], "{written}");
    assert!(!written.contains("the request ran on"), "a client's request ends at its write: {written}");
    for way in ways {
        assert!(!written.contains(&format!("ran on {way}.")), "the stop ends the program: {written}");
        for line in ["plain finally, aborted 1", "disposed", "finally"] {
            let ran = written.lines().filter(|written| written.ends_with(&format!("{line} {way}."))).count();
            let expected = if line == "finally" && way == "parallel" { 2 * workers } else { workers };
            assert_eq!(ran, expected, "`{line} {way}.`: {written}");
        }
    }
    assert_eq!(written.matches("beside finally parallel.").count(), workers, "{written}");
    for (way, expected) in [("plain", 0), ("timeout", workers), ("parallel", workers)] {
        let ran = written.lines().filter(|written| written.ends_with(&format!("callback {way}."))).count();
        assert_eq!(ran, expected, "`callback {way}.`: {written}");
    }
}

/// What `onCompleted` kept runs once the client has the whole response, also the 500 of a program that threw.
#[test]
fn a_callback_runs_once_the_client_has_the_whole_response() {
    let web = r#"namespace App;

import Sharp.Net.HttpContext;

extern Legacy uses none;

public class Web
{
    public void main(HttpContext context)
    {
        context.response.header("x-kept", "yes");
        context.response.onCompleted(async () => {
            Legacy.wait();
        });
        context.response.write("the page");

        if (Legacy.throws()) {
            throw new InvalidOperationException("thrown");
        }
    }
}
"#;
    let legacy = r"<?php

namespace App;

final class Legacy
{
    public static function throws(): bool
    {
        return isset($_GET['throw']);
    }

    public static function wait(): void
    {
        file_get_contents((string) $_GET['until']);
        error_log('the callback went on');
    }
}
";
    let project = Project::new("after-response", &[("app/Legacy.php", legacy), ("app/Web.sharp", web)]);
    project.write(
        "vendor/autoload.php",
        "<?php\n\nrequire_once dirname(__DIR__) . '/app/Legacy.php';\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    project.compile();
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    for (query, status, header) in [("", 200, Some("yes")), ("&throw", 500, None)] {
        let fifo = Fifo::new(&format!("after-response{}", query.replace('&', "-")));
        let head = format!("GET /?until={}{query} HTTP/1.1\r\nHost: localhost\r\n\r\n", fifo.path.display());
        let mut client = send(&server, head.as_bytes());

        // The callback waits for the FIFO's writer, so the whole response came before it went on.
        let reply = read_reply(&mut client);

        assert_eq!((reply.status, reply.header("x-kept")), (status, header), "{query}");
        if status == 200 {
            assert_eq!(reply.body, "the page");
        } else {
            assert_eq!(reply.header("content-type"), Some("application/problem+json"));
            assert!(reply.body.contains("\"status\":500"), "{}", reply.body);
        }
        drop(std::fs::OpenOptions::new().write(true).open(&fifo.path).expect("the FIFO opens"));
    }

    assert!(server.writes_to_stderr("the callback went on"), "the callback goes on once the FIFO opens");
}

/// A request can also end inside such a call by a fatal error, its time limit or its memory limit, and a shutdown
/// function can call the member after the fatal error.
#[test]
fn a_request_that_ends_inside_a_call_of_an_async_member_leaves_the_next_ones_answered() {
    let project = project_ending_in_a_call("ends-in-a-call", "request-timeout = 1\nheap-hard-limit = 67108864\n");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    for (target, status) in [("/?fatal", 500), ("/?spin", 504), ("/?memory", 500), ("/?fatal&shutdown", 500)] {
        let mut targets = vec![target];
        targets.extend(["/"; 8]);
        let answered: Vec<u16> = server.get_each(&targets).iter().map(|reply| reply.status).collect();

        let mut expected = vec![status];
        expected.extend([200; 8]);
        assert_eq!(answered, expected, "{target}: {}", server.stderr.lock().expect("the stderr buffer"));
    }
    let ran = within_two_seconds(
        || server.stderr.lock().expect("the stderr buffer").clone(),
        |written| written.contains("after the fatal error: done"),
    );
    assert!(ran.contains("after the fatal error: done"), "{ran}");
}

#[test]
fn a_request_past_its_timeout_answers_504() {
    let project = project_serving_with("request-timeout", "request-timeout = 1\n");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let replies = server.get_each(&["/?spin", "/"]);

    let replies: Vec<_> = replies.iter().map(|reply| (reply.status, reply.body.as_str())).collect();
    assert_eq!(replies, [(504, PROBLEM_504), (200, "Hello")]);
}

/// A front controller that answers "Hello", and with `?sleep` first waits 3 s in PHP's `usleep`, one call no opcode
/// interrupts.
const SLEEPING: &str = r#"namespace App;

import Sharp.Interop.Import;
import Sharp.Interop.PhpGlobals;
import Sharp.Interop.Superglobal;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private PhpGlobals globals) { }

    public void main(HttpContext context)
    {
        if (this.globals.read(Superglobal.Get, "sleep") is string) {
            Web.pause(3000000);
        }
        context.response.write("Hello");
    }

    [Import("usleep")]
    private static void pause(int microseconds);
}
"#;

/// How long a reply to a request blocked past its 1 s limit may take: the limit and two heartbeat periods of 1 s, since
/// the heartbeat looks at each request once a period, and so ends it up to one beat past the limit. A reply any later
/// fails the connection's read.
const BLOCKED_READ: Duration = Duration::from_secs(3);

/// A project whose front controller is SLEEPING, compiled with `request-timeout = 1`, served on one connection whose
/// reads wait [`BLOCKED_READ`].
fn serving_blocked(name: &str) -> (Project, Server, TcpStream) {
    let project = Project::new(name, &[("app/Web.sharp", SLEEPING)]);
    project.server("request-timeout = 1\n");
    project.compile();
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let stream = server.connection();
    stream.set_read_timeout(Some(BLOCKED_READ)).expect("a read timeout");

    (project, server, stream)
}

#[test]
fn a_request_blocked_past_request_timeout_answers_504_at_the_limit() {
    let (_project, server, mut stream) = serving_blocked("request-timeout-blocked");

    let blocked = request(&mut stream, "GET", "/?sleep", &[], &[]);
    let next = request(&mut stream, "GET", "/", &[], &[]);

    assert_eq!((blocked.status, next.status, next.body.as_str()), (504, 200, "Hello"));
    assert!(
        server.writes_to_stderr("Maximum execution time of 1 second exceeded"),
        "{}",
        server.stderr.lock().expect("the stderr buffer")
    );
}

#[test]
fn each_request_blocked_past_request_timeout_answers_504() {
    let (_project, _server, mut stream) = serving_blocked("request-timeout-blocked-each");

    let statuses: Vec<u16> = (0..3).map(|_| request(&mut stream, "GET", "/?sleep", &[], &[]).status).collect();
    let next = request(&mut stream, "GET", "/", &[], &[]);

    assert_eq!((statuses, next.status, next.body.as_str()), (vec![504, 504, 504], 200, "Hello"));
}

#[test]
fn set_time_limit_changes_nothing_in_php_http() {
    let project = project_serving_with("time-limit", "");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let limited = server.get("/?limit", &[]);

    assert_eq!((limited.status, limited.body.as_str()), (200, "set_time_limit false"));
}

#[test]
fn a_server_started_after_an_edit_that_does_not_compile_serves_the_last_good_build() {
    let index = greeting_index("Hello from Index");
    let project = Project::new("last-good-build", &[("app/Greets.sharp", GREETS), ("app/Web.sharp", &index)]);
    project.write("app/Greets.sharp", "namespace App;\n\ninternal interface Greets\n{\n    string greeting(\n}\n");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let served = server.get("/", &[]);

    assert_eq!((served.status, served.body.as_str()), (200, "Hello from Index"));
}

/// A class no front controller loads, which a program runs through its `main`.
const UNRELATED: &str = "namespace App;\n\npublic class Unrelated\n{\n    public void main() { }\n}\n";

#[test]
fn a_compile_that_refuses_one_file_still_serves_every_other_files_change() {
    let index = greeting_index("Hello from Index");
    let project = Project::new(
        "refused-elsewhere",
        &[("app/Greets.sharp", GREETS), ("app/Web.sharp", &index), ("app/Unrelated.sharp", UNRELATED)],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let served = || {
        let reply = server.get("/", &[]);
        (reply.status, reply.body)
    };
    let before = served();

    project.write("app/Unrelated.sharp", &UNRELATED.replace("public void main() { }", "public int main() => \"one\";"));
    project.write("app/Web.sharp", &greeting_index("Hello again"));
    project.compile_refused();
    let after = within_two_seconds(served, |reply| reply.1 == "Hello again");

    assert_eq!(before, (200, "Hello from Index".to_owned()));
    assert_eq!(after, (200, "Hello again".to_owned()));
}

#[test]
fn a_request_that_loads_a_refused_file_answers_500_until_it_compiles() {
    let index = greeting_index("Hello from Index");
    let project = Project::new("refused-index", &[("app/Greets.sharp", GREETS), ("app/Web.sharp", &index)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let served = || {
        let reply = server.get("/", &[]);
        (reply.status, reply.body)
    };

    project.write("app/Web.sharp", &index.replace("\"Hello from Index\";", "\"Hello from Index\" +;"));
    project.compile_refused();
    let refused = within_two_seconds(served, |reply| reply.0 == 500);
    project.write("app/Web.sharp", &greeting_index("Hello again"));
    project.compile();
    let fixed = within_two_seconds(served, |reply| reply.0 == 200);

    assert_eq!(refused.0, 500);
    assert_eq!(fixed, (200, "Hello again".to_owned()));
}

#[test]
fn a_good_compile_reaches_every_worker_within_two_seconds() {
    let index = greeting_index("Hello from Index");
    let project = Project::new("next-build", &[("app/Greets.sharp", GREETS), ("app/Web.sharp", &index)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let bodies = || -> Vec<String> {
        std::thread::scope(|scope| {
            let requests: Vec<_> = (0..workers).map(|_| scope.spawn(|| server.get("/", &[]).body)).collect();
            requests.into_iter().map(|request| request.join().expect("the request's thread")).collect()
        })
    };
    let before = bodies();

    project.write("app/Web.sharp", &greeting_index("Hello from the next build"));
    project.compile();
    let after = within_two_seconds(bodies, |after| after.iter().all(|body| body == "Hello from the next build"));

    assert_eq!(before, vec!["Hello from Index"; workers]);
    assert_eq!(after, vec!["Hello from the next build"; workers]);
}

/// A host that keeps opcache's file cache starts php-http with every worker storing the scripts it compiles there at
/// once, and each start serves its requests.
#[test]
fn a_start_with_opcache_s_file_cache_on_serves_its_requests() {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Front.sharp"));
    for start in 0..20 {
        let root = std::env::temp_dir().join(format!("php-http-file-cache-{}-{start}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ini")).expect("the INI folder");
        std::fs::create_dir_all(root.join("cache")).expect("the file cache folder");
        std::fs::write(
            root.join("ini/opcache.ini"),
            format!(
                "opcache.enable_cli=1\nopcache.file_cache={}\nopcache.file_cache_only=0\nopcache.jit=disable\n",
                root.join("cache").display()
            ),
        )
        .expect("the INI file");
        let ini = root.join("ini");

        let server = Server::serving(front, &[("PHP_INI_SCAN_DIR", ini.to_str().expect("a UTF-8 path"))]);
        let replies: Vec<u16> = (0..10).map(|_| server.get("/?do=show", &[]).status).collect();

        assert_eq!(replies, vec![200; 10], "start {start}");
        drop(server);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Plain PHP that requires 60 files, which each declare 50 constants, as each worker builds its services.
const BOOT_WITH_CONSTANTS: &str = "<?php\n\nnamespace App;\n\nfinal class Boot\n{\n    public static function make(): int\n    {\n        \
                                    for ($i = 0; $i < 60; $i++) {\n            \
                                    require_once __DIR__ . \"/constants/c$i.php\";\n        }\n\n        return 1;\n    }\n}\n";

/// opcache turns its JIT off, with a warning, when a user opcode handler is in place as it starts, so the server and
/// `php-http run` put their fetch handler on after it.
#[test]
fn the_server_and_run_keep_opcache_s_jit_on() {
    let index = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\nextern Jit uses any;\n\npublic class Web\n{\n    \
                 public void main(HttpContext context)\n    {\n        context.response.write(Jit.on());\n    }\n}\n";
    let jit = "<?php\n\nnamespace App;\n\nfinal class Jit\n{\n    public static function on(): string\n    {\n        \
               return var_export(opcache_get_status(false)['jit']['on'] ?? null, true);\n    }\n}\n";
    // The thread-safe engine has no JIT on macOS, so its status holds no `jit`.
    let on = if cfg!(target_os = "macos") { "NULL" } else { "true" };
    for mode in ["function", "tracing"] {
        let project = Project::new("jit-on", &[("app/Jit.php", jit), ("app/Web.sharp", index)]);
        project.write(
            "vendor/autoload.php",
            "<?php\n\nrequire_once dirname(__DIR__) . '/app/Jit.php';\n\
             require_once __DIR__ . '/composer/autoload_real.php';\n\
             require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
        );
        project.write("script.php", "<?php\n\nrequire __DIR__ . '/app/Jit.php';\n\necho App\\Jit::on();\n");
        let settings = format!("opcache.enable_cli=1\nopcache.jit={mode}\nopcache.jit_buffer_size=64M\n");
        project.write("ini/opcache.ini", &settings);
        let ini = project.root.join("ini");
        let variables = [("PHP_INI_SCAN_DIR", ini.to_str().expect("a UTF-8 path"))];
        let server = Server::serving(&project.root.join("app/Web.sharp"), &variables);
        let served = server.get("/", &[]).body;
        let logged = server.stderr.lock().expect("the stderr buffer").clone();
        drop(server);

        let ran = Command::new(std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test"))
            .arg("run")
            .arg(project.root.join("script.php"))
            .envs(variables)
            .output()
            .expect("php-http runs");

        assert_eq!(served, on, "{mode}: {logged}");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), on, "{mode}: {ran:?}");
    }
}

/// A server keeps in opcache's file cache the handler each script it compiles names, and `php-http run` loads the same
/// folder, so it runs the script with that handler too: here one that reads `$_SERVER`, which crashed it with a
/// segmentation fault. With the JIT on too, which no start turns off.
#[test]
fn run_runs_a_script_the_server_saved_in_opcache_s_file_cache() {
    let index = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\nextern Name uses any;\n\npublic class Web\n{\n    \
                 public void main(HttpContext context)\n    {\n        context.response.write(Name.of());\n    }\n}\n";
    let name = "<?php\n\nnamespace App;\n\nfinal class Name\n{\n    public static function of(): string\n    {\n        \
                return $_SERVER['REQUEST_METHOD'] ?? 'no request';\n    }\n}\n";
    for jit in ["disable", "tracing"] {
        run_a_saved_script(jit, index, name);
    }
}

fn run_a_saved_script(jit: &str, index: &str, name: &str) {
    let project = Project::new("file-cache-run", &[("app/Name.php", name), ("app/Web.sharp", index)]);
    project.write(
        "vendor/autoload.php",
        "<?php\n\nrequire_once dirname(__DIR__) . '/app/Name.php';\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    project.write("script.php", "<?php\n\nrequire __DIR__ . '/app/Name.php';\n\necho App\\Name::of();\n");
    let ini = project.root.join("ini");
    let cache = project.root.join("cache");
    std::fs::create_dir_all(&cache).expect("the file cache folder");
    project.write(
        "ini/opcache.ini",
        &format!(
            "opcache.enable_cli=1\nopcache.file_cache={}\nopcache.file_update_protection=0\nopcache.jit={jit}\n\
             opcache.jit_buffer_size=64M\n",
            cache.display()
        ),
    );
    let variables = [("PHP_INI_SCAN_DIR", ini.to_str().expect("a UTF-8 path"))];
    let server = Server::serving(&project.root.join("app/Web.sharp"), &variables);
    let served = server.get("/", &[]).body;
    let logged = server.stderr.lock().expect("the stderr buffer").clone();
    drop(server);

    let ran = Command::new(std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test"))
        .arg("run")
        .arg(project.root.join("script.php"))
        .envs(variables)
        .output()
        .expect("php-http runs");

    assert_eq!(served, "GET", "{logged}");
    assert_eq!(
        (ran.status.code(), String::from_utf8_lossy(&ran.stdout).into_owned()),
        (Some(0), "no request".to_owned()),
        "{ran:?}"
    );
}

/// An engine started ahead of its file runs the file as it is once it is told to, with the newest build of the project and
/// an empty standard input, and runs nothing when nobody tells it to.
#[test]
fn run_when_told_runs_the_file_written_since_the_engine_started() {
    let index = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    public void main(HttpContext context)\n    {\n        \
                 context.response.write(\"ok\");\n    }\n}\n";
    let project = Project::new("run-when-told", &[("app/Web.sharp", index)]);
    let script = project.root.join("script.php");
    let engine = || {
        Command::new(std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test"))
            .args(["run", "--when-told"])
            .arg(&script)
            .arg("given")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("php-http starts")
    };

    let mut told = engine();
    project
        .write("script.php", "<?php echo $argv[1], strlen(stream_get_contents(fopen('php://stdin', 'r'))); exit(3);");
    told.stdin.take().expect("its input").write_all(b"\nmore").expect("the engine reads its input");
    let told = told.wait_with_output().expect("php-http runs");
    let untold = engine().wait_with_output().expect("php-http ends");

    assert_eq!((told.status.code(), String::from_utf8_lossy(&told.stdout).as_ref()), (Some(3), "given0"));
    assert_eq!((untold.status.code(), untold.stdout.len()), (Some(0), 0));
}

/// Every worker compiles the same plain PHP files at start, which declare constants, while opcache's file cache stores
/// them. A compile that declares a constant interns its name twice, and a worker that stored the name between the two
/// lookups made the compile free a name it still registered, so the start corrupted the heap. 200 starts of 60 such
/// files each serve, and none of them prints an AddressSanitizer report.
#[test]
fn a_start_with_opcache_s_file_cache_on_never_corrupts_the_heap() {
    let constants: Vec<(String, String)> = (0..60)
        .map(|n| {
            let declarations: String = (0..50).map(|m| format!("const CONSTANT_{n}_{m} = {m};\n")).collect();
            (format!("app/constants/c{n}.php"), format!("<?php\n\n{declarations}"))
        })
        .collect();
    let index = booted_index("good");
    let mut files: Vec<(&str, &str)> = vec![
        ("app/Boot.php", BOOT_WITH_CONSTANTS),
        ("app/Booted.sharp", BOOTED),
        ("app/Module.sharp", BOOTED_MODULE),
        ("app/Web.sharp", &index),
    ];
    files.extend(constants.iter().map(|(path, contents)| (path.as_str(), contents.as_str())));
    let project = Project::new("file-cache-constants", &files);
    project.write(
        "vendor/autoload.php",
        "<?php\n\nspl_autoload_register(static function (string $class): void {\n    \
         $file = dirname(__DIR__) . '/app/' . substr($class, 4) . '.php';\n    \
         if (str_starts_with($class, 'App\\\\') && is_file($file)) {\n        require $file;\n    }\n});\n\
         require_once __DIR__ . '/composer/autoload_real.php';\n\
         require_once __DIR__ . '/heyjordanparker/php-sharp-composer/autoload.php';\n",
    );
    let front = project.root.join("app/Web.sharp");
    for start in 0..200 {
        let root = std::env::temp_dir().join(format!("php-http-file-cache-constants-{}-{start}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ini")).expect("the INI folder");
        std::fs::create_dir_all(root.join("cache")).expect("the file cache folder");
        std::fs::write(
            root.join("ini/opcache.ini"),
            format!(
                "opcache.enable_cli=1\nopcache.file_cache={}\nopcache.file_cache_only=0\nopcache.jit=disable\n",
                root.join("cache").display()
            ),
        )
        .expect("the INI file");
        let ini = root.join("ini");

        let server = Server::serving(&front, &[("PHP_INI_SCAN_DIR", ini.to_str().expect("a UTF-8 path"))]);
        let reply = server.get("/", &[]);

        let stderr = server.stderr.lock().expect("the stderr buffer").clone();
        assert_eq!((reply.status, reply.body.as_str()), (200, "booted 1 good"), "start {start}: {stderr}");
        assert!(!stderr.contains("AddressSanitizer"), "start {start}: {stderr}");
        drop(server);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[test]
fn each_request_s_context_holds_only_its_own_values() {
    let server = front();

    let first = server.get("/?do=show&name=ada", &[("Cookie", "flavor=mint"), ("X-Test", "one")]);
    let second = server.get("/?do=show", &[]);

    assert_eq!(first.body, "name: ada\ncookie: flavor=mint\nheader: one\nmethod: GET\nquery: do=show&name=ada\n");
    assert_eq!(second.body, "name: -\ncookie: -\nheader: -\nmethod: GET\nquery: do=show\n");
}

#[test]
fn a_shutdown_callback_runs_when_its_request_ends() {
    let server = front();
    let file = std::env::temp_dir().join(format!("php-http-shutdown-{}", std::process::id()));
    let _ = std::fs::remove_file(&file);
    let target = format!("/?do=shutdown&file={}", file.display());

    let mut stream = server.connection();
    let written: Vec<usize> = (0..3)
        .map(|_| {
            assert_eq!(request(&mut stream, "GET", &target, &[], &[]).body, "registered");
            std::fs::read(&file).map_or(0, |bytes| bytes.len())
        })
        .collect();
    let _ = std::fs::remove_file(&file);

    assert_eq!(written, [1, 2, 3], "each request's callback ran once, before its response");
}

#[test]
fn a_scoped_service_is_built_once_per_request_and_disposed_as_it_ends() {
    let server = Server::start();

    let replies = server.get_each(&["/?do=scoped", "/?do=scoped"]);

    for reply in replies {
        assert_eq!(reply.body, "shared: true, disposed before: false\n");
    }
    assert!(server.writes_to_stderr("disposed"), "{}", server.stderr.lock().expect("the stderr buffer"));
}

/// More requests than the runtime's threads, one per CPU and one more, each holding its own PHP context, make some
/// context serve a second, whose count goes on from its first.
fn counts_on_across_a_workers_requests(action: &str) {
    let server = front();
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);

    let bodies: Vec<String> = (0..workers + 2).map(|_| server.get(&format!("/?do={action}"), &[]).body).collect();

    let counts: Vec<u32> = bodies
        .iter()
        .map(|body| {
            let count = body.strip_prefix(&format!("{action}: ")).and_then(|rest| rest.strip_suffix("\n"));
            count.and_then(|count| count.parse().ok()).unwrap_or_else(|| panic!("{action}: {body:?}"))
        })
        .collect();
    assert!(counts.iter().any(|count| *count > 1), "{action}: {counts:?}");
}

#[test]
fn a_singleton_counts_on_across_a_workers_requests() {
    counts_on_across_a_workers_requests("singleton");
}

#[test]
fn a_static_counts_on_across_a_workers_requests() {
    counts_on_across_a_workers_requests("static");
}

#[test]
fn a_capitalized_header_name_reads_lowercase_on_http1() {
    let server = front();

    let reply = server.get("/?do=language", &[("Accept-Language", "fr")]);

    assert_eq!(reply.body, "fr");
}

/// A front controller that answers whether its request holds the `RequestCookies` it parses on the first read, with
/// `/twice` reading `cookies` twice first, and whether the two reads gave the same object. `print_r` shows an object's
/// properties, so a request that holds no `RequestCookies` has parsed none.
const READS_COOKIES: &str = r#"namespace App;

import Sharp.Net.HttpContext;

public class Web
{
    public void main(HttpContext context)
    {
        const request = context.request;
        List<string> parts = [];
        if (request.url.endsWith("/twice")) {
            parts.add(request.cookies["a"] ?? "-");
            parts.add(request.cookies["a"] ?? "-");
            parts.add(request.cookies === request.cookies ? "same" : "different");
        }
        parts.add(Dump.of(request).contains("RequestCookies") ? "parsed" : "unparsed");
        context.response.write(parts.join(" "));
    }
}
"#;

const DUMP: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Dump\n{\n    \
                    [Import(\"print_r\")]\n    private static string text(Any value, bool asString);\n\n    \
                    internal static string of(Any value) => Dump.text(value, true);\n}\n";

/// Spec section 27: `request.cookies` parses the `Cookie` header the first time the handler reads it and keeps the
/// result for the rest of the request, so a request whose handler never reads it parses nothing.
#[test]
fn a_request_parses_its_cookie_header_when_the_handler_first_reads_cookies_and_once() {
    let project = Project::new("reads-cookies", &[("app/Web.sharp", READS_COOKIES), ("app/Dump.sharp", DUMP)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let never = server.get("/never", &[("Cookie", "a=1")]);
    let twice = server.get("/twice", &[("Cookie", "a=1")]);

    assert_eq!((never.status, never.body.as_str()), (200, "unparsed"));
    assert_eq!((twice.status, twice.body.as_str()), (200, "1 1 same parsed"));
}

#[test]
fn a_response_that_sets_two_cookies_sends_both() {
    let server = front();

    let reply = server.get("/?do=cookies", &[]);

    let cookies = set_cookies(&reply);
    assert_eq!(cookies.len(), 2, "{cookies:?}");
    assert!(cookies.iter().any(|line| line.starts_with("a=1;")), "{cookies:?}");
    assert!(cookies.iter().any(|line| line.starts_with("b=2;")), "{cookies:?}");
}

#[test]
fn the_response_has_the_status_headers_and_body_the_request_set() {
    let server = front();

    let made = server.get("/?do=respond", &[]);
    let coded = server.get("/?do=code", &[]);

    assert_eq!(made.status, 201);
    assert_eq!(made.header("X-One"), Some("1"));
    assert_eq!(made.header("Set-Cookie"), Some("flavor=mint; path=/; secure; HttpOnly; SameSite=Lax"));
    assert_eq!(made.header("X-Powered-By"), None, "expose_php is off");
    assert_eq!(made.body, "made");
    assert_eq!(coded.status, 500, "a status outside 100 to 999 gives 500");
    assert_eq!(coded.body, "coded");
}

/// php-http on the front controller that maps its routes with `Routes`.
fn routed() -> &'static Server {
    shared(Path::new(ROUTED), &[])
}

/// The `Cookie` a visit to `sign_in` on `server` sends, which signs its visitor in.
fn signed_in(server: &Server, sign_in: &str) -> String {
    cookie_to_send(&server.get(sign_in, &[]), ".Sharp.Auth").expect("a sign-in sends the cookie `.Sharp.Auth`")
}

#[test]
fn a_route_s_value_reaches_its_handler_as_the_type_its_struct_names() {
    let server = signing_in();
    let cookie = signed_in(&server, "/signin");

    let reply = server.get("/orders/7", &[("Cookie", cookie.as_str())]);

    assert_eq!((reply.status, reply.body.as_str()), (200, r#"{"id":7,"name":"widget"}"#));
}

#[test]
fn a_handler_s_returned_response_is_written_with_its_status_headers_and_body() {
    let server = signing_in();
    let cookie = signed_in(&server, "/signin");

    let allowed = server.get("/orders/7", &[("Cookie", cookie.as_str())]);
    let refused = server.get("/orders/7", &[]);

    assert_eq!(allowed.status, 200);
    assert_eq!(allowed.header("content-type"), Some("application/json"));
    assert_eq!(allowed.body, r#"{"id":7,"name":"widget"}"#);
    assert_eq!((refused.status, refused.body.as_str()), (401, ""));
}

#[test]
fn a_segment_the_route_field_can_not_read_matches_no_route_so_it_answers_404() {
    let server = signing_in();
    let cookie = signed_in(&server, "/signin");

    let reply = server.get("/orders/x", &[("Cookie", cookie.as_str())]);

    assert_eq!((reply.status, reply.body.as_str()), (404, ""));
}

#[test]
fn a_route_s_defaults_reach_its_handler_and_the_query_never_replaces_them() {
    let reply = routed().get("/about?slug=billing", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "about"));
}

#[test]
fn a_path_no_route_matches_answers_404() {
    let reply = routed().get("/nothing", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (404, ""));
}

#[test]
fn a_link_built_from_a_route_path_reaches_that_route() {
    let server = signing_in();
    let cookie = signed_in(&server, "/signin");

    let link = server.get("/go/7", &[]);
    let reached = server.get(link.header("location").unwrap_or("/"), &[("Cookie", cookie.as_str())]);

    assert_eq!((link.status, link.header("location")), (302, Some("/orders/7")));
    assert_eq!((reached.status, reached.body.as_str()), (200, r#"{"id":7,"name":"widget"}"#));
}

#[test]
fn a_route_path_fills_its_segments_and_puts_other_fields_in_the_query() {
    let reply = signing_in().get("/link", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "/users/a%20b%40c?age=7"));
}

#[test]
fn a_path_matched_under_another_method_answers_405() {
    let reply = routed().post("/health", "text/plain", b"");

    assert_eq!((reply.status, reply.body.as_str()), (405, ""));
}

#[test]
fn a_group_s_filter_runs_before_its_routes_and_can_stop_them() {
    let server = signing_in();
    let cookie = signed_in(&server, "/signin");

    let denied = server.get("/orders/8", &[]);
    let allowed = server.get("/orders/8", &[("Cookie", cookie.as_str())]);

    assert_eq!((denied.status, denied.body.as_str()), (401, ""));
    assert_eq!((allowed.status, allowed.body.as_str()), (200, r#"{"id":8,"name":"widget"}"#));
}

#[test]
fn a_route_group_over_its_rate_limit_answers_429_with_retry_after() {
    let server = Server::serving(Path::new(ROUTED), &[]);

    let replies: Vec<Reply> = std::thread::scope(|scope| {
        let requests: Vec<_> = (0..8).map(|_| scope.spawn(|| server.get("/limited/ping", &[]))).collect();
        requests.into_iter().map(|request| request.join().expect("the request's thread")).collect()
    });

    let allowed = replies.iter().filter(|reply| reply.status == 200).count();
    let refused: Vec<&Reply> = replies.iter().filter(|reply| reply.status == 429).collect();
    assert_eq!((allowed, refused.len()), (5, 3), "{replies:?}");
    for reply in refused {
        assert_eq!(reply.header("content-type"), Some("application/problem+json"));
        assert!(reply.body.contains(r#""status":429"#), "{}", reply.body);
        let wait: u32 = reply.header("retry-after").expect("a Retry-After header").parse().expect("whole seconds");
        assert!((1..=60).contains(&wait), "{wait}");
    }
}

/// A front controller whose `/take` takes one of the key `signin`'s 2 permits a minute, answering 200 or 429, whose
/// `/look` answers the same and spends none, and whose `/reset` clears the key, as an app does once a sign-in succeeds.
const RESETTING_WEB: &str = r#"namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.RateLimits;
import Sharp.Time.Duration;

public class Web
{
    public Web(private RateLimits limits) {}

    public void main(HttpContext context)
    {
        if (context.request.url.endsWith("/reset")) {
            this.limits.reset("signin");
            context.response.write("reset");

            return;
        }
        const permitCount = context.request.url.endsWith("/look") ? 0 : 1;
        if (this.limits.take("signin", 2, Duration.ofMinutes(1), permitCount) != null) {
            context.response.status(429);
        }
    }
}
"#;

const RESETTING_MODULE: &str = "namespace App;\n\nimport Sharp.Net.RateLimits;\nimport Sharp.Net.SystemRateLimits;\n\nmodule\n{\n    singleton RateLimits = new SystemRateLimits();\n}\n";

#[test]
fn a_reset_key_has_a_full_windows_permits_again() {
    let project =
        Project::new("rate-reset", &[("app/Web.sharp", RESETTING_WEB), ("app/Module.sharp", RESETTING_MODULE)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let take = || server.get("/take", &[]).status;

    let before: Vec<u16> = (0..3).map(|_| take()).collect();
    assert_eq!(server.get("/reset", &[]).status, 200);
    let after: Vec<u16> = (0..3).map(|_| take()).collect();

    assert_eq!(before, vec![200, 200, 429]);
    assert_eq!(after, vec![200, 200, 429]);
}

#[test]
fn a_take_of_no_permit_spends_none_and_answers_the_wait_once_none_is_left() {
    let project =
        Project::new("rate-look", &[("app/Web.sharp", RESETTING_WEB), ("app/Module.sharp", RESETTING_MODULE)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let status = |path: &str| server.get(path, &[]).status;

    let seen: Vec<u16> = ["/look", "/take", "/look", "/take", "/look", "/take"].into_iter().map(status).collect();

    assert_eq!(seen, vec![200, 200, 200, 200, 429, 429]);
}

/// php-http on the front controller that logs a warning and a debug record on each request, with `level` as `LOG_LEVEL`.
fn logging(level: &str) -> Server {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Logging.sharp"));
    Server::serving(front, &[("LOG_LEVEL", level)])
}

#[test]
fn a_log_call_at_or_above_the_minimum_level_writes_one_json_line_to_stderr() {
    let server = logging("Warning");

    let reply = server.get("/", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "done"));
    assert!(
        server.writes_to_stderr(r#""message":"order failed""#),
        "{}",
        server.stderr.lock().expect("the stderr buffer")
    );
    let stderr = server.stderr.lock().expect("the stderr buffer");
    let lines: Vec<&str> = stderr.lines().filter(|line| line.starts_with('{')).collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    assert!(lines[0].contains(r#""level":"Warning""#), "{}", lines[0]);
    assert!(lines[0].contains(r#""fields":{"orderId":42}"#), "{}", lines[0]);
    assert!(!stderr.contains("order detail"), "{stderr}");
}

/// Spec section 32: an unknown `LOG_LEVEL` stops php-http's start, before it says it is listening, with the error of
/// the `Logger` singleton, which names the six levels.
#[test]
fn an_unknown_log_level_stops_the_start_and_names_the_six_levels() {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Logging.sharp"));

    let printed = stops_before_listening(front, &[("LOG_LEVEL", "Verbose")]);

    assert!(printed.contains("Logger") && printed.contains("ArgumentException"), "{printed}");
    assert!(
        printed.contains(
            r#"Logger: the log level "Verbose" is not one of Trace, Debug, Information, Warning, Error and Critical"#
        ),
        "{printed}"
    );
}

#[test]
fn a_known_log_level_and_no_log_level_both_serve() {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Logging.sharp"));

    let replies: Vec<u16> = [Some("Information"), None]
        .iter()
        .map(|level| {
            let variables: Vec<(&str, &str)> = level.map(|level| ("LOG_LEVEL", level)).into_iter().collect();
            Server::serving(front, &variables).get("/", &[]).status
        })
        .collect();

    assert_eq!(replies, [200, 200]);
}

#[test]
fn a_cors_group_answers_a_preflight_and_marks_an_allowed_origins_response() {
    let server = routed();
    let origin = "https://app.example";
    let send = |method: &str, headers: &[(&str, &str)]| {
        request(&mut server.connection(), method, "/cross/orders", headers, &[])
    };

    let preflight = send("OPTIONS", &[("Origin", origin), ("Access-Control-Request-Method", "POST")]);
    let allowed = send("POST", &[("Origin", origin), ("Content-Type", "application/json")]);
    let other = send("POST", &[("Origin", "https://other.example"), ("Content-Type", "application/json")]);

    assert_eq!((preflight.status, preflight.body.as_str()), (204, ""));
    assert_eq!(preflight.header("access-control-allow-origin"), Some(origin));
    assert_eq!(preflight.header("access-control-allow-methods"), Some("GET, POST"));
    assert_eq!(preflight.header("access-control-allow-headers"), Some("content-type"));
    assert_eq!(preflight.header("access-control-max-age"), Some("600"));
    assert_eq!(preflight.header("vary"), Some("Origin"));
    assert_eq!((allowed.status, allowed.body.as_str()), (201, "made"));
    assert_eq!(allowed.header("access-control-allow-origin"), Some(origin));
    assert_eq!(allowed.header("vary"), Some("Origin"));
    assert_eq!((other.status, other.body.as_str()), (201, "made"));
    assert!(other.headers.iter().all(|(name, _)| !name.to_ascii_lowercase().starts_with("access-control-")));
}

#[test]
fn a_worker_s_first_response_carries_only_the_content_type_its_handler_set() {
    let server = front();

    let reply = server.get("/?do=json", &[]);

    let types: Vec<&str> = reply
        .headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("content-type"))
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(types, ["application/json"]);
    assert_eq!(reply.body, "{\"id\":7}");
}

/// Each way a request ends early ends only that request: the next request on the same connection, which the same
/// worker serves, gets its own response.
fn ends_only_its_request(action: &str, status: u16, body: &str) {
    let server = front();

    let replies = server.get_each(&[&format!("/?do={action}"), "/?do=show&name=next"]);

    assert_eq!((replies[0].status, replies[0].body.as_str()), (status, body), "{action}");
    assert_eq!(replies[1].status, 200, "{action}");
    assert!(replies[1].body.starts_with("name: next\n"), "{action}: {}", replies[1].body);
}

#[test]
fn an_exit_ends_its_request_with_what_it_sent() {
    ends_only_its_request("exit", 200, "bye");
}

#[test]
fn an_uncaught_throw_ends_only_its_request_and_answers_problem_details() {
    ends_only_its_request("throw", 500, PROBLEM_500);
}

/// A project whose front controller's `main` throws `Error("boom")` when the request asks `?throw`, and answers "fine"
/// otherwise, beside the app's `extra` files.
fn throwing_project(name: &str, extra: &[(&str, &str)]) -> Project {
    let index = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
                 public void main(HttpContext context)\n    {\n        \
                 if (context.request.url.endsWith(\"/throw\")) {\n            throw new ArgumentException(\"boom\");\n        }\n        \
                 context.response.write(\"fine\");\n    }\n}\n";
    let mut files = vec![("app/Web.sharp", index)];
    files.extend_from_slice(extra);
    let project = Project::new(name, &files);
    project.compile();
    project
}

#[test]
fn an_uncaught_throw_is_logged_through_the_apps_logger() {
    let project = throwing_project("logged-throw", &[]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let reply = server.get("/throw", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (500, PROBLEM_500));
    assert!(server.writes_to_stderr(r#""level":"Error""#), "{}", server.stderr.lock().expect("the stderr buffer"));
    let stderr = server.stderr.lock().expect("the stderr buffer");
    let lines: Vec<&str> = stderr.lines().filter(|line| line.starts_with('{')).collect();
    assert_eq!(lines.len(), 1, "{stderr}");
    for part in [
        r#""message":"An unhandled exception has occurred while executing the request.""#,
        r#""fields":{"method":"GET","path":"/throw"}"#,
        r#""class":"Sharp.ArgumentException""#,
        r#""message":"boom""#,
    ] {
        assert!(lines[0].contains(part), "{part} is not in {}", lines[0]);
    }
    assert!(!stderr.contains("Uncaught"), "{stderr}");
}

/// A module that binds a `Logger` which writes `reported: <message>` to the standard error.
const REPORTING_MODULE: &str = r#"namespace App;

import Sharp.Logging.Logger;

module
{
    singleton Logger = Reporter;
}
"#;

const REPORTER: &str = r#"namespace App;

import Sharp.IO.Console;
import Sharp.Logging.Logger;

public effect class Reporter : Logger
{
    public Reporter(private Console console) {}

    public override void trace(string message, Map<string, Any> fields = [:]) {}

    public override void debug(string message, Map<string, Any> fields = [:]) {}

    public override void information(string message, Map<string, Any> fields = [:]) {}

    public override void warning(string message, Map<string, Any> fields = [:]) {}

    public override void error(string message, Map<string, Any> fields = [:], Throwable? exception = null)
    {
        this.console.writeError(`reported: ${message}\n`);
    }

    public override void critical(string message, Map<string, Any> fields = [:], Throwable? exception = null) {}
}
"#;

#[test]
fn an_app_binding_of_the_logger_gets_the_throw_and_none_for_a_request_that_succeeds() {
    let project =
        throwing_project("bound-logger", &[("app/Module.sharp", REPORTING_MODULE), ("app/Reporter.sharp", REPORTER)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let fine = server.get("/", &[]);
    assert_eq!((fine.status, fine.body.as_str()), (200, "fine"));
    let thrown = server.get("/throw", &[]);

    assert_eq!(thrown.status, 500);
    let reported = "reported: An unhandled exception has occurred while executing the request.";
    assert!(server.writes_to_stderr(reported), "{}", server.stderr.lock().expect("the stderr buffer"));
    let stderr = server.stderr.lock().expect("the stderr buffer");
    assert_eq!(stderr.matches("reported: ").count(), 1, "{stderr}");
}

/// A module whose `Logger` throws from `error`.
const BROKEN_REPORTER: &str = r#"namespace App;

import Sharp.Logging.Logger;

public effect class Reporter : Logger
{
    public override void trace(string message, Map<string, Any> fields = [:]) {}

    public override void debug(string message, Map<string, Any> fields = [:]) {}

    public override void information(string message, Map<string, Any> fields = [:]) {}

    public override void warning(string message, Map<string, Any> fields = [:]) {}

    public override void error(string message, Map<string, Any> fields = [:], Throwable? exception = null)
    {
        throw new IOException("the logger is down");
    }

    public override void critical(string message, Map<string, Any> fields = [:], Throwable? exception = null) {}
}
"#;

#[test]
fn a_logger_that_throws_still_leaves_the_request_answered_and_the_worker_serving() {
    let project = throwing_project(
        "throwing-logger",
        &[("app/Module.sharp", REPORTING_MODULE), ("app/Reporter.sharp", BROKEN_REPORTER)],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let replies = server.get_each(&["/throw", "/"]);

    assert_eq!((replies[0].status, replies[0].body.as_str()), (500, PROBLEM_500));
    assert_eq!((replies[1].status, replies[1].body.as_str()), (200, "fine"));
    assert!(server.writes_to_stderr("the logger is down"), "{}", server.stderr.lock().expect("the stderr buffer"));
}

/// A local OTLP/HTTP receiver: it keeps the body of each POST it gets and answers each with `status`, `delay` after the
/// body arrived.
struct Receiver {
    address: String,
    bodies: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Receiver {
    fn start(status: u16, delay: Duration) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("the receiver listens");
        let address = listener.local_addr().expect("the receiver's address").to_string();
        let bodies: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
        let kept = Arc::clone(&bodies);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let kept = Arc::clone(&kept);
                std::thread::spawn(move || {
                    let mut writer = stream.try_clone().expect("the connection's writer");
                    let mut reader = BufReader::new(stream);
                    while let Some(body) = read_post(&mut reader) {
                        kept.lock().expect("the bodies").push(body);
                        std::thread::sleep(delay);
                        let answer = format!("HTTP/1.1 {status} Status\r\nContent-Length: 0\r\n\r\n");
                        if writer.write_all(answer.as_bytes()).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        Self { address, bodies }
    }

    fn endpoint(&self) -> String {
        format!("http://{}/v1/logs", self.address)
    }

    /// Every record of the exports the receiver got, once it got at least `count`, polled each 10 ms for up to 15 s.
    fn records(&self, count: usize) -> Vec<ExportedRecord> {
        let ceiling = Instant::now() + Duration::from_secs(15);
        loop {
            let records: Vec<ExportedRecord> =
                self.bodies.lock().expect("the bodies").iter().flat_map(|body| exported_records(body)).collect();
            if records.len() >= count || Instant::now() >= ceiling {
                return records;
            }
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }
}

/// The body of the next POST on the connection, by its `Content-Length`, or none once the connection ends.
fn read_post(reader: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = 0;
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().expect("a Content-Length");
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    Some(body)
}

/// A field of a protobuf message: a varint's value, or the bytes of a fixed64 or length-delimited field.
enum Field {
    Varint(u64),
    Bytes(Vec<u8>),
}

fn read_varint(bytes: &mut &[u8]) -> u64 {
    let mut value = 0;
    let mut shift = 0;
    loop {
        let (byte, rest) = bytes.split_first().expect("a varint's byte");
        *bytes = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

/// Each field of the protobuf message `bytes`, with its number, in order.
fn protobuf_fields(mut bytes: &[u8]) -> Vec<(u64, Field)> {
    let mut fields = Vec::new();
    while !bytes.is_empty() {
        let key = read_varint(&mut bytes);
        let field = match key & 7 {
            0 => Field::Varint(read_varint(&mut bytes)),
            1 | 2 => {
                let length = if key & 7 == 1 { 8 } else { usize::try_from(read_varint(&mut bytes)).expect("a length") };
                let (value, rest) = bytes.split_at(length);
                bytes = rest;
                Field::Bytes(value.to_vec())
            }
            wire => panic!("a field of wire type {wire}"),
        };
        fields.push((key >> 3, field));
    }
    fields
}

/// The length-delimited fields numbered `number`.
fn messages(fields: &[(u64, Field)], number: u64) -> Vec<&[u8]> {
    fields
        .iter()
        .filter_map(|(field, value)| match value {
            Field::Bytes(bytes) if *field == number => Some(bytes.as_slice()),
            _ => None,
        })
        .collect()
}

/// A `KeyValue`'s key, and its `AnyValue`'s string, or none for another kind of value.
fn key_value(bytes: &[u8]) -> (String, Option<String>) {
    let fields = protobuf_fields(bytes);
    let key = String::from_utf8(messages(&fields, 1)[0].to_vec()).expect("a key");
    let value = messages(&fields, 2).first().and_then(|value| {
        messages(&protobuf_fields(value), 1).first().map(|text| String::from_utf8_lossy(text).into_owned())
    });
    (key, value)
}

/// One `LogRecord` an export carried, with its resource's `service.name`.
#[derive(Debug)]
struct ExportedRecord {
    service: Option<String>,
    severity: u64,
    body: String,
    attributes: Vec<(String, Option<String>)>,
}

impl ExportedRecord {
    fn attribute(&self, key: &str) -> Option<&str> {
        self.attributes.iter().find(|(name, _)| name == key).and_then(|(_, value)| value.as_deref())
    }
}

/// The records of OTLP's `ExportLogsServiceRequest` `body`.
fn exported_records(body: &[u8]) -> Vec<ExportedRecord> {
    let mut records = Vec::new();
    for resource_logs in messages(&protobuf_fields(body), 1) {
        let resource_logs = protobuf_fields(resource_logs);
        let service = messages(&resource_logs, 1).first().and_then(|resource| {
            messages(&protobuf_fields(resource), 1)
                .into_iter()
                .map(key_value)
                .find(|(key, _)| key == "service.name")
                .and_then(|(_, value)| value)
        });
        for scope_logs in messages(&resource_logs, 2) {
            for record in messages(&protobuf_fields(scope_logs), 2) {
                let fields = protobuf_fields(record);
                let severity = fields
                    .iter()
                    .find_map(|(number, value)| match value {
                        Field::Varint(severity) if *number == 2 => Some(*severity),
                        _ => None,
                    })
                    .unwrap_or(0);
                let body = messages(&fields, 5)
                    .first()
                    .and_then(|body| {
                        messages(&protobuf_fields(body), 1)
                            .first()
                            .map(|text| String::from_utf8_lossy(text).into_owned())
                    })
                    .unwrap_or_default();
                let attributes = messages(&fields, 6).into_iter().map(key_value).collect();
                records.push(ExportedRecord { service: service.clone(), severity, body, attributes });
            }
        }
    }
    records
}

/// The OTLP variables that turn export on to `receiver`, for the service `shop`.
fn exporting_to(receiver: &Receiver) -> Vec<(&'static str, String)> {
    vec![
        ("OTEL_LOGS_EXPORTER", "otlp".to_owned()),
        ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", receiver.endpoint()),
        ("OTEL_SERVICE_NAME", "shop".to_owned()),
    ]
}

fn variables_of<'a>(variables: &'a [(&'static str, String)]) -> Vec<(&'static str, &'a str)> {
    variables.iter().map(|(name, value)| (*name, value.as_str())).collect()
}

impl Server {
    /// Sends SIGTERM and waits up to 30 s for php-http to exit: whether it did.
    fn terminate(&mut self) -> bool {
        Command::new("kill").args(["-TERM", &self.child.id().to_string()]).status().expect("kill runs");
        let ceiling = Instant::now() + Duration::from_secs(30);
        while self.child.try_wait().expect("php-http's status").is_none() && Instant::now() < ceiling {
            std::thread::park_timeout(Duration::from_millis(20));
        }
        self.child.try_wait().expect("php-http's status").is_some()
    }
}

#[test]
fn the_library_logger_exports_a_throwing_requests_record_over_otlp_and_none_for_a_request_that_succeeds() {
    let receiver = Receiver::start(200, Duration::ZERO);
    let project = throwing_project("otlp-export", &[]);
    let variables = exporting_to(&receiver);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &variables_of(&variables));

    let fine = server.get("/", &[]);
    let thrown = server.get("/throw", &[]);

    assert_eq!((fine.status, thrown.status), (200, 500));
    let records = receiver.records(1);
    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!(records.len(), 1, "{records:?}\n{stderr}");
    let record = &records[0];
    assert_eq!(record.service.as_deref(), Some("shop"));
    assert_eq!(record.severity, 17, "SEVERITY_NUMBER_ERROR");
    assert_eq!(record.body, "An unhandled exception has occurred while executing the request.");
    assert_eq!(record.attribute("method"), Some("GET"));
    assert_eq!(record.attribute("path"), Some("/throw"));
    assert_eq!(record.attribute("exception.type"), Some("Sharp.ArgumentException"));
    assert!(
        stderr.contains(r#""message":"An unhandled exception has occurred while executing the request.""#),
        "{stderr}"
    );
}

#[test]
fn php_http_starts_only_with_an_otlp_log_exporter_it_knows_and_an_endpoint_it_can_send_to() {
    let project = throwing_project("otlp-variables", &[]);
    let front = project.root.join("app/Web.sharp");
    let endpoint = ("OTEL_EXPORTER_OTLP_ENDPOINT", "http://127.0.0.1:4318");

    for exporter in ["none", "console"] {
        let server = Server::serving(&front, &[("OTEL_LOGS_EXPORTER", exporter), endpoint]);
        assert_eq!(server.get("/", &[]).status, 200, "OTEL_LOGS_EXPORTER={exporter}");
    }
    let unset = stops_before_listening(&front, &[endpoint]);
    assert!(
        unset.contains("OTEL_EXPORTER_OTLP_ENDPOINT is set but log export is off: add OTEL_LOGS_EXPORTER=otlp to export, or OTEL_LOGS_EXPORTER=none to keep it off"),
        "{unset}"
    );
    let unknown = stops_before_listening(&front, &[("OTEL_LOGS_EXPORTER", "zipkin")]);
    assert!(
        unknown.contains(r#"OTEL_LOGS_EXPORTER is "zipkin", which is not one of otlp, console and none"#),
        "{unknown}"
    );
    let relative = stops_before_listening(
        &front,
        &[("OTEL_LOGS_EXPORTER", "otlp"), ("OTEL_EXPORTER_OTLP_LOGS_ENDPOINT", "otlp.example.com/v1/logs")],
    );
    assert!(
        relative.contains(r#"OTEL_EXPORTER_OTLP_LOGS_ENDPOINT is "otlp.example.com/v1/logs", which is no absolute http or https URL: write one such as https://otlp.example.com/v1/logs"#),
        "{relative}"
    );
}

/// An app whose `/flood` request logs 5,000 `information` records.
const FLOODING_WEB: &str = r#"namespace App;

import Sharp.Logging.Logger;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private Logger logger) {}

    public void main(HttpContext context)
    {
        for (int index = 0; index < 5000; index += 1) {
            this.logger.information("flood", ["index": index]);
        }
        context.response.write("logged");
    }
}
"#;

#[test]
fn a_full_export_queue_drops_records_and_says_how_many_in_the_loggers_shape() {
    // The receiver never answers, so a batch of 512 leaves the queue only as an export's 10 s end. The queue of 2,048
    // then overflows whenever the app logs more than about 105 records a second, however slow its build.
    let receiver = Receiver::start(200, Duration::MAX);
    let project = Project::new("otlp-flood", &[("app/Web.sharp", FLOODING_WEB)]);
    let variables = exporting_to(&receiver);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &variables_of(&variables));

    assert_eq!(server.get("/flood", &[]).status, 200);

    let warning =
        r#""level":"Warning","message":"OTLP log export dropped records: the queue was full","fields":{"dropped":"#;
    let ceiling = Instant::now() + Duration::from_secs(20);
    while !server.stderr.lock().expect("the stderr buffer").contains(warning) && Instant::now() < ceiling {
        std::thread::park_timeout(Duration::from_millis(20));
    }
    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    let line = stderr
        .lines()
        .find(|line| line.contains(warning))
        .unwrap_or_else(|| panic!("no warning:\n{}", &stderr[stderr.len().saturating_sub(2000)..]));
    assert!(line.starts_with(r#"{"timestamp":""#) && line.ends_with(r#"},"exception":null}"#), "{line}");
}

#[test]
fn an_export_the_endpoint_refuses_writes_its_failure_in_the_loggers_shape() {
    let receiver = Receiver::start(400, Duration::ZERO);
    let project = throwing_project("otlp-refused", &[]);
    let variables = exporting_to(&receiver);
    let mut server = Server::serving(&project.root.join("app/Web.sharp"), &variables_of(&variables));

    assert_eq!(server.get("/throw", &[]).status, 500);
    assert!(server.terminate(), "php-http stops");

    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    assert!(
        stderr.lines().any(|line| line.starts_with(r#"{"timestamp":""#)
            && line.ends_with(r#""level":"Error","message":"OTLP log export failed","fields":{"records":1,"status":400},"exception":null}"#)),
        "{stderr}"
    );
}

#[test]
fn a_stopped_server_sends_the_records_still_queued_before_it_exits() {
    let receiver = Receiver::start(200, Duration::ZERO);
    let project = throwing_project("otlp-stop", &[]);
    let variables = exporting_to(&receiver);
    let mut server = Server::serving(&project.root.join("app/Web.sharp"), &variables_of(&variables));

    assert_eq!(server.get("/throw", &[]).status, 500);
    assert!(server.terminate(), "php-http stops");

    // php-http waited for the receiver's answer before it exited, so the record is there already.
    let records = receiver.records(0);
    assert_eq!(
        records.iter().map(|record| record.body.as_str()).collect::<Vec<_>>(),
        ["An unhandled exception has occurred while executing the request."]
    );
}

#[test]
fn a_scoped_service_takes_the_requests_http_context() {
    let web = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{\n    \
               public Web(private CurrentUser user) {}\n\n    \
               public void main(HttpContext context)\n    {\n        \
               context.response.write(`user: ${this.user.name()}`);\n    }\n}\n";
    let user = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\ninternal class CurrentUser\n{\n    \
                public CurrentUser(private HttpContext context) {}\n\n    \
                internal string name() => this.context.request.headers[\"x-user\"] ?? \"nobody\";\n}\n";
    let module = "namespace App;\n\nimport Sharp.Net.HttpContext;\n\nmodule\n{\n    \
                  scoped CurrentUser(HttpContext context) = new CurrentUser(context);\n}\n";
    let project = Project::new(
        "scoped-context",
        &[("app/Web.sharp", web), ("app/CurrentUser.sharp", user), ("app/Module.sharp", module)],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let ada = server.get("/", &[("X-User", "ada")]);
    let nobody = server.get("/", &[]);

    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!((ada.status, ada.body.as_str()), (200, "user: ada"), "{stderr}");
    assert_eq!((nobody.status, nobody.body.as_str()), (200, "user: nobody"));

    project.write("app/Module.sharp", &module.replace("scoped CurrentUser", "singleton CurrentUser"));
    let refused = project.mago_compile();
    let printed = String::from_utf8_lossy(&refused.stdout);
    assert_eq!(refused.status.code(), Some(1), "{printed}");
    assert!(
        printed.contains(
            "The singleton `CurrentUser` holds the scoped `HttpContext`, which would outlive the scope it belongs to."
        ),
        "{printed}"
    );
}

/// A front controller that counts hits in a tenant's database the way a job does, outside the request's tenant: it
/// emits `Hit` inside `Tenants.run<Tenant>`, which gives the scope the listener is built in the tenant `job.test`, a
/// `JobTenant`, and answers
/// with the count the listener wrote.
const TENANT_JOB_WEB: &str = r#"namespace App;

import Sharp.IO.Files;
import Sharp.Net.HttpContext;
import Sharp.Net.Tenants;
import Sharp.System.Environment;

public class Web
{
    public Web(private Files files, private Environment environment) {}

    public async void main(HttpContext context)
    {
        const folder = this.environment.variable("TENANTS") ?? ".";
        await Tenants.run<Tenant, int>(new JobTenant(`${folder}/job.test.sqlite`), this.hit);
        context.response.write(`job hits: ${await this.files.read(`${folder}/job-hits.txt`) ?? "none"}`);
    }

    private async int hit()
    {
        await emit new Hit(1);

        return 0;
    }
}
"#;

const HIT: &str = "namespace App;\n\ninternal event Hit(int count);\n";

/// A subclass of the app's tenant type, which `Tenants.run<Tenant>` holds as the service of `Tenant`.
const JOB_TENANT: &str =
    "namespace App;\n\ninternal class JobTenant : Tenant\n{\n    public JobTenant(string file) : super(file) {}\n}\n";

const HIT_COUNTER: &str = r#"namespace App;

import Sharp.Data.Database;
import Sharp.IO.Files;
import Sharp.System.Environment;

internal class HitCounter
{
    public HitCounter(private Database database, private Files files, private Environment environment) {}

    internal async void count(Hit hit) on Hit
    {
        await this.database.execute("CREATE TABLE IF NOT EXISTS hits (n INTEGER)");
        await this.database.execute("INSERT INTO hits (n) VALUES (1)");
        const hits = await this.database.scalar("SELECT count(*) FROM hits") as int ?? 0;
        await this.files.write(`${this.environment.variable("TENANTS") ?? "."}/job-hits.txt`, `${hits}`);
    }
}
"#;

#[test]
fn tenants_run_gives_a_jobs_scope_the_tenants_database() {
    let project = Project::new(
        "tenant-job",
        &[
            ("app/Web.sharp", TENANT_JOB_WEB),
            ("app/Hit.sharp", HIT),
            ("app/HitCounter.sharp", HIT_COUNTER),
            ("app/Tenant.sharp", TENANT),
            ("app/JobTenant.sharp", JOB_TENANT),
            ("app/AppTenants.sharp", APP_TENANTS),
            ("app/AppStamps.sharp", APP_STAMPS),
            ("app/Module.sharp", TENANT_MODULE),
        ],
    );
    let folder = project.root.to_str().expect("a path");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[("TENANTS", folder)]);

    let first = server.get("/", &[("Host", "c.test")]);
    let second = server.get("/", &[("Host", "c.test")]);

    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!((first.status, first.body.as_str()), (200, "job hits: 1"), "{stderr}");
    assert_eq!((second.status, second.body.as_str()), (200, "job hits: 2"), "{stderr}");
    assert!(project.root.join("job.test.sqlite").exists());
}

/// A front controller that serves its `Tools` as an MCP server at `/mcp`.
const MCP_WEB: &str = r#"namespace App;

import Sharp.Net.HttpContext;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Tools tools) {}

    public void main(HttpContext context)
    {
        new Routes(context).mcp(new RoutePath<McpRoute>("/mcp"), this.tools);
    }
}
"#;

const MCP_ROUTE: &str = "namespace App;\n\ninternal struct McpRoute\n{\n}\n";

const MCP_TOOLS: &str = r#"namespace App;

import Sharp.Net.McpTool;

public class Tools
{
    [McpTool("Adds two numbers.")]
    public int add(Sum sum) => sum.a + sum.b;
}
"#;

const MCP_SUM: &str = "namespace App;\n\ninternal struct Sum\n{\n    public Sum(internal int a { get; }, internal int b { get; }) {}\n}\n";

const MCP_MODULE: &str = "namespace App;\n\nmodule\n{\n    transient Tools = Tools;\n}\n";

#[test]
fn an_mcp_server_lists_and_calls_its_tools_and_refuses_bad_arguments() {
    let project = Project::new(
        "mcp",
        &[
            ("app/Web.sharp", MCP_WEB),
            ("app/McpRoute.sharp", MCP_ROUTE),
            ("app/Tools.sharp", MCP_TOOLS),
            ("app/Sum.sharp", MCP_SUM),
            ("app/Module.sharp", MCP_MODULE),
        ],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let send = |body: &str| server.post("/mcp", "application/json", body.as_bytes());

    let listed = send(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let called =
        send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"add","arguments":{"a":2,"b":3}}}"#);
    let refused =
        send(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add","arguments":{"a":"two"}}}"#);

    let stderr = server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!(listed.status, 200, "{stderr}");
    assert_eq!(
        listed.body,
        r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"add","description":"Adds two numbers.","inputSchema":{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"a":{"type":"integer"},"b":{"type":"integer"}},"required":["a","b"]}}]}}"#
    );
    assert_eq!(
        called.body,
        r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"5"}],"isError":false}}"#
    );
    assert!(refused.body.contains(r#""error":{"code":-32602,"message":"Invalid params""#), "{}", refused.body);
}

/// Tools of each kind: named, `async`, refusing, throwing, holding itself, and inherited from a base class.
const MCP_SHOP_TOOLS: &str = r#"namespace App;

import Sharp.Net.McpTool;

public class Tools : LibraryTools
{
    [McpTool("Reads one swipe.", name: "swipe.get")]
    public Swipe swipe(Ask ask) => new Swipe(ask.id);

    [McpTool("Reads a block.")]
    public async Result<Block, Missing> block(Ask ask)
    {
        if (ask.id < 0) {
            return Result.Err(new Missing("no block"));
        }

        return Result.Ok(new Block(ask.id, [new Block(ask.id + 1, [])]));
    }

    [McpTool("Fails.", name: "swipe.fail")]
    public int fail(Ask ask) => throw new InvalidOperationException("secret detail");
}
"#;

const MCP_LIBRARY_TOOLS: &str = r#"namespace App;

import Sharp.Net.McpTool;

public class LibraryTools
{
    [McpTool("Says the shelf.")]
    public string shelf(Ask ask) => "A1";
}
"#;

const MCP_ASK: &str = "namespace App;\n\ninternal struct Ask\n{\n    public Ask(internal int id { get; }) {}\n}\n";

const MCP_SWIPE: &str =
    "namespace App;\n\ninternal struct Swipe\n{\n    public Swipe(internal int id { get; }) {}\n}\n";

const MCP_BLOCK: &str = r#"namespace App;

internal struct Block
{
    public Block(internal int id { get; }, internal List<Block> blocks { get; }) {}
}
"#;

const MCP_MISSING: &str = r#"namespace App;

internal class Missing : Error
{
    public Missing(public string message { get; }) {}
}
"#;

#[test]
fn an_mcp_server_answers_each_kind_of_tool() {
    let project = Project::new(
        "mcp-shop",
        &[
            ("app/Web.sharp", MCP_WEB),
            ("app/McpRoute.sharp", MCP_ROUTE),
            ("app/Tools.sharp", MCP_SHOP_TOOLS),
            ("app/LibraryTools.sharp", MCP_LIBRARY_TOOLS),
            ("app/Ask.sharp", MCP_ASK),
            ("app/Swipe.sharp", MCP_SWIPE),
            ("app/Block.sharp", MCP_BLOCK),
            ("app/Missing.sharp", MCP_MISSING),
            ("app/Module.sharp", MCP_MODULE),
        ],
    );
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
    let send = |body: &str| server.post("/mcp", "application/json", body.as_bytes());
    let call = |name: &str, id: i32| {
        send(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"{name}","arguments":{{"id":{id}}}}}}}"#
        ))
        .body
    };
    let answered = |result: &str| format!(r#"{{"jsonrpc":"2.0","id":1,"result":{result}}}"#);

    let listed = send(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#);
    let stderr = || server.stderr.lock().expect("the stderr buffer").clone();
    assert_eq!(listed.status, 200, "{}", stderr());
    let input = r#""inputSchema":{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}"#;
    let swipe = r#""outputSchema":{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"id":{"type":"integer"}},"required":["id"]}"#;
    let block = r##""outputSchema":{"$schema":"https://json-schema.org/draft/2020-12/schema","type":"object","properties":{"id":{"type":"integer"},"blocks":{"type":"array","items":{"$ref":"#"}}},"required":["id","blocks"]}"##;
    assert_eq!(
        listed.body,
        answered(&format!(
            r#"{{"tools":[{{"name":"shelf","description":"Says the shelf.",{input}}},{{"name":"swipe.get","description":"Reads one swipe.",{input},{swipe}}},{{"name":"block","description":"Reads a block.",{input},{block}}},{{"name":"swipe.fail","description":"Fails.",{input}}}]}}"#
        ))
    );
    assert_eq!(call("shelf", 1), answered(r#"{"content":[{"type":"text","text":"A1"}],"isError":false}"#));
    assert_eq!(
        call("swipe.get", 7),
        answered(r#"{"content":[{"type":"text","text":"{\"id\":7}"}],"isError":false,"structuredContent":{"id":7}}"#),
        "{}",
        stderr()
    );
    assert_eq!(
        call("block", 1),
        answered(
            r#"{"content":[{"type":"text","text":"{\"id\":1,\"blocks\":[{\"id\":2,\"blocks\":[]}]}"}],"isError":false,"structuredContent":{"id":1,"blocks":[{"id":2,"blocks":[]}]}}"#
        )
    );
    assert_eq!(call("block", -1), answered(r#"{"content":[{"type":"text","text":"no block"}],"isError":true}"#));
    assert_eq!(
        call("swipe.fail", 1),
        answered(r#"{"content":[{"type":"text","text":"An error occurred invoking 'swipe.fail'."}],"isError":true}"#)
    );
    assert!(server.writes_to_stderr("secret detail"), "{}", stderr());
}

/// A front controller whose `/orders` group's filter writes the endpoint it reads after `next` returns as a header, and
/// whose route's handler writes the endpoint it reads.
const ENDPOINT_WEB: &str = r#"namespace App;

import Sharp.Async;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public void main(HttpContext context)
    {
        new Routes(context).group("/orders", this.filter, (Routes orders) => orders.get(
            new RoutePath<OrderRoute>("/orders/{id}"),
            (HttpContext c, OrderRoute route) => HttpResponse.text(`handler: ${c.endpoint?.pattern ?? "none"}`),
        ));
    }

    private async HttpResponse filter(HttpContext context, Function<Async<HttpResponse>(HttpContext)> next)
    {
        const response = await next(context);
        context.response.header("x-endpoint", context.endpoint?.pattern ?? "none");

        return response;
    }
}
"#;

const ORDER_ROUTE: &str =
    "namespace App;\n\ninternal struct OrderRoute\n{\n    public OrderRoute(public int id { get; }) {}\n}\n";

/// A front controller whose handlers each write a console line before they return their response.
const PRINTING_WEB: &str = r#"namespace App;

import Sharp.IO.Console;
import Sharp.Net.HttpContext;
import Sharp.Net.HttpResponse;
import Sharp.Net.RoutePath;
import Sharp.Net.Routes;

public class Web
{
    public Web(private Console console) {}

    public void main(HttpContext context)
    {
        this.console.writeLine("asked");
        new Routes(context)
            .get(new RoutePath<Page>("/moved"), this.moved)
            .get(new RoutePath<Page>("/page"), this.page);
    }

    private HttpResponse moved(HttpContext context, Page page)
    {
        this.console.writeLine("moving");

        return HttpResponse.redirect("/there");
    }

    private HttpResponse page(HttpContext context, Page page)
    {
        this.console.writeLine("showing");

        return HttpResponse.text("the page");
    }
}
"#;

/// Spec section 27: what a program prints goes to the server's log, and the response is what the request writes to it.
#[test]
fn a_console_line_leaves_the_response_its_status_and_headers() {
    let page = "namespace App;\n\ninternal struct Page\n{\n    public Page() {}\n}\n";
    let project = Project::new("printing", &[("app/Web.sharp", PRINTING_WEB), ("app/Page.sharp", page)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let moved = server.get("/moved", &[]);
    let head = request(&mut server.connection(), "HEAD", "/by-head", &[], &[]);
    let page = server.get("/page", &[]);

    assert_eq!((moved.status, moved.header("location")), (302, Some("/there")));
    assert_eq!(head.status, 404);
    assert_eq!((page.status, page.body.as_str()), (200, "the page"));
    assert_eq!(page.header("content-type"), Some("text/plain; charset=utf-8"));
    assert!(server.writes_to_stderr("showing"), "{}", server.stderr.lock().expect("the stderr buffer"));
    let written = server.stderr.lock().expect("the stderr buffer").clone();
    // Each request writes a line, the HEAD request's too.
    assert_eq!((written.matches("asked").count(), written.matches("moving").count()), (3, 1), "{written}");
    assert!(!written.contains("Warning"), "{written}");
}

#[test]
fn a_matched_routes_endpoint_reaches_its_handler_and_its_groups_filter() {
    let project = Project::new("endpoint", &[("app/Web.sharp", ENDPOINT_WEB), ("app/OrderRoute.sharp", ORDER_ROUTE)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let matched = server.get("/orders/5", &[]);
    let unmatched = server.get("/orders", &[]);

    let endpoint = |reply: &Reply| {
        reply.headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("x-endpoint")).map(|(_, value)| value.clone())
    };
    assert_eq!((matched.status, matched.body.as_str()), (200, "handler: /orders/{id}"));
    assert_eq!(endpoint(&matched).as_deref(), Some("/orders/{id}"));
    assert_eq!(unmatched.status, 404);
    assert_eq!(endpoint(&unmatched).as_deref(), Some("none"));
}

/// Two hosts, each a tenant with its own SQLite file, which the app's scoped `Database` opens for the tenant the
/// `TenantStore` binding serves: php-http awaits the store's `find` for each request's host before it builds the
/// request's services. The app's `SecurityStamps` awaits its lookup too.
const TENANT_MODULE: &str = r#"namespace App;

import Sharp.Data.Database;
import Sharp.Data.SystemSqliteDatabase;
import Sharp.Net.SecurityStamps;
import Sharp.Net.TenantStore;

module
{
    singleton TenantStore<Tenant> = AppTenants;
    singleton SecurityStamps = AppStamps;
    scoped Database(Tenant tenant) = new SystemSqliteDatabase(tenant.file);
}
"#;

const APP_STAMPS: &str = r#"namespace App;

import Sharp.Net.SecurityStamps;

internal effect class AppStamps : SecurityStamps
{
    public override async string? stamp(string user) => await this.lookup(user);

    private async string? lookup(string user) => user;
}
"#;

/// A front controller that takes no service built from the tenant, which answers on a host no tenant serves.
const HEALTH_WEB: &str = r#"namespace App;

import Sharp.Net.HttpContext;

public class Web
{
    public void main(HttpContext context)
    {
        context.response.write("ok");
    }
}
"#;

const TENANT: &str =
    "namespace App;\n\ninternal class Tenant\n{\n    public Tenant(public string file { get; }) {}\n}\n";

const APP_TENANTS: &str = r#"namespace App;

import Sharp.Net.TenantStore;
import Sharp.System.Environment;

internal effect class AppTenants : TenantStore<Tenant>
{
    public AppTenants(private Environment environment) {}

    public override async Tenant? find(string host)
    {
        const folder = await this.folder();

        return host.endsWith(".test") && !host.startsWith("c.") ? new Tenant(`${folder}/${host}.sqlite`) : null;
    }

    private async string folder() => this.environment.variable("TENANTS") ?? ".";
}
"#;

const TENANT_WEB: &str = r#"namespace App;

import Sharp.Data.Database;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private Database database) {}

    public async void main(HttpContext context)
    {
        await this.database.execute("CREATE TABLE IF NOT EXISTS hits (n INTEGER)");
        await this.database.execute("INSERT INTO hits (n) VALUES (1)");
        context.response.write(`hits: ${await this.database.scalar("SELECT count(*) FROM hits") as int ?? 0}`);
    }
}
"#;

#[test]
fn each_host_reads_its_own_tenants_database_and_an_unknown_host_answers_404() {
    let project = Project::new(
        "tenants",
        &[
            ("app/Web.sharp", TENANT_WEB),
            ("app/Tenant.sharp", TENANT),
            ("app/AppTenants.sharp", APP_TENANTS),
            ("app/AppStamps.sharp", APP_STAMPS),
            ("app/Module.sharp", TENANT_MODULE),
        ],
    );
    let folder = project.root.to_str().expect("a path");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[("TENANTS", folder)]);
    let tenant_free = Project::new(
        "tenant-free",
        &[
            ("app/Web.sharp", HEALTH_WEB),
            ("app/Tenant.sharp", TENANT),
            ("app/AppTenants.sharp", APP_TENANTS),
            ("app/AppStamps.sharp", APP_STAMPS),
            ("app/Module.sharp", TENANT_MODULE),
        ],
    );
    let health = Server::serving(&tenant_free.root.join("app/Web.sharp"), &[("TENANTS", folder)]);
    let unknown = health.get("/", &[("Host", "c.test")]);

    let replies: Vec<(u16, String)> = ["a.test", "a.test", "b.test", "c.test"]
        .iter()
        .map(|host| {
            let reply = server.get("/", &[("Host", host)]);
            (reply.status, reply.body)
        })
        .collect();

    assert_eq!(
        replies,
        [
            (200, "hits: 1".to_owned()),
            (200, "hits: 2".to_owned()),
            (200, "hits: 1".to_owned()),
            (
                404,
                r#"{"type":"https://tools.ietf.org/html/rfc9110#section-15.5.5","title":"No tenant serves the host c.test.","status":404}"#
                    .to_owned()
            ),
        ]
    );
    assert_eq!((unknown.status, unknown.body.as_str()), (200, "ok"));
    assert!(project.root.join("a.test.sqlite").exists() && project.root.join("b.test.sqlite").exists());
    assert!(!server.writes_to_stderr("No tenant"), "{}", server.stderr.lock().expect("the stderr buffer"));
}

#[test]
fn a_fatal_error_ends_only_its_request_and_answers_problem_details() {
    ends_only_its_request("fatal", 500, PROBLEM_500);
}

#[test]
fn a_throw_after_writing_answers_500_with_problem_details() {
    ends_only_its_request("write-then-throw", 500, PROBLEM_500);
}

#[test]
fn a_throw_answers_500_with_problem_details_and_none_of_its_headers() {
    let server = front();

    let reply = server.get("/?do=cookie-then-throw", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (500, PROBLEM_500));
    assert_eq!(reply.headers.iter().filter(|(name, _)| name.eq_ignore_ascii_case("set-cookie")).count(), 0);
    assert_eq!(reply.header("content-type"), Some("application/problem+json"));
}

#[test]
fn a_fatal_error_answers_500_with_problem_details() {
    let server = Server::start();

    let reply = server.get("/?do=fatal", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (500, PROBLEM_500));
    assert!(server.writes_to_stderr("stopped"), "{}", server.stderr.lock().expect("the stderr buffer"));
}

/// A front controller that answers "Hello", and with `?grow` adds to a list until the process holds more than its budget.
const GROWING: &str = r#"namespace App;

import Sharp.Interop.PhpGlobals;
import Sharp.Interop.Superglobal;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private PhpGlobals globals) { }

    public void main(HttpContext context)
    {
        if (this.globals.read(Superglobal.Get, "grow") is string) {
            List<string> items = [];
            while (items.count() >= 0) {
                items.add("x");
            }
        }
        context.response.write("Hello");
    }
}
"#;

/// Each `grow` request adds to a list until the process holds more than its 64 MiB budget, `extra.sharp.server`'s
/// `heap-hard-limit`.
#[test]
fn a_request_past_the_memory_budget_answers_500_with_problem_details_and_the_server_keeps_serving() {
    let project = Project::new("memory-budget", &[("app/Web.sharp", GROWING)]);
    project.server("heap-hard-limit = 67108864\n");
    project.compile();
    let mut server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    for round in 0..10 {
        let grown = server.get("/?grow", &[]);
        let next = server.get("/", &[]);

        assert_eq!((grown.status, grown.body.as_str()), (500, PROBLEM_500), "round {round}");
        assert_eq!((next.status, next.body.as_str()), (200, "Hello"), "round {round}");
    }

    assert!(
        server.writes_to_stderr("Allowed memory size of 67108864 bytes exhausted"),
        "{}",
        server.stderr.lock().expect("the stderr buffer")
    );
    assert!(server.child.try_wait().expect("php-http's state").is_none(), "php-http is still running");
}

#[test]
fn a_form_post_reaches_the_app_s_post_fields() {
    let server = front();

    let reply = server.post("/?do=form", "application/x-www-form-urlencoded", b"field=posted+value&other=1");

    assert_eq!((reply.status, reply.body.as_str()), (200, "field: posted value"));
}

#[test]
fn an_uploaded_file_reaches_the_app_s_files() {
    let server = front();
    let body = "--edge\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"note.txt\"\r\n\
        Content-Type: text/plain\r\n\r\nuploaded text\r\n--edge--\r\n";

    let reply = server.post("/?do=upload", "multipart/form-data; boundary=edge", body.as_bytes());

    assert_eq!(reply.status, 200);
    assert!(reply.body.contains("filename=\"note.txt\"") && reply.body.contains("uploaded text"), "{}", reply.body);
}

/// The front controller reads `$_POST` first, then `$_FILES`, both filled by the one read of the form, on a worker
/// whose last request built both empty.
#[test]
fn an_uploaded_file_reaches_the_app_s_files_after_its_post_fields() {
    let server = front();
    let body = "--edge\r\nContent-Disposition: form-data; name=\"field\"\r\n\r\nposted\r\n\
        --edge\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"note.txt\"\r\n\
        Content-Type: text/plain\r\n\r\nuploaded text\r\n--edge--\r\n";

    let mut stream = server.connection();
    let empty = request(&mut stream, "GET", "/?do=fields-then-upload", &[], &[]);
    let content_type = [("Content-Type", "multipart/form-data; boundary=edge")];
    let reply = request(&mut stream, "POST", "/?do=fields-then-upload", &content_type, body.as_bytes());

    assert_eq!((empty.status, empty.body.as_str()), (200, "body: -"));
    assert_eq!(reply.status, 200);
    assert!(reply.body.contains("filename=\"note.txt\"") && reply.body.contains("uploaded text"), "{}", reply.body);
}

#[test]
fn the_raw_body_reads_from_php_input() {
    let server = front();

    let reply = server.post("/?do=input", "application/json", br#"{"raw": true}"#);

    assert_eq!((reply.status, reply.body.as_str()), (200, "input: {\"raw\": true}"));
}

/// A body past the server's limit gets 413 before the app runs, so the reply holds nothing the front controller wrote.
#[test]
fn a_body_over_30_000_000_bytes_gets_413() {
    let server = front();

    let reply = server.post("/?do=form", "application/x-www-form-urlencoded", &vec![b'a'; 30_000_001]);

    assert_eq!((reply.status, reply.body.as_str()), (413, ""));
}

#[test]
fn memory_limit_returns_to_its_configured_value_after_each_request() {
    let server = front();

    let replies = server.get_each(&["/?do=raise", "/?do=limit", "/?do=raise", "/?do=limit"]);

    assert_eq!(replies[1].body, "memory_limit 128M");
    assert_eq!(replies[3].body, "memory_limit 128M");
}

/// The front controller writes "first", flushes, sleeps 1 s and writes "second": the flushed text arrives while the
/// request still sleeps.
#[test]
fn a_flush_sends_what_the_app_wrote_before_the_request_ends() {
    let server = front();
    let mut reader = send(&server, b"GET /?do=stream HTTP/1.1\r\nHost: localhost\r\n\r\n");

    let (status, headers) = read_head(&mut reader);
    let reply = Reply { status, headers, body: String::new(), bytes: Vec::new() };
    assert_eq!((reply.status, reply.header("transfer-encoding")), (200, Some("chunked")), "{reply:?}");
    let first = read_chunk(&mut reader).expect("a first chunk");
    let first_arrived = Instant::now();
    let mut rest = Vec::new();
    while let Some(chunk) = read_chunk(&mut reader) {
        rest.extend(chunk);
    }
    let ended = Instant::now();

    assert_eq!(String::from_utf8_lossy(&first), "first\n");
    assert_eq!(String::from_utf8_lossy(&rest), "second\n");
    assert!(ended - first_arrived >= Duration::from_millis(900), "{:?} between them", ended - first_arrived);
}

/// A GET of the front controller's `finish`, which writes "body", calls `fastcgi_finish_request()`, then reads a FIFO
/// until the test releases it: the whole response arrives while the request still holds, and once released, the
/// connection answers its next request.
#[test]
fn a_finished_response_reaches_the_client_before_the_request_ends() {
    let server = front();
    let fifo = Fifo::new("finished");
    let mut stream = server.connection();

    let finished = request(&mut stream, "GET", &format!("/?do=finish&fifo={}", fifo.path.display()), &[], &[]);
    fifo.release();
    let next = request(&mut stream, "GET", "/?do=show&name=next", &[], &[]);

    assert_eq!((finished.status, finished.body.as_str()), (200, "body"));
    assert_eq!(next.status, 200);
    assert!(next.body.starts_with("name: next\n"), "{next:?}");
}

/// A GET of the front controller's `finish-twice`, which writes "body", calls `context.response.finish()`, writes
/// "later" and calls it again: the client gets the response once, holding what it wrote before the first call alone,
/// the request logs no error, and the worker answers the next request.
#[test]
fn a_second_finish_does_nothing_and_later_writes_are_dropped() {
    let server = Server::start();

    let replies = server.get_each(&["/?do=finish-twice", "/?do=show&name=next"]);

    assert_eq!((replies[0].status, replies[0].body.as_str()), (200, "body"));
    assert_eq!(replies[1].status, 200);
    assert!(replies[1].body.starts_with("name: next\n"), "{}", replies[1].body);
    assert!(!server.stderr.lock().expect("the stderr buffer").contains("PHP "), "no error is logged");
}

/// A response far larger than the socket's send buffer, read 64 KiB at a time, arrives whole and in order.
#[test]
fn a_response_larger_than_the_socket_buffer_reaches_a_slow_reader_whole() {
    let server = front();
    let mut reader = BufReader::with_capacity(
        64 * 1024,
        send(&server, b"GET /?do=large HTTP/1.1\r\nHost: localhost\r\n\r\n").into_inner(),
    );

    let reply = read_reply(&mut SlowReader(&mut reader));

    assert_eq!(reply.status, 200);
    assert!(reply.body == "0123456789".repeat(1_000_000), "{} bytes", reply.body.len());
}

/// A reader that takes at most 64 KiB a read and pauses 1 ms before each, as a slow client reads.
struct SlowReader<'a>(&'a mut BufReader<TcpStream>);

impl Read for SlowReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        std::thread::sleep(Duration::from_millis(1));
        let length = buffer.len().min(64 * 1024);
        self.0.read(&mut buffer[..length])
    }
}

impl BufRead for SlowReader<'_> {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        std::thread::sleep(Duration::from_millis(1));
        self.0.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.0.consume(amount);
    }
}

#[test]
fn two_requests_on_one_connection_are_both_answered() {
    let server = front();

    let replies = server.get_each(&["/?do=show&name=one", "/?do=show&name=two"]);

    assert!(replies[0].body.starts_with("name: one\n"), "{}", replies[0].body);
    assert!(replies[1].body.starts_with("name: two\n"), "{}", replies[1].body);
}

#[test]
fn connection_close_closes_the_connection_after_its_response() {
    let server = front();
    let mut reader = send(&server, b"GET /?do=show&name=last HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");

    let reply = read_reply(&mut reader);

    assert!(reply.body.starts_with("name: last\n"), "{}", reply.body);
    assert!(closed(&mut reader), "the connection stays open");
}

#[test]
fn an_http_1_0_request_closes_the_connection_unless_it_asks_to_keep_it_alive() {
    let server = front();
    let mut plain = send(&server, b"GET /?do=show&name=old HTTP/1.0\r\n\r\n");
    let mut kept = send(&server, b"GET /?do=show&name=kept HTTP/1.0\r\nConnection: keep-alive\r\n\r\n");

    let reply = read_reply(&mut plain);
    let first = read_reply(&mut kept);
    kept.get_mut().write_all(b"GET /?do=show&name=again HTTP/1.0\r\nConnection: keep-alive\r\n\r\n").expect("sent");
    let second = read_reply(&mut kept);

    assert!(reply.body.starts_with("name: old\n"), "{}", reply.body);
    assert!(closed(&mut plain), "an HTTP/1.0 connection stays open");
    assert!(first.body.starts_with("name: kept\n"), "{}", first.body);
    assert!(second.body.starts_with("name: again\n"), "{}", second.body);
}

#[test]
fn pipelined_requests_are_answered_in_order() {
    let server = front();
    let mut reader = send(
        &server,
        b"GET /?do=show&name=one HTTP/1.1\r\nHost: localhost\r\n\r\nGET /?do=show&name=two HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );

    let first = read_reply(&mut reader);
    let second = read_reply(&mut reader);

    assert!(first.body.starts_with("name: one\n"), "{}", first.body);
    assert!(second.body.starts_with("name: two\n"), "{}", second.body);
}

/// Two keep-alive connections are each served once, and stay idle 50 ms, so every worker parks. Then one sends a
/// `stream` request, which writes a chunk, runs 1 s of PHP and writes its second, and the other sends a `now` request
/// once the stream's first chunk arrives: its answer comes while the stream's second chunk has not.
#[test]
fn a_request_is_read_while_another_connection_runs_php() {
    let server = front();
    let mut streaming = server.connection();
    let mut other = server.connection();
    assert_eq!(request(&mut streaming, "GET", "/?do=show&name=one", &[], &[]).status, 200);
    assert_eq!(request(&mut other, "GET", "/?do=show&name=two", &[], &[]).status, 200);
    let idle = Instant::now() + Duration::from_millis(50);
    while let Some(left) = idle.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        std::thread::park_timeout(left);
    }

    streaming.write_all(b"GET /?do=stream HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("sent");
    let mut stream = BufReader::new(streaming);
    let (status, _) = read_head(&mut stream);
    let first = read_chunk(&mut stream);
    let answer = request(&mut other, "GET", "/?do=now", &[], &[]);
    stream.get_ref().set_nonblocking(true).expect("a nonblocking read");
    let second = stream.fill_buf().map(|pending| pending.len());
    stream.get_ref().set_nonblocking(false).expect("a blocking read");

    assert_eq!(status, 200);
    assert_eq!(first.as_deref(), Some(&b"first\n"[..]));
    assert!(answer.body.starts_with("now "), "{answer:?}");
    assert!(
        matches!(&second, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "the stream's second chunk came first: {second:?}"
    );
}

/// With every other worker running a `hold` request, the first connection sends a `stream` request, which runs 1 s,
/// and its next request in one write. The second connection sends its request once the stream's head arrives, so it
/// waits while its request is ready, and the free worker serves it before the first connection's second request: each
/// is a `now` request, which prints the monotonic clock every worker reads, at the request's start.
#[test]
fn a_connection_with_its_next_request_waiting_lets_another_connection_go_first() {
    let server = Server::start();
    let mut second = server.connection();
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let fifos: Vec<Fifo> = (1..workers).map(|hold| Fifo::new(&format!("turns-{hold}"))).collect();
    let busy: Vec<_> = fifos.iter().map(|fifo| held(&server, fifo)).collect();
    let mut first = send(
        &server,
        b"GET /?do=stream HTTP/1.1\r\nHost: localhost\r\n\r\nGET /?do=now HTTP/1.1\r\nHost: localhost\r\n\r\n",
    );
    let (status, _) = read_head(&mut first);
    assert_eq!(status, 200);
    second.write_all(b"GET /?do=now HTTP/1.1\r\nHost: localhost\r\n\r\n").expect("sent");

    while read_chunk(&mut first).is_some() {}
    let first_next = read_reply(&mut first).body;
    let second_reply = read_reply(&mut BufReader::new(second)).body;

    let now = |body: &str| -> u64 {
        body.strip_prefix("now ")
            .and_then(|rest| rest.parse().ok())
            .unwrap_or_else(|| panic!("no clock reading: {body:?}"))
    };
    assert!(
        now(&second_reply) < now(&first_next),
        "the first connection's second request ran first: {first_next:?}, then {second_reply:?}"
    );
    for (fifo, mut reader) in fifos.iter().zip(busy) {
        fifo.release();
        while read_chunk(&mut reader).is_some() {}
    }
}

#[test]
fn a_chunked_request_body_reaches_php_input_whole() {
    let server = front();
    let mut reader = send(
        &server,
        b"POST /?do=input HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n\
          5\r\n{\"raw\r\n8\r\n\": true}\r\n0\r\n\r\n",
    );

    let reply = read_reply(&mut reader);

    assert_eq!((reply.status, reply.body.as_str()), (200, "input: {\"raw\": true}"));
}

/// With every worker running a `hold` request, which writes "held" and then reads a FIFO of its own until the test
/// writes it, and as many more holds waiting for a worker, a malformed request gets its 400 before any hold ends. Then
/// the test writes each FIFO in the order the holds were sent, and each hold ends.
#[test]
fn a_malformed_request_gets_400_while_every_worker_runs_a_held_request() {
    let server = Server::start();
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let holds: Vec<_> = (0..2 * workers)
        .map(|hold| {
            let fifo = Fifo::new(&format!("held-{hold}"));
            if hold < workers {
                let reader = held(&server, &fifo);
                return (fifo, reader);
            }
            let head = format!("GET /?do=hold&fifo={} HTTP/1.1\r\nHost: localhost\r\n\r\n", fifo.path.display());
            let reader = send(&server, head.as_bytes());
            (fifo, reader)
        })
        .collect();

    let mut malformed = send(&server, b"GET / HTTP/1.1\r\nHost localhost\r\n\r\n");
    let mut line = String::new();
    let answered = malformed.read_line(&mut line);
    for (hold, (fifo, mut reader)) in holds.into_iter().enumerate() {
        fifo.release();
        if hold >= workers {
            read_head(&mut reader);
        }
        while read_chunk(&mut reader).is_some() {}
    }

    assert!(answered.is_ok(), "no answer: {answered:?}");
    assert!(line.starts_with("HTTP/1.1 400 "), "{line:?}");
}

#[test]
fn expect_100_continue_gets_100_continue_before_the_body_is_read() {
    let server = front();
    let mut reader = send(
        &server,
        b"POST /?do=input HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 13\r\nExpect: 100-continue\r\n\r\n",
    );

    let interim = read_reply(&mut reader);
    reader.get_mut().write_all(br#"{"raw": true}"#).expect("the body is sent");
    let reply = read_reply(&mut reader);

    assert_eq!(interim.status, 100);
    assert_eq!((reply.status, reply.body.as_str()), (200, "input: {\"raw\": true}"));
}

#[test]
fn a_head_of_more_than_100_headers_gets_431_and_the_connection_closes() {
    let server = front();
    let headers: String = (0..101).map(|index| format!("X-Field-{index}: {index}\r\n")).collect();
    let mut reader = send(&server, format!("GET / HTTP/1.1\r\nHost: localhost\r\n{headers}\r\n").as_bytes());

    let reply = read_reply(&mut reader);

    assert_eq!(reply.status, 431);
    assert!(closed(&mut reader), "the connection stays open");
}

#[test]
fn a_head_past_32_kib_answers_431() {
    let server = front();
    let long = "x".repeat(40 * 1024);
    let mut reader = send(&server, format!("GET / HTTP/1.1\r\nHost: localhost\r\nX-Long: {long}\r\n\r\n").as_bytes());

    let reply = read_reply(&mut reader);

    assert_eq!(reply.status, 431);
    assert!(closed(&mut reader), "the connection stays open");
}

#[test]
fn a_request_line_past_8_kib_answers_414() {
    let server = front();
    let query = "x".repeat(9 * 1024);
    let mut reader = send(&server, format!("GET /?q={query} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes());

    let reply = read_reply(&mut reader);

    assert_eq!(reply.status, 414);
    assert!(closed(&mut reader), "the connection stays open");
}

#[test]
fn a_malformed_request_gets_400_and_the_connection_closes() {
    let server = front();
    let mut reader = send(&server, b"GET / HTTP/1.1\r\nHost localhost\r\n\r\n");

    let reply = read_reply(&mut reader);

    assert_eq!(reply.status, 400);
    assert!(closed(&mut reader), "the connection stays open");
}

#[test]
fn a_request_with_a_header_that_is_not_utf8_is_refused_with_400() {
    let server = front();
    let mut reader = send(&server, b"GET /?do=show HTTP/1.1\r\nHost: localhost\r\nX-Name: bad\xFF\r\n\r\n");

    let reply = read_reply(&mut reader);

    assert_eq!((reply.status, reply.body.as_str()), (400, ""));
    assert!(closed(&mut reader), "the connection stays open");
}

/// RFC 9112 section 3.2: an HTTP/1.1 request with no `Host` field, or with two, gets 400, and its connection closes.
#[test]
fn an_http_1_1_request_without_one_host_gets_400() {
    let server = front();
    let mut none = send(&server, b"GET / HTTP/1.1\r\n\r\n");
    let mut two = send(&server, b"GET / HTTP/1.1\r\nHost: localhost\r\nHost: localhost\r\n\r\n");

    let replies = (read_reply(&mut none).status, read_reply(&mut two).status);

    assert_eq!(replies, (400, 400));
    assert!(closed(&mut none), "the connection without a Host stays open");
    assert!(closed(&mut two), "the connection with two Hosts stays open");
}

/// The front controller starts a session before it reads `$_COOKIE`, and the session takes the id the cookie names.
#[test]
fn a_session_finds_its_cookie_when_the_app_reads_no_cookie_first() {
    let server = front();

    let reply = server.get("/?do=session", &[("Cookie", "PHPSESSID=kept0session0id")]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "session: kept0session0id"));
}

/// `ada:lovelace` in a Basic `Authorization` header.
#[test]
fn basic_credentials_reach_the_authorization_header() {
    let server = front();

    let reply = server.get("/?do=auth", &[("Authorization", "Basic YWRhOmxvdmVsYWNl")]);
    let none = server.get("/?do=auth", &[]);

    assert_eq!(reply.body, "authorization: Basic YWRhOmxvdmVsYWNl");
    assert_eq!(none.body, "authorization: -");
}

/// The first request puts a variable in the environment, and the next one, on whichever worker, finds none.
#[test]
fn a_putenv_ends_with_its_request() {
    let server = front();

    let replies = server.get_each(&["/?do=putenv", "/?do=getenv"]);

    assert_eq!(replies[0].body, "env: set");
    assert_eq!(replies[1].body, "env: -");
}

/// The client reads the response's head and leaves. The front controller, with `ignore_user_abort(true)`, sends the head,
/// waits on a GET of `/sent` to a port of the test's, which the test answers once the client left, then writes and
/// flushes a byte each 10 ms until `connection_aborted()` reads 1, for 30 s at most. It reports what it read by a GET of
/// `/<what it read>` on the same port. The test waits for each GET 30 s at most.
#[test]
fn a_client_that_leaves_aborts_its_request() {
    assert_eq!(leave_during("abort"), "/1", "connection_aborted() read");
}

/// The client reads the response's head and nothing more, while the front controller writes and flushes 20 MiB, far
/// past what the socket takes, before its GET of `/sent`. Then the client leaves, and the front controller flushes a
/// byte each 10 ms until `connection_aborted()` reads 1, for 30 s at most, and reports what it read.
#[test]
fn a_client_that_leaves_a_full_socket_aborts_its_request() {
    assert_eq!(leave_during("fill"), "/1", "connection_aborted() read");
}

/// Sends a GET of `action` to the front controller, reads the response's head, and leaves once the front controller
/// reports it sent what it sends first. Gives the path of the front controller's last report.
fn leave_during(action: &str) -> String {
    let server = front();
    let reports = std::net::TcpListener::bind("127.0.0.1:0").expect("the test's port for the reports");
    let port = reports.local_addr().expect("the port's address").port();
    let (lines, received) = mpsc::channel();
    let (answer, answered) = mpsc::channel::<()>();
    std::thread::spawn(move || {
        for _ in 0..2 {
            let (stream, _) = reports.accept().expect("the front controller reports");
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).expect("the report's request line");
            let _ = lines.send(line);
            let _ = answered.recv();
            let _ = reader.get_mut().write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        }
    });

    let mut client =
        send(&server, format!("GET /?do={action}&report={port} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes());
    let (status, _) = read_head(&mut client);
    let sent = received.recv_timeout(Duration::from_secs(30)).expect("the front controller sent within 30 s");
    drop(client);
    answer.send(()).expect("the report thread waits");
    let report = received.recv_timeout(Duration::from_secs(30)).expect("the front controller reported within 30 s");
    let _ = answer.send(());

    assert_eq!(status, 200);
    assert_eq!(sent.split(' ').nth(1), Some("/sent"));
    report.split(' ').nth(1).expect("the report's path").to_owned()
}

/// Each request counts its worker's visits in a global, which a worker keeps, reads `precision` and `date.timezone`,
/// then sets both. More requests than the runtime's threads, one per CPU and one more, make some worker serve a second,
/// and every request reads what the first did.
#[test]
fn a_requests_ini_settings_end_with_it() {
    let server = front();
    let workers = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);

    let bodies: Vec<String> = (0..workers + 2).map(|_| server.get("/?do=settings", &[]).body).collect();

    let settings = |body: &str| body.split_once(": ").map(|(_, settings)| settings.to_owned());
    assert!(bodies.iter().any(|body| !body.starts_with("visit 1:")), "{bodies:?}");
    assert!(bodies.iter().all(|body| settings(body) == settings(&bodies[0])), "{bodies:?}");
}

/// A silenced call lowers `error_reporting` while it runs, and the request's end puts back the level the next request
/// starts with.
#[test]
fn a_silenced_call_leaves_the_next_request_s_error_reporting_as_configured() {
    let server = front();

    let replies = server.get_each(&["/?do=level", "/?do=silence", "/?do=level"]);

    assert!(replies[0].body.starts_with("error_reporting "), "{:?}", replies[0].body);
    assert_eq!(replies[1].body, "missing");
    assert_eq!(replies[2].body, replies[0].body);
}

#[test]
fn every_response_carries_a_date() {
    let server = front();

    let reply = server.get("/?do=show", &[]);
    let date = reply.header("date").expect("a date header");

    assert!(date.len() == 29 && date.ends_with(" GMT") && date.as_bytes()[3] == b',', "{date:?}");
}

/// The suite project's public/style.css, which the tests serve as a file.
const STYLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/public/style.css");

#[test]
fn a_file_under_public_is_served_as_itself() {
    let server = front();
    let style = std::fs::read_to_string(STYLE).expect("the suite project's `public/` holds style.css");

    let got = server.get("/style.css", &[]);
    let mut headed = send(&server, b"HEAD /style.css HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    let (status, headers) = read_head(&mut headed);
    let head = Reply { status, headers, body: String::new(), bytes: Vec::new() };

    assert_eq!(got.status, 200);
    assert_eq!(got.header("content-type"), Some("text/css; charset=utf-8"));
    assert_eq!(got.header("content-length"), Some(style.len().to_string().as_str()));
    assert!(got.header("last-modified").is_some_and(|modified| modified.ends_with(" GMT")), "{:?}", got.headers);
    assert_eq!(got.body, style);
    assert_eq!(head.status, 200);
    assert_eq!(head.header("content-type"), got.header("content-type"));
    assert_eq!(head.header("content-length"), got.header("content-length"));
    assert_eq!(head.header("last-modified"), got.header("last-modified"));
    assert!(closed(&mut headed), "a HEAD gets no body");
}

/// A project whose front controller answers "Hello", with app/notes.txt beside it.
fn project_with_notes(name: &str) -> Project {
    let project = project_serving_with(name, "");
    project.write("app/notes.txt", "secret");
    project
}

#[test]
fn a_file_beside_the_front_controller_is_never_served() {
    let project = project_with_notes("beside");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let beside = server.get("/notes.txt", &[]);

    assert_eq!((beside.status, beside.body.as_str()), (200, "Hello"));
}

#[test]
fn a_path_that_leaves_public_reaches_the_app() {
    let project = project_with_notes("leaves");
    std::fs::create_dir(project.root.join("public")).expect("the project's `public/`");
    std::os::unix::fs::symlink(project.root.join("app/notes.txt"), project.root.join("public/out.txt"))
        .expect("a link out of `public/`");
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let replies = ["/../app/notes.txt", "/out.txt"].map(|target| {
        let reply = server.get(target, &[]);
        (reply.status, reply.body)
    });

    assert_eq!(replies, [(200, "Hello".to_owned()), (200, "Hello".to_owned())]);
}

#[test]
fn a_path_outside_the_folder_or_to_a_php_file_runs_the_front_controller() {
    let server = front();

    for target in [
        "/../secret",
        "/%2e%2e/secret",
        "/%2E%2E/%2e%2e/sharp/secret",
        "/index.php",
        "/missing.js",
        "/app.sharp",
        "/.env",
    ] {
        let reply = server.get(target, &[]);

        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"), "{target}");
    }
}

/// One connection open with nothing sent, then SIGTERM: php-http closes it and exits 0 within 2 s.
#[test]
fn a_stop_closes_a_connection_that_sent_no_request() {
    let mut server = Server::start();
    let _idle = server.connection();

    let pid = server.child.id().to_string();
    let killed = Command::new("kill").args(["-TERM", &pid]).status().expect("kill runs");
    let exited = within_two_seconds(|| server.child.try_wait().expect("php-http's status"), Option::is_some);

    assert!(killed.success());
    assert_eq!(exited.map(|status| status.code()), Some(Some(0)), "php-http still runs 2 s after SIGTERM");
}

/// A GET of the front controller's `hold`, then SIGTERM once its `held` chunk arrives, and then the hold's end: the
/// response arrives whole, and php-http exits 0.
#[test]
fn sigterm_finishes_the_request_in_flight() {
    let mut server = Server::start();
    let fifo = Fifo::new("sigterm");
    let head = format!("GET /?do=hold&fifo={} HTTP/1.1\r\nHost: localhost\r\n\r\n", fifo.path.display());
    let mut reader = send(&server, head.as_bytes());
    let (status, _) = read_head(&mut reader);
    let first = read_chunk(&mut reader).expect("the held chunk");
    let stderr = Arc::clone(&server.stderr);

    let pid = server.child.id().to_string();
    let killed = Command::new("kill").args(["-TERM", &pid]).status().expect("kill runs");
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(server.child.wait());
        server
    });
    fifo.release();
    let mut body = first;
    while let Some(chunk) = read_chunk(&mut reader) {
        body.extend(chunk);
    }
    let exited = receiver.recv_timeout(Duration::from_secs(60)).expect("php-http exits within 60 s of SIGTERM");

    let stderr = stderr.lock().expect("the stderr buffer").clone();

    assert!(killed.success());
    assert_eq!(status, 200, "php-http's stderr: {stderr}");
    assert_eq!(String::from_utf8(body).expect("UTF-8"), "held\n", "php-http's stderr: {stderr}");
    assert_eq!(exited.expect("php-http's status").code(), Some(0), "php-http's stderr: {stderr}");
}

/// The PHP functions DRAINING calls.
const DRAINING_PHP: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
                            [Import(\"sleep\")]\n    internal static int sleep(int seconds);\n}\n";

/// A front controller that writes and flushes "first", sleeps 2 s, or 5 s with `?long`, then writes "second".
const DRAINING: &str = r#"namespace App;

import Sharp.Interop.PhpGlobals;
import Sharp.Interop.Superglobal;
import Sharp.Net.HttpContext;

public class Web
{
    public Web(private PhpGlobals globals) { }

    public void main(HttpContext context)
    {
        context.response.write("first\n");
        context.response.flush();
        Php.sleep(this.globals.read(Superglobal.Get, "long") is string ? 5 : 2);
        context.response.write("second\n");
    }
}
"#;

/// With `shutdown-timeout = 3`, SIGTERM once a request's first chunk arrives: a request that sleeps 2 s more arrives
/// whole and php-http exits 0, and one that sleeps 5 s more is cut, its last chunk never sent, and php-http exits 1.
#[test]
fn sigterm_waits_its_shutdown_timeout_for_a_request_in_flight() {
    let project = Project::new("shutdown-timeout", &[("app/Php.sharp", DRAINING_PHP), ("app/Web.sharp", DRAINING)]);
    project.server("shutdown-timeout = 3\n");
    project.compile();

    for (target, code) in [("/", 0), ("/?long", 1)] {
        let mut server = Server::serving(&project.root.join("app/Web.sharp"), &[]);
        let mut reader = send(&server, format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes());
        let (status, _) = read_head(&mut reader);
        let first = read_chunk(&mut reader).expect("the first chunk");

        let pid = server.child.id().to_string();
        let killed = Command::new("kill").args(["-TERM", &pid]).status().expect("kill runs");
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sender.send(server.child.wait());
            server
        });
        let mut after = Vec::new();
        let _ = reader.read_to_end(&mut after);
        let exited = receiver.recv_timeout(Duration::from_secs(60)).expect("php-http exits within 60 s of SIGTERM");

        let after = String::from_utf8(after).expect("UTF-8");
        assert!(killed.success());
        assert_eq!((status, String::from_utf8(first).expect("UTF-8").as_str()), (200, "first\n"), "{target}");
        let finished = code == 0;
        assert_eq!(
            (after.contains("second"), after.ends_with("0\r\n\r\n")),
            (finished, finished),
            "{target}: {after:?}"
        );
        assert_eq!(exited.expect("php-http's status").code(), Some(code), "{target}");
    }
}

/// The key ring a session's cookie encrypts its id under.
const SESSION_KEYS: &str = "test:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

/// The cookie `.Sharp.Session` holding the JSON `{"id":"0123456789abcdef"}`, whose id no key encrypted.
const PLAIN_SESSION_COOKIE: &str = ".Sharp.Session=eyJpZCI6IjAxMjM0NTY3ODlhYmNkZWYifQ";

/// The cookie `.Sharp.Session` holding the encrypted form `{"id":{"encrypted":"…"}}` with bytes no key encrypted.
const FORGED_SESSION_COOKIE: &str = ".Sharp.Session=eyJpZCI6eyJlbmNyeXB0ZWQiOiJBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQSJ9fQ";

/// The shared server of the front controller of cookies and sessions, Zend/tests/sharp/HttpServer/Visitor.sharp, with
/// the key ring and the SQLite file that keeps the sessions' values, which the test binary removes as it exits.
fn visitors() -> &'static Server {
    static CACHE: LazyLock<PathBuf> = LazyLock::new(|| {
        let cache = std::env::temp_dir().join(format!("php-http-sessions-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&cache);
        at_exit().paths.push(cache.clone());
        cache
    });
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Visitor.sharp"));

    shared(front, &[("SHARP_KEYS", SESSION_KEYS), ("SESSION_CACHE", CACHE.to_str().expect("a UTF-8 path"))])
}

/// The `Set-Cookie` header lines of `reply`.
fn set_cookies(reply: &Reply) -> Vec<&str> {
    reply
        .headers
        .iter()
        .filter(|(header, _)| header.eq_ignore_ascii_case("set-cookie"))
        .map(|(_, value)| value.as_str())
        .collect()
}

/// The `name=value` pair of the `Set-Cookie` line of `reply` that sets `name`, which a next request sends as its `Cookie`.
fn cookie_to_send(reply: &Reply, name: &str) -> Option<String> {
    set_cookies(reply)
        .into_iter()
        .filter_map(|line| line.split(';').next())
        .find(|pair| pair.starts_with(&format!("{name}=")))
        .map(str::to_owned)
}

#[test]
fn a_request_s_cookies_reach_its_handler() {
    let reply = visitors().get("/?do=cookies", &[("Cookie", "a=1; b=two%20words")]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "a=1,b=two words"));
}

#[test]
fn a_cookie_the_handler_writes_is_secure_http_only_and_lax() {
    let reply = visitors().get("/?do=cookie", &[]);

    let cookies = set_cookies(&reply);
    assert_eq!(cookies.len(), 1, "{cookies:?}");
    for attribute in ["cart=3", "path=/", "secure", "HttpOnly", "SameSite=Lax"] {
        assert!(cookies[0].contains(attribute), "{attribute} in {}", cookies[0]);
    }
}

#[test]
fn a_session_value_reaches_the_visitor_s_next_request() {
    let server = visitors();

    let stored = server.get("/?do=store", &[]);
    let cookie = cookie_to_send(&stored, ".Sharp.Session").expect("the first write sends the session's cookie");
    let next = server.get("/?do=read", &[("Cookie", cookie.as_str())]);
    let stranger = server.get("/?do=read", &[]);

    assert_eq!((stored.status, stored.body.as_str()), (200, "stored"));
    assert_eq!((next.status, next.body.as_str()), (200, "cart=3"));
    assert_eq!((stranger.status, stranger.body.as_str()), (200, "cart=-"));
}

#[test]
fn a_visitor_who_stores_nothing_gets_no_session_cookie() {
    let reply = visitors().get("/?do=read", &[]);

    assert_eq!((reply.status, reply.body.as_str()), (200, "cart=-"));
    assert_eq!(set_cookies(&reply), Vec::<&str>::new());
}

#[test]
fn a_session_cookie_the_keys_did_not_encrypt_counts_as_none() {
    let server = visitors();

    let plain = server.get("/?do=read", &[("Cookie", PLAIN_SESSION_COOKIE)]);
    let forged = server.get("/?do=read", &[("Cookie", FORGED_SESSION_COOKIE)]);

    assert_eq!((plain.status, plain.body.as_str()), (200, "cart=-"));
    assert_eq!((forged.status, forged.body.as_str()), (200, "cart=-"));
}

/// The cookie `.Sharp.Auth` holding the JSON `{"expires":"2099-01-01T00:00:00Z","user":"ada"}`, whose fields no key
/// encrypted.
const PLAIN_AUTH_COOKIE: &str = ".Sharp.Auth=eyJleHBpcmVzIjoiMjA5OS0wMS0wMVQwMDowMDowMFoiLCJ1c2VyIjoiYWRhIn0";

/// php-http on the routed front controller, Zend/tests/sharp/HttpServer/Routed.sharp, with the key ring that encrypts a
/// sign-in's cookie.
fn signing_in() -> &'static Server {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Routed.sharp"));
    shared(front, &[("SHARP_KEYS", SESSION_KEYS)])
}

#[test]
fn a_visitor_signed_in_reaches_a_group_that_requires_a_user_and_one_signed_out_gets_401() {
    let server = signing_in();

    let stranger = server.get("/account/7", &[]);
    let signed_in = server.get("/signin", &[]);
    let cookie = cookie_to_send(&signed_in, ".Sharp.Auth").expect("a sign-in sends the cookie `.Sharp.Auth`");
    let user = server.get("/account/7", &[("Cookie", cookie.as_str())]);
    let signed_out = server.get("/signout", &[("Cookie", cookie.as_str())]);

    assert_eq!(stranger.status, 401);
    assert_eq!((user.status, user.body.as_str()), (200, "ada"));
    let deleted = set_cookies(&signed_out);
    assert!(deleted.iter().any(|line| line.starts_with(".Sharp.Auth=") && line.contains("Max-Age=0")), "{deleted:?}");
}

#[test]
fn a_group_that_requires_a_policy_answers_401_without_a_user_403_to_a_refused_user_and_200_to_an_allowed_one() {
    let server = signing_in();
    let ada = signed_in(&server, "/signin");
    let bob = signed_in(&server, "/signin/guest");

    let stranger = server.get("/admin/7", &[]);
    let refused = server.get("/admin/7", &[("Cookie", bob.as_str())]);
    let allowed = server.get("/admin/7", &[("Cookie", ada.as_str())]);

    assert_eq!(stranger.status, 401);
    assert_eq!(refused.status, 403);
    assert_eq!((allowed.status, allowed.body.as_str()), (200, "ada"));
}

#[test]
fn a_handler_that_checks_one_resource_answers_403_to_a_user_the_policy_refuses_for_it() {
    let server = signing_in();
    let ada = signed_in(&server, "/signin");
    let bob = signed_in(&server, "/signin/guest");

    let owner = server.get("/invoices/7", &[("Cookie", ada.as_str())]);
    let other = server.get("/invoices/7", &[("Cookie", bob.as_str())]);

    assert_eq!((owner.status, owner.body.as_str()), (200, "invoice"));
    assert_eq!(other.status, 403);
}

#[test]
fn a_sign_in_cookie_the_keys_did_not_encrypt_counts_as_no_user() {
    let reply = signing_in().get("/account/7", &[("Cookie", PLAIN_AUTH_COOKIE)]);

    assert_eq!(reply.status, 401);
}

/// The start of the problem details body RFC 9457 gives a 400, which each test finishes with its `errors`.
const PROBLEM_DETAILS: &str = "{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"One or more validation errors occurred.\",\"status\":400,\"errors\":";

#[test]
fn a_route_struct_reads_the_query_and_body_and_an_invalid_request_gets_problem_details() {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Users.sharp"));
    let server = Server::serving(front, &[("SHARP_KEYS", SESSION_KEYS)]);

    let page = server.get("/page", &[]);
    let cookie = cookie_to_send(&page, "__Host-Antiforgery").expect("a page with a form sends the antiforgery cookie");
    let token = request_token(&page);
    let body = format!("email=a@b.c&age=7&__RequestVerificationToken={token}");
    let form = post_with_cookie(&server, "/users", "application/x-www-form-urlencoded", &cookie, &body);
    let json = server.post("/users", "application/json", br#"{"email":"a@b.c","age":7}"#);
    let query = server.get("/users?email=a@b.c&age=7", &[]);
    let path_first = server.get("/users/a@b.c?email=x@y.z&age=7", &[]);
    let invalid = server.get("/users?age=old", &[]);

    for reply in [&form, &json, &query, &path_first] {
        assert_eq!((reply.status, reply.body.as_str()), (200, "a@b.c 7"), "{reply:?}");
    }
    assert_eq!(invalid.status, 400);
    assert_eq!(invalid.header("content-type"), Some("application/problem+json"));
    assert_eq!(
        invalid.body,
        format!("{PROBLEM_DETAILS}{{\"email\":[\"missing\"],\"age\":[\"expected int, got string 'old'\"]}}}}")
    );
}

/// php-http on the front controller of a page with a form and a route it posts to, Zend/tests/sharp/HttpServer/Forms.sharp,
/// with the key ring that encrypts the antiforgery cookie.
fn forms() -> &'static Server {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Forms.sharp"));
    shared(front, &[("SHARP_KEYS", SESSION_KEYS)])
}

/// The request token the page `reply` holds in its hidden input.
fn request_token(reply: &Reply) -> String {
    let marker = "name=\"__RequestVerificationToken\" type=\"hidden\" value=\"";
    let (_, after) = reply.body.split_once(marker).expect("a hidden input");
    after.split_once('"').expect("the value ends").0.to_owned()
}

/// One POST of `body` as `content_type` to `target` with `cookie` as its `Cookie`.
fn post_with_cookie(server: &Server, target: &str, content_type: &str, cookie: &str, body: &str) -> Reply {
    let headers = [("Content-Type", content_type), ("Cookie", cookie)];

    request(&mut server.connection(), "POST", target, &headers, body.as_bytes())
}

#[test]
fn a_form_post_reaches_its_handler_only_with_the_antiforgery_token_of_its_page() {
    let server = forms();

    let page = server.get("/form", &[]);
    let cookie = cookie_to_send(&page, "__Host-Antiforgery").expect("a page with a form sends the antiforgery cookie");
    let form = "application/x-www-form-urlencoded";
    let token = format!("__RequestVerificationToken={}", request_token(&page));
    let with_token = post_with_cookie(&server, "/transfer", form, &cookie, &token);
    let without_token = post_with_cookie(&server, "/transfer", form, &cookie, "to=mallory");
    let json = post_with_cookie(&server, "/transfer", "application/json", &cookie, r#"{"to":"mallory"}"#);

    assert_eq!((with_token.status, with_token.body.as_str()), (200, "handler ran"));
    assert_eq!(without_token.status, 400);
    assert_eq!(without_token.header("content-type"), Some("application/problem+json"));
    assert_eq!(
        without_token.body,
        "{\"type\":\"https://tools.ietf.org/html/rfc9110#section-15.5.1\",\"title\":\"The antiforgery token is missing or invalid.\",\"status\":400}"
    );
    assert_eq!((json.status, json.body.as_str()), (200, "handler ran"));
    let sent = set_cookies(&page).into_iter().find(|line| line.starts_with("__Host-Antiforgery=")).expect("the cookie");
    let sent = sent.to_ascii_lowercase();
    for attribute in ["secure", "httponly", "path=/", "samesite=strict"] {
        assert!(sent.contains(attribute), "{sent}");
    }
    assert!(!sent.contains("domain"), "{sent}");
}

#[test]
fn a_request_no_browser_can_be_made_to_send_needs_no_antiforgery_token() {
    let server = forms();
    let page = server.get("/form", &[]);
    let cookie = cookie_to_send(&page, "__Host-Antiforgery").expect("the antiforgery cookie");
    let form = "application/x-www-form-urlencoded";
    let status = |method: &str, target: &str, headers: &[(&str, &str)], body: &str| {
        request(&mut server.connection(), method, target, headers, body.as_bytes()).status
    };

    for authorization in ["Bearer abc", "bearer abc"] {
        for method in ["DELETE", "POST"] {
            assert_eq!(status(method, "/transfer", &[("Authorization", authorization)], ""), 200, "{method}");
        }
    }
    for target in ["/token", "/programs/callback"] {
        assert_eq!(status("POST", target, &[("Content-Type", form)], "code=abc"), 200, "{target}");
    }
    assert_eq!(status("POST", "/page", &[("Content-Type", form)], "code=abc"), 400);
    assert_eq!(status("DELETE", "/transfer", &[("Cookie", &cookie)], ""), 400);
    let basic = [("Content-Type", form), ("Cookie", cookie.as_str()), ("Authorization", "Basic eDp5")];
    assert_eq!(status("POST", "/transfer", &basic, "to=mallory"), 400);
}

#[test]
fn a_form_post_with_the_request_token_of_another_visitor_answers_400() {
    let server = forms();

    let mine = server.get("/form", &[]);
    let theirs = server.get("/form", &[]);
    let cookie = cookie_to_send(&mine, "__Host-Antiforgery").expect("the antiforgery cookie");
    let token = format!("__RequestVerificationToken={}", request_token(&theirs));
    let reply = post_with_cookie(&server, "/transfer", "application/x-www-form-urlencoded", &cookie, &token);

    assert_eq!(reply.status, 400);
}

/// php-http on the front controller of posted forms and uploaded files, Zend/tests/sharp/HttpServer/Uploads.sharp.
fn uploads() -> &'static Server {
    let front = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Uploads.sharp"));

    shared(front, &[])
}

/// A `multipart/form-data` body of the text field `title` and the file field `avatar`, whose `file` bytes it holds.
fn multipart(boundary: &str, title: &str, file: &[u8]) -> Vec<u8> {
    let mut body = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\n{title}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"a.txt\"\r\nContent-Type: text/plain\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(file);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

#[test]
fn a_handler_reads_a_form_s_fields_and_its_uploaded_file() {
    let server = uploads();
    let body = multipart("XBOUNDARYX", "Hello", &b"ABCD".repeat(256));

    let reply = server.post("/?do=upload", "multipart/form-data; boundary=XBOUNDARYX", &body);

    assert_eq!((reply.status, reply.body.as_str()), (200, "title=Hello;avatar|a.txt|text/plain|1024|ABCD"));
}

#[test]
fn a_urlencoded_form_s_list_field_parses() {
    let server = uploads();

    let reply = server.post("/?do=tags", "application/x-www-form-urlencoded", b"title=Hello&tags[]=a&tags[]=b");

    assert_eq!((reply.status, reply.body.as_str()), (200, "title=Hello;tags=a,b;files=0"));
}

#[test]
fn a_3_mb_upload_reaches_the_handler() {
    let server = uploads();
    let body = multipart("XBOUNDARYX", "Hello", &vec![b'x'; 3_145_728]);

    let reply = server.post("/?do=size", "multipart/form-data; boundary=XBOUNDARYX", &body);

    assert_eq!((reply.status, reply.body.as_str()), (200, "size=3145728"));
}

#[test]
fn an_upload_that_arrives_cut_short_answers_400() {
    let server = uploads();
    let mut body = multipart("XBOUNDARYX", "Hello", &b"ABCD".repeat(256));
    body.truncate(body.len() - 200);

    let reply = server.post("/?do=upload", "multipart/form-data; boundary=XBOUNDARYX", &body);

    assert_eq!((reply.status, reply.body.as_str()), (400, ""));
}

#[test]
fn a_body_is_a_form_only_when_its_content_type_says_so() {
    let server = uploads();

    let form = server.post("/?do=fields", "Application/X-WWW-Form-URLencoded; charset=utf-8", b"title=Hello");
    let text = server.post("/?do=fields", "text/plain", b"title=Hello");

    assert_eq!((form.status, form.body.as_str()), (200, "fields=1;title=Hello"));
    assert_eq!((text.status, text.body.as_str()), (200, "fields=0;title=-"));
}

const RAW: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Raw\n{\n    \
                   [Import(\"hex2bin\")]\n    internal static Bytes bytes(string hex);\n}\n";

/// Spec section 27: a response body is bytes, so a plain PHP library's binary output, here all 256 byte values from
/// PHP's `hex2bin` declared `Bytes`, reaches the client unchanged.
#[test]
fn a_handler_s_bytes_reach_the_client_unchanged() {
    let every: String = (0..=255u8).map(|value| format!("{value:02x}")).collect();
    let index = format!(
        "namespace App;\n\nimport Sharp.Net.HttpContext;\n\npublic class Web\n{{\n    \
         public void main(HttpContext context)\n    {{\n        context.response.write(Raw.bytes(\"{every}\"));\n    }}\n}}\n"
    );
    let project = Project::new("handler-bytes", &[("app/Web.sharp", &index), ("app/Raw.sharp", RAW)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    let reply = server.get("/", &[]);

    assert_eq!(reply.status, 200);
    assert_eq!(reply.bytes, (0..=255u8).collect::<Vec<u8>>());
}

/// PHP's `define`, `defined`, `zend_thread_id` and `strval`, which the constants app calls.
const CONSTANTS_PHP: &str = "namespace App;\n\nimport Sharp.Interop.Import;\n\ninternal static class Php\n{\n    \
                             [Import(\"define\")]\n    internal static bool defineLong(string name, int value);\n\n    \
                             [Import(\"defined\")]\n    internal static bool isDefined(string name);\n\n    \
                             [Import(\"zend_thread_id\")]\n    internal static int threadId();\n\n    \
                             [Import(\"strval\")]\n    internal static string text(int value);\n\n    \
                             [Import(\"file_get_contents\")]\n    internal static string read(string path);\n}\n";

/// A front controller that answers with the id of the PHP thread that serves the request, then, on `/define`, whether
/// it defined a constant, and holds that thread until the FIFO at `FIFO` ends, and on every other path whether that
/// constant is defined and whether `E_ALL`, a constant the engine registered at startup, is.
const CONSTANTS_WEB: &str = r#"namespace App;

import Sharp.Net.HttpContext;

public class Web
{
    public void main(HttpContext context)
    {
        context.response.write(Php.text(Php.threadId()));
        if (context.request.url.endsWith("/define")) {
            context.response.write(Php.defineLong("APP_REQUEST_CONSTANT", 7) ? " defined" : " refused");
            context.response.flush();
            Php.read("FIFO");

            return;
        }
        context.response.write(Php.isDefined("APP_REQUEST_CONSTANT") ? " defined" : " undefined");
        context.response.write(Php.isDefined("E_ALL") ? " startup" : " missing");
    }
}
"#;

/// A constant a request defines is undefined on every other PHP thread, while a constant the engine registered at
/// startup, which every PHP thread reads from one shared table, reads as defined on each (#2851).
#[test]
fn a_constant_one_request_defines_is_undefined_on_the_other_threads_while_startup_constants_read_on_each() {
    let fifo = Fifo::new("constants");
    let web = CONSTANTS_WEB.replace("FIFO", &fifo.path.display().to_string());
    let project = Project::new("constants", &[("app/Php.sharp", CONSTANTS_PHP), ("app/Web.sharp", &web)]);
    let server = Server::serving(&project.root.join("app/Web.sharp"), &[]);

    // The definer's thread stays busy while the other requests run, so each of them runs on another thread.
    let mut definer = send(&server, b"GET /define HTTP/1.1\r\nHost: localhost\r\n\r\n");
    let (status, _) = read_head(&mut definer);
    let defined = String::from_utf8(read_chunk(&mut definer).expect("the definer's answer")).expect("its text");
    let read: Vec<String> = (0..8 * worker_threads()).map(|_| server.get("/read", &[]).body).collect();
    fifo.release();
    let (definer, defined) = defined.split_once(' ').expect("a thread and an answer");
    let answers: Vec<(&str, &str)> = read.iter().filter_map(|body| body.split_once(' ')).collect();

    assert_eq!((status, defined), (200, "defined"));
    assert!(answers.iter().all(|(thread, _)| *thread != definer), "{definer}: {read:?}");
    assert_eq!(
        answers.iter().map(|(_, answer)| *answer).collect::<Vec<_>>(),
        vec!["undefined startup"; 8 * worker_threads()]
    );
}
