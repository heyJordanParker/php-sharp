//! `load <address> <path> <connections> <seconds>`: requests one after another on each connection, and how many the
//! server answered.

use std::io::Read;
use std::io::Write;
use std::net::TcpStream;
use std::time::Duration;
use std::time::Instant;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [address, path, connections, seconds] = arguments.as_slice() else {
        panic!("load <address> <path> <connections> <seconds>");
    };
    let end = Instant::now() + Duration::from_secs_f64(seconds.parse().unwrap());
    let request = format!("GET {path} HTTP/1.1\r\nhost: localhost\r\naccept: */*\r\n\r\n");
    let threads: Vec<_> = (0..connections.parse().unwrap())
        .map(|_| {
            let (address, request) = (address.clone(), request.clone());
            std::thread::spawn(move || {
                let mut stream = TcpStream::connect(address).unwrap();
                stream.set_nodelay(true).unwrap();
                let (mut held, mut count, mut bytes) = (vec![0; 256 * 1024], 0u64, 0);
                while Instant::now() < end {
                    stream.write_all(request.as_bytes()).unwrap();
                    let (mut length, mut whole) = (0, usize::MAX);
                    while length < whole {
                        let read = stream.read(&mut held[length..]).unwrap();
                        assert!(read > 0, "the server closed the connection");
                        length += read;
                        if whole == usize::MAX
                            && let Some(head) = held[..length].windows(4).position(|end| end == b"\r\n\r\n")
                        {
                            let lines = String::from_utf8_lossy(&held[..head]).to_ascii_lowercase();
                            assert!(lines.starts_with("http/1.1 200"), "{lines}");
                            let size = lines.lines().find_map(|line| line.strip_prefix("content-length: "));
                            whole = head + 4 + size.unwrap().parse::<usize>().unwrap();
                        }
                    }
                    count += 1;
                    bytes = whole;
                }
                (count, bytes)
            })
        })
        .collect();
    let (mut count, mut bytes) = (0, 0);
    for thread in threads {
        let (answered, size) = thread.join().unwrap();
        count += answered;
        bytes = size;
    }
    println!("{count} {bytes}");
}
