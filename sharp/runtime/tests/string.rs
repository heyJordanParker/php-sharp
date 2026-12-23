use sharp_runtime::ValueError;
use sharp_runtime::string::crc32;
use sharp_runtime::string::rtrim;
use sharp_runtime::string::str_contains;
use sharp_runtime::string::str_starts_with;
use sharp_runtime::string::strlen;
use sharp_runtime::string::strpos;
use sharp_runtime::string::substr;

#[test]
fn strlen_counts_bytes() {
    assert_eq!(strlen("né\0".as_bytes()), 4);
}

#[test]
fn substr_cuts_a_range_to_the_text() {
    let cases: [(i64, Option<i64>, &str); 12] = [
        (0, None, "abcdef"),
        (2, Some(3), "cde"),
        (-2, None, "ef"),
        (-9, Some(2), "ab"),
        (6, None, ""),
        (7, None, ""),
        (1, Some(-1), "bcde"),
        (1, Some(-9), ""),
        (4, Some(9), "ef"),
        (-4, Some(-1), "cde"),
        (i64::MIN, Some(i64::MIN), ""),
        (i64::MIN, Some(i64::MAX), "abcdef"),
    ];
    for (from, length, expected) in cases {
        assert_eq!(substr(b"abcdef", from, length), expected.as_bytes(), "substr(\"abcdef\", {from}, {length:?})");
    }
}

#[test]
fn strpos_finds_a_needle_from_an_offset() {
    assert_eq!(strpos(b"a:b:c", b":", 0), Ok(Some(1)));
    assert_eq!(strpos(b"a:b:c", b":", 2), Ok(Some(3)));
    assert_eq!(strpos(b"a:b:c", b":", -1), Ok(None));
    assert_eq!(strpos(b"a:b:c", b"", 5), Ok(Some(5)));
    assert_eq!(strpos(b"a:b:c", b"d", 0), Ok(None));

    let outside = ValueError("strpos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)");
    assert_eq!(strpos(b"a:b:c", b":", 6), Err(outside));
}

#[test]
fn str_contains_and_str_starts_with_read_an_empty_needle_as_found() {
    assert!(str_contains(b"abc", b"bc"));
    assert!(str_contains(b"", b""));
    assert!(!str_contains(b"abc", b"cb"));
    assert!(str_starts_with(b"abc", b""));
    assert!(str_starts_with(b"abc", b"ab"));
    assert!(!str_starts_with(b"abc", b"bc"));
}

/// A text, the characters to take off its end, and what is left.
type Trim = (&'static [u8], Option<&'static [u8]>, &'static [u8]);

#[test]
fn rtrim_takes_the_listed_bytes_and_ranges_off_the_end() {
    let cases: [Trim; 6] = [
        (b"line \t\n\r\x0B\0", None, b"line"),
        (b"page\x0C", None, b"page\x0C"),
        (b"1.500", Some(b"0"), b"1.5"),
        (b"a\r\n\n", Some(b"\r\n"), b"a"),
        (b"abc123", Some(b"0..9"), b"abc"),
        (b"///", Some(b"/"), b""),
    ];
    for (text, characters, expected) in cases {
        let mut warnings = Vec::new();
        let trimmed = rtrim(text, characters, &mut |warning| warnings.push(warning.to_owned()));
        assert_eq!((trimmed, warnings), (expected, Vec::new()), "rtrim({text:?}, {characters:?})");
    }
}

#[test]
fn rtrim_warns_about_a_range_that_runs_backwards() {
    let mut warnings = Vec::new();
    let trimmed = rtrim(b"xz.a", Some(b"z..a"), &mut |warning| warnings.push(warning.to_owned()));

    assert_eq!(trimmed, b"x");
    assert_eq!(warnings, ["Invalid '..'-range, '..'-range needs to be incrementing"]);
}

#[test]
fn crc32_answers_an_unsigned_number() {
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32(b"Sharp.Decimal::digits"), 971_182_074);
    assert_eq!(crc32(b"The quick brown fox jumps over the lazy dog"), 1_095_738_169);
}
