//! Random work on the PostgreSQL driver.
//!
//! `database values <seed> <seconds> <address>` reads random values of each type back, as the PDO driver gives them: an
//! `int`, a `float` and a `bool` as themselves, and any other type as the text PostgreSQL writes of it.
//! `database wire <seed> <seconds> <address>` changes bytes of what the server sends, which a call answers with a failure
//! at worst, and never with an end of the program or of its answers.
//! `database answers <seed> <seconds>` reads the columns of random bytes in place of an answer.

use std::io::Read;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::net::TcpListener;
use std::net::TcpStream;
use std::time::Duration;
use std::time::Instant;

use sharp_runtime::database::sharp_database_answer;
use sharp_runtime::database::sharp_database_close;
use sharp_runtime::database::sharp_database_column;
use sharp_runtime::database::sharp_database_count;
use sharp_runtime::database::sharp_database_failure;
use sharp_runtime::database::sharp_database_int;
use sharp_runtime::database::sharp_database_is_int;
use sharp_runtime::database::sharp_database_is_text;
use sharp_runtime::database::sharp_database_open;
use sharp_runtime::database::sharp_database_opened;
use sharp_runtime::database::sharp_database_over;
use sharp_runtime::database::sharp_database_query;
use sharp_runtime::database::sharp_database_text;
use sharp_runtime::database::waited;
use sharp_runtime::functions::sharp_serialize;
use sharp_runtime::memory::memory_get_usage;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;
use sharp_runtime::value::sharp_list_mixed;

/// How long a call may take before it counts as one that never ends.
const LONG: Duration = Duration::from_secs(1);

/// Each type's name and how a random value of it is written, where `#` is a number, and `~` a small one.
const TYPES: &[(&str, &[&str])] = &[
    ("int2", &["~", "-~"]),
    ("int4", &["~", "-2147483648", "2147483647"]),
    ("int8", &["#", "-#", "-9223372036854775808", "9223372036854775807"]),
    ("float4", &["~.~", "-0.1", "NaN", "Infinity", "-Infinity", "1e~", "3.4e38", "1e-40"]),
    ("float8", &["#.#", "-0.1", "NaN", "Infinity", "-Infinity", "1e~", "-0", "5e-324"]),
    (
        "numeric",
        &[
            "#.#",
            "-#",
            "0.000~",
            "-0.0~",
            "~e30",
            "~e-30",
            "NaN",
            "Infinity",
            "-Infinity",
            "10000",
            "0.00",
            "-0.00010000",
        ],
    ),
    ("bool", &["t", "f"]),
    ("text", &["~", "", "\u{e9}\u{1f600}"]),
    ("varchar", &["~", ""]),
    ("bpchar", &["~  "]),
    ("name", &["~"]),
    ("json", &["{\"a\": [~, null]}", "\"\u{e9}\""]),
    ("jsonb", &["{\"a\": [~, null]}", "1.50", "\"\u{e9}\""]),
    ("uuid", &["01234~67-0000-4000-8000-00000000~~00"]),
    ("date", &["2024-02-29", "0001-01-01", "0044-03-15 BC", "12024-01-01", "infinity", "-infinity", "1999-12-31"]),
    ("time", &["12:34:56.789", "24:00:00", "00:00:00.000001"]),
    ("timetz", &["12:34:56+02", "01:02:03.5-11:30"]),
    (
        "timestamp",
        &[
            "2024-02-29 12:34:56.789",
            "0044-03-15 01:02:03 BC",
            "1969-12-31 23:59:59.999999",
            "infinity",
            "12024-01-01 00:00:00",
        ],
    ),
    (
        "timestamptz",
        &["2024-02-29 12:34:56.789+02", "0044-03-15 01:02:03+00 BC", "-infinity", "12024-01-01 00:00:00+00"],
    ),
    ("interval", &["~ days", "1 year 2 mons -3 days 04:05:06.7"]),
    ("bytea", &["\\x00ff41", "\\x"]),
    ("int4[]", &["{~,NULL,-3}", "{}"]),
    ("text[]", &["{a,\"b c\",NULL}"]),
    ("inet", &["10.0.0.1/8", "::1"]),
    ("cidr", &["10.0.0.0/8"]),
    ("macaddr", &["08:00:2b:01:02:03"]),
    ("money", &["~.50", "-3.00"]),
    ("bit(5)", &["10101"]),
    ("varbit", &["1010"]),
    ("point", &["(1.5,~)"]),
    ("int4range", &["[1,~5)", "empty"]),
    ("tsvector", &["fat cat"]),
    ("xml", &["<a>~</a>"]),
];

struct Chance(u64);

impl Chance {
    fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        ((self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16) % bound.max(1) as u64) as usize
    }
}

fn lent<T>(value: &T) -> ManuallyDrop<T> {
    // SAFETY: the copy is never dropped, and no call keeps it.
    ManuallyDrop::new(unsafe { std::ptr::read(value) })
}

struct Loop(tokio::runtime::Runtime);

impl Loop {
    /// Waits for the call, and gives whether it ended in time.
    fn ended(&self, call: i64) -> bool {
        let started = Instant::now();
        while !sharp_database_over(call) {
            if started.elapsed() > LONG {
                return false;
            }
            self.0.block_on(waited(Some(Duration::from_millis(500))));
        }

        true
    }

    fn open(&self, address: &str) -> Option<i64> {
        let (host, port) = address.split_once(':').expect("an address as host:port");
        let settings = Text::of(format!("host={host};port={port};dbname=postgres").as_bytes());
        let (driver, user, password) = (Text::of(b"postgres"), Text::of(b"postgres"), Text::of(b""));
        let _inside = self.0.enter();
        let call = sharp_database_open(lent(&driver), lent(&settings), lent(&user), lent(&password));
        assert!(self.ended(call), "opening a connection never ends");

        failure(call).map_or_else(|| Some(sharp_database_opened(call)), |_| None)
    }

    fn query(&self, connection: i64, sql: &str, parameters: Vec<Mixed>) -> i64 {
        let sql = Text::of(sql.as_bytes());
        let parameters = list(parameters);
        let _inside = self.0.enter();

        sharp_database_query(connection, lent(&sql), lent(&parameters))
    }
}

fn list(values: Vec<Mixed>) -> List<sharp_runtime::value::Held> {
    let slots: Vec<[u64; 2]> = values.into_iter().map(Mixed::into_slot).collect();

    // SAFETY: the list takes each value over.
    unsafe { sharp_list_mixed(slots.as_ptr(), slots.len()) }
}

fn failure(call: i64) -> Option<String> {
    let failure = sharp_database_failure(call);

    (!failure.is_empty()).then(move || {
        let [word, tag] = *failure[2].slot();
        // `sharp_serialize` takes the message over, so the list gives none of its values up.
        std::mem::forget(failure);

        String::from_utf8_lossy(&sharp_serialize(word, tag)).into_owned()
    })
}

/// PHP's `serialize` of the column.
fn column(answer: &Text, row: i64, at: i64) -> Vec<u8> {
    let words = sharp_database_column(lent(answer), row, at);
    // SAFETY: both are two words, which `sharp_serialize` takes over.
    let [word, tag] = unsafe { std::mem::transmute::<sharp_runtime::compiled::Words, [u64; 2]>(words) };

    sharp_serialize(word, tag).to_vec()
}

fn value_of(chance: &mut Chance, written: &str) -> String {
    let mut value = String::new();
    for character in written.chars() {
        match character {
            '#' => value.push_str(&(chance.below(1 << 50) >> chance.below(50)).to_string()),
            '~' => value.push_str(&(chance.below(10)).to_string()),
            _ => value.push(character),
        }
    }

    value
}

/// Whether the driver's value is what PDO gives of the text PostgreSQL writes.
fn is_as_pdo(kind: &str, given: &[u8], text: &[u8]) -> bool {
    let text_of = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (given, written) = (text_of(given), text_of(text));
    match kind {
        "int2" | "int4" | "int8" => given == format!("i:{written};"),
        "bool" => given == format!("b:{};", u8::from(written == "t" || written == "true")),
        "float4" | "float8" => {
            let wanted: f64 = written.parse().expect("a float");
            let given =
                given.trim_start_matches("d:").trim_end_matches(';').replace("INF", "inf").replace("NAN", "nan");

            given.parse::<f64>().is_ok_and(|given| given == wanted || given.is_nan() && wanted.is_nan())
        }
        _ => given == format!("s:{}:\"{written}\";", text.len()),
    }
}

fn values(mut chance: Chance, until: Instant, address: &str) {
    let here = Loop(tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a loop"));
    let connection = here.open(address).expect("a server at the address");
    let mut held = Vec::new();
    let (mut count, mut faults) = (0, std::collections::BTreeMap::<String, String>::new());
    while Instant::now() < until {
        let (kind, written) = TYPES[chance.below(TYPES.len())];
        let written = written[chance.below(written.len())];
        let value = value_of(&mut chance, written);
        // The text a `bytea` holds is its bytes, which PDO gives.
        let text = if kind == "bytea" { "v".to_owned() } else { "format('%s', v)".to_owned() };
        let sql = format!("select v, {text} from (select ?::text::{kind} as v) x");
        let call = here.query(connection, &sql, vec![Mixed::text(value.as_bytes())]);
        assert!(here.ended(call), "{sql} of {value} never ends");
        count += 1;
        if count % 500 == 0 {
            held.push(memory_get_usage());
        }
        if let Some(why) = failure(call) {
            faults.entry(format!("{kind} is refused")).or_insert(format!("{value}: {why}"));
            continue;
        }
        let answer = sharp_database_answer(call);
        let given = column(&answer, 0, 0);
        let text = column(&answer, 0, 1);
        let quote = text.iter().position(|byte| *byte == b'"').expect("a text") + 1;
        let text = &text[quote..text.len() - 2];
        if kind != "bytea" && !is_as_pdo(kind, &given, text) {
            let told = format!(
                "{:?} where PostgreSQL writes {:?}",
                String::from_utf8_lossy(&given),
                String::from_utf8_lossy(text)
            );
            faults.entry(kind.to_owned()).or_insert(told);
        }
    }
    sharp_database_close(connection);
    let (early, last) = (held[held.len() / 2], held[held.len() - 1]);
    println!(
        "database values: {count} read, {} types differ, {early} bytes held halfway and {last} at the end",
        faults.len()
    );
    for (kind, told) in faults {
        println!("  {kind}: {told}");
    }
}

/// Passes what the client and the server send on to each other, with some bytes of the server's changed.
fn between(listener: &TcpListener, address: &str, seed: u64) -> TcpStream {
    let (client, _) = listener.accept().expect("the driver's connection");
    let kept = client.try_clone().expect("a socket");
    let server = TcpStream::connect(address).expect("the server");
    let (mut from, mut to) = (client.try_clone().expect("a socket"), server.try_clone().expect("a socket"));
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut from, &mut to);
        let _ = to.shutdown(std::net::Shutdown::Both);
    });
    std::thread::spawn(move || {
        let (mut server, mut client) = (server, client);
        let mut chance = Chance(seed | 1);
        let mut buffer = [0; 4096];
        let calm = chance.below(8);
        let mut reads = 0;
        while let Ok(count @ 1..) = server.read(&mut buffer) {
            reads += 1;
            let mut sent = count;
            if reads > calm && chance.below(3) == 0 {
                for _ in 0..=chance.below(3) {
                    buffer[chance.below(count)] = [0, 1, 0x7F, 0x80, 0xFF, chance.below(256) as u8][chance.below(6)];
                }
                if chance.below(6) == 0 {
                    sent = chance.below(count);
                }
            }
            if client.write_all(&buffer[..sent]).is_err() || sent < count {
                break;
            }
        }
        let _ = client.shutdown(std::net::Shutdown::Both);
    });

    kept
}

fn wire(mut chance: Chance, until: Instant, address: &str) {
    let here = Loop(tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a loop"));
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let own = listener.local_addr().expect("an address").to_string();
    let (mut connections, mut answered, mut failed, mut endless) = (0, 0, 0, 0);
    while Instant::now() < until {
        connections += 1;
        let seed = chance.below(usize::MAX >> 1) as u64;
        let (connection, socket) = std::thread::scope(|scope| {
            let socket = scope.spawn(|| between(&listener, address, seed));
            (here.open(&own), socket.join().expect("the sockets"))
        });
        let Some(connection) = connection else {
            failed += 1;
            continue;
        };
        for _ in 0..6 {
            let (kind, written) = TYPES[chance.below(TYPES.len())];
            let value = value_of(&mut chance, written[0]);
            let call = here.query(
                connection,
                &format!("select ?::text::{kind}, 1, 'a' from generate_series(1, 3)"),
                vec![Mixed::text(value.as_bytes())],
            );
            // A length that grew has the driver wait for bytes that never come, until the connection ends.
            if !here.ended(call) {
                socket.shutdown(std::net::Shutdown::Both).expect("an open socket");
                if !here.ended(call) {
                    endless += 1;
                    println!("seed {seed}: a call goes on after its connection ended");
                    break;
                }
            }
            if failure(call).is_some() {
                failed += 1;
                break;
            }
            let answer = sharp_database_answer(call);
            read(&answer, &mut chance);
            answered += 1;
        }
        sharp_database_close(connection);
    }
    println!(
        "database wire: {connections} connections, {answered} calls answered, {failed} failed, {endless} never ended"
    );
}

/// Reads each column by each of its ways, and places outside the answer.
fn read(answer: &Text, chance: &mut Chance) {
    let count = sharp_database_count(lent(answer)).min(4);
    for row in [0, count - 1, count, -1, chance.below(1 << 40) as i64, i64::MAX, i64::MIN] {
        for at in [0, 1, 2, -1, i64::MAX, chance.below(1 << 33) as i64] {
            column(answer, row, at);
            sharp_database_int(lent(answer), row, at);
            sharp_database_text(lent(answer), row, at);
            sharp_database_is_int(lent(answer), row, at);
            sharp_database_is_text(lent(answer), row, at);
        }
    }
}

/// An answer of a row of one column of each built-in type, with random bytes as its value.
fn answers(mut chance: Chance, until: Instant) {
    let mut count = 0;
    const KINDS: [u32; 20] =
        [16, 17, 20, 21, 23, 25, 26, 114, 700, 701, 1042, 1043, 1082, 1083, 1114, 1184, 1700, 2950, 3802, 0];
    while Instant::now() < until {
        let kind = KINDS[chance.below(KINDS.len())];
        let length = match kind {
            16 => 1,
            21 => 2,
            23 | 26 | 700 | 1082 => 4,
            20 | 701 | 1083 | 1114 | 1184 => 8,
            2950 => 16,
            _ => chance.below(40),
        };
        let edge = chance.below(4);
        let raw: Vec<u8> = (0..length)
            .map(|at| match edge {
                0 => 0xFF,
                1 => {
                    if at == 0 {
                        0x80
                    } else {
                        0
                    }
                }
                2 => {
                    if at == 0 {
                        0x7F
                    } else {
                        0xFF
                    }
                }
                _ => chance.below(256) as u8,
            })
            .collect();
        let mut held: Vec<u8> = [1, 1, kind, 20, length as u32].iter().flat_map(|word| word.to_be_bytes()).collect();
        held.extend(&raw);
        // The places of the values may be wrong, and no length, since each type's own is fixed.
        if chance.below(4) == 0 {
            let at = [chance.below(8), 12 + chance.below(4)][chance.below(2)];
            held[at] = chance.below(256) as u8;
        }
        if std::env::var_os("SHOW").is_some() {
            eprintln!("type {kind} of {raw:?}");
        }
        let answer = Text::new(held);
        column(&answer, 0, 0);
        read(&answer, &mut chance);
        count += 1;
    }
    println!("database answers: {count} read");
}

fn main() {
    let given: Vec<String> = std::env::args().skip(1).collect();
    let number = |at: usize| given.get(at).and_then(|one| one.parse::<u64>().ok());
    let chance = Chance(number(1).unwrap_or(1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let until = Instant::now() + Duration::from_secs(number(2).unwrap_or(10));
    match (given.first().map(String::as_str), given.get(3)) {
        (Some("values"), Some(address)) => values(chance, until, address),
        (Some("wire"), Some(address)) => wire(chance, until, address),
        (Some("answers"), _) => answers(chance, until),
        _ => eprintln!("database values|wire <seed> <seconds> <host:port>, or database answers <seed> <seconds>"),
    }
}
