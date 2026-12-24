use sharp_runtime::ValueError;
use sharp_runtime::string::addcslashes;
use sharp_runtime::string::bin2hex;
use sharp_runtime::string::chr;
use sharp_runtime::string::crc32;
use sharp_runtime::string::explode;
use sharp_runtime::string::implode;
use sharp_runtime::string::ord;
use sharp_runtime::string::rtrim;
use sharp_runtime::string::str_contains;
use sharp_runtime::string::str_ends_with;
use sharp_runtime::string::str_replace;
use sharp_runtime::string::str_starts_with;
use sharp_runtime::string::strlen;
use sharp_runtime::string::strpbrk;
use sharp_runtime::string::strpos;
use sharp_runtime::string::strrpos;
use sharp_runtime::string::strtolower;
use sharp_runtime::string::strtr;
use sharp_runtime::string::substr;
use sharp_runtime::string::trim;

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

#[test]
fn trim_str_ends_with_ord_bin2hex_and_implode_answer_on_bytes() {
    let mut ignore = |_: &str| {};

    assert_eq!(trim(b" \t line \r\n\0", None, &mut ignore), b"line");
    assert_eq!(trim(b"//a//", Some(b"/"), &mut ignore), b"a");
    assert_eq!(trim(b"   ", None, &mut ignore), b"");
    assert!(str_ends_with(b"abc", b""));
    assert!(str_ends_with(b"abc", b"bc"));
    assert!(!str_ends_with(b"abc", b"ab"));
    assert_eq!((ord(b""), ord(b"A"), ord("é".as_bytes())), (0, 65, 195));
    assert_eq!(bin2hex(b"\x00\x7f\xffa"), b"007fff61");
    assert_eq!(implode(b", ", &[b"a", b"", b"c"]), b"a, , c");
    assert_eq!(implode(b", ", &[]), b"");
}

#[test]
fn explode_counts_its_limit_from_either_end() {
    let cases: [(&str, i64, &[&str]); 8] = [
        ("a,b,c", i64::MAX, &["a", "b", "c"]),
        ("a,b,c", 2, &["a", "b,c"]),
        ("a,b,c", 1, &["a,b,c"]),
        ("a,b,c", 0, &["a,b,c"]),
        ("a,b,c", -1, &["a", "b"]),
        ("abc", -1, &[]),
        ("", 0, &[""]),
        ("", -1, &[]),
    ];
    for (text, limit, expected) in cases {
        let expected: Vec<&[u8]> = expected.iter().map(|piece| piece.as_bytes()).collect();
        assert_eq!(explode(b",", text.as_bytes(), limit), Ok(expected), "explode(\",\", {text:?}, {limit})");
    }

    let empty = ValueError("explode(): Argument #1 ($separator) must not be empty");
    assert_eq!(explode(b"", b"a", i64::MAX), Err(empty));
}

#[test]
fn chr_wraps_and_strtolower_lowers_ascii() {
    let mut warnings = 0;

    assert_eq!(chr(65, &mut |_| warnings += 1), b'A');
    assert_eq!(chr(-191, &mut |_| warnings += 1), b'A');
    assert_eq!(warnings, 1);
    assert_eq!(strtolower(b"AbC\xC3\x89"), b"abc\xC3\x89");
}

#[test]
fn strpbrk_and_strrpos_search_bytes() {
    assert_eq!(strpbrk(b"a=b;c", b";="), Ok(Some(b"=b;c".as_slice())));
    assert_eq!(strpbrk(b"abc", b";"), Ok(None));
    assert_eq!(
        strpbrk(b"abc", b""),
        Err(ValueError("strpbrk(): Argument #2 ($characters) must be a non-empty string"))
    );
    assert_eq!(strrpos(b"a.b.c", b"."), Some(3));
    assert_eq!(strrpos(b"abc", b""), Some(3));
    assert_eq!(strrpos(b"abc", b"."), None);
}

#[test]
fn str_replace_strtr_and_addcslashes_rewrite_bytes() {
    assert_eq!(str_replace(&[b"~", b"/"], &[b"~0", b"~1"], b"a/~b"), b"a~1~0b");
    assert_eq!(str_replace(&[b"a", b""], &[], b"banana"), b"bnn");
    assert_eq!(strtr(b"a+b/c", b"+/", b"-_"), b"a-b_c");
    assert_eq!(strtr(b"abc", b"abc", b"x"), b"xbc");
    // A byte changes once, by the last pair that names it, in a text longer than one vector and with many pairs too.
    assert_eq!(strtr(b"abab-abab-abab-abab-ab", b"abaa", b"bacz"), b"zaza-zaza-zaza-zaza-za");
    assert_eq!(strtr(b"abcdefghij-abcdefghij", b"abcdefghij", b"bcdefghija"), b"bcdefghija-bcdefghija");
    assert_eq!(addcslashes(b"50%_\\a\n\x01", b"%_\\\n\x01", &mut |_| {}), b"50\\%\\_\\\\a\\n\\001");
}
