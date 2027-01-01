//! A row function reads an `int` and a text column of a driver's answer straight, and every other through a value of any
//! type.

#![expect(clippy::big_endian_bytes, reason = "an answer holds its numbers big-endian")]
#![expect(clippy::expect_used, reason = "the server test stops where its server or its runtime isn't there")]

use std::mem::ManuallyDrop;
use std::time::Duration;

use sharp_runtime::compiled::Words;
use sharp_runtime::database::sharp_database_answer;
use sharp_runtime::database::sharp_database_batch;
use sharp_runtime::database::sharp_database_column;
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
use sharp_runtime::value::List;
use sharp_runtime::value::Text;

/// An answer of one row, from each column's type OID and bytes, or none for null.
fn answer(row: &[(u32, Option<&[u8]>)]) -> Text {
    let start = 8 + 12 * row.len();
    let mut held = Vec::new();
    let word = |held: &mut Vec<u8>, value: usize| held.extend(u32::try_from(value).unwrap_or(u32::MAX).to_be_bytes());
    word(&mut held, 1);
    word(&mut held, row.len());
    for (kind, _) in row {
        held.extend(kind.to_be_bytes());
    }
    let mut offset = start;
    for (_, bytes) in row {
        word(&mut held, offset);
        word(&mut held, bytes.map_or(usize::MAX, <[u8]>::len));
        offset += bytes.map_or(0, <[u8]>::len);
    }
    for (_, bytes) in row {
        held.extend_from_slice(bytes.unwrap_or_default());
    }

    Text::new(held)
}

fn int(answer: &Text, at: i64) -> Option<i64> {
    let held = || ManuallyDrop::new(answer.clone());

    sharp_database_is_int(held(), 0, at).then(|| sharp_database_int(held(), 0, at))
}

fn text(answer: &Text, at: i64) -> Option<Vec<u8>> {
    let held = || ManuallyDrop::new(answer.clone());

    sharp_database_is_text(held(), 0, at).then(|| sharp_database_text(held(), 0, at).to_vec())
}

#[test]
fn an_int_and_a_text_column_are_read_straight_and_no_other() {
    let row = answer(&[
        (21, Some(b"-2")),
        (23, Some(b"256")),
        (20, Some(b"-1")),
        (25, Some(b"ada")),
        (1043, Some(b"")),
        (23, None),
        (1043, None),
        (1700, Some(b"ab")),
    ]);

    assert_eq!([int(&row, 0), int(&row, 1), int(&row, 2)], [Some(-2), Some(256), Some(-1)]);
    assert_eq!([text(&row, 3), text(&row, 4)], [Some(b"ada".to_vec()), Some(Vec::new())]);
    assert_eq!([int(&row, 3), int(&row, 5), int(&row, 7), int(&row, 8)], [None; 4]);
    assert_eq!([text(&row, 0), text(&row, 6), text(&row, 7)], [None, None, None]);
}

/// PHP's `serialize` of a column of the type with the OID, whose bytes are these.
fn value(kind: u32, raw: &[u8]) -> String {
    let words = sharp_database_column(ManuallyDrop::new(answer(&[(kind, Some(raw))])), 0, 0);
    // SAFETY: both are two words, which `sharp_serialize` takes over.
    let [word, tag] = unsafe { std::mem::transmute::<Words, [u64; 2]>(words) };

    String::from_utf8_lossy(&sharp_serialize(word, tag)).into_owned()
}

fn written(text: &str) -> String {
    format!("s:{}:\"{text}\";", text.len())
}

/// PDO gives the text PostgreSQL writes of a value, so each case holds that text and the bytes the server sends.
#[test]
fn a_value_is_read_from_the_text_postgresql_writes_of_it() {
    assert_eq!(value(16, b"t"), "b:1;");
    assert_eq!(value(20, b"-9223372036854775808"), "i:-9223372036854775808;");
    assert_eq!(value(700, b"9.8"), "d:9.8;");
    assert_eq!(value(17, br"\x68690a"), written("hi\n"));
    assert_eq!(value(1184, b"2027-01-01 05:30:00+05:30"), written("2027-01-01 00:00:00+00"));
    for (kind, text) in [(1186, "3 days"), (1007, "{5}"), (1700, "-Infinity"), (1082, "0044-03-15 BC")] {
        assert_eq!(value(kind, text.as_bytes()), written(text));
    }
}

#[test]
#[ignore = "asks the PostgreSQL server at SHARP_TEST_POSTGRES, as host=127.0.0.1;port=5432;dbname=sharp|postgres|sharp"]
fn a_server_writes_every_value_and_gets_a_quoted_question_mark_as_written() {
    let server = std::env::var("SHARP_TEST_POSTGRES").expect("SHARP_TEST_POSTGRES names a server");
    let mut parts = server.split('|').map(|part| ManuallyDrop::new(Text::new(part.as_bytes().to_vec())));
    let mut part = || parts.next().expect("the settings, the user and the password");
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a loop");
    let _inside = runtime.enter();
    let ended = |call: i64| {
        while !sharp_database_over(call) {
            runtime.block_on(waited(Some(Duration::from_millis(100))));
        }

        call
    };
    let driver = ManuallyDrop::new(Text::new(b"postgres".to_vec()));
    let connection = sharp_database_opened(ended(sharp_database_open(driver, part(), part(), part())));
    let given = |sql: &str| {
        let sql = ManuallyDrop::new(Text::new(sql.as_bytes().to_vec()));
        let call = ended(sharp_database_query(connection, sql, ManuallyDrop::new(List::new(Vec::new()))));
        if !sharp_database_failure(call).is_empty() {
            return "a failure".to_owned();
        }
        let words = sharp_database_column(ManuallyDrop::new(sharp_database_answer(call)), 0, 0);
        // SAFETY: both are two words, which `sharp_serialize` takes over.
        let [word, tag] = unsafe { std::mem::transmute::<Words, [u64; 2]>(words) };

        String::from_utf8_lossy(&sharp_serialize(word, tag)).into_owned()
    };
    let setup = "CREATE TYPE pg_temp.mood AS ENUM ('sad', 'happy'); \
        CREATE TYPE pg_temp.pair AS (left_side int, right_side text); SET lc_monetary = 'C'";
    let setup = ManuallyDrop::new(Text::new(setup.as_bytes().to_vec()));
    ended(sharp_database_batch(connection, setup));

    let texts = [
        ("interval", "3 days"),
        ("int4[]", "{5}"),
        ("inet", "10.0.0.1/8"),
        ("timetz", "12:34:56+02"),
        ("numeric", "Infinity"),
        ("numeric", "-Infinity"),
        ("date", "0044-03-15 BC"),
        ("money", "$12.34"),
        ("int4range", "[1,5)"),
        ("nummultirange", "{[1.5,2.5],[4,5)}"),
        ("bit(3)", "101"),
        ("point", "(1.5,2)"),
        ("tsvector", "'fat' 'rat'"),
        ("macaddr", "08:00:2b:01:02:03"),
        ("pg_temp.mood", "happy"),
        ("pg_temp.mood[]", "{sad,happy}"),
        ("pg_temp.pair", "(1,\"b c\")"),
    ];
    let mut cases: Vec<(String, String)> = texts
        .iter()
        .map(|(kind, text)| (format!("SELECT '{}'::{kind}", text.replace('\'', "''")), written(text)))
        .collect();
    cases.extend(
        [
            ("SELECT '9.8'::float4", "d:9.8;".to_owned()),
            ("SELECT true", "b:1;".to_owned()),
            ("SELECT '\\x68690a'::bytea", written("hi\n")),
            ("SELECT '2027-01-01 00:00:00+00'::timestamptz", written("2027-01-01 00:00:00+00")),
            ("select $$a?$$", written("a?")),
            ("select $q$a?$q$", written("a?")),
            ("select E'\\'a?'", written("'a?")),
            ("select '?' /* '?' */", written("?")),
        ]
        .map(|(sql, wanted)| (sql.to_owned(), wanted)),
    );
    let differ: Vec<_> =
        cases.iter().map(|(sql, wanted)| (sql, given(sql), wanted)).filter(|(_, is, wanted)| is != *wanted).collect();

    assert!(differ.is_empty(), "{differ:?}");
}
