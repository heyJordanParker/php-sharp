//! Random requests to the HTTP server, whose app answers with the request as it read it. `http <seed> <seconds>`, or
//! `http 1 0` to serve alone
//!
//! A request that is well formed comes back as it was sent, also when several arrive together or in parts. One with
//! some bytes changed is answered the same whether it arrives whole or in parts, and a request after it still is.

use std::io::ErrorKind;
use std::io::Read;
use std::io::Write;
use std::net::Shutdown;
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use sharp_runtime::memory::memory_get_usage;
use sharp_server::Request;
use sharp_server::Response;
use sharp_server::Serving;
use sharp_server::Settings;

const ADDRESS: &str = "127.0.0.1:55440";

const SETTINGS: &str = r#"{"listen": "127.0.0.1:55440", "max-request-body-size": 100000, "max-request-headers-total-size": 32768,
    "max-request-header-count": 100, "max-request-line-size": 8192, "keep-alive-timeout": 30, "request-headers-timeout": 30,
    "min-request-body-data-rate": 240, "min-response-data-rate": 240, "request-timeout": null, "shutdown-timeout": 1,
    "heap-hard-limit": null, "known-proxies": [], "known-networks": [], "forward-limit": 1, "certificate": null}"#;

/// What the threads of the server panicked with.
static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct Chance(u64);

impl Chance {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % bound.max(1) as u64) as usize
    }

    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len())]
    }
}

/// The app's answer: the method, the target, each field and the body.
fn told(method: &[u8], target: &[u8], fields: &[(Vec<u8>, Vec<u8>)], body: &[u8]) -> Vec<u8> {
    let mut told = [method, b" ", target, b"\n"].concat();
    for (name, value) in fields {
        told.extend([&name[..], b"=", value, b"\n"].concat());
    }
    told.push(b'\n');
    told.extend_from_slice(body);

    told
}

fn app(request: &Request<'_>) -> Response {
    let fields: Vec<_> =
        request.fields.iter().map(|field| (field.name.bytes().to_vec(), field.value.bytes().to_vec())).collect();

    Response {
        status: 200,
        headers: b"x-app: yes".to_vec(),
        body: told(request.method.to_bytes(), request.uri, &fields, request.body),
    }
}

/// A well-formed request's bytes, and what the app says of it.
fn request(chance: &mut Chance) -> (Vec<u8>, Vec<u8>) {
    let method = chance.one(&["GET", "POST", "PUT", "DELETE", "PATCH", "OPTIONS"]);
    let target = chance.one(&["/", "/a?b=c&d[]=1", "/%2e%2e/x", "/a%00b", "/?", "//x", "/\u{e9}", "/a/../b"]);
    let mut fields: Vec<(String, String)> = vec![("Host".to_owned(), "localhost".to_owned())];
    for _ in 0..chance.below(6) {
        let name = chance.one(&["Accept", "X-One", "x-two", "Cookie", "X_Under", "Content-Type", "X-Long"]);
        let long = "v".repeat(chance.below(900));
        let value = [chance.one(&["", "a", "a, b", "x=1; y=2", "text/plain", "\"q\"", "\u{e9}", "a\tb"]), &long]
            [chance.below(2)];
        fields.push((name.to_owned(), value.to_owned()));
    }
    let length = [0, 1, chance.below(40), chance.below(9000)][chance.below(4)];
    let body: Vec<u8> = (0..length).map(|_| b"\r\n0a;: GET"[chance.below(10)]).collect();
    let mut framed = body.clone();
    match chance.below(3) {
        0 if length == 0 => {}
        0 | 1 => fields.push(("Content-Length".to_owned(), length.to_string())),
        _ => {
            fields.push(("Transfer-Encoding".to_owned(), chance.one(&["chunked", "Chunked"]).to_owned()));
            framed.clear();
            let mut left = &body[..];
            while !left.is_empty() {
                let (part, rest) = left.split_at(1 + chance.below(left.len()));
                let size =
                    if chance.below(2) == 0 { format!("{:x}", part.len()) } else { format!("{:03X}", part.len()) };
                framed.extend(
                    [size.as_bytes(), chance.one(&["", ";a=b", ";q=\"x\""]).as_bytes(), b"\r\n", part, b"\r\n"]
                        .concat(),
                );
                left = rest;
            }
            framed.extend_from_slice(chance.one(&["0\r\n\r\n", "000\r\n\r\n", "0\r\nX-Trailer: 1\r\n\r\n"]).as_bytes());
        }
    }
    let mut bytes = format!("{method} {target} HTTP/1.1\r\n").into_bytes();
    for (name, value) in &fields {
        bytes.extend(format!("{name}: {value}\r\n").bytes());
    }
    bytes.extend_from_slice(b"\r\n");
    bytes.extend(framed);
    let fields: Vec<_> =
        fields.into_iter().map(|(name, value)| (name.into_bytes(), value.trim().as_bytes().to_vec())).collect();

    (bytes, told(method.as_bytes(), target.as_bytes(), &fields, &body))
}

/// What the server answers to the bytes, sent in so many parts, until it closes the connection, or nothing when it
/// takes too long.
fn answered(bytes: &[u8], parts: usize, chance: &mut Chance) -> Option<Vec<u8>> {
    let mut stream = TcpStream::connect(ADDRESS).expect("the server listens");
    stream.set_nodelay(true).expect("a socket");
    // The close leaves no socket behind, of which there are only so many.
    socket2::SockRef::from(&stream).set_linger(Some(Duration::ZERO)).expect("a socket");
    stream.set_read_timeout(Some(Duration::from_secs(5))).expect("a socket");
    let mut left = bytes;
    for part in (0..parts).rev() {
        let count = if part == 0 { left.len() } else { chance.below(left.len() + 1) };
        if stream.write_all(&left[..count]).is_err() {
            break;
        }
        left = &left[count..];
        std::thread::yield_now();
    }
    let _ = stream.shutdown(Shutdown::Write);
    let mut answer = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return Some(answer),
            Ok(count) => answer.extend_from_slice(&buffer[..count]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => return None,
            // A server that closed with bytes of the request unread resets the connection.
            Err(_) => return Some(answer),
        }
    }
}

/// Each response's status and body, and nothing of what is no whole response.
fn responses(mut answer: &[u8]) -> Vec<(u16, Vec<u8>)> {
    let mut found = Vec::new();
    while let Some(end) = answer.windows(4).position(|four| four == b"\r\n\r\n") {
        let head = String::from_utf8_lossy(&answer[..end]).to_ascii_lowercase();
        let status = head.get(9..12).and_then(|status| status.parse().ok()).unwrap_or(0);
        let length =
            head.split("\r\n").find_map(|line| line.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
        answer = &answer[end + 4..];
        let Some(body) = answer.get(..length) else { break };
        if status != 100 {
            found.push((status, body.to_vec()));
        }
        answer = &answer[length..];
    }

    found
}

fn changed(bytes: &mut Vec<u8>, chance: &mut Chance) {
    for _ in 0..=chance.below(3) {
        let at = chance.below(bytes.len().min(400));
        match chance.below(6) {
            0 => bytes[at] = b"\r\n\0 :;,+-0fFxX\t\xff\x7f"[chance.below(17)],
            1 => drop(bytes.remove(at)),
            2 => bytes.insert(at, b"\r\n\0 :;,+-0fF\xff"[chance.below(13)]),
            3 => bytes.truncate(at + 1),
            4 => {
                let put = chance.one(&[
                    "Content-Length: 3\r\n",
                    "Content-Length: +3\r\n",
                    "Content-Length: 99999999999999999999\r\n",
                    "Transfer-Encoding: chunked\r\n",
                    "Transfer-Encoding: gzip\r\n",
                    "Connection: close\r\n",
                    "Expect: 100-continue\r\n",
                    "Host: b\r\n",
                    " folded\r\n",
                    "HTTP/1.0\r\n",
                    "FFFFFFFFFFFFFFFE\r\n",
                ]);
                let line = bytes[at..].iter().position(|byte| *byte == b'\n').map_or(at, |found| at + found + 1);
                bytes.splice(line..line, put.bytes());
            }
            _ => {
                let part = bytes[at..bytes.len().min(at + chance.below(60))].to_vec();
                bytes.splice(at..at, part);
            }
        }
        if bytes.is_empty() {
            bytes.push(b'G');
        }
    }
}

fn shown(bytes: &[u8]) -> String {
    bytes.iter().take(700).flat_map(|byte| std::ascii::escape_default(*byte)).map(char::from).collect()
}

fn work(seed: u64, until: Instant, faults: &Mutex<Vec<String>>) -> usize {
    let mut chance = Chance(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut count = 0;
    let fault = |told: String| {
        if std::env::var_os("SHOW").is_some() {
            eprintln!("- {told}");
        }
        faults.lock().expect("no panic").push(told);
    };
    while Instant::now() < until {
        count += 1;
        let several: Vec<_> = (0..=chance.below(4)).map(|_| request(&mut chance)).collect();
        let mut bytes: Vec<u8> = several.iter().flat_map(|(bytes, _)| bytes.clone()).collect();
        let parts = 1 + chance.below(6);
        if chance.below(2) == 0 {
            let Some(answer) = answered(&bytes, parts, &mut chance) else {
                fault(format!("no end of the answer to {}", shown(&bytes)));
                continue;
            };
            let given = responses(&answer);
            let wanted: Vec<_> = several.into_iter().map(|(_, told)| (200, told)).collect();
            if given != wanted {
                let at = given.iter().zip(&wanted).take_while(|(one, two)| one == two).count();
                let of = |one: Option<&(u16, Vec<u8>)>| {
                    one.map_or("nothing".to_owned(), |(status, body)| format!("{status} {}", shown(body)))
                };
                fault(format!(
                    "another answer to {}\n  got  {}\n  not  {}",
                    shown(&bytes),
                    of(given.get(at)),
                    of(wanted.get(at))
                ));
            }
            continue;
        }
        changed(&mut bytes, &mut chance);
        let (whole, split) = (answered(&bytes, 1, &mut chance), answered(&bytes, parts + 1, &mut chance));
        match (whole.as_deref().map(responses), split.as_deref().map(responses)) {
            (Some(whole), Some(split)) => {
                // A reset can take the last answers with it, so one is the start of the other.
                let shared = whole.len().min(split.len());
                if whole[..shared] != split[..shared] {
                    fault(format!("the answer depends on the parts that {} arrives in", shown(&bytes)));
                }
            }
            _ => fault(format!("no end of the answer to {}", shown(&bytes))),
        }
    }

    count
}

fn main() {
    let mut given = std::env::args().skip(1).map(|one| one.parse::<u64>().expect("a number"));
    let (seed, seconds) = (given.next().unwrap_or(1), given.next().unwrap_or(10));
    std::panic::set_hook(Box::new(|panic| {
        let place = panic.location().map(ToString::to_string).unwrap_or_default();
        let told = panic
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.payload().downcast_ref::<&str>().map(|told| (*told).to_owned()));
        // A fault of this program itself.
        if place.starts_with("src/") {
            eprintln!("{place}: {told:?}");
        }
        PANICS.lock().unwrap_or_else(|error| error.into_inner()).push(format!("{place}: {}", told.unwrap_or_default()));
    }));
    let settings: Settings = serde_json::from_str(SETTINGS).expect("the settings");
    std::thread::spawn(move || {
        sharp_server::run(Box::leak(Box::new(app)), settings, Serving { listen: None, public: None, builds: None })
    });
    let started = Instant::now();
    while TcpStream::connect(ADDRESS).is_err() {
        assert!(started.elapsed() < Duration::from_secs(10), "the server does not listen");
        std::thread::yield_now();
    }
    if seconds == 0 {
        // Serves for whoever asks, until it is stopped.
        loop {
            std::thread::park();
        }
    }
    if let Ok(only) = std::env::var("REQUEST") {
        let bytes = unescaped(&only);
        let answer = answered(&bytes, 1, &mut Chance(1));
        println!("{}", answer.map_or("no end of the answer".to_owned(), |answer| shown(&answer)));
    } else {
        let faults = Mutex::new(Vec::new());
        let half = Instant::now() + Duration::from_secs(seconds) / 2;
        let round = |from: u64, until| {
            std::thread::scope(|scope| {
                let workers: Vec<_> = (0..4)
                    .map(|index| (index, &faults))
                    .map(|(index, faults)| scope.spawn(move || work(from + index, until, faults)))
                    .collect();
                workers.into_iter().map(|worker| worker.join().expect("a worker ends")).sum::<usize>()
            })
        };
        let mut count = round(seed * 100, half);
        let early = memory_get_usage();
        count += round(seed * 100 + 50, half + Duration::from_secs(seconds) / 2);
        let faults = faults.into_inner().expect("no panic");
        println!(
            "http: {count} connections, {} faults, {early} bytes held halfway and {} at the end",
            faults.len(),
            memory_get_usage()
        );
        for fault in faults.iter().take(12) {
            println!("- {fault}");
        }
    }
    let panics = PANICS.lock().unwrap_or_else(|error| error.into_inner());
    let mut kinds: Vec<_> = panics.iter().collect();
    kinds.sort();
    kinds.dedup();
    println!("{} panics {kinds:?}", panics.len());
    std::process::exit(i32::from(!panics.is_empty()));
}

/// The bytes that `\r`, `\n` and `\xNN` in the text stand for.
fn unescaped(text: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut left = text.as_bytes();
    while let [first, rest @ ..] = left {
        let (byte, rest) = match (first, rest) {
            (b'\\', [b'r', rest @ ..]) => (b'\r', rest),
            (b'\\', [b'n', rest @ ..]) => (b'\n', rest),
            (b'\\', [b'x', high, low, rest @ ..]) => {
                let digits = [*high, *low];
                let digits = std::str::from_utf8(&digits).expect("two digits");

                (u8::from_str_radix(digits, 16).expect("two digits"), rest)
            }
            _ => (*first, rest),
        };
        bytes.push(byte);
        left = rest;
    }

    bytes
}
