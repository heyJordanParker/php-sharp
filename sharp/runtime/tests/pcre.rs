use sharp_runtime::pcre::PregError;
use sharp_runtime::pcre::preg_grep;
use sharp_runtime::pcre::preg_last_error_msg;
use sharp_runtime::pcre::preg_match;
use sharp_runtime::pcre::preg_match_all;
use sharp_runtime::pcre::preg_match_from;
use sharp_runtime::pcre::preg_quote;
use sharp_runtime::pcre::preg_replace;
use sharp_runtime::pcre::preg_split;
use sharp_runtime::pcre::preg_test;
use sharp_runtime::value::Text;

/// What PHP's `preg_match` and `$matches` hold, as `name=value` and `value` entries, and each warning.
fn run(pattern: &[u8], subject: &[u8]) -> (Result<Option<Vec<String>>, PregError>, Vec<String>) {
    let mut warnings = Vec::new();
    let found = preg_match(pattern, subject, &mut |warning| warnings.push(warning.to_owned()));
    let entries = found.map(|found| {
        found.map(|matches| {
            matches
                .groups
                .iter()
                .map(|group| {
                    let value = String::from_utf8_lossy(group.value.unwrap_or_default());
                    match &group.name {
                        Some(name) => format!("{}={value}", String::from_utf8_lossy(name)),
                        None => value.into_owned(),
                    }
                })
                .collect()
        })
    });

    (entries, warnings)
}

#[test]
fn preg_match_answers_the_first_match_and_its_groups() {
    let cases: [(&str, &str, Option<&[&str]>); 7] = [
        ("/\\A[0-9]+\\z/", "12", Some(&["12"])),
        ("/\\A[0-9]+\\z/", "1a", None),
        ("/(a)(x)?(b)(y)?/", "zab", Some(&["ab", "a", "", "b"])),
        ("/(?<hour>[0-9]+):([0-9]+)/", "at 10:42", Some(&["10:42", "hour=10", "42"])),
        ("~^[a-z]+://~i", "HTTP://x", Some(&["HTTP://"])),
        ("{a{2}}", "caab", Some(&["aa"])),
        ("/\\A[\\p{L}]+\\z/u", "né", Some(&["né"])),
    ];
    for (pattern, subject, expected) in cases {
        let expected = expected.map(|entries| entries.iter().map(|&entry| entry.to_owned()).collect());
        assert_eq!(run(pattern.as_bytes(), subject.as_bytes()), (Ok(expected), Vec::new()), "{pattern} {subject}");
    }
}

#[test]
fn preg_match_reads_a_subject_that_holds_no_memory() {
    let subject = Vec::new();

    assert_eq!(run(b"/(?:a+)+$/", &subject), (Ok(None), Vec::new()));
}

#[test]
fn preg_match_answers_an_error_where_php_returns_false() {
    assert_eq!(run(b"/a/u", b"\xFF"), (Err(PregError::BadUtf8), Vec::new()));
    let subject = [b"a".repeat(30), b"b".to_vec()].concat();
    assert_eq!(run(b"/(?:a+)+$/", &subject), (Err(PregError::BacktrackLimit), Vec::new()));
}

/// PCRE2's interpreter takes the first matches of a pattern, and its JIT the later ones.
#[test]
fn a_pattern_answers_the_same_on_its_first_match_and_on_every_later_one() {
    // More steps than the interpreter may take, and fewer than the JIT may.
    let steps = [b"a".repeat(20), b"b".to_vec()].concat();
    let nested = [b"(".repeat(120), b")".repeat(120)].concat();
    let cases: [(&[u8], &[u8]); 6] = [
        (b"/^(?:a+)+$/", &steps),
        (b"/^(\\((?1)*\\))$/", &nested),
        (b"/(?<year>[0-9]{4})-(?<month>[0-9]{2})(x)?/", b"on 2024-05."),
        (b"/^\\p{L}+$/u", "\u{e9}t\u{e9}".as_bytes()),
        (b"/^.$/u", b"\xff"),
        (b"/a*?$/", b""),
    ];
    for (pattern, subject) in cases {
        let first = run(pattern, subject);
        for _ in 0..40 {
            assert_eq!(run(pattern, subject), first, "{}", String::from_utf8_lossy(pattern));
        }
        // One longer than the interpreter takes has the JIT compile the pattern.
        let _ = run(pattern, &b" ".repeat(300));
        assert_eq!(run(pattern, subject), first, "{}", String::from_utf8_lossy(pattern));
    }
}

#[test]
fn preg_match_warns_about_a_pattern_it_cannot_read() {
    let cases = [
        ("", "Empty regular expression"),
        ("abc", "Delimiter must not be alphanumeric, backslash, or NUL byte"),
        ("/abc", "No ending delimiter '/' found"),
        ("(abc", "No ending matching delimiter ')' found"),
        ("/a/e", "Unknown modifier 'e'"),
        ("/(/", "Compilation failed: missing closing parenthesis at offset 1"),
        ("/\\C/u", "Compilation failed: using \\C is incompatible with the 'u' modifier at offset 2"),
    ];
    for (pattern, warning) in cases {
        let expected = (Err(PregError::Internal), vec![format!("preg_match(): {warning}")]);
        assert_eq!(run(pattern.as_bytes(), b"abc"), expected, "{pattern}");
    }
}

/// A pattern, a subject, and the answer and first warning they give.
type Case<'case> = (&'case str, &'case [u8], Result<bool, PregError>, Option<&'case str>);

#[test]
fn preg_test_answers_whether_a_pattern_matches_with_its_warning_and_its_error() {
    let cases: [Case<'_>; 4] = [
        ("/b+/", b"abc", Ok(true), None),
        ("/z/", b"abc", Ok(false), None),
        ("/a/u", b"\xFF", Err(PregError::BadUtf8), None),
        (
            "abc",
            b"abc",
            Err(PregError::Internal),
            Some("preg_match(): Delimiter must not be alphanumeric, backslash, or NUL byte"),
        ),
    ];
    for (pattern, subject, answer, expected) in cases {
        let mut warnings = Vec::new();
        let found = preg_test(pattern.as_bytes(), subject, &mut |warning| warnings.push(warning.to_owned()));
        assert_eq!((found, warnings.first().map(String::as_str)), (answer, expected), "{pattern}");
    }
}

#[test]
fn preg_split_cuts_at_each_match() {
    let cases: [(&str, &str, &[&str]); 7] = [
        ("/\\r\\n|\\n|\\r/", "a\r\nb\nc\r", &["a", "b", "c", ""]),
        ("/,/", "", &[""]),
        ("//", "ab", &["", "a", "b", ""]),
        ("//u", "né", &["", "n", "é", ""]),
        ("/x*/", "axb", &["", "a", "", "b", ""]),
        ("/(,)/", "a,b", &["a", "b"]),
        ("/\\d*/", "a1", &["", "a", "", ""]),
    ];
    for (pattern, subject, expected) in cases {
        let expected: Vec<&[u8]> = expected.iter().map(|piece| piece.as_bytes()).collect();
        let pieces = preg_split(pattern.as_bytes(), subject.as_bytes(), &mut |_| {});
        assert_eq!(pieces, Ok(expected), "preg_split({pattern:?}, {subject:?})");
    }
}

#[test]
fn preg_split_names_itself_in_a_warning() {
    let mut warnings = Vec::new();
    let pieces = preg_split(b"/(/", b"a", &mut |warning| warnings.push(warning.to_owned()));

    assert_eq!(pieces, Err(PregError::Internal));
    assert_eq!(warnings, ["preg_split(): Compilation failed: missing closing parenthesis at offset 1"]);
}

#[test]
fn preg_replace_writes_each_group_the_replacement_names() {
    for (pattern, replacement, subject, limit, expected, count) in [
        ("/(\\d+)-(\\d+)/", "$2.\\1.${1}", "1-2 3-4", -1, "2.1.1 4.3.3", 2),
        ("/a/", "\\\\$0\\$1$9", "aaa", 1, "\\a$1aa", 1),
        ("/x*/", "-", "abc", -1, "-a-b-c-", 4),
        ("/a/", "b", "aaa", 0, "aaa", 0),
    ] {
        let mut ignore = |_: &str| {};
        let replaced = preg_replace(pattern.as_bytes(), replacement.as_bytes(), subject.as_bytes(), limit, &mut ignore);

        assert_eq!(replaced, Ok((expected.as_bytes().to_vec(), count)), "{pattern} {replacement}");
    }
}

/// Each set `preg_match_all` answers, its groups joined by `,` and its mark after a `:`.
fn all(pattern: &[u8], subject: &[u8]) -> Result<Vec<String>, PregError> {
    let sets = preg_match_all(pattern, subject, &mut |_| {})?;

    Ok(sets
        .into_iter()
        .map(|set| {
            let groups: Vec<_> =
                set.groups.iter().map(|group| String::from_utf8_lossy(group.value.unwrap_or_default())).collect();
            let mark = set.mark.map(|mark| format!(":{}", String::from_utf8_lossy(&mark))).unwrap_or_default();

            format!("{}{mark}", groups.join(","))
        })
        .collect())
}

#[test]
fn preg_match_all_answers_every_match_and_its_groups() {
    assert_eq!(all(br"/(?<k>\w)=(\d)?/", b"a=1 b= c=3"), Ok(vec!["a=1,a,1".into(), "b=,b".into(), "c=3,c,3".into()]));
    assert_eq!(all(b"/x*/", b"axb"), Ok(vec![String::new(), "x".into(), String::new(), String::new()]));
    assert_eq!(all(b"/(*MARK:A)a|(*MARK:B)b/", b"ab"), Ok(vec!["a:A".into(), "b:B".into()]));
    assert_eq!(all(b"/./u", b"\xc3\xa9\xff"), Err(PregError::BadUtf8));
}

#[test]
fn preg_grep_keeps_the_subjects_that_match_until_one_fails() {
    let mut warnings = Vec::new();
    let mut warn = |warning: &str| warnings.push(warning.to_owned());

    let digits = preg_grep(br"/^\d+$/", &[b"1", b"a", b"22"], &mut warn);
    assert_eq!(digits, Ok((vec![&b"1"[..], b"22"], None)));
    let broken = preg_grep(b"/a/u", &[b"a", b"\xff", b"a"], &mut warn);
    assert_eq!(broken, Ok((vec![&b"a"[..]], Some(PregError::BadUtf8))));
    assert_eq!(preg_grep(b"/(/", &[b"a"], &mut warn), Err(PregError::Internal));
    assert_eq!(warnings, ["preg_grep(): Compilation failed: missing closing parenthesis at offset 1"]);
}

#[test]
fn preg_last_error_msg_names_each_error() {
    assert_eq!(preg_last_error_msg(None), "No error");
    assert_eq!(preg_last_error_msg(Some(PregError::Internal)), "Internal error");
    assert_eq!(
        preg_last_error_msg(Some(PregError::BadUtf8)),
        "Malformed UTF-8 characters, possibly incorrectly encoded"
    );
}

#[test]
fn preg_quote_escapes_what_a_pattern_reads() {
    assert_eq!(preg_quote(b"a.b#c\0", None), b"a\\.b\\#c\\000");
    assert_eq!(preg_quote(b"a/b", Some(b"/")), b"a\\/b");
    assert_eq!(preg_quote(b"a/b", None), b"a/b");
}

#[test]
fn splits_by_the_limit_and_the_flags() {
    let split = |limit, flags| {
        sharp_runtime::pcre::preg_split_pieces(b"/(,)|;/", b"a,;b,c", limit, flags, &mut |_| {}).unwrap_or_default()
    };
    let some = |pieces: &[&'static str]| pieces.iter().map(|piece| Some(piece.as_bytes())).collect::<Vec<_>>();

    assert_eq!(split(-1, 0), some(&["a", "", "b", "c"]));
    assert_eq!(split(2, 0), some(&["a", ";b,c"]));
    assert_eq!(split(-5, 0), some(&["a,;b,c"]));
    assert_eq!(split(3, 1), some(&["a", "b", "c"]));
    assert_eq!(split(-1, 2), some(&["a", ",", "", "b", ",", "c"]));
}

#[test]
fn replaces_by_a_callback_that_matches_too_and_keeps_the_last_error() {
    use sharp_runtime::pcre::preg_last_error;
    use sharp_runtime::pcre::preg_replace_callback;

    let answer =
        preg_replace_callback(b"/\\d+/", b"a1b22", -1, ("preg_replace_callback", &mut |_| {}), &mut |matched| {
            let digits = matched.groups.first().and_then(|group| group.value).unwrap_or_default();
            assert!(matches!(sharp_runtime::pcre::preg_match(br"/(\d)/", b"99", &mut |_| {}), Ok(Some(_))));

            Some([b"<".as_slice(), digits, b">"].join(&b""[..]))
        });

    assert_eq!(answer, Ok(Some((b"a<1>b<22>".to_vec(), 2))));
    assert_eq!(preg_last_error(), None);
    assert_eq!(preg_match(b"/./u", b"\xff", &mut |_| {}), Err(sharp_runtime::pcre::PregError::BadUtf8));
    assert_eq!(preg_last_error(), Some(sharp_runtime::pcre::PregError::BadUtf8));
}

#[test]
fn a_search_from_an_offset_checks_the_offset_and_the_subject_of_a_utf_pattern() {
    let from = |subject: &[u8], offset| {
        let subject = Text::new(subject.to_vec());

        preg_match_from(b"/./u", &subject, offset, &mut |_| {}).map(|found| found.is_some())
    };

    assert_eq!(from(b"\xc3\xa9a", 2), Ok(true));
    assert_eq!(from(b"\xc3\xa9a", 1), Err(PregError::BadUtf8Offset));
    assert_eq!(from(b"a\xff", 0), Err(PregError::BadUtf8));
}
