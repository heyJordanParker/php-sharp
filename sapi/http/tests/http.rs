//! php-http on the PHP# suite's front controller, Zend/tests/sharp/HttpServer/Front.sharp, which sharp/bin/test compiles
//! before it runs these, over real HTTP/1.1. `PHP_HTTP` names the php-http binary under test. Each request's `do`
//! parameter names what the front controller does, and its scoped Visit writes "disposed" as the request's scope ends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// A php-http process, stopped when the test ends.
struct Server {
    child: Child,
    address: String,
}

/// What a request got back.
#[derive(Debug)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(header, _)| header.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

impl Server {
    /// php-http on the front controller, on a free port it binds itself, once it accepts connections: the address of
    /// the `Now listening on:` line it prints first, within 30 s, the time a debug engine takes to start.
    fn start() -> Self {
        let binary = std::env::var("PHP_HTTP").expect("PHP_HTTP names the php-http binary under test");
        let front = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Zend/tests/sharp/HttpServer/Front.sharp");
        let child = Command::new(binary)
            .args([front, "--listen", "127.0.0.1:0"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("php-http starts");
        let mut server = Self { child, address: String::new() };
        let mut output = BufReader::new(server.child.stdout.take().expect("php-http's standard output"));
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let mut line = String::new();
            let _ = sender.send(output.read_line(&mut line).map(|_| line));
        });
        let line = receiver.recv_timeout(Duration::from_secs(30)).expect("php-http printed its address within 30 s");
        let line = line.expect("php-http's standard output");
        let address = line.trim_end().strip_prefix("Now listening on: http://");
        server.address =
            address.unwrap_or_else(|| panic!("php-http's first line names its address: {line:?}")).to_owned();
        server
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

fn request(stream: &mut TcpStream, method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
    let mut text = format!("{method} {target} HTTP/1.1\r\nHost: localhost\r\n");
    for (name, value) in headers {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    if !body.is_empty() {
        text.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    text.push_str("\r\n");
    stream.write_all(text.as_bytes()).expect("the request is sent");
    stream.write_all(body).expect("the request's body is sent");

    let mut reader = BufReader::new(stream);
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
    let length: usize = headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .map_or(0, |(_, value)| value.parse().expect("Content-Length is a number"));
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("the body arrives");

    Reply { status, headers, body: String::from_utf8(body).expect("the body is UTF-8") }
}

#[test]
fn each_request_s_superglobals_hold_only_its_own_values() {
    let server = Server::start();

    let first = server.get("/?do=show&name=ada", &[("Cookie", "flavor=mint"), ("X-Test", "one")]);
    let second = server.get("/?do=show", &[]);

    assert_eq!(
        first.body,
        "name: ada\ncookie: mint\nheader: one\nmethod: GET\nquery: do=show&name=ada\nsoftware: php-http\nrequest: ada\ndisposed\n"
    );
    assert_eq!(
        second.body,
        "name: -\ncookie: -\nheader: -\nmethod: GET\nquery: do=show\nsoftware: php-http\nrequest: -\ndisposed\n"
    );
}

#[test]
fn a_scoped_service_is_built_once_per_request_and_disposed_as_it_ends() {
    let server = Server::start();

    let replies = server.get_each(&["/?do=scoped", "/?do=scoped"]);

    for reply in replies {
        assert_eq!(reply.body, "shared: true, disposed before: false\ndisposed\n");
    }
}

#[test]
fn the_response_has_the_status_headers_and_body_the_request_set() {
    let server = Server::start();

    let made = server.get("/?do=respond", &[]);
    let coded = server.get("/?do=code", &[]);

    assert_eq!(made.status, 201);
    assert_eq!(made.header("X-One"), Some("1"));
    assert_eq!(made.header("X-Two"), None);
    assert_eq!(made.header("Set-Cookie"), Some("flavor=mint"));
    assert_eq!(made.header("X-Powered-By"), None, "expose_php is off");
    assert_eq!(made.body, "madedisposed\n");
    assert_eq!(coded.status, 500, "a status outside 100 to 999 gives 500");
    assert_eq!(coded.body, "codeddisposed\n");
}

/// Each way a request ends early ends only that request: the next request on the same connection, which the same
/// worker serves, gets its own response.
fn ends_only_its_request(action: &str, status: u16, body: &str) {
    let server = Server::start();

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
fn an_uncaught_throw_ends_only_its_request() {
    ends_only_its_request("throw", 500, "");
}

#[test]
fn a_fatal_error_ends_only_its_request() {
    ends_only_its_request("fatal", 500, "");
}

#[test]
fn the_memory_limit_ends_only_its_request() {
    ends_only_its_request("memory", 500, "");
}

#[test]
fn a_form_post_reaches_the_app_s_post_fields() {
    let server = Server::start();

    let reply = server.post("/?do=form", "application/x-www-form-urlencoded", b"field=posted+value&other=1");

    assert_eq!((reply.status, reply.body.as_str()), (200, "field: posted valuedisposed\n"));
}

#[test]
fn an_uploaded_file_reaches_the_app_s_files() {
    let server = Server::start();
    let body = "--edge\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"note.txt\"\r\n\
        Content-Type: text/plain\r\n\r\nuploaded text\r\n--edge--\r\n";

    let reply = server.post("/?do=upload", "multipart/form-data; boundary=edge", body.as_bytes());

    assert_eq!((reply.status, reply.body.as_str()), (200, "file: note.txt uploaded textdisposed\n"));
}

/// The front controller reads `$_POST` first, then `$_FILES`, both filled by the one read of the form, on a worker
/// whose last request built both empty.
#[test]
fn an_uploaded_file_reaches_the_app_s_files_after_its_post_fields() {
    let server = Server::start();
    let body = "--edge\r\nContent-Disposition: form-data; name=\"field\"\r\n\r\nposted\r\n\
        --edge\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"note.txt\"\r\n\
        Content-Type: text/plain\r\n\r\nuploaded text\r\n--edge--\r\n";

    let mut stream = server.connection();
    let empty = request(&mut stream, "GET", "/?do=fields-then-upload", &[], &[]);
    let content_type = [("Content-Type", "multipart/form-data; boundary=edge")];
    let reply = request(&mut stream, "POST", "/?do=fields-then-upload", &content_type, body.as_bytes());

    assert_eq!((empty.status, empty.body.as_str()), (200, "field: - file: -disposed\n"));
    assert_eq!((reply.status, reply.body.as_str()), (200, "field: posted file: note.txt uploaded textdisposed\n"));
}

#[test]
fn the_raw_body_reads_from_php_input() {
    let server = Server::start();

    let reply = server.post("/?do=input", "application/json", br#"{"raw": true}"#);

    assert_eq!((reply.status, reply.body.as_str()), (200, "input: {\"raw\": true}disposed\n"));
}

/// A body past the server's limit gets 413 before the app runs, so the reply holds nothing the front controller wrote.
#[test]
fn a_body_over_30_000_000_bytes_gets_413() {
    let server = Server::start();

    let reply = server.post("/?do=form", "application/x-www-form-urlencoded", &vec![b'a'; 30_000_001]);

    assert_eq!((reply.status, reply.body.as_str()), (413, ""));
}

#[test]
fn memory_limit_returns_to_its_configured_value_after_each_request() {
    let server = Server::start();

    let replies = server.get_each(&["/?do=raise", "/?do=limit", "/?do=raise", "/?do=limit"]);

    assert_eq!(replies[1].body, "memory_limit 128Mdisposed\n");
    assert_eq!(replies[3].body, "memory_limit 128Mdisposed\n");
}
