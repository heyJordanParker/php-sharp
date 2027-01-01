//! The `postgres` driver: PostgreSQL through tokio-postgres on the I/O thread, so a statement never blocks a request
//! thread. A `SystemPostgresDatabase` borrows a connection from the process's pool until it is disposed. Parameters cross in text, as PDO's
//! pgsql driver sends them, so the server reads each as its column's type. Rows come back in PHP's `serialize` format,
//! each cell as PDO's pgsql driver gives it.

use std::error::Error;
use std::fmt::Write as _;
use std::future::poll_fn;
use std::io::Write as _;
use std::thread::ThreadId;
use std::time::Duration;

use bytes::BytesMut;
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::OnceCell;
use tokio::sync::mpsc;
use tokio_postgres::AsyncMessage;
use tokio_postgres::Client;
use tokio_postgres::NoTls;
use tokio_postgres::Row;
use tokio_postgres::SimpleQueryMessage;
use tokio_postgres::types::Format;
use tokio_postgres::types::FromSql;
use tokio_postgres::types::IsNull;
use tokio_postgres::types::ToSql;
use tokio_postgres::types::Type;
use tokio_postgres::types::to_sql_checked;

use crate::driver::Failure;
use crate::driver::Pool;
use crate::driver::Pooled;
use crate::driver::StopsStatement;
use crate::driver::field;
use crate::driver::line;
use crate::driver::serialized_float;
use crate::driver::serialized_string;
use crate::driver::settings;
use crate::servers::Meter;
use crate::servers::Spent;

struct Connection {
    client: Client,
    notifications: AsyncMutex<mpsc::UnboundedReceiver<(String, String, i32)>>,
    /// Whether the server is named as one on this computer.
    local: bool,
    /// What opened it, so a second connection can read it while a statement runs.
    config: String,
    second: OnceCell<Option<Client>>,
    meter: Meter,
    /// Where its server's numbers are read, found on the first reading.
    source: OnceCell<Source>,
}

enum Source {
    /// The server reads its own, as Linux counts them, of the process that answers the connection.
    Itself(i32),
    /// This computer counts the process that answers the connection, as a server installed here.
    Here(i32),
    Nowhere,
}

const SCHEDSTAT: &str = "SELECT pg_read_file('/proc/self/schedstat', 0, 100, true)";

/// Whether the login may read it, and the process that answers the connection.
const MAY: &str = "SELECT has_function_privilege('pg_read_file(text,bigint,bigint,boolean)', 'execute') \
    AND pg_has_role('pg_read_server_files', 'usage'), pg_backend_pid()";

/// The work and the time in line `schedstat` holds, in nanoseconds.
fn schedstat(text: &str) -> Option<Spent> {
    let mut numbers = text.split_whitespace().map(str::parse);

    Some(Spent {
        work: numbers.next()?.ok()?,
        in_line: numbers.next()?.ok()?,
    })
}

/// What this computer counted for the process `pid`, where it is a PostgreSQL server's.
#[cfg(target_os = "linux")]
fn here(pid: i32) -> Option<Spent> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    if !name.starts_with("postgres") {
        return None;
    }

    schedstat(&std::fs::read_to_string(format!("/proc/{pid}/schedstat")).ok()?)
}

#[cfg(target_os = "macos")]
#[expect(
    deprecated,
    reason = "libc points to another crate for this one call, which is not worth one"
)]
fn here(pid: i32) -> Option<Spent> {
    let mut name = [0_u8; 64];
    let length = unsafe { libc::proc_name(pid, name.as_mut_ptr().cast(), name.len() as u32) };
    if !name
        .get(..usize::try_from(length).ok()?)?
        .starts_with(b"postgres")
    {
        return None;
    }
    let mut usage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let mut base = libc::mach_timebase_info { numer: 0, denom: 0 };
    let read = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            std::ptr::from_mut(&mut usage).cast(),
        ) == 0
            && libc::mach_timebase_info(&mut base) == 0
    };
    if !read || base.denom == 0 {
        return None;
    }
    let ran = usage.ri_user_time + usage.ri_system_time;
    let nanoseconds = |ticks: u64| ticks * u64::from(base.numer) / u64::from(base.denom);

    Some(Spent {
        work: nanoseconds(ran),
        in_line: nanoseconds(usage.ri_runnable_time.saturating_sub(ran)),
    })
}

impl Connection {
    async fn value(&self, sql: &str) -> Option<String> {
        self.client
            .simple_query(sql)
            .await
            .ok()?
            .iter()
            .find_map(|answer| match answer {
                SimpleQueryMessage::Row(row) => row.get(0).map(str::to_owned),
                _ => None,
            })
    }

    /// What the server counted for the process `pid`, asked through a second connection.
    async fn read_second(&self, pid: i32) -> Option<Spent> {
        let second = self
            .second
            .get_or_init(|| async {
                let (client, connection) =
                    tokio_postgres::connect(&self.config, NoTls).await.ok()?;
                tokio::spawn(connection);

                Some(client)
            })
            .await
            .as_ref()?;
        let read = format!("SELECT pg_read_file('/proc/{pid}/schedstat', 0, 100, true)");
        let answers = second.simple_query(&read).await.ok()?;

        answers.iter().find_map(|answer| match answer {
            SimpleQueryMessage::Row(row) => schedstat(row.get(0)?),
            _ => None,
        })
    }

    async fn source(&self) -> &Source {
        self.source
            .get_or_init(|| async {
                let answers = self.client.simple_query(MAY).await.unwrap_or_default();
                let found = answers.iter().find_map(|answer| match answer {
                    SimpleQueryMessage::Row(row) => Some((row.get(0) == Some("t"), row.get(1)?.parse::<i32>().ok()?)),
                    _ => None,
                });
                let Some((may, pid)) = found else {
                    return Source::Nowhere;
                };
                if may && self.value(SCHEDSTAT).await.and_then(|text| schedstat(&text)).is_some() {
                    return Source::Itself(pid);
                }
                if self.local && here(pid).is_some() {
                    return Source::Here(pid);
                }
                crate::servers::unseen(
                    "PostgreSQL doesn't tell its times to this login. Grant them with: \
                        GRANT pg_read_server_files TO <the login>; \
                        GRANT EXECUTE ON FUNCTION pg_read_file(text, bigint, bigint, boolean) TO <the login>"
                        .to_owned(),
                );

                Source::Nowhere
            })
            .await
    }
}

static CONNECTIONS: Pool<Connection> = Pool::new();

/// Reads what the server of each borrowed connection has done.
pub async fn count(owner: ThreadId, running: bool) {
    CONNECTIONS.count(owner, running).await;
}

const RESET: &str = "SELECT now() = statement_timestamp(); CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; \
    UNLISTEN *; SELECT pg_advisory_unlock_all(); DISCARD PLANS; DISCARD SEQUENCES; DISCARD TEMP";

impl Pooled for Connection {
    fn forget(&self) {
        self.meter.forget();
    }

    async fn count(&self, owner: ThreadId) {
        let spent = match self.source().await {
            Source::Itself(_) => self
                .value(SCHEDSTAT)
                .await
                .and_then(|text| schedstat(&text)),
            Source::Here(pid) => here(*pid),
            Source::Nowhere => None,
        };
        if let Some(spent) = spent {
            self.meter.read(owner, spent);
        }
    }

    async fn peek(&self, owner: ThreadId) {
        let spent = match self.source.get() {
            Some(Source::Itself(pid)) => self.read_second(*pid).await,
            Some(Source::Here(pid)) => here(*pid),
            _ => None,
        };
        if let Some(spent) = spent {
            self.meter.read(owner, spent);
        }
    }

    async fn reusable(&self) -> bool {
        !self.client.is_closed()
    }

    /// Everything `DISCARD ALL` does but `DEALLOCATE ALL`, as Npgsql sends it on a connection that keeps prepared
    /// statements: tokio-postgres keeps the ones it looks a type up with. Outside a transaction, this message's first
    /// statement starts one, so their times are equal. A connection that comes back inside one is closed.
    async fn reset(&self) -> bool {
        let Ok(answers) = self.client.simple_query(RESET).await else {
            return false;
        };
        let outside = answers.iter().find_map(|answer| match answer {
            SimpleQueryMessage::Row(row) => row.get(0),
            _ => None,
        });
        if outside != Some("t") {
            return false;
        }
        let Ok(mut notifications) = self.notifications.try_lock() else {
            return false;
        };
        while notifications.try_recv().is_ok() {}

        true
    }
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
            CONNECTIONS.close(id).await;
            Ok(Vec::new())
        }
        b"batch" => {
            let stops = stops(id);
            let answer = batch(id, rest).await;
            stops.ended();
            answer
        }
        b"query" | b"rows" | b"first" | b"scalar" | b"execute" => {
            let stops = stops(id);
            let answer = statement(operation, id, rest).await;
            stops.ended();
            answer
        }
        b"wait" => wait(id, rest).await,
        _ => {
            return Err(format!(
                "the postgres driver has no operation {}",
                String::from_utf8_lossy(operation)
            ));
        }
    };

    Ok(super::driver::answer(answer))
}

impl From<tokio_postgres::Error> for Failure {
    fn from(error: tokio_postgres::Error) -> Self {
        match error.as_db_error() {
            Some(refused) => Failure {
                state: refused.code().code().to_owned(),
                code: 7,
                message: format!("SQLSTATE[{}]: {}", refused.code().code(), refused.message()),
            },
            None => Failure {
                state: "08006".to_owned(),
                code: 7,
                message: match error.source() {
                    Some(cause) => format!("{error}: {cause}"),
                    None => error.to_string(),
                },
            },
        }
    }
}

/// `open`: PDO's settings, as "host=db;dbname=shop", the user and the password, each a field.
async fn open(rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let id = CONNECTIONS.open(rest, connect(rest)).await?;

    Ok(id.to_string().into_bytes())
}

async fn connect(mut rest: &[u8]) -> Result<Connection, Failure> {
    let dsn = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let user = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let password = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let mut config = String::new();
    for (key, value) in settings(&dsn) {
        let _ = write!(config, "{key}={} ", quoted(&value));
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

    let local = settings(&dsn)
        .iter()
        .find(|(key, _)| key == "host")
        .is_none_or(|(_, host)| {
            host.starts_with('/') || ["", "localhost", "127.0.0.1", "::1"].contains(&host.as_str())
        });

    Ok(Connection {
        client,
        notifications: AsyncMutex::new(receiver),
        local,
        config: config.trim().to_owned(),
        second: OnceCell::new(),
        meter: Meter::default(),
        source: OnceCell::new(),
    })
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Cancels the statement the connection `id` runs, as PostgreSQL's cancel request does, once its call is dropped.
fn stops(id: u64) -> StopsStatement<impl FnOnce()> {
    let token = CONNECTIONS
        .get(id)
        .ok()
        .map(|connection| connection.client.cancel_token());

    StopsStatement::new(move || {
        if let Some(token) = token {
            tokio::spawn(async move {
                // A server that can't be reached runs nothing this process could stop.
                let _ = token.cancel_query(NoTls).await;
            });
        }
    })
}

/// `batch`: statements with no parameters, run as one, as `LISTEN` and `BEGIN`.
async fn batch(id: u64, rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let connection = CONNECTIONS.get(id)?;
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
    let connection = CONNECTIONS.get(id)?;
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
        b"rows" => {
            let _ = write!(out, "a:{}:{{", rows.len());
            for (index, row) in rows.iter().enumerate() {
                let _ = write!(out, "i:{index};a:{}:{{", row.len());
                for place in 0..row.len() {
                    let _ = write!(out, "i:{place};");
                    serialized_cell(&mut out, row, place)?;
                }
                out.push(b'}');
            }
            out.push(b'}');
        }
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
            serialized_float(out, value);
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
    let connection = CONNECTIONS.get(id)?;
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
