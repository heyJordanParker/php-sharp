#![allow(clippy::unwrap_used, clippy::missing_assert_message)]

#[cfg(unix)]
mod deleted_service;
#[cfg(unix)]
mod folder;
#[cfg(unix)]
mod postgres;
#[cfg(unix)]
mod real_mysql;
#[cfg(unix)]
mod real_postgres;
#[cfg(unix)]
mod real_redis;
#[cfg(unix)]
mod slow_start;

use std::io;
use std::io::Read;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use mago_session::Server;
use mago_session::Session;

const IDLE: Duration = Duration::from_mins(15);

/// A server that answers each connection with what it reads, and counts its starts and stops.
#[derive(Default)]
struct Echo {
    starts: AtomicUsize,
    stops: AtomicUsize,
}

struct Shared(Arc<Echo>);

impl Server for Shared {
    fn start(&self) -> io::Result<SocketAddr> {
        self.0.starts.fetch_add(1, Ordering::SeqCst);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = listener.local_addr()?;
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let mut connection = connection.unwrap();
                std::thread::spawn(move || io::copy(&mut connection.try_clone().unwrap(), &mut connection));
            }
        });

        Ok(address)
    }

    fn stop(&self) {
        self.0.stops.fetch_add(1, Ordering::SeqCst);
    }
}

/// A session whose clock stands until the test moves it, and the server it listens for.
struct Running {
    session: Session,
    echo: Arc<Echo>,
    now: Arc<Mutex<Instant>>,
    port: u16,
}

impl Running {
    fn new() -> Self {
        let now = Arc::new(Mutex::new(Instant::now()));
        let clock = Arc::clone(&now);
        let session = Session::new(move || *clock.lock().unwrap());
        let echo = Arc::new(Echo::default());
        let port = session.listen(Shared(Arc::clone(&echo))).unwrap();

        Self { session, echo, now, port }
    }

    fn pass(&self, time: Duration) {
        *self.now.lock().unwrap() += time;
    }

    /// A connection that has sent `text` and read it back.
    fn connect(&self, text: &[u8]) -> TcpStream {
        let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        connection.write_all(text).unwrap();
        let mut answer = vec![0; text.len()];
        connection.read_exact(&mut answer).unwrap();
        assert_eq!(answer, text);

        connection
    }

    /// Closes `connection`, and waits until the session has seen it end.
    fn close(&self, mut connection: TcpStream) {
        let open = self.session.open_connections();
        connection.shutdown(std::net::Shutdown::Write).unwrap();
        connection.read_to_end(&mut Vec::new()).unwrap();
        // The session counts a connection out on a thread of its own, after the last byte has left it.
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.session.open_connections() == open {
            assert!(Instant::now() < deadline, "the session still holds the closed connection");
            std::thread::yield_now();
        }
    }

    fn counts(&self) -> (usize, usize) {
        (self.echo.starts.load(Ordering::SeqCst), self.echo.stops.load(Ordering::SeqCst))
    }
}

#[test]
fn a_server_starts_on_its_first_connection_and_the_next_ones_use_it() {
    let running = Running::new();
    assert_eq!(running.counts(), (0, 0));

    let first = running.connect(b"select 1");
    let second = running.connect(b"select 2");

    assert_eq!(running.counts(), (1, 0));
    running.close(first);
    running.close(second);
}

#[test]
fn a_server_stops_once_it_has_been_unused_for_as_long_as_asked_and_starts_again_when_used() {
    let running = Running::new();
    let held = running.connect(b"one");

    running.pass(IDLE * 2);
    assert!(!running.session.stop_idle(IDLE), "a server with an open connection is in use");

    running.close(held);
    running.pass(IDLE - Duration::from_secs(1));
    assert!(!running.session.stop_idle(IDLE));
    assert_eq!(running.counts(), (1, 0));

    running.pass(Duration::from_secs(1));
    assert!(running.session.stop_idle(IDLE));
    assert_eq!(running.counts(), (1, 1));

    let again = running.connect(b"two");
    assert_eq!(running.counts(), (2, 1));
    running.close(again);
}

#[test]
fn a_session_is_unused_from_the_last_moment_a_connection_was_open() {
    let running = Running::new();
    let held = running.connect(b"one");
    running.pass(IDLE);
    assert_eq!(running.session.unused_for(), Duration::ZERO);

    running.close(held);
    running.pass(IDLE);

    assert_eq!(running.session.unused_for(), IDLE);
}
