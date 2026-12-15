//! The `postgres` driver: PostgreSQL through tokio-postgres on the I/O thread, so a statement never blocks a request
//! thread. A connection opens once per `SystemPostgresDatabase` and stays open. Parameters cross in text, as PDO's
//! pgsql driver sends them, so the server reads each as its column's type. Rows come back in PHP's `serialize` format,
//! each cell as PDO's pgsql driver gives it.
//!
//! A call is one operation line, the connection's number line, and the operation's input. Its answer starts with `+`
//! and the result, or with `!`, the SQLSTATE, a line break and the server's message.

use std::collections::HashMap;
use std::error::Error;
use std::fmt::Write as _;
use std::future::poll_fn;
use std::io::Write as _;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::BytesMut;
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::mpsc;
use tokio_postgres::AsyncMessage;
use tokio_postgres::Client;
use tokio_postgres::NoTls;
use tokio_postgres::Row;
use tokio_postgres::types::Format;
use tokio_postgres::types::FromSql;
use tokio_postgres::types::IsNull;
use tokio_postgres::types::ToSql;
use tokio_postgres::types::Type;
use tokio_postgres::types::to_sql_checked;

struct Connection {
    client: Client,
    notifications: AsyncMutex<mpsc::UnboundedReceiver<(String, String, i32)>>,
}

/// The open connections, by number, of the process that opened them: a child `pcntl_fork` makes opens its own.
static CONNECTIONS: Mutex<Option<(u32, HashMap<u64, Arc<Connection>>)>> = Mutex::new(None);

fn connections<T>(change: impl FnOnce(&mut HashMap<u64, Arc<Connection>>) -> T) -> T {
    let process = std::process::id();
    let mut held = CONNECTIONS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if held.as_ref().is_none_or(|(owner, _)| *owner != process) {
        // The parent's clients wake the parent's I/O thread when they drop, which a child doesn't have, so a child
        // forgets them.
        std::mem::forget(held.replace((process, HashMap::new())));
    }

    change(&mut held.get_or_insert_with(|| (process, HashMap::new())).1)
}
static NEXT: AtomicU64 = AtomicU64::new(1);

fn connection(id: u64) -> Result<Arc<Connection>, String> {
    connections(|open| open.get(&id).cloned())
        .ok_or_else(|| "the connection is not open".to_owned())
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
            close(id);
            Ok(Vec::new())
        }
        b"batch" => batch(id, rest).await,
        b"query" | b"first" | b"scalar" | b"execute" => statement(operation, id, rest).await,
        b"wait" => wait(id, rest).await,
        _ => {
            return Err(format!(
                "the postgres driver has no operation {}",
                String::from_utf8_lossy(operation)
            ));
        }
    };

    Ok(match answer {
        Ok(result) => [b"+".as_slice(), &result].concat(),
        Err(failure) => format!("!{}\n{}", failure.state, failure.message).into_bytes(),
    })
}

struct Failure {
    state: String,
    message: String,
}

impl From<tokio_postgres::Error> for Failure {
    fn from(error: tokio_postgres::Error) -> Self {
        match error.as_db_error() {
            Some(refused) => Failure {
                state: refused.code().code().to_owned(),
                message: format!("SQLSTATE[{}]: {}", refused.code().code(), refused.message()),
            },
            None => Failure {
                state: "08006".to_owned(),
                message: match error.source() {
                    Some(cause) => format!("{error}: {cause}"),
                    None => error.to_string(),
                },
            },
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Failure {
            state: "HY000".to_owned(),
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

/// `open`: PDO's settings, as "host=db;dbname=shop", the user and the password, each a field.
async fn open(mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let settings = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let user = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let password = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let mut config = String::new();
    for pair in settings.split(';').filter(|pair| !pair.trim().is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let _ = write!(config, "{}={} ", key.trim(), quoted(value.trim()));
    }
    for (key, value) in [("user", &user), ("password", &password)] {
        if !value.is_empty() {
            let _ = write!(config, "{key}={} ", quoted(value));
        }
    }
    let (client, mut connection) = tokio_postgres::connect(config.trim(), NoTls).await?;
    let (sender, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(message) = poll_fn(|context| connection.poll_message(context)).await {
            match message {
                Ok(AsyncMessage::Notification(note)) => {
                    let _ = sender.send((
                        note.channel().to_owned(),
                        note.payload().to_owned(),
                        note.process_id(),
                    ));
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
    });
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    connections(|open| {
        open.insert(
            id,
            Arc::new(Connection {
                client,
                notifications: AsyncMutex::new(receiver),
            }),
        )
    });

    Ok(id.to_string().into_bytes())
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn close(id: u64) {
    connections(|open| open.remove(&id));
}

/// `batch`: statements with no parameters, run as one, as `LISTEN` and `BEGIN`.
async fn batch(id: u64, rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let connection = connection(id)?;
    connection
        .client
        .batch_execute(&String::from_utf8_lossy(rest))
        .await?;

    Ok(Vec::new())
}

/// A parameter in text, as PHP gave it: `n` null, `b` a bool, `i` an int, `d` a float or `s` a string, then its field.
struct Parameter(Option<Vec<u8>>);

impl std::fmt::Debug for Parameter {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Parameter")
    }
}

impl ToSql for Parameter {
    fn to_sql(&self, _: &Type, out: &mut BytesMut) -> Result<IsNull, Box<dyn Error + Sync + Send>> {
        match &self.0 {
            Some(text) => {
                out.extend_from_slice(text);
                Ok(IsNull::No)
            }
            None => Ok(IsNull::Yes),
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    fn encode_format(&self, _: &Type) -> Format {
        Format::Text
    }

    to_sql_checked!();
}

fn parameters(mut rest: &[u8]) -> Result<Vec<Parameter>, String> {
    let mut parameters = Vec::new();
    while let Some((&tag, tail)) = rest.split_first() {
        rest = tail;
        let value = field(&mut rest)?;
        parameters.push(Parameter(match tag {
            b'n' => None,
            b'b' => Some(if value == b"1" {
                b"t".to_vec()
            } else {
                b"f".to_vec()
            }),
            _ => Some(value.to_vec()),
        }));
    }

    Ok(parameters)
}

/// `query`, `first`, `scalar` and `execute`: the statement as a field, then each parameter.
async fn statement(operation: &[u8], id: u64, mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let sql = numbered(&String::from_utf8_lossy(field(&mut rest)?));
    let parameters = parameters(rest)?;
    let connection = connection(id)?;
    let prepared = connection.client.prepare(&sql).await?;
    let arguments: Vec<&(dyn ToSql + Sync)> =
        parameters.iter().map(|parameter| parameter as _).collect();
    if operation == b"execute" {
        return Ok(connection
            .client
            .execute(&prepared, &arguments)
            .await?
            .to_string()
            .into_bytes());
    }
    let rows = connection.client.query(&prepared, &arguments).await?;
    let mut out = Vec::new();
    match operation {
        b"query" => {
            let _ = write!(out, "a:{}:{{", rows.len());
            for (index, row) in rows.iter().enumerate() {
                let _ = write!(out, "i:{index};");
                serialized_row(&mut out, row)?;
            }
            out.push(b'}');
        }
        b"first" => match rows.first() {
            Some(row) => serialized_row(&mut out, row)?,
            None => out.extend_from_slice(b"N;"),
        },
        _ => match rows.first() {
            Some(row) if !row.is_empty() => serialized_cell(&mut out, row, 0)?,
            _ => out.extend_from_slice(b"N;"),
        },
    }

    Ok(out)
}

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside quotes and comments.
fn numbered(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut count = 0;
    let mut characters = sql.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == character {
                        break;
                    }
                }
            }
            '-' if characters.peek() == Some(&'-') => {
                out.push(character);
                for inner in characters.by_ref() {
                    out.push(inner);
                    if inner == '\n' {
                        break;
                    }
                }
            }
            '?' if characters.peek() == Some(&'?') => {
                characters.next();
                out.push('?');
            }
            '?' => {
                count += 1;
                let _ = write!(out, "${count}");
            }
            _ => out.push(character),
        }
    }

    out
}

fn serialized_row(out: &mut Vec<u8>, row: &Row) -> Result<(), Failure> {
    let _ = write!(out, "a:{}:{{", row.len());
    for (index, column) in row.columns().iter().enumerate() {
        serialized_string(out, column.name().as_bytes());
        serialized_cell(out, row, index)?;
    }
    out.push(b'}');

    Ok(())
}

fn serialized_string(out: &mut Vec<u8>, bytes: &[u8]) {
    let _ = write!(out, "s:{}:\"", bytes.len());
    out.extend_from_slice(bytes);
    out.extend_from_slice(b"\";");
}

/// A cell as it crossed, its type and its bytes in PostgreSQL's binary format.
struct Cell<'a>(Type, Option<&'a [u8]>);

impl<'a> FromSql<'a> for Cell<'a> {
    fn from_sql(kind: &Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Cell(kind.clone(), Some(raw)))
    }

    fn from_sql_null(kind: &Type) -> Result<Self, Box<dyn Error + Sync + Send>> {
        Ok(Cell(kind.clone(), None))
    }

    fn accepts(_: &Type) -> bool {
        true
    }
}

fn serialized_cell(out: &mut Vec<u8>, row: &Row, index: usize) -> Result<(), Failure> {
    let Cell(kind, raw) = row.try_get::<_, Cell<'_>>(index)?;
    let Some(raw) = raw else {
        out.extend_from_slice(b"N;");
        return Ok(());
    };
    let integer = |bytes: &[u8]| -> i64 {
        bytes.iter().fold(
            if bytes.first().is_some_and(|byte| *byte & 0x80 != 0) {
                -1
            } else {
                0
            },
            |value, byte| (value << 8) | i64::from(*byte),
        )
    };
    match kind {
        Type::BOOL => {
            let _ = write!(out, "b:{};", u8::from(raw.first() == Some(&1)));
        }
        Type::INT2 | Type::INT4 | Type::INT8 => {
            let _ = write!(out, "i:{};", integer(raw));
        }
        Type::OID => {
            let _ = write!(out, "i:{};", integer(raw) & 0xFFFF_FFFF);
        }
        Type::FLOAT4 | Type::FLOAT8 => {
            let value = if raw.len() == 4 {
                f64::from(f32::from_be_bytes(raw.try_into().unwrap_or_default()))
            } else {
                f64::from_be_bytes(raw.try_into().unwrap_or_default())
            };
            let text = if value.is_nan() {
                "NAN".to_owned()
            } else if value.is_infinite() {
                if value > 0.0 {
                    "INF".to_owned()
                } else {
                    "-INF".to_owned()
                }
            } else {
                format!("{value:?}")
            };
            let _ = write!(out, "d:{text};");
        }
        Type::NUMERIC => serialized_string(out, numeric(raw).as_bytes()),
        Type::TIMESTAMPTZ => serialized_string(out, timestamp(integer(raw), true).as_bytes()),
        Type::TIMESTAMP => serialized_string(out, timestamp(integer(raw), false).as_bytes()),
        Type::DATE => serialized_string(out, date(integer(raw)).as_bytes()),
        Type::TIME => serialized_string(out, time_of_day(integer(raw)).as_bytes()),
        Type::JSONB => serialized_string(out, raw.get(1..).unwrap_or_default()),
        Type::UUID => {
            let hex: String = raw.iter().map(|byte| format!("{byte:02x}")).collect();
            let text = format!(
                "{}-{}-{}-{}-{}",
                &hex[..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..]
            );
            serialized_string(out, text.as_bytes());
        }
        _ => serialized_string(out, raw),
    }

    Ok(())
}

/// PostgreSQL's binary `numeric` as its text, with its scale's digits.
fn numeric(raw: &[u8]) -> String {
    let word = |at: usize| {
        u16::from_be_bytes([
            raw.get(at).copied().unwrap_or(0),
            raw.get(at + 1).copied().unwrap_or(0),
        ])
    };
    let count = usize::from(word(0));
    let weight = i32::from(word(2) as i16);
    let sign = word(4);
    let scale = usize::from(word(6));
    if sign == 0xC000 {
        return "NaN".to_owned();
    }
    let digits: Vec<u16> = (0..count).map(|index| word(8 + index * 2)).collect();
    let mut whole = String::new();
    for group in 0..=weight.max(0) {
        let digit = usize::try_from(group)
            .ok()
            .and_then(|at| digits.get(at))
            .copied()
            .unwrap_or(0);
        if whole.is_empty() {
            if group <= weight {
                whole = digit.to_string();
            }
        } else {
            let _ = write!(whole, "{digit:04}");
        }
    }
    if weight < 0 {
        whole = "0".to_owned();
    }
    let mut fraction = String::new();
    let mut group = weight + 1;
    while fraction.len() < scale {
        let digit = usize::try_from(group)
            .ok()
            .and_then(|at| digits.get(at))
            .copied()
            .unwrap_or(0);
        let _ = write!(fraction, "{digit:04}");
        group += 1;
    }
    fraction.truncate(scale);
    let negative = if sign == 0x4000 { "-" } else { "" };

    if scale == 0 {
        format!("{negative}{whole}")
    } else {
        format!("{negative}{whole}.{fraction}")
    }
}

const DAY: i64 = 86_400_000_000;

/// The civil date of `days` after 2000-01-01.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 10_957 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };

    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

fn date(days: i64) -> String {
    match days {
        2_147_483_647 => "infinity".to_owned(),
        -2_147_483_648 => "-infinity".to_owned(),
        _ => {
            let (year, month, day) = civil(days);
            format!("{year:04}-{month:02}-{day:02}")
        }
    }
}

fn time_of_day(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let fraction = micros % 1_000_000;
    let mut text = format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    if fraction != 0 {
        let digits = format!("{fraction:06}");
        let _ = write!(text, ".{}", digits.trim_end_matches('0'));
    }

    text
}

/// A timestamp as PostgreSQL's ISO output in UTC gives it, with `+00` for one with a time zone.
fn timestamp(micros: i64, zoned: bool) -> String {
    match micros {
        i64::MAX => return "infinity".to_owned(),
        i64::MIN => return "-infinity".to_owned(),
        _ => {}
    }

    format!(
        "{} {}{}",
        date(micros.div_euclid(DAY)),
        time_of_day(micros.rem_euclid(DAY)),
        if zoned { "+00" } else { "" }
    )
}

/// `wait`: the longest wait in milliseconds, empty for none. Gives the channel, the payload and the sender's process
/// as a list, or null when none came in time.
async fn wait(id: u64, rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let connection = connection(id)?;
    let mut notifications = connection.notifications.lock().await;
    let limit: Option<u64> = String::from_utf8_lossy(rest).trim().parse().ok();
    let next = match limit {
        Some(milliseconds) => {
            tokio::time::timeout(Duration::from_millis(milliseconds), notifications.recv())
                .await
                .ok()
                .flatten()
        }
        None => notifications.recv().await,
    };
    let mut out = Vec::new();
    match next {
        Some((channel, payload, process)) => {
            out.extend_from_slice(b"a:3:{i:0;");
            serialized_string(&mut out, channel.as_bytes());
            out.extend_from_slice(b"i:1;");
            serialized_string(&mut out, payload.as_bytes());
            let _ = write!(out, "i:2;i:{process};}}");
        }
        None => out.extend_from_slice(b"N;"),
    }

    Ok(out)
}
