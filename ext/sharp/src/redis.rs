//! The `redis` driver: Redis through redis-rs on the I/O thread, so a command never blocks a request thread. Each
//! `RedisConnection` has one connection, multiplexed, so the commands of every fiber share it. Once its socket ends,
//! the next command opens another, and a command already handed to a connection is never sent again.
//! Replies come back in PHP's `serialize` format: a bulk or simple string as a string, an integer as an int, nil as
//! null, and an array, a set or a map as a list.
//!
//! A call is one operation line, the connection's number line, and the operation's input. Its answer starts with `+`
//! and the result, or with `!`, Redis' error code, a line break and its message.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ::redis::AsyncConnectionConfig;
use ::redis::ConnectionAddr;
use ::redis::ConnectionInfo;
use ::redis::RedisError;
use ::redis::RedisResult;
use ::redis::Value;
use ::redis::aio::MultiplexedConnection;
use rustls::pki_types::ServerName;
use tokio::io::AsyncRead;
use tokio::io::AsyncWrite;
use tokio::net::TcpStream;

/// The open connections, by number, of the process that opened them: a child `pcntl_fork` makes opens its own, and
/// keeps each map its parents opened, which it never drops.
static CONNECTIONS: Mutex<(Option<Opened>, Vec<Opened>)> = Mutex::new((None, Vec::new()));

/// The process that opened the connections, and each one by its number.
type Opened = (u32, HashMap<u64, Arc<Server>>);
static NEXT: AtomicU64 = AtomicU64::new(1);

/// What a `RedisConnection` opens its connections from, and the one it has open.
struct Server {
    info: ConnectionInfo,
    response_timeout: Duration,
    connection_timeout: Duration,
    live: Mutex<Option<Live>>,
    /// Held by the one command that opens a new connection, which the others wait for.
    opening: tokio::sync::Mutex<()>,
}

struct Live {
    connection: MultiplexedConnection,
    /// Set once the socket has ended.
    lost: Arc<AtomicBool>,
}

fn connections<T>(change: impl FnOnce(&mut HashMap<u64, Arc<Server>>) -> T) -> T {
    let process = std::process::id();
    let mut held = CONNECTIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (current, inherited) = &mut *held;
    if current.as_ref().is_none_or(|(owner, _)| *owner != process) {
        // The parent's connections wake the parent's I/O thread when they drop, which a child doesn't have, so a child
        // keeps them, never dropped.
        inherited.extend(current.replace((process, HashMap::new())));
    }

    change(&mut current.get_or_insert_with(|| (process, HashMap::new())).1)
}

/// The connection to send one command on: the open one, or a new one when its socket has ended.
async fn connection(id: u64) -> Result<MultiplexedConnection, Failure> {
    let server = connections(|open| open.get(&id).cloned())
        .ok_or_else(|| Failure::from("the connection is not open".to_owned()))?;
    if let Some(connection) = server.open_connection() {
        return Ok(connection);
    }

    // Boxed, so a command on an open connection doesn't carry and copy the future that opens one, TLS and all.
    Box::pin(server.reopened()).await
}

impl Server {
    /// The connection, unless its socket has ended.
    fn open_connection(&self) -> Option<MultiplexedConnection> {
        let live = self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        live.as_ref()
            .filter(|open| !open.lost.load(Ordering::Acquire))
            .map(|open| open.connection.clone())
    }

    /// A new connection, which the commands that arrive meanwhile share, within the time a command waits.
    async fn reopened(&self) -> Result<MultiplexedConnection, Failure> {
        let mut last = None;
        let reopened = async {
            let _opening = self.opening.lock().await;
            if let Some(connection) = self.open_connection() {
                return Ok::<_, RedisError>(connection);
            }
            let live = self.reopen(&mut last).await?;
            let connection = live.connection.clone();
            self.replace(live);

            Ok(connection)
        };
        match tokio::time::timeout(self.response_timeout, reopened).await {
            Ok(connection) => Ok(connection?),
            Err(_) => Err(last.unwrap_or_else(timed_out).into()),
        }
    }

    fn replace(&self, open: Live) {
        *self
            .live
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(open);
    }

    /// A new connection to a Redis that answers `PING`. One that can't be reached yet, or is still loading its data, is
    /// tried again after a growing delay, and `last` holds why, until the caller stops waiting.
    async fn reopen(&self, last: &mut Option<RedisError>) -> RedisResult<Live> {
        let mut delay = Duration::from_millis(10);
        loop {
            let opened = async {
                let mut live = self.open().await?;
                ::redis::cmd("PING")
                    .query_async::<()>(&mut live.connection)
                    .await?;

                Ok::<_, RedisError>(live)
            };
            match opened.await {
                Ok(live) => return Ok(live),
                Err(error) if error.is_io_error() || error.code() == Some("LOADING") => {
                    *last = Some(error);
                }
                Err(error) => return Err(error),
            }
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_millis(500));
        }
    }

    /// A new connection, within the time a connection may take to open. The host is looked up each time, since a
    /// restarted server can have a new address.
    async fn open(&self) -> RedisResult<Live> {
        tokio::time::timeout(self.connection_timeout, async {
            match self.info.addr() {
                ConnectionAddr::Tcp(host, port) => {
                    self.multiplexed(TcpStream::connect((host.as_str(), *port)).await?)
                        .await
                }
                ConnectionAddr::TcpTls { insecure: true, .. } => Err(RedisError::from((
                    ::redis::ErrorKind::InvalidClientConfig,
                    "Cannot create insecure client without tls-rustls-insecure feature",
                ))),
                ConnectionAddr::TcpTls { host, port, .. } => {
                    let name = ServerName::try_from(host.clone()).map_err(|_| {
                        RedisError::from((
                            ::redis::ErrorKind::InvalidClientConfig,
                            "the host is no name a certificate can hold",
                        ))
                    })?;
                    let stream = TcpStream::connect((host.as_str(), *port)).await?;
                    self.multiplexed(connector()?.connect(name, stream).await?)
                        .await
                }
                ConnectionAddr::Unix(path) => {
                    self.multiplexed(tokio::net::UnixStream::connect(path).await?)
                        .await
                }
                _ => Err(RedisError::from((
                    ::redis::ErrorKind::InvalidClientConfig,
                    "the URL names a kind of address the driver doesn't open",
                ))),
            }
        })
        .await
        .map_err(|_| timed_out())?
    }

    /// The Redis connection over `stream`, with the task that drives it, which ends when the socket does.
    async fn multiplexed<S>(&self, stream: S) -> RedisResult<Live>
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    {
        let configuration =
            AsyncConnectionConfig::new().set_response_timeout(Some(self.response_timeout));
        let (connection, driver) = MultiplexedConnection::new_with_config(
            self.info.redis_settings(),
            stream,
            configuration,
        )
        .await?;
        let lost = Arc::new(AtomicBool::new(false));
        let ended = lost.clone();
        tokio::spawn(async move {
            driver.await;
            ended.store(true, Ordering::Release);
        });

        Ok(Live { connection, lost })
    }
}

fn timed_out() -> RedisError {
    std::io::Error::from(std::io::ErrorKind::TimedOut).into()
}

/// TLS that trusts the system's root certificates, as redis-rs does.
fn connector() -> RedisResult<tokio_rustls::TlsConnector> {
    let mut roots = rustls::RootCertStore::empty();
    let found = rustls_native_certs::load_native_certs();
    for certificate in found.certs {
        // One the system holds but rustls can't read is left out.
        let _ = roots.add(certificate);
    }
    if roots.is_empty() {
        return Err(RedisError::from((
            ::redis::ErrorKind::InvalidClientConfig,
            "the system has no root certificate",
        )));
    }
    let configuration = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    Ok(tokio_rustls::TlsConnector::from(Arc::new(configuration)))
}

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut rest = payload;
    let operation = line(&mut rest)?;
    let id: u64 = String::from_utf8_lossy(line(&mut rest)?)
        .parse()
        .unwrap_or(0);
    let answer = match operation {
        // Boxed for the same reason as `reopened`: it happens once a connection.
        b"open" => Box::pin(open(rest)).await,
        b"close" => {
            connections(|open| open.remove(&id));
            Ok(Vec::new())
        }
        b"command" => command(id, rest).await,
        b"transaction" => transaction(id, rest).await,
        _ => {
            return Err(format!(
                "the redis driver has no operation {}",
                String::from_utf8_lossy(operation)
            ));
        }
    };

    Ok(match answer {
        Ok(result) => [b"+".as_slice(), &result].concat(),
        Err(failure) => format!("!{}\n{}", failure.code, failure.message).into_bytes(),
    })
}

struct Failure {
    code: String,
    message: String,
}

impl From<::redis::RedisError> for Failure {
    fn from(error: ::redis::RedisError) -> Self {
        Failure {
            code: error.code().unwrap_or("IO").to_owned(),
            message: error.to_string(),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure {
            code: "ERR".to_owned(),
            message,
        }
    }
}

fn line<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("the call is cut short")?;
    let (head, tail) = rest.split_at(end);
    *rest = &tail[1..];

    Ok(head)
}

/// Reads one `<length>:<bytes>` field.
fn field<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let colon = rest
        .iter()
        .position(|byte| *byte == b':')
        .ok_or("a field has no length")?;
    let length: usize = String::from_utf8_lossy(&rest[..colon])
        .parse()
        .map_err(|_| "a field's length is no number")?;
    let end = colon + 1 + length;
    if end > rest.len() {
        return Err("a field is cut short".to_owned());
    }
    let value = &rest[colon + 1..end];
    *rest = &rest[end..];

    Ok(value)
}

/// A field of whole milliseconds.
fn milliseconds(rest: &mut &[u8]) -> Result<Duration, String> {
    String::from_utf8_lossy(field(rest)?)
        .parse()
        .map(Duration::from_millis)
        .map_err(|_| "a timeout is no number of milliseconds".to_owned())
}

/// `open`: the URL, `redis://` or `rediss://`, with its password and database number, then the milliseconds a command
/// waits for its reply and the milliseconds the connection waits to open.
async fn open(mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let url = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let response_timeout = milliseconds(&mut rest)?;
    let connection_timeout = milliseconds(&mut rest)?;
    let client = ::redis::Client::open(url)?;
    let server = Server {
        info: client.get_connection_info().clone(),
        response_timeout,
        connection_timeout,
        live: Mutex::new(None),
        opening: tokio::sync::Mutex::new(()),
    };
    server.replace(server.open().await?);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    connections(|open| open.insert(id, Arc::new(server)));

    Ok(id.to_string().into_bytes())
}

/// A command's name and arguments, each a field.
fn command_of(mut rest: &[u8]) -> Result<::redis::Cmd, String> {
    let mut command = ::redis::Cmd::new();
    while !rest.is_empty() {
        command.arg(field(&mut rest)?);
    }

    Ok(command)
}

/// `command`: one command, whose reply is the result.
async fn command(id: u64, rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let command = command_of(rest)?;
    let reply: Value = command.query_async(&mut connection(id).await?).await?;
    let mut out = Vec::new();
    serialized(&mut out, &reply)?;

    Ok(out)
}

/// `transaction`: commands, each a field of its own fields, run in one `MULTI`, whose replies are the result's list.
async fn transaction(id: u64, mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let mut pipeline = ::redis::pipe();
    pipeline.atomic();
    while !rest.is_empty() {
        pipeline.add_command(command_of(field(&mut rest)?)?);
    }
    let replies: Vec<Value> = pipeline.query_async(&mut connection(id).await?).await?;
    let mut out = Vec::new();
    serialized(&mut out, &Value::Array(replies))?;

    Ok(out)
}

/// `reply` in PHP's `serialize` format.
fn serialized(out: &mut Vec<u8>, reply: &Value) -> Result<(), Failure> {
    match reply {
        Value::Nil => out.extend_from_slice(b"N;"),
        Value::Int(number) => {
            let _ = write!(out, "i:{number};");
        }
        Value::BulkString(bytes) => string(out, bytes),
        Value::SimpleString(text) => string(out, text.as_bytes()),
        Value::VerbatimString { text, .. } => string(out, text.as_bytes()),
        Value::Okay => string(out, b"OK"),
        Value::Boolean(flag) => {
            let _ = write!(out, "b:{};", u8::from(*flag));
        }
        Value::Double(real) => {
            let _ = write!(out, "d:{real};");
        }
        Value::Array(items) | Value::Set(items) => {
            let _ = write!(out, "a:{}:{{", items.len());
            for (index, item) in items.iter().enumerate() {
                let _ = write!(out, "i:{index};");
                serialized(out, item)?;
            }
            out.push(b'}');
        }
        Value::Map(pairs) => {
            let _ = write!(out, "a:{}:{{", pairs.len() * 2);
            for (index, (key, value)) in pairs.iter().enumerate() {
                let _ = write!(out, "i:{};", index * 2);
                serialized(out, key)?;
                let _ = write!(out, "i:{};", index * 2 + 1);
                serialized(out, value)?;
            }
            out.push(b'}');
        }
        Value::Attribute { data, .. } => serialized(out, data)?,
        Value::ServerError(error) => {
            return Err(Failure {
                code: error.code().to_owned(),
                message: format!("{} {}", error.code(), error.details().unwrap_or_default()),
            });
        }
        _ => {
            return Err(Failure::from(
                "Redis gave a reply of a kind the driver doesn't read".to_owned(),
            ));
        }
    }

    Ok(())
}

fn string(out: &mut Vec<u8>, bytes: &[u8]) {
    let _ = write!(out, "s:{}:\"", bytes.len());
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\";");
}
