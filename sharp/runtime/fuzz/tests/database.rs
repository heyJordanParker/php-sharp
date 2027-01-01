//! Faults of the PostgreSQL driver. Each test here fails until its fault is fixed.
//!
//! What PDO gives of a value is the text PostgreSQL writes of it, so each test names that text and the bytes the server
//! sends in its binary format, which `fuzz/src/database.rs` read from PostgreSQL 17.

use std::mem::ManuallyDrop;
use std::time::Duration;

use sharp_runtime::compiled::Words;
use sharp_runtime::database::sharp_database_answer;
use sharp_runtime::database::sharp_database_column;
use sharp_runtime::database::sharp_database_failure;
use sharp_runtime::database::sharp_database_open;
use sharp_runtime::database::sharp_database_opened;
use sharp_runtime::database::sharp_database_over;
use sharp_runtime::database::sharp_database_query;
use sharp_runtime::database::waited;
use sharp_runtime::functions::sharp_serialize;
use sharp_runtime::value::List;
use sharp_runtime::value::Text;

/// PHP's `serialize` of the first column.
fn column(answer: Text) -> String {
    let words = sharp_database_column(ManuallyDrop::new(answer), 0, 0);
    // SAFETY: both are two words, which `sharp_serialize` takes over.
    let [word, tag] = unsafe { std::mem::transmute::<Words, [u64; 2]>(words) };

    String::from_utf8_lossy(&sharp_serialize(word, tag)).into_owned()
}

/// The value of a column of the type with the OID, whose bytes are these.
fn value(oid: u32, raw: &[u8]) -> String {
    let mut held: Vec<u8> = [1, 1, oid, 20, raw.len() as u32].iter().flat_map(|word| word.to_be_bytes()).collect();
    held.extend_from_slice(raw);

    column(Text::new(held))
}

fn text(written: &str) -> String {
    format!("s:{}:\"{written}\";", written.len())
}

#[test]
fn a_float4_is_the_float_its_shortest_text_names() {
    assert_eq!(value(700, &9.8f32.to_be_bytes()), "d:9.8;");
}

#[test]
fn a_numeric_is_infinite() {
    assert_eq!(value(1700, &[0, 0, 0, 0, 0xD0, 0, 0, 0x20]), text("Infinity"));
    assert_eq!(value(1700, &[0, 0, 0, 0, 0xF0, 0, 0, 0x20]), text("-Infinity"));
}

#[test]
fn a_date_before_the_first_year_is_bc() {
    assert_eq!(value(1082, &(-746_117i32).to_be_bytes()), text("0044-03-15 BC"));
}

#[test]
fn an_interval_is_its_text() {
    assert_eq!(value(1186, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0]), text("3 days"));
}

#[test]
fn an_array_is_its_text() {
    let raw = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 23, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 5];
    assert_eq!(value(1007, &raw), text("{5}"));
}

#[test]
fn an_address_is_its_text() {
    assert_eq!(value(869, &[2, 8, 0, 4, 10, 0, 0, 1]), text("10.0.0.1/8"));
}

#[test]
fn a_time_with_its_zone_is_its_text() {
    let raw = [&45_296_000_000i64.to_be_bytes()[..], &(-7200i32).to_be_bytes()].concat();
    assert_eq!(value(1266, &raw), text("12:34:56+02"));
}

/// PDO reads no placeholder in a text with a backslash or a text between dollars.
#[test]
#[ignore = "asks the PostgreSQL server at SHARP_FUZZ_POSTGRES, as host=127.0.0.1;port=5432;dbname=postgres"]
fn a_question_mark_in_a_text_is_no_placeholder() {
    let settings = std::env::var("SHARP_FUZZ_POSTGRES").expect("SHARP_FUZZ_POSTGRES names a server");
    let [settings, driver, user, none] =
        [&settings[..], "postgres", "postgres", ""].map(|text| ManuallyDrop::new(Text::of(text.as_bytes())));
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a loop");
    let _inside = runtime.enter();
    let ended = |call: i64| {
        while !sharp_database_over(call) {
            runtime.block_on(waited(Some(Duration::from_millis(100))));
        }

        call
    };
    let connection = sharp_database_opened(ended(sharp_database_open(driver, settings, user, none)));
    let mut differ = Vec::new();
    for (sql, wanted) in
        [("select $$a?$$", "a?"), ("select $q$a?$q$", "a?"), ("select E'\\'a?'", "'a?"), ("select '?' /* '?' */", "?")]
    {
        let sql_text = ManuallyDrop::new(Text::of(sql.as_bytes()));
        let call = ended(sharp_database_query(connection, sql_text, ManuallyDrop::new(List::new(Vec::new()))));
        let failed = !sharp_database_failure(call).is_empty();
        let given = if failed { "a failure".to_owned() } else { column(sharp_database_answer(call)) };
        if given != text(wanted) {
            differ.push((sql, given));
        }
    }
    assert!(differ.is_empty(), "{differ:?}");
}
