//! The `mysql` driver: MySQL through mysql_async on the I/O thread, so a statement never blocks a request thread. A
//! `SystemMySqlDatabase` borrows a connection from the process's pool until it is disposed. Rows come back in PHP's `serialize` format, each cell
//! as PDO's mysql driver gives it: an integer or a float column as a number, and every other column as text.

use std::fmt::Write as _;
use std::io::Write as _;
use std::thread::ThreadId;

use mysql_async::Column;
use mysql_async::Conn;
use mysql_async::Opts;
use mysql_async::OptsBuilder;
use mysql_async::Params;
use mysql_async::Row;
use mysql_async::Value;
use mysql_async::consts::ColumnType;
use mysql_async::prelude::Queryable;
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::OnceCell;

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

static CONNECTIONS: Pool<Connection> = Pool::new();

/// Reads what the server of each borrowed connection has done.
pub async fn count(owner: ThreadId, running: bool) {
    CONNECTIONS.count(owner, running).await;
}

struct Connection {
    held: AsyncMutex<Conn>,
    meter: Meter,
    /// What opened it, and its number there, so a second connection can stop its statement.
    options: Opts,
    number: u32,
    /// Whether its server keeps its numbers for this login, found on the first reading.
    tells: OnceCell<bool>,
}

impl std::ops::Deref for Connection {
    type Target = AsyncMutex<Conn>;

    fn deref(&self) -> &AsyncMutex<Conn> {
        &self.held
    }
}

/// A connection's own thread in `performance_schema`, in picoseconds: its statements, their processor time, and its
/// waits, but for the wait for the next statement.
const SPENT: &str = "SELECT \
    (SELECT CAST(COALESCE(SUM(SUM_TIMER_WAIT), 0) AS UNSIGNED) \
        FROM performance_schema.events_statements_summary_by_thread_by_event_name WHERE THREAD_ID = PS_CURRENT_THREAD_ID()), \
    (SELECT CAST(COALESCE(SUM(SUM_CPU_TIME), 0) AS UNSIGNED) \
        FROM performance_schema.events_statements_summary_by_thread_by_event_name WHERE THREAD_ID = PS_CURRENT_THREAD_ID()), \
    (SELECT CAST(COALESCE(SUM(SUM_TIMER_WAIT), 0) AS UNSIGNED) \
        FROM performance_schema.events_waits_summary_by_thread_by_event_name \
        WHERE THREAD_ID = PS_CURRENT_THREAD_ID() AND EVENT_NAME <> 'idle')";

/// What a server keeps only once it is switched on.
const SWITCH: [&str; 2] = [
    "UPDATE performance_schema.setup_consumers SET ENABLED = 'YES' \
        WHERE NAME IN ('global_instrumentation', 'thread_instrumentation', 'events_statements_cpu')",
    "UPDATE performance_schema.setup_instruments SET ENABLED = 'YES', TIMED = 'YES' \
        WHERE NAME LIKE 'wait/%' OR NAME LIKE 'statement/%'",
];

/// How many of the consumers and instruments the numbers need are still off.
const OFF: &str = "SELECT \
    (SELECT COUNT(*) FROM performance_schema.setup_consumers \
        WHERE NAME IN ('global_instrumentation', 'thread_instrumentation', 'events_statements_cpu') AND ENABLED = 'NO') \
    + (SELECT COUNT(*) FROM performance_schema.setup_instruments \
        WHERE NAME = 'wait/synch/cond/sql/Item_func_sleep::cond' AND ENABLED = 'NO')";

impl Connection {
    /// Whether the server keeps the numbers for this login, switching them on where `sharp` started the program.
    async fn tells(&self, connection: &mut Conn) -> bool {
        let found = async {
            if crate::servers::switching_on() {
                for statement in SWITCH {
                    // A login with no `UPDATE` there can't, and the check below says what is off.
                    let _ = connection.query_drop(statement).await;
                }
            }
            match connection.query_first::<u64, _>(OFF).await {
                Ok(Some(0)) => true,
                Ok(_) => {
                    let statements = SWITCH.join("; ");
                    crate::servers::unseen(format!(
                        "MySQL doesn't keep its times. Switch them on with: {statements}"
                    ));
                    false
                }
                Err(_) => {
                    crate::servers::unseen(
                        "MySQL doesn't tell its times to this login. Grant them with: \
                            GRANT SELECT, UPDATE ON performance_schema.* TO <the login>"
                            .to_owned(),
                    );
                    false
                }
            }
        };

        *self.tells.get_or_init(|| found).await
    }
}

impl Pooled for Connection {
    fn forget(&self) {
        self.meter.forget();
    }

    async fn count(&self, owner: ThreadId) {
        let mut connection = self.lock().await;
        if !self.tells(&mut connection).await {
            return;
        }
        if let Ok(Some((statements, work, waits))) =
            connection.query_first::<(u64, u64, u64), _>(SPENT).await
        {
            // What the server names neither as work nor as a wait, it spent in line for a processor.
            let in_line = statements.saturating_sub(work).saturating_sub(waits);
            self.meter.read(
                owner,
                Spent {
                    work: work / 1000,
                    in_line: in_line / 1000,
                },
            );
        }
    }

    async fn reusable(&self) -> bool {
        self.lock().await.ping().await.is_ok()
    }

    /// MySQL refuses `SET TRANSACTION` inside a transaction, so a connection that comes back in one is closed.
    async fn reset(&self) -> bool {
        let mut connection = self.lock().await;
        if connection
            .query_drop("SET TRANSACTION READ WRITE")
            .await
            .is_err()
        {
            return false;
        }

        connection.reset().await.unwrap_or(false)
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
        b"query" | b"rows" | b"first" | b"scalar" | b"execute" | b"upsert" => {
            let stops = stops(id);
            let answer = statement(operation, id, rest).await;
            stops.ended();
            answer
        }
        _ => {
            return Err(format!(
                "the mysql driver has no operation {}",
                String::from_utf8_lossy(operation)
            ));
        }
    };

    Ok(crate::driver::answer(answer))
}

impl From<mysql_async::Error> for Failure {
    fn from(error: mysql_async::Error) -> Self {
        match error {
            mysql_async::Error::Server(refused) => Failure {
                message: format!(
                    "SQLSTATE[{}]: {} {}",
                    refused.state, refused.code, refused.message
                ),
                state: refused.state,
                code: i64::from(refused.code),
            },
            other => Failure {
                state: "HY000".to_owned(),
                code: 2002,
                message: other.to_string(),
            },
        }
    }
}

/// `open`: PDO's settings, as "host=db;port=3306;dbname=shop", the user and the password, each a field.
async fn open(rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let id = CONNECTIONS.open(rest, connect(rest)).await?;

    Ok(id.to_string().into_bytes())
}

async fn connect(mut rest: &[u8]) -> Result<Connection, Failure> {
    let dsn = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let user = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let password = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let mut settings = settings(&dsn);
    let owner = owner_mark(&mut settings)?;
    // The code's own user and password, and else those of the address, as the one `sharp run` supplies holds them.
    let login = |given: String, name: &str| {
        let written = settings
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone());

        if owner || given.is_empty() {
            written
        } else {
            Some(given)
        }
    };
    let mut options = OptsBuilder::default()
        .prefer_socket(false)
        .user(login(user, "user"))
        .pass(login(password, "password"));
    for (key, value) in settings {
        options = match key.as_str() {
            "host" => options.ip_or_hostname(value),
            "port" => options.tcp_port(
                value
                    .parse()
                    .map_err(|_| format!("the port {value} is no number"))?,
            ),
            "dbname" => options.db_name(Some(value)),
            "unix_socket" => options.socket(Some(value)),
            _ => options,
        };
    }
    let options = Opts::from(options);
    let connection = Conn::new(options.clone()).await?;

    Ok(Connection {
        number: connection.id(),
        held: AsyncMutex::new(connection),
        meter: Meter::default(),
        options,
        tells: OnceCell::new(),
    })
}

/// Stops the statement the connection `id` runs, with `KILL QUERY` through a second connection, once its call is
/// dropped.
fn stops(id: u64) -> StopsStatement<impl FnOnce()> {
    let running = CONNECTIONS
        .get(id)
        .ok()
        .map(|connection| (connection.options.clone(), connection.number));

    StopsStatement::new(move || {
        if let Some((options, number)) = running {
            tokio::spawn(async move {
                // A server that can't be reached runs nothing this process could stop.
                if let Ok(mut second) = Conn::new(options).await {
                    let _ = second.query_drop(format!("KILL QUERY {number}")).await;
                    let _ = second.disconnect().await;
                }
            });
        }
    })
}

/// `batch`: statements with no parameters, as `START TRANSACTION`.
async fn batch(id: u64, rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let connection = CONNECTIONS.get(id)?;
    connection
        .lock()
        .await
        .query_drop(String::from_utf8_lossy(rest))
        .await?;

    Ok(Vec::new())
}

/// Each parameter as PHP gave it: `n` null, `b` a bool, `i` an int, `d` a float or `s` a string, then its field.
fn parameters(mut rest: &[u8]) -> Result<Vec<Value>, String> {
    let mut parameters = Vec::new();
    while let Some((&tag, tail)) = rest.split_first() {
        rest = tail;
        let value = field(&mut rest)?;
        let text = String::from_utf8_lossy(value);
        parameters.push(match tag {
            b'n' => Value::NULL,
            b'b' => Value::Int(i64::from(value == b"1")),
            b'i' => Value::Int(text.parse().map_err(|_| format!("{text} is no int"))?),
            b'd' => Value::Double(text.parse().map_err(|_| format!("{text} is no float"))?),
            _ => Value::Bytes(value.to_vec()),
        });
    }

    Ok(parameters)
}

/// The rows an `INSERT … ON DUPLICATE KEY UPDATE` added or changed. MySQL counts a changed row twice, and a statement of
/// several rows says how many it changed, as `Records: 4  Duplicates: 2  Warnings: 0`. A statement of one row says
/// nothing, and its count is 0, 1 for an added row or 2 for a changed one.
fn upserted(affected: u64, info: &str) -> u64 {
    let changed = info
        .split_once("Duplicates:")
        .and_then(|(_, rest)| rest.split_whitespace().next())
        .and_then(|count| count.parse::<u64>().ok());

    changed.map_or_else(
        || affected.min(1),
        |changed| affected.saturating_sub(changed),
    )
}

/// `query`, `first`, `scalar`, `execute` and `upsert`: the statement as a field, then each parameter.
async fn statement(operation: &[u8], id: u64, mut rest: &[u8]) -> Result<Vec<u8>, Failure> {
    let sql = String::from_utf8_lossy(field(&mut rest)?).into_owned();
    let parameters = parameters(rest)?;
    let connection = CONNECTIONS.get(id)?;
    let mut connection = connection.lock().await;
    if operation == b"execute" || operation == b"upsert" {
        if parameters.is_empty() {
            connection.query_drop(sql).await?;
        } else {
            connection
                .exec_drop(sql, Params::Positional(parameters))
                .await?;
        }
        let affected = connection.affected_rows();
        let written = if operation == b"upsert" {
            upserted(affected, &connection.info())
        } else {
            affected
        };
        return Ok(written.to_string().into_bytes());
    }
    let rows: Vec<Row> = connection.exec(sql, Params::Positional(parameters)).await?;
    let mut out = Vec::new();
    match operation {
        b"rows" => {
            let _ = write!(out, "a:{}:{{", rows.len());
            for (index, row) in rows.iter().enumerate() {
                let _ = write!(out, "i:{index};a:{}:{{", row.len());
                for (place, column) in row.columns_ref().iter().enumerate() {
                    let _ = write!(out, "i:{place};");
                    serialized_cell(&mut out, column, row.as_ref(place));
                }
                out.push(b'}');
            }
            out.push(b'}');
        }
        b"query" => {
            let _ = write!(out, "a:{}:{{", rows.len());
            for (index, row) in rows.iter().enumerate() {
                let _ = write!(out, "i:{index};");
                serialized_row(&mut out, row);
            }
            out.push(b'}');
        }
        b"first" => match rows.first() {
            Some(row) => serialized_row(&mut out, row),
            None => out.extend_from_slice(b"N;"),
        },
        _ => match rows.first() {
            Some(row) if !row.is_empty() => {
                serialized_cell(&mut out, &row.columns_ref()[0], row.as_ref(0))
            }
            _ => out.extend_from_slice(b"N;"),
        },
    }

    Ok(out)
}

fn serialized_row(out: &mut Vec<u8>, row: &Row) {
    let _ = write!(out, "a:{}:{{", row.len());
    for (index, column) in row.columns_ref().iter().enumerate() {
        serialized_string(out, column.name_ref());
        serialized_cell(out, column, row.as_ref(index));
    }
    out.push(b'}');
}

fn serialized_cell(out: &mut Vec<u8>, column: &Column, value: Option<&Value>) {
    match value {
        None | Some(Value::NULL) => out.extend_from_slice(b"N;"),
        Some(Value::Int(number)) => {
            let _ = write!(out, "i:{number};");
        }
        Some(Value::UInt(number)) => match i64::try_from(*number) {
            Ok(number) => {
                let _ = write!(out, "i:{number};");
            }
            Err(_) => serialized_string(out, number.to_string().as_bytes()),
        },
        Some(Value::Float(real)) => {
            serialized_float(out, real.to_string().parse().unwrap_or(f64::from(*real)));
        }
        Some(Value::Double(real)) => serialized_float(out, *real),
        Some(Value::Bytes(bytes)) => serialized_string(out, bytes),
        Some(Value::Date(year, month, day, hour, minute, second, micros)) => {
            let mut text = format!("{year:04}-{month:02}-{day:02}");
            if column.column_type() != ColumnType::MYSQL_TYPE_DATE {
                let _ = write!(text, " {hour:02}:{minute:02}:{second:02}");
                fraction(&mut text, *micros, column.decimals());
            }
            serialized_string(out, text.as_bytes());
        }
        Some(Value::Time(negative, days, hours, minutes, seconds, micros)) => {
            let mut text = format!(
                "{}{:02}:{minutes:02}:{seconds:02}",
                if *negative { "-" } else { "" },
                days * 24 + u32::from(*hours)
            );
            fraction(&mut text, *micros, column.decimals());
            serialized_string(out, text.as_bytes());
        }
    }
}

/// The `decimals` digits of a column's fraction of a second, as MySQL writes them.
fn fraction(text: &mut String, micros: u32, decimals: u8) {
    let digits = usize::from(decimals.min(6));
    if digits > 0 {
        let _ = write!(text, ".{}", &format!("{micros:06}")[..digits]);
    }
}
