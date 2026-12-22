//! A registry served from memory: each path's status and body, and every request it got.

use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;

pub struct Served {
    pub url: String,
    pub requests: Arc<Mutex<Vec<String>>>,
}

pub fn serve(files: Vec<(String, u16, String)>) -> Served {
    serve_bytes(files.into_iter().map(|(path, status, body)| (path, status, body.into_bytes())).collect())
}

pub fn serve_bytes(files: Vec<(String, u16, Vec<u8>)>) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&requests);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line == "\r\n" || line.is_empty() {
                    break;
                }
                request.push_str(&line);
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            request.push_str(&String::from_utf8(body).unwrap());

            let path = request.split_whitespace().nth(1).unwrap_or_default().to_owned();
            let (mut status, mut body) =
                files.iter().find(|file| file.0 == path).map_or((404, Vec::new()), |file| (file.1, file.2.clone()));
            if request.to_ascii_lowercase().contains("if-modified-since:") {
                (status, body) = (304, Vec::new());
            }
            seen.lock().unwrap().push(request);
            // A redirect's body is where it leads.
            let location = if (300..400).contains(&status) && status != 304 {
                format!("Location: {}\r\n", String::from_utf8(std::mem::take(&mut body)).unwrap())
            } else {
                String::new()
            };
            write!(
                stream,
                "HTTP/1.1 {status} -\r\n{location}Last-Modified: Mon, 01 Jan 2024 00:00:00 GMT\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });

    Served { url, requests }
}

/// An empty cache folder of this test's own.
pub fn cache(name: &str) -> PathBuf {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    drop(std::fs::remove_dir_all(&path));

    path
}
