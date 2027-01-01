//! A row function reads an `int` and a text column of a driver's answer straight, and every other through a value of any
//! type.

#![expect(clippy::big_endian_bytes, reason = "an answer holds its numbers big-endian")]

use std::mem::ManuallyDrop;

use sharp_runtime::compiled::Words;
use sharp_runtime::database::sharp_database_column;
use sharp_runtime::database::sharp_database_int;
use sharp_runtime::database::sharp_database_is_int;
use sharp_runtime::database::sharp_database_is_text;
use sharp_runtime::database::sharp_database_text;
use sharp_runtime::functions::sharp_serialize;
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
        (21, Some(&[0xFF, 0xFE])),
        (23, Some(&[0, 0, 1, 0])),
        (20, Some(&[0xFF; 8])),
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
fn a_value_is_the_text_postgresql_writes_of_it() {
    let zoned = [&45_296_000_000_i64.to_be_bytes()[..], &(-7200_i32).to_be_bytes()].concat();
    let array = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 23, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 5];
    let cases: [(u32, &[u8], &str); 8] = [
        (1186, &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0], "3 days"),
        (1007, &array, "{5}"),
        (869, &[2, 8, 0, 4, 10, 0, 0, 1], "10.0.0.1/8"),
        (1266, &zoned, "12:34:56+02"),
        (1700, &[0, 0, 0, 0, 0xD0, 0, 0, 0x20], "Infinity"),
        (1700, &[0, 0, 0, 0, 0xF0, 0, 0, 0x20], "-Infinity"),
        (1082, &(-746_117_i32).to_be_bytes(), "0044-03-15 BC"),
        (829, &[8, 0, 0x2B, 1, 2, 3], "08:00:2b:01:02:03"),
    ];
    for (kind, raw, text) in cases {
        assert_eq!(value(kind, raw), written(text));
    }
    assert_eq!(value(700, &9.8_f32.to_be_bytes()), "d:9.8;");
}
