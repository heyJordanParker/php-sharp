//! How a connection to PostgreSQL is opened.

#![expect(clippy::big_endian_bytes, reason = "PostgreSQL's binary format is big-endian")]

use std::error::Error as _;
use std::fmt::Write as _;
use std::future::poll_fn;
use std::io;
use std::net::IpAddr;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::task::Context;
use std::task::Poll;
use std::task::ready;
use std::time::Duration;

use rand::seq::SliceRandom;
use socket2::SockRef;
use socket2::TcpKeepalive;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::io::ReadBuf;
use tokio::net::TcpStream;
use tokio::net::UnixStream;
use tokio::sync::Notify;
use tokio_postgres::Config;
use tokio_postgres::NoTls;
use tokio_postgres::config::Host;
use tokio_postgres::config::LoadBalanceHosts;
use tokio_postgres::config::TargetSessionAttrs;

use super::answer::Failure;

/// What a pool connects with.
pub(super) struct Settings {
    pub(super) driver: String,
    /// PDO's settings, as "host=db;dbname=shop".
    pub(super) written: String,
    pub(super) user: String,
    pub(super) password: String,
    /// Whether the program sets up each connection itself before its first statement.
    pub(super) sets_up: AtomicBool,
    /// Tells a thread that waits for SQLite's lock that another thread's connection may have let it go.
    pub(super) freed: Arc<Notify>,
}

pub(super) enum Socket {
    Tcp(TcpStream),
    Unix(UnixStream),
}

impl AsyncRead for Socket {
    fn poll_read(self: Pin<&mut Self>, context: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_read(context, into),
            Self::Unix(stream) => Pin::new(stream).poll_read(context, into),
        }
    }
}

impl AsyncWrite for Socket {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_write(context, bytes),
            Self::Unix(stream) => Pin::new(stream).poll_write(context, bytes),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Tcp(stream) => Pin::new(stream).poll_shutdown(context),
            Self::Unix(stream) => Pin::new(stream).poll_shutdown(context),
        }
    }
}

/// The socket while `tokio_postgres` signs in through it, which gives no socket back. It reads one message at a time, so
/// the sign-in takes no byte of what follows it.
struct Lent {
    socket: Arc<Mutex<Option<Socket>>>,
    /// The bytes of the message's head that were read, and how many of its bytes are left.
    head: Vec<u8>,
    left: usize,
}

/// A message's type and its length.
const HEAD: usize = 5;

impl Lent {
    fn with<R>(&self, use_it: impl FnOnce(Pin<&mut Socket>) -> Poll<io::Result<R>>) -> Poll<io::Result<R>> {
        match self.socket.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            Some(socket) => use_it(Pin::new(socket)),
            None => Poll::Ready(Err(io::ErrorKind::NotConnected.into())),
        }
    }
}

impl AsyncRead for Lent {
    fn poll_read(mut self: Pin<&mut Self>, context: &mut Context<'_>, into: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let most = if self.left > 0 { self.left } else { HEAD - self.head.len() };
        let mut part = into.take(most);
        ready!(self.with(|socket| socket.poll_read(context, &mut part)))?;
        let read = part.filled().to_vec();
        // SAFETY: `part` is the next of `into`'s bytes, and these were filled.
        unsafe { into.assume_init(read.len()) };
        into.advance(read.len());
        if self.left > 0 {
            self.left -= read.len();
            return Poll::Ready(Ok(()));
        }
        self.head.extend_from_slice(&read);
        if let Ok([_, length @ ..]) = <[u8; HEAD]>::try_from(&*self.head) {
            self.left = (u32::from_be_bytes(length) as usize).saturating_sub(4);
            self.head.clear();
        }

        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Lent {
    fn poll_write(self: Pin<&mut Self>, context: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        self.with(|socket| socket.poll_write(context, bytes))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.with(|socket| socket.poll_shutdown(context))
    }
}

impl From<tokio_postgres::Error> for Failure {
    fn from(error: tokio_postgres::Error) -> Self {
        match error.as_db_error() {
            Some(refused) => Self::stated(refused.code().code(), refused.message()),
            None => Self::lost(match error.source() {
                Some(cause) => format!("{error}: {cause}"),
                None => error.to_string(),
            }),
        }
    }
}

/// Why no socket was opened.
fn unreached(error: &io::Error) -> Failure {
    Failure::lost(format!("error connecting to server: {error}"))
}

fn misconfigured(message: &str) -> Failure {
    Failure::lost(format!("invalid configuration: {message}"))
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

impl Settings {
    fn config(&self) -> Result<Config, Failure> {
        let mut config = String::new();
        for pair in self.written.split(';').filter(|pair| !pair.trim().is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let _ = write!(config, "{}={} ", key.trim(), quoted(value.trim()));
        }
        for (key, value) in [("user", &self.user), ("password", &self.password)] {
            if !value.is_empty() {
                let _ = write!(config, "{key}={} ", quoted(value));
            }
        }

        Ok(config.trim().parse()?)
    }
}

/// Opens a connection, signs in, and gives the socket, on which PostgreSQL waits for the first statement.
pub(super) async fn connect(settings: &Settings) -> Result<Socket, Failure> {
    let config = settings.config()?;
    let (hosts, addresses, ports) = (config.get_hosts(), config.get_hostaddrs(), config.get_ports());
    if hosts.is_empty() && addresses.is_empty() {
        return Err(misconfigured("both host and hostaddr are missing"));
    }
    if !hosts.is_empty() && !addresses.is_empty() && hosts.len() != addresses.len() {
        return Err(misconfigured(&format!(
            "number of hosts ({}) is different from number of hostaddrs ({})",
            hosts.len(),
            addresses.len()
        )));
    }
    let count = hosts.len().max(addresses.len());
    if ports.len() > 1 && ports.len() != count {
        return Err(misconfigured("invalid number of ports"));
    }
    let random = config.get_load_balance_hosts() == LoadBalanceHosts::Random;
    let mut places: Vec<usize> = (0..count).collect();
    if random {
        places.shuffle(&mut rand::rng());
    }

    let mut last = misconfigured("both host and hostaddr are missing");
    for place in places {
        let port = ports.get(place).or_else(|| ports.first()).copied().unwrap_or(5432);
        let reached = match (addresses.get(place), hosts.get(place)) {
            (Some(address), _) => to_addresses(vec![*address], port, &config).await,
            (None, Some(Host::Tcp(name))) => match tokio::net::lookup_host((&**name, port)).await {
                Ok(found) => {
                    let mut found: Vec<IpAddr> = found.map(|found| found.ip()).collect();
                    if random {
                        found.shuffle(&mut rand::rng());
                    }

                    to_addresses(found, port, &config).await
                }
                Err(error) => Err(unreached(&error)),
            },
            (None, Some(Host::Unix(folder))) => to_folder(folder, port, &config).await,
            (None, None) => continue,
        };
        match reached {
            Ok(socket) => return Ok(socket),
            Err(failure) => last = failure,
        }
    }

    Err(last)
}

async fn to_addresses(addresses: Vec<IpAddr>, port: u16, config: &Config) -> Result<Socket, Failure> {
    let mut last = unreached(&io::Error::new(io::ErrorKind::InvalidInput, "could not resolve any addresses"));
    for address in addresses {
        let reached = match within(config.get_connect_timeout(), TcpStream::connect((address, port))).await {
            Ok(stream) => match keep_alive(&stream, config) {
                Ok(()) => sign_in(Socket::Tcp(stream), config).await,
                Err(error) => Err(unreached(&error)),
            },
            Err(failure) => Err(failure),
        };
        match reached {
            Ok(socket) => return Ok(socket),
            Err(failure) => last = failure,
        }
    }

    Err(last)
}

async fn to_folder(folder: &Path, port: u16, config: &Config) -> Result<Socket, Failure> {
    let path = folder.join(format!(".s.PGSQL.{port}"));
    let stream = within(config.get_connect_timeout(), UnixStream::connect(path)).await?;

    sign_in(Socket::Unix(stream), config).await
}

async fn within<T>(longest: Option<&Duration>, connecting: impl Future<Output = io::Result<T>>) -> Result<T, Failure> {
    let reached = match longest {
        Some(longest) => tokio::time::timeout(*longest, connecting)
            .await
            .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "connection timed out"))),
        None => connecting.await,
    };

    reached.map_err(|error| unreached(&error))
}

fn keep_alive(stream: &TcpStream, config: &Config) -> io::Result<()> {
    stream.set_nodelay(true)?;
    let socket = SockRef::from(stream);
    #[cfg(target_os = "linux")]
    if let Some(longest) = config.get_tcp_user_timeout() {
        socket.set_tcp_user_timeout(Some(*longest))?;
    }
    if config.get_keepalives() {
        let mut keepalive = TcpKeepalive::new().with_time(config.get_keepalives_idle());
        if let Some(interval) = config.get_keepalives_interval() {
            keepalive = keepalive.with_interval(interval);
        }
        if let Some(retries) = config.get_keepalives_retries() {
            keepalive = keepalive.with_retries(retries);
        }
        socket.set_tcp_keepalive(&keepalive)?;
    }

    Ok(())
}

async fn sign_in(socket: Socket, config: &Config) -> Result<Socket, Failure> {
    let socket = Arc::new(Mutex::new(Some(socket)));
    let lent = Lent { socket: Arc::clone(&socket), head: Vec::with_capacity(HEAD), left: 0 };
    // The two only answer statements `tokio_postgres` sends, and dropping them sends nothing.
    drop(config.connect_raw(lent, NoTls).await?);
    let socket = socket.lock().unwrap_or_else(PoisonError::into_inner).take();
    let mut socket = socket.ok_or_else(|| unreached(&io::ErrorKind::NotConnected.into()))?;
    let wants = config.get_target_session_attrs();
    if wants != TargetSessionAttrs::Any {
        let reads_only = reads_only(&mut socket).await.map_err(|error| unreached(&error))?;
        let refusal = match wants {
            TargetSessionAttrs::ReadWrite if reads_only => Some("database does not allow writes"),
            TargetSessionAttrs::ReadOnly if !reads_only => Some("database is not read only"),
            _ => None,
        };
        if let Some(refusal) = refusal {
            return Err(unreached(&io::Error::new(io::ErrorKind::PermissionDenied, refusal)));
        }
    }

    Ok(socket)
}

/// Asks the server whether its transactions only read.
async fn reads_only(socket: &mut Socket) -> io::Result<bool> {
    const ASKS: &[u8] = b"Q\0\0\0\x1fSHOW transaction_read_only\0";
    const READY: &[u8] = b"Z\0\0\0\x05I";

    let mut sent = 0;
    while sent < ASKS.len() {
        sent += poll_fn(|context| Pin::new(&mut *socket).poll_write(context, &ASKS[sent..])).await?;
    }
    let mut answer = Vec::new();
    while !answer.ends_with(READY) {
        let mut held = [0; 256];
        let mut room = ReadBuf::new(&mut held);
        poll_fn(|context| Pin::new(&mut *socket).poll_read(context, &mut room)).await?;
        if room.filled().is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        answer.extend_from_slice(room.filled());
    }

    // The row's one value, after its length.
    Ok(memchr::memmem::find(&answer, b"\0\0\0\x02on").is_some())
}
