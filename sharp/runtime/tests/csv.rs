use sharp_runtime::csv;
use sharp_runtime::csv::plain_fields;
use sharp_runtime::csv::row;
use sharp_runtime::csv::str_getcsv;
use sharp_runtime::pcre;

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
        let plain = plain_fields(record.as_bytes(), b',', b'"');
        assert_eq!(plain.is_none(), record.contains('"'), "{record:?}");
        if let Some(plain) = plain {
            assert_eq!(String::from_utf8_lossy(&plain.join(&b'|')), expected.replace("null", ""), "{record:?}");
        }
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
fn a_row_quotes_what_would_end_a_field() {
    let fields: [&[u8]; 5] = [b"a", b"", b"b,c", b"say \"hi\"", b"two\nlines"];
    let record = row(fields.into_iter());

    assert_eq!(record, b"a,,\"b,c\",\"say \"\"hi\"\"\",\"two\nlines\"");
    let read: Vec<_> = str_getcsv(&record, b',', b'"', None).into_iter().flatten().collect();
    assert_eq!(read, fields);
    assert_eq!(row(std::iter::empty()), b"");
}

/// Plain PHP asks this pattern, which the native program's walk stands for.
#[test]
fn a_record_is_what_the_librarys_pattern_takes() {
    const PATTERN: &[u8] = br#"/\A(?:"(?:[^"]++|"")*+"|[^",]*+)(?:,(?:"(?:[^"]++|"")*+"|[^",]*+))*+\z/"#;

    for length in 0..8 {
        for number in 0..4usize.pow(length) {
            let text: Vec<u8> = (0..length).map(|place| b"a\",\n"[number / 4usize.pow(place) % 4]).collect();
            let matched = pcre::preg_test(PATTERN, text.as_slice(), &mut |_| {});
            assert_eq!(matched.ok(), Some(csv::is_record(&text)), "{:?}", String::from_utf8_lossy(&text));
        }
    }
}
