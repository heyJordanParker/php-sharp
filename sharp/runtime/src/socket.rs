//! PHP's socket streams over TCP and Unix sockets, of main/streams/xp_socket.c.

use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::net::ToSocketAddrs;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use crate::stream::Stream;

/// The stream types PHP names these sockets by.
const TCP: &str = "tcp_socket/ssl";
const UNIX: &str = "unix_socket";

/// Why a socket is not opened, as `$error_code` and `$error_message` tell it.
#[derive(Debug, Default)]
pub struct Failed {
    pub code: i64,
    pub message: String,
    /// Whether the host's name is what failed, which PHP warns of by itself too.
    pub lookup: bool,
}

/// What an address names.
enum Address<'text> {
    Tcp(&'text str, u16),
    Unix(&'text str),
}

fn said(message: String) -> Failed {
    Failed { message, ..Failed::default() }
}

fn system(error: &std::io::Error) -> Failed {
    let code = match error.raw_os_error() {
        Some(code) => code,
        None if error.kind() == std::io::ErrorKind::TimedOut => libc::ETIMEDOUT,
        None => 0,
    };
    let message = std::io::Error::from_raw_os_error(code).to_string();
    let message = message.split(" (os error").next().unwrap_or_default().to_owned();

    Failed { code: i64::from(code), message, lookup: false }
}

fn parsed(address: &[u8]) -> Result<Address<'_>, Failed> {
    let text = std::str::from_utf8(address).map_err(|_| said("Failed to parse address".to_owned()))?;
    let (transport, rest) = text.split_once("://").unwrap_or(("tcp", text));
    match transport {
        "unix" => Ok(Address::Unix(rest)),
        "tcp" => {
            let failed = || said(format!("Failed to parse address \"{rest}\""));
            let (host, port) = rest.rsplit_once(':').ok_or_else(failed)?;
            let port = port.trim_end_matches('/').parse().map_err(|_| failed())?;
            let host = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')).unwrap_or(host);

            Ok(Address::Tcp(host, port))
        }
        "udp" | "udg" => Err(said(format!("A {transport}:// socket is not answered yet"))),
        other => Err(said(format!(
            "Unable to find the socket transport \"{other}\" - did you forget to enable it when you configured PHP?"
        ))),
    }
}

fn resolved(host: &str, port: u16) -> Result<Vec<SocketAddr>, Failed> {
    (host, port).to_socket_addrs().map(Iterator::collect).map_err(|error| {
        let why = error.to_string();
        let why = why.rsplit(": ").next().unwrap_or_default();
        let message = format!("php_network_getaddresses: getaddrinfo for {host} failed: {why}");

        Failed { code: 0, message, lookup: true }
    })
}

/// A write to a socket the other side closed fails, as under PHP, and does not end the program.
fn keep_writing() {
    let mut held = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: the call only fills the action it is given.
    let read = unsafe { libc::sigaction(libc::SIGPIPE, std::ptr::null(), held.as_mut_ptr()) };
    // SAFETY: a zeroed `sigaction` is valid.
    if read == 0 && unsafe { held.assume_init() }.sa_sigaction == libc::SIG_DFL {
        // SAFETY: ignoring a signal runs no code.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    }
}

fn stream(socket: OwnedFd, kind: &'static str, wait: Duration) -> Stream {
    let mut stream = Stream::socket(socket, kind);
    // A socket that takes no timeout waits as long as the system does.
    let _ = stream.stream_set_timeout(wait);

    stream
}

/// Connects to the address within `limit`, to a stream whose reads wait `wait` at most.
///
/// # Errors
///
/// Returns why no connection is made.
pub fn connect(address: &[u8], limit: Duration, wait: Duration) -> Result<Stream, Failed> {
    keep_writing();
    match parsed(address)? {
        Address::Unix(path) => {
            let socket = UnixStream::connect(path).map_err(|error| system(&error))?;

            Ok(stream(socket.into(), UNIX, wait))
        }
        Address::Tcp(host, port) => {
            let mut failed = said("Failed to parse address".to_owned());
            for found in resolved(host, port)? {
                match TcpStream::connect_timeout(&found, limit.max(Duration::from_micros(1))) {
                    Ok(socket) => return Ok(stream(socket.into(), TCP, wait)),
                    Err(error) => failed = system(&error),
                }
            }

            Err(failed)
        }
    }
}

/// Listens on the address.
///
/// # Errors
///
/// Returns why the address is not listened on.
pub fn listen(address: &[u8]) -> Result<Stream, Failed> {
    keep_writing();
    match parsed(address)? {
        Address::Unix(path) => {
            let socket = UnixListener::bind(path).map_err(|error| system(&error))?;

            Ok(Stream::socket(socket.into(), UNIX))
        }
        Address::Tcp(host, port) => {
            let found = resolved(host, port)?;
            let socket = TcpListener::bind(found.as_slice()).map_err(|error| system(&error))?;

            Ok(Stream::socket(socket.into(), TCP))
        }
    }
}

/// Takes the next connection of a listening stream, waiting `limit` at most.
///
/// # Errors
///
/// Returns why no connection is taken.
pub fn accept(listener: &Stream, limit: Duration, wait: Duration) -> Result<Stream, Failed> {
    let descriptor = listener.file().as_raw_fd();
    let mut asked = libc::pollfd { fd: descriptor, events: libc::POLLIN, revents: 0 };
    let limit = libc::c_int::try_from(limit.as_millis()).unwrap_or(libc::c_int::MAX);
    // SAFETY: the one descriptor asked of is the listener's.
    match unsafe { libc::poll(&raw mut asked, 1, limit) } {
        0 => return Err(system(&std::io::Error::from_raw_os_error(libc::ETIMEDOUT))),
        ready if ready < 0 => return Err(system(&std::io::Error::last_os_error())),
        _ => {}
    }
    // SAFETY: the call takes no address back.
    let taken = unsafe { libc::accept(descriptor, std::ptr::null_mut(), std::ptr::null_mut()) };
    if taken < 0 {
        return Err(system(&std::io::Error::last_os_error()));
    }
    // SAFETY: `accept` gave a descriptor nothing else holds.
    let taken = unsafe { OwnedFd::from_raw_fd(taken) };
    // SAFETY: the call sets a flag of the descriptor.
    unsafe { libc::fcntl(taken.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };

    Ok(stream(taken, listener.kind(), wait))
}

/// The address of one end of a socket, as `stream_socket_get_name` writes it.
#[must_use]
pub fn name(socket: &Stream, remote: bool) -> Option<Vec<u8>> {
    let held = socket.file().try_clone().ok().map(OwnedFd::from)?;
    if socket.kind() == UNIX {
        let held = UnixStream::from(held);
        let address = if remote { held.peer_addr() } else { held.local_addr() }.ok()?;

        return Some(address.as_pathname().map_or_else(Vec::new, |path| path.as_os_str().as_encoded_bytes().to_vec()));
    }
    let held = TcpStream::from(held);
    let address = if remote { held.peer_addr() } else { held.local_addr() }.ok()?;

    Some(address.to_string().into_bytes())
}
