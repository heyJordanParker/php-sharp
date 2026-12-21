//! The `redis` driver: Redis through redis-rs on the I/O thread, so a command never blocks a request thread. A
//! connection opens once per `RedisConnection` and stays open, multiplexed, so the commands of every fiber share it.
//! Replies come back in PHP's `serialize` format: a bulk or simple string as a string, an integer as an int, nil as
//! null, and an array, a set or a map as a list.
//!
//! A call is one operation line, the connection's number line, and the operation's input. Its answer starts with `+`
//! and the result, or with `!`, Redis' error code, a line break and its message.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use ::redis::AsyncConnectionConfig;
use ::redis::Value;
use ::redis::aio::MultiplexedConnection;

/// The open connections, by number, of the process that opened them: a child `pcntl_fork` makes opens its own, and
/// keeps each map its parents opened, which it never drops.
static CONNECTIONS: Mutex<(Option<Opened>, Vec<Opened>)> = Mutex::new((None, Vec::new()));

/// The process that opened the connections, and each one by its number.
type Opened = (u32, HashMap<u64, MultiplexedConnection>);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn connections<T>(change: impl FnOnce(&mut HashMap<u64, MultiplexedConnection>) -> T) -> T {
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

fn connection(id: u64) -> Result<MultiplexedConnection, Failure> {
    connections(|open| open.get(&id).cloned())
        .ok_or_else(|| Failure::from("the connection is not open".to_owned()))
}

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut rest = payload;
    let operation = line(&mut rest)?;
    let id: u64 = String::from_utf8_lossy(line(&mut rest)?)
        .parse()
        .unwrap_or(0);
    let answer = match operation {
        b"open" => open(rest).await,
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
    let configuration = AsyncConnectionConfig::new()
        .set_response_timeout(Some(response_timeout))
        .set_connection_timeout(Some(connection_timeout));
    let opened = client
        .get_multiplexed_async_connection_with_config(&configuration)
        .await?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    connections(|open| open.insert(id, opened));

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
    let reply: Value = command.query_async(&mut connection(id)?).await?;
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
    let replies: Vec<Value> = pipeline.query_async(&mut connection(id)?).await?;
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
