use std::borrow::Cow;

use sharp_runtime::filter;
use sharp_runtime::url::PHP_QUERY_RFC1738;
use sharp_runtime::url::PHP_QUERY_RFC3986;
use sharp_runtime::url::Url;
use sharp_runtime::url::http_build_query;
use sharp_runtime::url::parse_str;
use sharp_runtime::url::parse_url;
use sharp_runtime::url::places;
use sharp_runtime::url::rawurldecode;
use sharp_runtime::url::rawurlencode;
use sharp_runtime::url::urldecode;
use sharp_runtime::url::urlencode;

fn text(value: &str) -> Option<Cow<'_, [u8]>> {
    Some(Cow::Borrowed(value.as_bytes()))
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
fn places_are_those_of_the_parts() {
    let hosts = ["localhost", "example.com", "a-b.c", "1.2.3.4", "-a.b", "a..b", "", "a_b", "[::1]", "jo@b.c", "a.b."];
    let ports = ["", ":80", ":0", ":65535", ":65536", ":123456", ":", ":8a", ":080"];
    let paths = ["", "/", "/a/b", "/a:b@c", "/a b", "/\u{e9}"];
    let ends = ["", "?", "?a=/b?c", "#", "#x?y#z", "?a#b", "?:80/#/"];
    let mut found = 0;
    for (host, port) in hosts.iter().flat_map(|host| ports.map(|port| (host, port))) {
        for (path, end) in paths.iter().flat_map(|path| ends.map(|end| (path, end))) {
            for scheme in ["http", "https", "HTTP", "httpx"] {
                let url = format!("{scheme}://{host}{port}{path}{end}");
                let Some(places) = places(url.as_bytes()) else { continue };
                let place =
                    |at: u32, bits: u32| usize::try_from((places >> at) & ((1 << bits) - 1)).unwrap_or(usize::MAX);
                let (scheme, host, port) = (place(0, 5), place(5, 12), place(17, 17));
                let (path, query) = (place(37, 12), place(49, 12));
                let piece = |from: usize, to: usize| text(&url[from..to]);
                let path_start = host + place(34, 3);
                let expected = Url {
                    scheme: piece(0, scheme),
                    host: piece(scheme + 3, host),
                    port: port.checked_sub(1).and_then(|port| u16::try_from(port).ok()),
                    path: (path_start < path).then(|| piece(path_start, path)).flatten(),
                    query: (path < query).then(|| piece(path + 1, query)).flatten(),
                    fragment: (query < url.len()).then(|| piece(query + 1, url.len())).flatten(),
                    ..Url::default()
                };
                assert_eq!(parse_url(url.as_bytes()), Some(expected), "{url}");
                assert!(filter::url(url.as_bytes()), "{url}");
                found += 1;
            }
        }
    }
    assert!(found > 1000, "{found}");
}

#[test]
fn parse_url_reads_high_bytes_as_the_c_library_does() {
    // Apple's C.UTF-8 counts 0x80 a control character and 0xC3 a letter.
    let apple = cfg!(target_vendor = "apple");
    let query = parse_url(b"?\x80").and_then(|parts| parts.query);
    let scheme = parse_url(b"\xC3:x").and_then(|parts| parts.scheme);

    assert_eq!(query.as_deref(), Some(if apple { &b"_"[..] } else { &[0x80] }));
    assert_eq!(scheme.as_deref(), apple.then_some(&[0xC3][..]));
}

#[test]
fn rawurlencode_and_rawurldecode_follow_rfc_3986() {
    assert_eq!(rawurlencode(b"a b+c/~\xC3\xA9"), b"a%20b%2Bc%2F~%C3%A9");
    assert_eq!(rawurldecode(b"a%20b+c%2F%zz%4"), b"a b+c/%zz%4");
}

#[test]
fn a_query_is_built_from_an_array_and_read_back() {
    let mut warn = |_: &str| {};
    assert_eq!(urlencode(b"a b~+"), b"a+b%7E%2B");
    assert_eq!(urldecode(b"a+b%7e%2"), b"a b~%2");
    let parsed = parse_str(b"a[x]=1+2&a[]=3&b.c=%26&&d", &mut warn);
    let query = http_build_query(&parsed, b"", None, PHP_QUERY_RFC1738, &mut warn);
    assert_eq!(query, b"a%5Bx%5D=1+2&a%5B0%5D=3&b_c=%26&d=");
    let spaced = http_build_query(&parsed, b"", Some(b";"), PHP_QUERY_RFC3986, &mut warn);
    assert_eq!(spaced, b"a%5Bx%5D=1%202;a%5B0%5D=3;b_c=%26;d=");
}
