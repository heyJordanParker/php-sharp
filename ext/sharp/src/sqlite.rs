//! The `sqlite` driver: SQLite through rusqlite, each statement on the I/O runtime's blocking pool, so a statement never
//! blocks a request thread. A connection opens once per `SystemSqliteDatabase` and stays open, so ":memory:" lives as
//! long as its object. Rows come back in PHP's `serialize` format, each cell as PDO's sqlite driver gives it.

use std::io::Write as _;
use std::sync::Mutex;

use rusqlite::Connection;
use rusqlite::ErrorCode;
use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::types::ValueRef;

use crate::driver::Connections;
use crate::driver::Failure;
use crate::driver::field;
use crate::driver::line;
use crate::driver::serialized_float;
use crate::driver::serialized_string;

static CONNECTIONS: Connections<Mutex<Connection>> = Connections::new();

/// Runs the call `payload` holds.
pub async fn run(payload: &[u8]) -> Result<Vec<u8>, String> {
    let mut rest = payload;
    let operation = line(&mut rest)?.to_vec();
    let id: u64 = String::from_utf8_lossy(line(&mut rest)?)
        .parse()
        .unwrap_or(0);
    let input = rest.to_vec();
    let answer = match operation.as_slice() {
        b"open" => blocking(move || open(&input)).await,
        b"close" => {
            CONNECTIONS.close(id);
            Ok(Vec::new())
        }
        b"batch" | b"query" | b"rows" | b"first" | b"scalar" | b"execute" => {
            let connection = CONNECTIONS.get(id)?;
            blocking(move || {
                let connection = connection
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                match operation.as_slice() {
                    b"batch" => {
                        connection.execute_batch(&String::from_utf8_lossy(&input))?;
                        Ok(Vec::new())
                    }
                    _ => statement(&operation, &connection, &input),
                }
            })
            .await
        }
        _ => {
            return Err(format!(
                "the sqlite driver has no operation {}",
                String::from_utf8_lossy(&operation)
            ));
        }
    };

    Ok(crate::driver::answer(answer))
}

async fn blocking(
    work: impl FnOnce() -> Result<Vec<u8>, Failure> + Send + 'static,
) -> Result<Vec<u8>, Failure> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Failure::from(error.to_string()))?
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        let (code, constraint) = match &error {
            rusqlite::Error::SqliteFailure(failure, _) => (
                i64::from(failure.extended_code.get() & 0xFF),
                failure.code == ErrorCode::ConstraintViolation,
            ),
            _ => (0, false),
        };
        let message = match &error {
            rusqlite::Error::SqliteFailure(_, Some(message)) => message.clone(),
            other => other.to_string(),
        };
        let (state, kind) = if constraint {
            ("23000", "Integrity constraint violation")
        } else {
            ("HY000", "General error")
        };

        Failure {
            state: state.to_owned(),
            code,
            message: format!("SQLSTATE[{state}]: {kind}: {code} {message}"),
        }
    }
}

/// `open`: the database's file, or ":memory:". The connection enforces foreign keys from the moment it opens, as every
/// other database does.
fn open(mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let path = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let connection = Connection::open(path)?;
    // PDO's sqlite driver waits 60 seconds for another connection's lock before it fails with SQLITE_BUSY.
    connection.busy_timeout(std::time::Duration::from_secs(60))?;
    connection.execute_batch("PRAGMA foreign_keys = 1")?;
    add_regexp(&connection)?;

    Ok(CONNECTIONS
        .open(Mutex::new(connection))
        .to_string()
        .into_bytes())
}

/// SQLite reads `text REGEXP pattern` as a call of `regexp(pattern, text)`, which it leaves to its caller to define. A
/// null text matches nothing.
fn add_regexp(connection: &Connection) -> rusqlite::Result<()> {
    connection.create_scalar_function(
        "regexp",
        2,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |context| {
            let pattern = context.get_or_create_aux(0, |value| {
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(regex::Regex::new(
                    value.as_str()?,
                )?)
            })?;

            Ok(context
                .get_raw(1)
                .as_str_or_null()?
                .map(|text| pattern.is_match(text)))
        },
    )
}

/// Each parameter as PHP gave it: `n` null, `b` a bool, `i` an int, `d` a float or `s` a string, then its field.
fn parameters(mut rest: &[u8]) -> Result<Vec<Value>, String> {
    let mut parameters = Vec::new();
    while let Some((&tag, tail)) = rest.split_first() {
        rest = tail;
        let value = field(&mut rest)?;
        let text = String::from_utf8_lossy(value);
        parameters.push(match tag {
            b'n' => Value::Null,
            b'b' => Value::Integer(i64::from(value == b"1")),
            b'i' => Value::Integer(text.parse().map_err(|_| format!("{text} is no int"))?),
            b'd' => Value::Real(text.parse().map_err(|_| format!("{text} is no float"))?),
            _ => match std::str::from_utf8(value) {
                Ok(text) => Value::Text(text.to_owned()),
                Err(_) => Value::Blob(value.to_vec()),
            },
        });
    }

    Ok(parameters)
}

/// `query`, `first`, `scalar` and `execute`: the statement as a field, then each parameter.
fn statement(
    operation: &[u8],
    connection: &Connection,
    mut rest: &[u8],
) -> Result<Vec<u8>, Failure> {
    let sql = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let parameters = parameters(rest)?;
    let mut prepared = connection.prepare_cached(&sql)?;
    let bound = rusqlite::params_from_iter(parameters.iter());
    if operation == b"execute" {
        return Ok(prepared.execute(bound)?.to_string().into_bytes());
    }
    let names: Vec<String> = prepared.column_names().map(str::to_owned).collect();
    let mut rows = prepared.query(bound)?;
    let mut out = Vec::new();
    match operation {
        b"rows" => {
            let mut body = Vec::new();
            let mut count = 0;
            while let Some(row) = rows.next()? {
                let _ = write!(body, "i:{count};a:{}:{{", names.len());
                for index in 0..names.len() {
                    let _ = write!(body, "i:{index};");
                    serialized_cell(&mut body, row.get_ref(index)?);
                }
                body.push(b'}');
                count += 1;
            }
            let _ = write!(out, "a:{count}:{{");
            out.extend_from_slice(&body);
            out.push(b'}');
        }
        b"query" => {
            let mut body = Vec::new();
            let mut count = 0;
            while let Some(row) = rows.next()? {
                let _ = write!(body, "i:{count};");
                serialized_row(&mut body, &names, row)?;
                count += 1;
            }
            let _ = write!(out, "a:{count}:{{");
            out.extend_from_slice(&body);
            out.push(b'}');
        }
        b"first" => match rows.next()? {
            Some(row) => serialized_row(&mut out, &names, row)?,
            None => out.extend_from_slice(b"N;"),
        },
        _ => match rows.next()? {
            Some(row) if !names.is_empty() => serialized_cell(&mut out, row.get_ref(0)?),
            _ => out.extend_from_slice(b"N;"),
        },
    }

    Ok(out)
}

fn serialized_row(
    out: &mut Vec<u8>,
    names: &[String],
    row: &rusqlite::Row<'_>,
) -> Result<(), Failure> {
    let _ = write!(out, "a:{}:{{", names.len());
    for (index, name) in names.iter().enumerate() {
        serialized_string(out, name.as_bytes());
        serialized_cell(out, row.get_ref(index)?);
    }
    out.push(b'}');

    Ok(())
}

fn serialized_cell(out: &mut Vec<u8>, value: ValueRef<'_>) {
    match value {
        ValueRef::Null => out.extend_from_slice(b"N;"),
        ValueRef::Integer(number) => {
            let _ = write!(out, "i:{number};");
        }
        ValueRef::Real(real) => serialized_float(out, real),
        ValueRef::Text(bytes) | ValueRef::Blob(bytes) => serialized_string(out, bytes),
    }
}
