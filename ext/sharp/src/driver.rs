//! What the database drivers share: a call's lines and fields, the open connections of this process, and an answer in
//! PHP's `serialize` format.
//!
//! A call is one operation line, the connection's number line, and the operation's input. Its answer starts with `+`
//! and the result, or with `!` and the failure.

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

pub struct Failure {
    pub state: String,
    pub code: i64,
    pub message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure {
            state: "HY000".to_owned(),
            code: 0,
            message,
        }
    }
}

/// The answer to a call: `+` and the result, or `!`, the SQLSTATE, the driver's own error code and the message, each
/// after a line break.
pub fn answer(result: Result<Vec<u8>, Failure>) -> Vec<u8> {
    match result {
        Ok(result) => [b"+".as_slice(), &result].concat(),
        Err(failure) => {
            format!("!{}\n{}\n{}", failure.state, failure.code, failure.message).into_bytes()
        }
    }
}

/// The open connections, by number, of the process that opened them: a child `pcntl_fork` makes opens its own, and
/// keeps each map its parents opened, which it never drops, as `io.rs` keeps an inherited runtime.
pub struct Connections<T>(Mutex<Held<T>>);

/// The connections of this process, and each map its parents opened.
type Held<T> = (Option<Opened<T>>, Vec<Opened<T>>);

/// The process that opened the connections, and each one by its number.
type Opened<T> = (u32, HashMap<u64, Arc<T>>);

static NEXT: AtomicU64 = AtomicU64::new(1);

impl<T> Connections<T> {
    pub const fn new() -> Self {
        Connections(Mutex::new((None, Vec::new())))
    }

    fn with<R>(&self, change: impl FnOnce(&mut HashMap<u64, Arc<T>>) -> R) -> R {
        let process = std::process::id();
        let mut held = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (current, inherited) = &mut *held;
        if current.as_ref().is_none_or(|(owner, _)| *owner != process) {
            // The parent's connections wake the parent's I/O thread when they drop, which a child doesn't have, so a
            // child keeps them, never dropped.
            inherited.extend(current.replace((process, HashMap::new())));
        }

        change(&mut current.get_or_insert_with(|| (process, HashMap::new())).1)
    }

    pub fn open(&self, connection: T) -> u64 {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        self.with(|open| open.insert(id, Arc::new(connection)));

        id
    }

    pub fn get(&self, id: u64) -> Result<Arc<T>, String> {
        self.with(|open| open.get(&id).cloned())
            .ok_or_else(|| "the connection is not open".to_owned())
    }

    pub fn close(&self, id: u64) {
        self.with(|open| open.remove(&id));
    }
}

pub fn line<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
    let end = rest
        .iter()
        .position(|byte| *byte == b'\n')
        .ok_or("the call is cut short")?;
    let (head, tail) = rest.split_at(end);
    *rest = &tail[1..];

    Ok(head)
}

/// Reads one `<length>:<bytes>` field.
pub fn field<'a>(rest: &mut &'a [u8]) -> Result<&'a [u8], String> {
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

/// The settings PDO reads from a DSN's body, as "host=db;dbname=shop", in their order.
pub fn settings(dsn: &str) -> Vec<(String, String)> {
    dsn.split(';')
        .filter(|pair| !pair.trim().is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (key.trim().to_owned(), value.trim().to_owned())
        })
        .collect()
}

pub fn serialized_string(out: &mut Vec<u8>, bytes: &[u8]) {
    let _ = write!(out, "s:{}:\"", bytes.len());
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\";");
}

/// A float as PHP's `serialize` writes it.
pub fn serialized_float(out: &mut Vec<u8>, value: f64) {
    let text = if value.is_nan() {
        "NAN".to_owned()
    } else if value.is_infinite() {
        if value > 0.0 { "INF" } else { "-INF" }.to_owned()
    } else {
        format!("{value:?}")
    };
    let _ = write!(out, "d:{text};");
}
