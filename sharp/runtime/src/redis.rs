//! The client of `RedisConnection`.
//!
//! Redis is spoken through redis-rs on a thread of its own, which drives every connection of the process. The thread
//! that asks waits for its reply, and runs its other requests meanwhile.

use std::collections::HashMap;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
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
use tokio::runtime::Handle;

use crate::value::Text;
use crate::waits;

/// What a process holds: its I/O thread's loop, and its connections. A child of a fork starts its own.
struct Process {
    id: u32,
    handle: Handle,
    shared: Shared,
}

static PROCESS: Mutex<Option<Process>> = Mutex::new(None);

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What this process holds, started by the first call.
fn with<R>(change: impl FnOnce(&mut Process) -> R) -> R {
    let mut held = lock(&PROCESS);
    let id = std::process::id();
    if held.as_ref().is_none_or(|process| process.id != id) {
        // A parent's connections wake the parent's I/O thread when they drop, which a child doesn't have, so a child
        // keeps them, never dropped.
        std::mem::forget(held.take());
    }
    let process = held.get_or_insert_with(|| Process { id, handle: started(), shared: Shared::default() });

    change(process)
}

/// The loop of a new I/O thread, which runs for the rest of the process.
fn started() -> Handle {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let Ok(runtime) = runtime else {
        crate::console::end("error: the Redis client cannot start its event loop");
    };
    let handle = runtime.handle().clone();
    let spawned = std::thread::Builder::new()
        .name("sharp-redis".to_owned())
        .spawn(move || runtime.block_on(std::future::pending::<()>()));
    if spawned.is_err() {
        crate::console::end("error: the Redis client cannot start its thread");
    }

    handle
}

/// The answer to the request `request` of `RedisConnection`: `+` and the reply, or `!`, Redis's code and the message,
/// each after a line break.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_redis_call(request: ManuallyDrop<Text>) -> Text {
    let payload = request.strip_prefix(b"redis\n").unwrap_or(&request).to_vec();
    let (sent, received) = mpsc::channel();
    with(|process| process.handle.clone()).spawn(async move {
        // A thread that is no longer waiting takes no answer.
        drop(sent.send(run(&payload).await));
    });
    let answer = waits::received(&received).unwrap_or_else(|| Err("the Redis client's thread ended".to_owned()));

    Text::new(answer.unwrap_or_else(|message| format!("!ERR\n{message}").into_bytes()))
}

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The connections of this process: each one by its number, and the number of each `open` call's input.
#[derive(Default)]
struct Shared {
    servers: HashMap<u64, Arc<Server>>,
    numbers: HashMap<Vec<u8>, u64>,
}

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

/// The connection to send one command on: the open one, or a new one when its socket has ended.
async fn connection(id: u64) -> Result<MultiplexedConnection, Failure> {
    let server = with(|process| process.shared.servers.get(&id).cloned())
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
        let ended = Arc::clone(&lost);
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
    // ring, the one provider linked here, has no post-quantum algorithms, which rustls 0.23.49 deprecates it for.
    // sharp/mago's lock holds an older rustls that doesn't, so this is no `expect`.
    #[allow(deprecated)]
    let configuration = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();

    Ok(tokio_rustls::TlsConnector::from(Arc::new(configuration)))
}

/// Runs the call `payload` holds.
async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut rest = payload;
    let operation = line(&mut rest)?;
    let id: u64 = String::from_utf8_lossy(line(&mut rest)?)
        .parse()
        .unwrap_or(0);
    let answer = match operation {
        // Boxed for the same reason as `reopened`: it happens once a connection.
        b"open" => Box::pin(open(rest)).await,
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

fn line<'bytes>(rest: &mut &'bytes [u8]) -> Result<&'bytes [u8], String> {
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("the call is cut short")?;
    let (head, tail) = rest.split_at(end);
    *rest = &tail[1..];

    Ok(head)
}

/// Reads one `<length>:<bytes>` field.
fn field<'bytes>(rest: &mut &'bytes [u8]) -> Result<&'bytes [u8], String> {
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
    let input = rest.to_vec();
    if let Some(id) = with(|process| process.shared.numbers.get(&input).copied()) {
        return Ok(id.to_string().into_bytes());
    }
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
    // Another call with this input may have opened its connection meanwhile, which every caller then shares.
    let id = with(|process| {
        let shared = &mut process.shared;
        *shared.numbers.entry(input).or_insert_with(|| {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            shared.servers.insert(id, Arc::new(server));

            id
        })
    });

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
