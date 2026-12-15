//! The `redis` driver: Redis through redis-rs on the I/O thread, so a command never blocks a request thread. A
//! connection opens once per `RedisConnection` and stays open, multiplexed, so the commands of every fiber share it.
//! Replies come back in PHP's `serialize` format: a bulk or simple string as a string, an integer as an int, nil as
//! null, and an array, a set or a map as a list. A failure's state is Redis' error code, as `WRONGTYPE`.

use std::io::Write as _;

use ::redis::Value;
use ::redis::aio::MultiplexedConnection;

use crate::driver::Connections;
use crate::driver::Failure;
use crate::driver::field;
use crate::driver::line;
use crate::driver::serialized_float;
use crate::driver::serialized_string;

static CONNECTIONS: Connections<MultiplexedConnection> = Connections::new();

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
            CONNECTIONS.close(id);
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

    Ok(crate::driver::answer(answer))
}

impl From<::redis::RedisError> for Failure {
    fn from(error: ::redis::RedisError) -> Self {
        Failure {
            state: error.code().unwrap_or("IO").to_owned(),
            message: error.to_string(),
        }
    }
}

/// `open`: the URL, `redis://` or `rediss://`, with its password and database number.
async fn open(mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let url = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let opened = ::redis::Client::open(url)?
        .get_multiplexed_async_connection()
        .await?;

    Ok(CONNECTIONS.open(opened).to_string().into_bytes())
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
    let mut connection = (*CONNECTIONS.get(id)?).clone();
    let reply: Value = command.query_async(&mut connection).await?;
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
    let mut connection = (*CONNECTIONS.get(id)?).clone();
    let replies: Vec<Value> = pipeline.query_async(&mut connection).await?;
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
        Value::BulkString(bytes) => serialized_string(out, bytes),
        Value::SimpleString(text) | Value::VerbatimString { text, .. } => {
            serialized_string(out, text.as_bytes());
        }
        Value::Okay => serialized_string(out, b"OK"),
        Value::Boolean(flag) => {
            let _ = write!(out, "b:{};", u8::from(*flag));
        }
        Value::Double(real) => serialized_float(out, *real),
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
                state: error.code().to_owned(),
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
