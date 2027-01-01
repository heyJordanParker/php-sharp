//! Faults of the HTTP server. Each test here fails until its fault is fixed.

use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::net::TcpStream;
use std::sync::Once;

use sharp_server::Request;
use sharp_server::Response;
use sharp_server::Serving;
use sharp_server::Settings;

const ADDRESS: &str = "127.0.0.1:55441";

/// A body of more than 100 000 bytes is refused.
const SETTINGS: &str = r#"{"listen": "127.0.0.1:55441", "max-request-body-size": 100000, "max-request-headers-total-size": 32768,
    "max-request-header-count": 100, "max-request-line-size": 8192, "keep-alive-timeout": 30, "request-headers-timeout": 30,
    "min-request-body-data-rate": 240, "min-response-data-rate": 240, "request-timeout": null, "shutdown-timeout": 1,
    "heap-hard-limit": null, "known-proxies": [], "known-networks": [], "forward-limit": 1, "certificate": null}"#;

const CHUNKED: &[u8] = b"POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n";

fn connected() -> TcpStream {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let app = |request: &Request<'_>| Response { status: 200, headers: Vec::new(), body: request.body.to_vec() };
        let settings: Settings = serde_json::from_str(SETTINGS).expect("the settings");
        std::thread::spawn(move || {
            sharp_server::run(Box::leak(Box::new(app)), settings, Serving { listen: None, public: None, builds: None })
        });
    });
    loop {
        if let Ok(stream) = TcpStream::connect(ADDRESS) {
            return stream;
        }
        std::thread::yield_now();
    }
}

/// The status that the server answers the bytes with, or 0 for none.
fn status(bytes: &[u8]) -> u16 {
    let mut stream = connected();
    stream.write_all(bytes).expect("the server reads");
    let _ = stream.shutdown(Shutdown::Write);
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);

    String::from_utf8_lossy(&answer).get(9..12).and_then(|status| status.parse().ok()).unwrap_or(0)
}

/// RFC 9112 section 7.1 has a recipient expect large sizes, and prevent errors by integer overflow. Here the sum of the
/// sizes wraps, and the thread of the request panics.
#[test]
fn a_chunk_larger_than_memory_is_refused() {
    let status = status(&[CHUNKED, b"2\r\nab\r\nFFFFFFFFFFFFFFFE\r\n\r\n0\r\n\r\n"].concat());
    assert!(matches!(status, 400 | 413), "answered with {status}");
}

/// Kestrel refuses a chunked body as soon as it passes the limit, and keeps none of what follows.
#[test]
fn a_chunked_body_past_the_limit_is_refused_as_it_arrives() {
    let mut stream = connected();
    stream.write_all(CHUNKED).expect("the server reads");
    stream.set_nonblocking(true).expect("a socket");
    let chunk = [b"4000\r\n", &[b'a'; 0x4000][..], b"\r\n"].concat();
    let mut answer = [0; 64];
    let mut sent = 0;
    while sent < 50_000_000 {
        match stream.read(&mut answer) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            _ => return,
        }
        let mut left = &chunk[..];
        while !left.is_empty() {
            match stream.write(left) {
                Ok(count) => left = &left[count..],
                Err(error) if error.kind() == ErrorKind::WouldBlock => std::thread::yield_now(),
                Err(_) => return,
            }
        }
        sent += 0x4000;
    }
    panic!("the server took {sent} bytes of a body that may have 100000, and says nothing");
}

/// RFC 9110 section 8.6 and RFC 9112 section 7.1 give a length digits alone. A proxy in front of the server that reads
/// another length than it does has two requests where the server has one.
#[test]
fn a_length_with_a_sign_is_refused() {
    let length = status(b"POST / HTTP/1.1\r\nHost: a\r\nContent-Length: +5\r\n\r\nhello");
    let chunk = status(&[CHUNKED, b"+5\r\nhello\r\n0\r\n\r\n"].concat());
    assert_eq!((length, chunk), (400, 400));
}
