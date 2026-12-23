use sharp_runtime::pcre::PregError;
use sharp_runtime::pcre::preg_match;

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
