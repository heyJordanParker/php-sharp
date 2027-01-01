//! A server of one test.

use crate::Must;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::mpsc;

/// One request as the server read it.
#[derive(Debug, Default)]
pub struct Request {
    /// The connection it came on, from 0.
    pub connection: usize,
    pub line: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(held, _)| held == name).map(|(_, value)| value.as_str())
    }
}

/// Serves every connection to a port of its own with `answer`, each on a thread, and gives the address.
pub fn serve(answer: impl Fn(usize, TcpStream) + Send + Clone + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").must("a free port");
    let address = listener.local_addr().must("its address").to_string();
    std::thread::spawn(move || {
        for (connection, stream) in listener.incoming().enumerate() {
            let (answer, Ok(stream)) = (answer.clone(), stream) else { return };
            std::thread::spawn(move || answer(connection, stream));
        }
    });

    address
}

/// Serves each request with the whole answer `answer` gives, and hands each on. The connection is kept.
pub fn answering(answer: fn(&Request) -> String) -> (String, mpsc::Receiver<Request>) {
    let (asked, requests) = mpsc::channel();
    let address = serve(move |connection, mut stream| {
        while let Some(mut request) = read_request(&mut stream) {
            request.connection = connection;
            let written = stream.write_all(answer(&request).as_bytes());
            if asked.send(request).is_err() || written.is_err() {
                return;
            }
        }
    });

    (address, requests)
}

/// An answer of `status` and `body`, with `headers`, each ended by a line break.
pub fn answer(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}content-length: {}\r\n\r\n{body}", body.len())
}

/// The next request of `stream`, or `None` once its client left.
pub fn read_request(stream: &mut impl Read) -> Option<Request> {
    let mut request = read_head(stream)?;
    if request.header("transfer-encoding") == Some("chunked") {
        while let Some(chunk) = read_chunk(stream)? {
            request.body.extend(chunk);
        }
    } else if let Some(length) = request.header("content-length") {
        request.body = vec![0; length.parse().ok()?];
        stream.read_exact(&mut request.body).ok()?;
    }

    Some(request)
}

pub fn read_head(stream: &mut impl Read) -> Option<Request> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(byte(stream)?);
    }
    let head = String::from_utf8(head).ok()?;
    let mut lines = head.trim_end().split("\r\n");

    Some(Request {
        line: lines.next()?.to_owned(),
        headers: lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
            .collect(),
        ..Request::default()
    })
}

/// The next chunk of a chunked body, `Some(None)` at its end, or `None` when the client left before it.
pub fn read_chunk(stream: &mut impl Read) -> Option<Option<Vec<u8>>> {
    let mut size = Vec::new();
    while !size.ends_with(b"\r\n") {
        size.push(byte(stream)?);
    }
    let size = usize::from_str_radix(std::str::from_utf8(&size).ok()?.trim_end(), 16).ok()?;
    let mut chunk = vec![0; size + 2];
    stream.read_exact(&mut chunk).ok()?;
    chunk.truncate(size);

    Some((size > 0).then_some(chunk))
}

fn byte(stream: &mut impl Read) -> Option<u8> {
    let mut byte = [0];
    stream.read_exact(&mut byte).ok()?;

    Some(byte[0])
}

/// Whether the client closed the connection, which this waits for.
pub fn left(stream: &mut TcpStream) -> bool {
    let left = matches!(stream.read(&mut [0]), Ok(0) | Err(_));
    let _ = stream.shutdown(Shutdown::Both);

    left
}
