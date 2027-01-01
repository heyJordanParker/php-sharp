use sharp_runtime::csv;

fn str_getcsv(text: &[u8], delimiter: u8, enclosure: u8, escape: Option<u8>) -> Vec<Option<Vec<u8>>> {
    let mut fields = Vec::new();
    csv::str_getcsv(text, delimiter, enclosure, escape, &mut |field| fields.push(field.map(<[u8]>::to_vec)));

    fields
}

/// Each field, joined by `|`, a `null` field as `null`.
fn fields(record: &str) -> String {
    let fields = str_getcsv(record.as_bytes(), b',', b'"', None);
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
