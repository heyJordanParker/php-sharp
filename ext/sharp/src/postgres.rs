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
use crate::driver::owner_mark;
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

/// The text of a value depends on these settings, whatever the server's defaults are, so each session sets them.
macro_rules! session {
    () => {
        "SET datestyle = 'ISO'; SET intervalstyle = 'postgres'; SET bytea_output = 'hex'; SET extra_float_digits = 1"
    };
}

const RESET: &str = concat!(
    "SELECT now() = statement_timestamp(); CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; ",
    "UNLISTEN *; SELECT pg_advisory_unlock_all(); DISCARD PLANS; DISCARD SEQUENCES; DISCARD TEMP; ",
    session!()
);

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
    let mut parts = settings(&dsn);
    let owner = owner_mark(&mut parts)?;
    for (key, value) in parts {
        let _ = write!(config, "{key}={} ", quoted(&value));
    }
    for (key, value) in [("user", &user), ("password", &password)] {
        if !owner && !value.is_empty() {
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

    client.batch_execute(session!()).await?;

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

/// The statement with each `?` placeholder PDO reads written as PostgreSQL's `$n`, outside texts, names and comments.
fn numbered(sql: &str) -> String {
    let bytes = sql.as_bytes();
    let mut out = String::with_capacity(sql.len());
    let mut count = 0;
    let (mut at, mut copied) = (0, 0);
    while at < bytes.len() {
        if bytes[at] != b'?' {
            at += unread(bytes, at);
            continue;
        }
        out.push_str(&sql[copied..at]);
        if bytes.get(at + 1) == Some(&b'?') {
            out.push('?');
            at += 2;
        } else {
            count += 1;
            let _ = write!(out, "${count}");
            at += 1;
        }
        copied = at;
    }
    out.push_str(&sql[copied..]);

    out
}

/// How many bytes from `at` hold no placeholder: a whole text, quoted name or comment as PostgreSQL reads it, else one.
fn unread(sql: &[u8], at: usize) -> usize {
    let named =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || !byte.is_ascii();
    let follows_a_name = |place: usize| place > 0 && named(sql[place - 1]);
    let rest = &sql[at..];
    // Where the first `end` from `from` on ends, or the statement's end.
    let past = |from: usize, end: &[u8]| {
        rest[from..]
            .windows(end.len())
            .position(|window| window == end)
            .map_or(rest.len(), |found| from + found + end.len())
    };
    match rest {
        [quote @ (b'\'' | b'"'), ..] => {
            // A backslash escapes only in a text written as `E'...'`.
            let escapes = *quote == b'\''
                && at > 0
                && matches!(sql[at - 1], b'e' | b'E')
                && !follows_a_name(at - 1);
            let mut end = 1;
            while end < rest.len() && rest[end] != *quote {
                end += if escapes && rest[end] == b'\\' { 2 } else { 1 };
            }

            rest.len().min(end + 1)
        }
        [b'-', b'-', ..] => past(2, b"\n"),
        [b'/', b'*', ..] => {
            let (mut end, mut depth) = (2, 1);
            while end < rest.len() && depth > 0 {
                let (step, deeper) = match &rest[end..] {
                    [b'/', b'*', ..] => (2, 1),
                    [b'*', b'/', ..] => (2, -1),
                    _ => (1, 0),
                };
                end += step;
                depth += deeper;
            }

            end
        }
        // A text between dollars, as `$$...$$` or `$tag$...$tag$`. A `$` inside a name starts none.
        [b'$', tail @ ..] if !follows_a_name(at) => {
            let tag = tail
                .iter()
                .take_while(|byte| named(**byte) && **byte != b'$')
                .count();
            if tail.get(tag) != Some(&b'$') || tail.first().is_some_and(u8::is_ascii_digit) {
                return 1;
            }

            past(tag + 2, &rest[..tag + 2])
        }
        _ => 1,
    }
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

/// A cell as it crossed, its type and the text PostgreSQL writes of it.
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

/// A cell as PDO's pgsql driver gives it: a bool, an int, a float, the bytes of a `bytea`, and the text of every other
/// type.
fn serialized_cell(out: &mut Vec<u8>, row: &Row, index: usize) -> Result<(), Failure> {
    let Cell(kind, raw) = row.try_get::<_, Cell<'_>>(index)?;
    let Some(raw) = raw else {
        out.extend_from_slice(b"N;");
        return Ok(());
    };
    match kind {
        Type::BOOL => {
            let _ = write!(out, "b:{};", u8::from(raw == b"t"));
        }
        Type::INT2 | Type::INT4 | Type::INT8 | Type::OID => {
            let _ = write!(out, "i:{};", String::from_utf8_lossy(raw));
        }
        Type::FLOAT4 | Type::FLOAT8 => {
            let number = String::from_utf8_lossy(raw).parse().unwrap_or(f64::NAN);
            serialized_float(out, number);
        }
        Type::BYTEA => serialized_string(out, &unhexed(raw)),
        Type::TIMESTAMPTZ => match in_utc(&String::from_utf8_lossy(raw)) {
            Some(text) => serialized_string(out, text.as_bytes()),
            None => serialized_string(out, raw),
        },
        _ => serialized_string(out, raw),
    }

    Ok(())
}

/// The bytes of a `bytea`'s text, which is `\x` and two hex digits a byte.
fn unhexed(text: &[u8]) -> Vec<u8> {
    let digit = |byte: u8| (byte as char).to_digit(16).unwrap_or(0) as u8;

    text.get(2..)
        .unwrap_or_default()
        .chunks_exact(2)
        .map(|pair| digit(pair[0]) << 4 | digit(pair[1]))
        .collect()
}

/// A `timestamptz`'s text in UTC, as `2027-01-01 10:00:00+00`, from its text in the session's time zone. None for one
/// that is already there, and for `infinity`.
fn in_utc(text: &str) -> Option<String> {
    let (text, before_christ) = match text.strip_suffix(" BC") {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (date, time) = text.split_once(' ')?;
    let (clock, zone) = time.split_at(time.find(['+', '-'])?);
    if zone == "+00" {
        return None;
    }
    let (clock, fraction) = clock.split_at(clock.find('.').unwrap_or(clock.len()));
    let seconds = |parts: &str| {
        parts
            .split(':')
            .zip([3600, 60, 1])
            .try_fold(0_i64, |sum, (part, unit)| {
                Some(sum + part.parse::<i64>().ok()? * unit)
            })
    };
    let ahead = seconds(&zone[1..])? * if zone.starts_with('-') { -1 } else { 1 };
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    let year = if before_christ { 1 - year } else { year };

    // Howard Hinnant's days of a civil date and back, counted from 0000-03-01.
    let march_year = year - i64::from(month <= 2);
    let in_era = march_year.rem_euclid(400);
    let days = march_year.div_euclid(400) * 146_097 + in_era * 365 + in_era / 4 - in_era / 100
        + (153 * ((month + 9) % 12) + 2) / 5
        + day
        - 1;
    let total = days * 86_400 + seconds(clock)? - ahead;
    let (days, of_day) = (total.div_euclid(86_400), total.rem_euclid(86_400));
    let (era, in_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year_of_era = (in_era - in_era / 1460 + in_era / 36_524 - in_era / 146_096) / 365;
    let of_year = in_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * march_month + 2) / 5 + 1;
    let month = (march_month + 2) % 12 + 1;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (year, era) = if year > 0 {
        (year, "")
    } else {
        (1 - year, " BC")
    };

    Some(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}{fraction}+00{era}",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60
    ))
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
