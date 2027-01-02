use sharp_runtime::ValueError;
use sharp_runtime::ctype::ctype_alpha;
use sharp_runtime::ctype::ctype_digit;
use sharp_runtime::ctype::ctype_lower;
use sharp_runtime::ctype::ctype_upper;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::string;
use sharp_runtime::string::addcslashes;
use sharp_runtime::string::basename;
use sharp_runtime::string::bin2hex;
use sharp_runtime::string::chr;
use sharp_runtime::string::crc32;
use sharp_runtime::string::dirname;
use sharp_runtime::string::explode;
use sharp_runtime::string::implode;
use sharp_runtime::string::lines;
use sharp_runtime::string::ltrim;
use sharp_runtime::string::ord;
use sharp_runtime::string::rtrim;
use sharp_runtime::string::str_contains;
use sharp_runtime::string::str_ends_with;
use sharp_runtime::string::str_repeat;
use sharp_runtime::string::str_replace;
use sharp_runtime::string::str_starts_with;
use sharp_runtime::string::strcasecmp;
use sharp_runtime::string::strcspn;
use sharp_runtime::string::stripos;
use sharp_runtime::string::strlen;
use sharp_runtime::string::strncmp;
use sharp_runtime::string::strpbrk;
use sharp_runtime::string::strpos;
use sharp_runtime::string::strripos;
use sharp_runtime::string::strrpos;
use sharp_runtime::string::strspn;
use sharp_runtime::string::strstr;
use sharp_runtime::string::strtolower;
use sharp_runtime::string::strtoupper;
use sharp_runtime::string::strtr;
use sharp_runtime::string::substr;
use sharp_runtime::string::substr_count;
use sharp_runtime::string::substr_replace;
use sharp_runtime::string::trim;
use sharp_runtime::string::ucfirst;
use sharp_runtime::string::ucwords;
use sharp_runtime::value::Text;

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
fn strrpos_finds_the_last_needle_within_its_offset() {
    let text = b"hello mellow";
    assert_eq!(strrpos(text, b"ello", 0), Ok(Some(7)));
    assert_eq!(strrpos(text, b"l", 0), Ok(Some(9)));
    assert_eq!(strrpos(text, b"ello", 8), Ok(None));
    assert_eq!(strrpos(text, b"l", 8), Ok(Some(9)));
    assert_eq!(strrpos(text, b"ello", 11), Ok(None));
    assert_eq!(strrpos(text, b"l", 11), Ok(None));
    assert_eq!(strrpos(text, b"ello", -1), Ok(Some(7)));
    assert_eq!(strrpos(text, b"l", -1), Ok(Some(9)));
    assert_eq!(strrpos(text, b"ello", -5), Ok(Some(7)));
    assert_eq!(strrpos(text, b"l", -5), Ok(Some(3)));
    assert_eq!(strrpos(text, b"ello", -6), Ok(Some(1)));
    assert_eq!(strrpos(text, b"l", -6), Ok(Some(3)));
    assert_eq!(strrpos(text, b"ello", -12), Ok(None));
    assert_eq!(strrpos(text, b"l", -12), Ok(None));
    assert_eq!(strrpos(text, b"", -1), Ok(Some(11)));
    assert_eq!(strripos(text, b"ELLO", -6), Ok(Some(1)));

    let outside = ValueError("strrpos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)");
    assert_eq!(strrpos(text, b"l", 13), Err(outside));
    let outside = ValueError("strripos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)");
    assert_eq!(strripos(text, b"l", -13), Err(outside));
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
    assert_eq!(implode(b", ", [b"a".as_slice(), b"", b"c"].into_iter()), b"a, , c");
    assert_eq!(implode(b", ", std::iter::empty()), b"");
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
    assert_eq!(strrpos(b"a.b.c", b".", 0), Ok(Some(3)));
    assert_eq!(strrpos(b"abc", b"", 0), Ok(Some(3)));
    assert_eq!(strrpos(b"abc", b".", 0), Ok(None));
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

#[test]
fn basename_and_dirname_read_a_path() {
    assert_eq!(basename(b"/a/b.php/", b".php"), b"b");
    assert_eq!(basename(b".php", b".php"), b".php");
    assert_eq!(basename(b"/", b""), b"");
    let cases: [(&str, i64, &str); 7] = [
        ("/a/b/c", 1, "/a/b"),
        ("/a/b/c", 2, "/a"),
        ("/a", 9, "/"),
        ("a", 1, "."),
        ("a//b//", 1, "a"),
        ("", 1, ""),
        ("//", 1, "/"),
    ];
    for (path, levels, folder) in cases {
        assert_eq!(dirname(path.as_bytes(), levels), Ok(folder.as_bytes()), "dirname({path:?}, {levels})");
    }
    assert_eq!(
        dirname(b"a", 0),
        Err(ValueError("dirname(): Argument #2 ($levels) must be greater than or equal to 1"))
    );
}

#[test]
fn comparisons_and_spans_read_bytes() {
    assert_eq!(strcasecmp(b"\nc", b"C"), -89);
    assert_eq!(strcasecmp(b"ab", b"AB"), 0);
    assert_eq!(strcasecmp(b"ab", b"a"), 1);
    assert_eq!(strncmp(b"abc", b"abd", 2), Ok(0));
    assert_eq!(strncmp(b"ab", b"abc", 9), Ok(-1));
    assert_eq!(
        strncmp(b"a", b"a", -1),
        Err(ValueError("strncmp(): Argument #3 ($length) must be greater than or equal to 0"))
    );
    assert_eq!(strspn(b"42 is the answer", b"0123456789", 0, None), 2);
    assert_eq!(strspn(b"aab", b"a", -2, Some(9)), 1);
    assert_eq!(strcspn(b"abcd,x", b",", 1, Some(-1)), 3);
    assert_eq!(strcspn(b"abc", b"", 0, None), 3);
}

#[test]
fn searches_and_rewrites_change_ascii_letters_alone() {
    let mut warn = |_: &str| {};
    assert_eq!(stripos(b"Hello World", b"WORLD", 0), Ok(Some(6)));
    assert_eq!(stripos(b"abc", b"", -1), Ok(Some(2)));
    assert_eq!(
        stripos(b"abc", b"a", 4),
        Err(ValueError("stripos(): Argument #3 ($offset) must be contained in argument #1 ($haystack)"))
    );
    assert_eq!(strstr(b"a@b.com", b"@", false), Some(&b"@b.com"[..]));
    assert_eq!(strstr(b"a@b.com", b"@", true), Some(&b"a"[..]));
    assert_eq!(strstr(b"abc", b"d", false), None);
    assert_eq!(ltrim(b" \n x ", None, &mut warn), b"x ");
    assert_eq!(ltrim(b"\x0cx", None, &mut warn), b"\x0cx");
    assert_eq!(str_repeat(b"ab", 3), Ok(b"ababab".to_vec()));
    assert_eq!(
        str_repeat(b"ab", -1),
        Err(ValueError("str_repeat(): Argument #2 ($times) must be greater than or equal to 0"))
    );
    assert_eq!(strtoupper("a\u{e9}".as_bytes()), "A\u{e9}".as_bytes());
    assert_eq!(substr_count(b"aaaa", b"aa", 0, None), Ok(2));
    assert_eq!(substr_count(b"hello", b"l", -3, Some(-1)), Ok(2));
    assert_eq!(
        substr_count(b"abc", b"a", 0, Some(4)),
        Err(ValueError("substr_count(): Argument #4 ($length) must be contained in argument #1 ($haystack)"))
    );
    assert_eq!(substr_replace(b"Hello", b"J", 0, Some(1)), b"Jello");
    assert_eq!(substr_replace(b"abc", b"-", -1, Some(0)), b"ab-c");
    assert_eq!(ucfirst(b"php"), b"Php");
    assert_eq!(ucwords(b"hello world\tx", None, &mut warn), b"Hello World\tX");
    assert_eq!(ucwords(b"a-b c", Some(b"-"), &mut warn), b"A-B c");
}

#[test]
fn a_value_is_of_a_byte_class_when_every_byte_is() {
    assert!(ctype_digit(&Mixed::text(b"0123")));
    assert!(!ctype_digit(&Mixed::text(b"")));
    assert!(!ctype_lower(&Mixed::text(b"aB")));
    assert!(ctype_upper(&Mixed::Int(65)));
    assert!(ctype_digit(&Mixed::Int(1000)));
    assert!(!ctype_alpha(&Mixed::Float(1.5)));
}

#[test]
fn compares_pads_wraps_and_measures_as_php_does() {
    use sharp_runtime::string::levenshtein;
    use sharp_runtime::string::natural_order;
    use sharp_runtime::string::str_pad;
    use sharp_runtime::string::strcmp;
    use sharp_runtime::string::strncasecmp;
    use sharp_runtime::string::wordwrap;

    assert_eq!([strcmp(b"a", b"d"), strcmp(b"abc", b"a"), strcmp(b"", b"")], [-3, 1, 0]);
    assert_eq!(
        [strncasecmp(b"AB", b"ad", 2), strncasecmp(b"abc", b"a", 5), strncasecmp(b"abc", b"abd", 2)],
        [Ok(-2), Ok(1), Ok(0)]
    );
    assert_eq!(str_pad(b"5", 4, b"0", 0), Ok(b"0005".to_vec()));
    assert_eq!(str_pad(b"ab", 7, b"xy", 2), Ok(b"xyabxyx".to_vec()));
    assert_eq!(str_pad(b"", 14, b"abc", 1), Ok(b"abcabcabcabcab".to_vec()));
    assert!(str_pad(b"a", 4, b"", 1).is_err() && str_pad(b"a", 4, b" ", 7).is_err());
    assert_eq!(
        wordwrap(b"A very long woooooooooooord.", 8, b"\n", true),
        Ok(b"A very\nlong\nwooooooo\nooooord.".to_vec())
    );
    assert_eq!(wordwrap(b"abc def", 1, b"<>", false), Ok(b"abc<>def".to_vec()));
    let natural = [("img12", "IMG10"), ("a1", "a01"), ("1.5", "1.05"), (" 5", "5"), ("", "a"), ("x", "x"), ("00", "0")];
    assert_eq!(natural.map(|(one, two)| natural_order(one.as_bytes(), two.as_bytes(), true)), [1, 1, 1, 0, -1, 0, 0]);
    assert_eq!(natural_order(b"a ", b"a", false), 1);
    assert_eq!(levenshtein(b"kitten", b"sitting", 1, 1, 1), 3);
    assert_eq!([levenshtein(b"abc", b"abd", 2, 3, 4), levenshtein(b"abc", b"", 2, 3, 4)], [3, 12]);
}

#[test]
fn slashes_are_added_and_stripped_as_php_does() {
    assert_eq!(string::addslashes(b"a'b\"c\\d\0"), b"a\\'b\\\"c\\\\d\\0");
    assert_eq!(string::stripslashes(b"a\\'b\\\\c\\0d\\"), b"a'b\\c\0d");
    assert_eq!(string::quotemeta(b"1+1=?"), b"1\\+1=\\?");
}

#[test]
fn nl2br_breaks_once_at_each_line_end() {
    assert_eq!(string::nl2br(b"a\r\nb\n\rc\n\nd", true), b"a<br />\r\nb<br />\n\rc<br />\n<br />\nd");
    assert_eq!(string::nl2br(b"a\n", false), b"a<br>\n");
}

#[test]
fn soundex_codes_the_first_letter_and_three_sounds() {
    assert_eq!(&string::soundex(b"Tymczak"), b"T522");
    assert_eq!(&string::soundex(b"Pfister"), b"P236");
    assert_eq!(&string::soundex(b"12"), b"0000");
}

#[test]
fn substr_compare_and_hex2bin_answer_as_php_does() {
    assert_eq!(string::substr_compare(b"Hello", b"LLO", -3, None, true), Ok(0));
    let past = string::substr_compare(b"Hello", b"o", 6, None, false);
    assert!(matches!(past, Err(ValueError(message)) if message.starts_with("substr_compare(): Argument #3")));
    assert_eq!(string::hex2bin(b"41zz"), Err(string::NotHex::Digit));
    assert_eq!(string::hex2bin(b"414"), Err(string::NotHex::OddLength));
    assert_eq!(string::hex2bin(b"4142"), Ok(b"AB".to_vec()));
}

#[test]
fn a_backslash_is_added_past_the_first_block_of_a_long_text() {
    let text = [b"a".repeat(40), b"^.[\\]$()*+?'\0".to_vec(), b"b".repeat(40)].concat();
    let quoted = [b"a".repeat(40), b"\\^\\.\\[\\\\\\]\\$\\(\\)\\*\\+\\?'\0".to_vec(), b"b".repeat(40)].concat();
    assert_eq!(string::quotemeta(&text), quoted);
    assert_eq!(string::stripslashes(&string::addslashes(&text)), text);
}

#[test]
fn quoted_printable_breaks_long_lines_and_reads_them_back() {
    let text = [b"a".repeat(80), b"=\x01\r\n \r\n".to_vec()].concat();
    let wanted = [b"a".repeat(75), b"=\r\naaaaa=3D=01\r\n=20\r\n".to_vec()].concat();
    assert_eq!(string::quoted_printable_encode(&text), wanted);
    assert_eq!(string::quoted_printable_decode(&wanted), text);
    assert_eq!(string::quoted_printable_decode(b"a= \nb=4x=\0c"), b"ab=4x");
}

#[test]
fn pathinfo_tells_the_parts_php_tells() {
    let parts = string::pathinfo(b"/a/b.tar.gz", string::PATHINFO_ALL);
    let wanted: [(&[u8], &[u8]); 4] =
        [(b"dirname", b"/a"), (b"basename", b"b.tar.gz"), (b"extension", b"gz"), (b"filename", b"b.tar")];
    assert_eq!(parts, wanted);
    assert_eq!(string::pathinfo(b"", string::PATHINFO_ALL).len(), 2);
}

/// PHP 8.5 answers so for these words.
#[test]
fn metaphone_sounds_words_as_php_does() {
    let words: [(&[u8], &[u8]); 8] = [
        (b"Thompson", b"0MPSN"),
        (b"knight", b"NFT"),
        (b"Christopher", b"XRSTFR"),
        (b"school", b"SXL"),
        (b"box", b"BKS"),
        (b"Schwartz", b"SXWRTS"),
        (b"Ghislaine", b"FSLN"),
        (b"  42", b""),
    ];
    for (word, sounds) in words {
        assert_eq!(string::metaphone(word, 0), sounds, "{}", String::from_utf8_lossy(word));
    }
    assert_eq!(string::metaphone(b"Christopher", 3), b"XRS");
}

#[test]
fn strtok_goes_on_where_its_last_token_ended() {
    let next = |text: Option<&[u8]>| string::strtok(text.map(|text| Text::new(text.to_vec())), b" ,", &mut |_| {});

    assert_eq!(next(Some(b" a,,b ")), Some(b"a".to_vec()));
    assert_eq!(next(None), Some(b"b".to_vec()));
    assert_eq!(next(None), None);
}

#[test]
fn str_ireplace_matches_in_either_case_and_keeps_the_rest() {
    let mut count = 0;
    let replaced = string::str_ireplace_counting(&[b"ab"], &[b"x"], b"AB-cAbD", &mut count);

    assert_eq!((replaced, count), (b"x-cxD".to_vec(), 2));
}

#[test]
fn strpbrk_finds_the_first_of_any_number_of_characters() {
    let text = [b"x".repeat(37), b"\n,\"".to_vec()].concat();
    for (characters, at) in [(b",".as_slice(), 38), (b"\",", 38), (b"\",;", 38), (b"\"\r\n,", 37), (b"\"\xff;\0,", 38)]
    {
        assert_eq!(strpbrk(&text, characters), Ok(Some(&text[at..])), "{characters:?}");
    }
    for at in 0..50 {
        let mut text = [b'x'; 50];
        text[at] = b'\r';
        assert_eq!(strpbrk(&text, b",\"\r\n"), Ok(Some(&text[at..])), "{at}");
    }
    assert_eq!(strpbrk(&text, b"\r;ab"), Ok(None));
    assert_eq!(strpbrk(&text, b"\r;ab\xe9"), Ok(None));
}

#[test]
fn lines_stand_between_each_kind_of_line_end() {
    let cases: [(&[u8], &[&[u8]]); 5] = [
        (b"", &[b""]),
        (b"a", &[b"a"]),
        (b"a\n", &[b"a", b""]),
        (b"a\r\nb\rc\n\nd", &[b"a", b"b", b"c", b"", b"d"]),
        (b"\n\r", &[b"", b"", b""]),
    ];
    for (text, expected) in cases {
        assert_eq!(lines(text).collect::<Vec<_>>(), expected, "{text:?}");
    }
}

#[test]
fn a_byte_gives_way_to_each_length_of_text_in_a_short_and_a_long_one() {
    for length in [0usize, 1, 5, 31, 32, 64, 100, 4095, 4096, 5000] {
        for needle in [b',', 0, 0x80, 0xFF] {
            for replacement in [&b""[..], b"x", b",", b"--", b"12345678", b"123456789"] {
                let text: Vec<u8> =
                    (0..length).map(|at: usize| if at % 7 == 3 { needle } else { (at % 251) as u8 }).collect();
                let given = sharp_runtime::string::str_replace(&[&[needle]], &[replacement], &text);
                let expected = text.split(|&byte| byte == needle).collect::<Vec<_>>().join(replacement);
                assert_eq!(given, expected, "{needle} to {replacement:?} in {length}");
            }
        }
    }
}

/// What a tag nobody keeps takes is read at once. With tags that are kept it is read byte by byte, which gives the same
/// where no tag is one of those.
#[test]
fn strip_tags_takes_each_tag_at_once_as_it_does_byte_by_byte() {
    let parts =
        ["<", ">", "\"", "'", "a", " ", "!", "?", "-", "/b", "\0", "<b>", "=\"x\"", "<p t='<'>", "text of some length"];
    let mut state = 1;
    for length in 0..20_000usize {
        let mut text = String::new();
        for _ in 0..length % 12 {
            state = state * 75 % 0x1_0001;
            text += parts[state % parts.len()];
        }
        let strip = |allow| sharp_runtime::string::strip_tags(text.as_bytes(), allow);
        assert_eq!(strip(None), strip(Some(&b"<none>"[..])), "{text:?}");
    }
}
