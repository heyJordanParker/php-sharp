//! Loads the open pages of a web app again once `sharp watch` started it anew, as `dotnet watch` refreshes a browser:
//! each page the app sends listens to the watch, which outlives the app, for as long as it is open.

use std::io::Read;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

/// The environment variable that gives the app the address its pages listen at.
pub const VARIABLE: &str = "SHARP_WATCH";

/// The start of an answer that goes on for as long as the page is open.
const ANSWER: &str = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-store\r\naccess-control-allow-origin: *\r\n\r\n";

/// How long a browser has to send its request.
const ASKS: Duration = Duration::from_secs(5);

/// The pages that are open.
pub struct Reload {
    address: String,
    pages: Arc<Mutex<Vec<TcpStream>>>,
}

impl Reload {
    /// Listens for the app's pages, on this machine alone.
    pub fn start() -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = format!("http://{}", listener.local_addr()?);
        let pages = Arc::new(Mutex::new(Vec::new()));
        let held = Arc::clone(&pages);
        std::thread::Builder::new().name("reload".to_owned()).spawn(move || {
            for page in listener.incoming().flatten() {
                if let Some(page) = answered(page) {
                    held.lock().unwrap_or_else(PoisonError::into_inner).push(page);
                }
            }
        })?;

        Ok(Self { address, pages })
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// Has each open page load again, and forgets those that are gone.
    pub fn tell(&self) {
        let mut pages = self.pages.lock().unwrap_or_else(PoisonError::into_inner);
        pages.retain_mut(|page| page.write_all(b"data: built\n\n").is_ok());
    }
}

/// The page whose request `page` sends, once it has the start of its answer.
fn answered(mut page: TcpStream) -> Option<TcpStream> {
    page.set_read_timeout(Some(ASKS)).ok()?;
    let mut request = Vec::new();
    let mut part = [0; 1024];
    while !request.ends_with(b"\r\n\r\n") {
        let read = page.read(&mut part).ok().filter(|read| *read > 0 && request.len() < 64 * 1024)?;
        request.extend_from_slice(&part[..read]);
    }
    page.write_all(ANSWER.as_bytes()).ok()?;

    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_page_hears_of_each_build() -> std::io::Result<()> {
        let reload = Reload::start()?;
        let mut page = TcpStream::connect(reload.address().trim_start_matches("http://"))?;
        page.write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\n\r\n")?;
        let mut answer = vec![0; ANSWER.len()];
        page.read_exact(&mut answer)?;
        while reload.pages.lock().unwrap_or_else(PoisonError::into_inner).is_empty() {
            std::thread::yield_now();
        }

        reload.tell();

        let mut told = [0; 13];
        page.read_exact(&mut told)?;
        assert_eq!(&told, b"data: built\n\n");

        Ok(())
    }
}
