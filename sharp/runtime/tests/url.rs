use sharp_runtime::url::Url;
use sharp_runtime::url::parse_url;
use sharp_runtime::url::rawurldecode;
use sharp_runtime::url::rawurlencode;

fn text(value: &str) -> Option<Vec<u8>> {
    Some(value.as_bytes().to_vec())
}

#[test]
fn parse_url_answers_each_part() {
    assert_eq!(
        parse_url(b"https://jo:secret@example.com:8080/a/b?q=1#top"),
        Some(Url {
            scheme: text("https"),
            host: text("example.com"),
            port: Some(8080),
            user: text("jo"),
            pass: text("secret"),
            path: text("/a/b"),
            query: text("q=1"),
            fragment: text("top"),
        })
    );
    assert_eq!(parse_url(b""), Some(Url { path: text(""), ..Url::default() }));
    assert_eq!(parse_url(b"mailto:a\x01b"), Some(Url { scheme: text("mailto"), path: text("a_b"), ..Url::default() }));
    assert_eq!(parse_url(b"file:///c:/a"), Some(Url { scheme: text("file"), path: text("c:/a"), ..Url::default() }));
    assert_eq!(
        parse_url(b"//host: 80?"),
        Some(Url { host: text("host"), port: Some(80), query: text(""), ..Url::default() })
    );
    assert_eq!(parse_url(b"http://:80"), None);
    assert_eq!(parse_url(b"http://a:65536"), None);
}

#[test]
fn parse_url_reads_high_bytes_as_the_c_library_does() {
    // Apple's C.UTF-8 counts 0x80 a control character and 0xC3 a letter.
    let apple = cfg!(target_vendor = "apple");
    let query = parse_url(b"?\x80").and_then(|parts| parts.query);
    let scheme = parse_url(b"\xC3:x").and_then(|parts| parts.scheme);

    assert_eq!(query, Some(if apple { b"_".to_vec() } else { vec![0x80] }));
    assert_eq!(scheme, apple.then(|| vec![0xC3]));
}

#[test]
fn rawurlencode_and_rawurldecode_follow_rfc_3986() {
    assert_eq!(rawurlencode(b"a b+c/~\xC3\xA9"), b"a%20b%2Bc%2F~%C3%A9");
    assert_eq!(rawurldecode(b"a%20b+c%2F%zz%4"), b"a b+c/%zz%4");
}
