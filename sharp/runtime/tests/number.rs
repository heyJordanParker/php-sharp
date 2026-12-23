use sharp_runtime::number::intval;

#[test]
fn intval_reads_the_leading_number_in_base_10() {
    let cases: [(&str, i64); 18] = [
        ("42", 42),
        (" \n\t-42 ", -42),
        ("+7", 7),
        ("12abc", 12),
        ("abc", 0),
        ("", 0),
        ("-", 0),
        ("007", 7),
        ("0x1A", 0),
        ("1.9", 1),
        ("-1.9", -1),
        (".5e1", 5),
        ("1e3", 1000),
        ("1e", 1),
        ("9223372036854775807", i64::MAX),
        ("-9223372036854775808", i64::MIN),
        ("9223372036854775808", i64::MAX),
        ("1e999", 0),
    ];
    for (text, expected) in cases {
        assert_eq!(intval(text.as_bytes(), 10), expected, "intval({text:?})");
    }
}

#[test]
fn intval_reads_another_base_as_strtoll_does() {
    let cases: [(&str, i64, i64); 14] = [
        ("z", 36, 35),
        ("A", 36, 10),
        ("_", 36, 0),
        ("-ff", 16, -255),
        ("0x1A", 16, 26),
        ("0x1A", 0, 26),
        ("012", 0, 10),
        ("0b11", 0, 3),
        (" -0b11", 2, -3),
        ("19", 8, 1),
        ("10", 1, 0),
        ("10", 37, 0),
        ("ffffffffffffffffff", 16, i64::MAX),
        ("-ffffffffffffffffff", 16, i64::MIN),
    ];
    for (text, base, expected) in cases {
        assert_eq!(intval(text.as_bytes(), base), expected, "intval({text:?}, {base})");
    }
}
