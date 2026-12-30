use sharp_runtime::csv::plain;
use sharp_runtime::csv::str_getcsv;

/// Each field, joined by `|`, a `null` field as `null`. A record cut the short way has the same.
fn fields(record: &str) -> String {
    let fields = str_getcsv(record.as_bytes(), b',', b'"', None);
    if let Some(cells) = plain(record.as_bytes(), b',', b'"') {
        let cells: Vec<Option<Vec<u8>>> = cells.iter().map(|cell| Some(cell.to_vec())).collect();
        assert_eq!(cells, fields, "{record}");
    }
    let shown: Vec<String> = fields
        .into_iter()
        .map(|field| field.map_or_else(|| "null".to_owned(), |field| String::from_utf8_lossy(&field).into_owned()))
        .collect();

    shown.join("|")
}

#[test]
fn str_getcsv_splits_a_record_as_php_does() {
    let cases = [
        ("a,b,c", "a|b|c"),
        ("", "null"),
        ("\n", "null"),
        ("a,", "a|"),
        (",", "|"),
        (" \"a\" ,b", "a |b"),
        ("  a ,b ", "  a |b "),
        ("\"a\"\"b\",c", "a\"b|c"),
        ("\"a\"x,y", "ax|y"),
        ("\"ab", "ab"),
        ("\"ab\r\n", "ab\r\n"),
        ("a,b\r\n", "a|b"),
        ("\"a,b\",c", "a,b|c"),
        ("a\"b,c", "a\"b|c"),
        ("\"", ""),
        ("\"\"", ""),
        ("\"a\nb\",c", "a\nb|c"),
        (" \t\"q\"", "q"),
        ("a,\n", "a|"),
    ];
    for (record, expected) in cases {
        assert_eq!(fields(record), expected, "{record:?}");
    }
}

#[test]
fn str_getcsv_reads_the_escape_and_enclosure_it_is_given() {
    let escaped = str_getcsv(br#""a\"b",c"#, b',', b'"', Some(b'\\'));
    assert_eq!(escaped, [Some(b"a\\\"b".to_vec()), Some(b"c".to_vec())]);
    let quoted = str_getcsv(b"a;'b;c'", b';', b'\'', None);
    assert_eq!(quoted, [Some(b"a".to_vec()), Some(b"b;c".to_vec())]);
}

#[test]
fn every_short_record_has_the_same_fields_when_it_is_cut_the_short_way() {
    let letters = ['a', ',', '"', ' ', '\u{e9}', '\n'];
    for number in 0..letters.len().pow(6) {
        let record: String = (0..6).map(|place| letters[number / letters.len().pow(place) % letters.len()]).collect();
        fields(&record);
        fields(record.trim_end());
    }
}
