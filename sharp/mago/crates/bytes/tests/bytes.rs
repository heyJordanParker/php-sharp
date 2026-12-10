use mago_bytes::*;

fn escaped(bytes: &[u8]) -> String {
    BytesDisplay(bytes).to_string()
}

#[test]
fn escape_pure_ascii_is_verbatim() {
    assert_eq!(escaped(b""), "");
    assert_eq!(escaped(b"hello"), "hello");
    assert_eq!(escaped(b"a b\tc"), "a b\tc");
}

#[test]
fn escape_valid_utf8_is_verbatim() {
    // `café` and `日本語` are valid UTF-8 and must render unchanged, not escaped.
    assert_eq!(escaped("café".as_bytes()), "café");
    assert_eq!(escaped("日本語".as_bytes()), "日本語");
}

#[test]
fn escape_invalid_bytes() {
    // 0xC9 is an incomplete 2-byte lead, 0xFF is never valid UTF-8.
    assert_eq!(escaped(b"Caf\xC9\xE9\xFF"), "Caf\\xC9\\xE9\\xFF");
    assert_eq!(escaped(b"\xFF\xFE"), "\\xFF\\xFE");
    // Invalid byte between valid runs.
    assert_eq!(escaped(b"a\xFFb"), "a\\xFFb");
    // Valid multibyte char followed by an invalid byte.
    assert_eq!(escaped(b"\xC3\xA9\xFF"), "é\\xFF");
    // Trailing incomplete sequence (error_len() == None path).
    assert_eq!(escaped(b"ab\xC9"), "ab\\xC9");
}

#[test]
fn trim_start_byte_basic() {
    assert_eq!(trim_start_byte(b"", b'x'), b"");
    assert_eq!(trim_start_byte(b"xxx", b'x'), b"");
    assert_eq!(trim_start_byte(b"xxxa", b'x'), b"a");
    assert_eq!(trim_start_byte(b"axxx", b'x'), b"axxx");
    assert_eq!(trim_start_byte(b"abc", b'x'), b"abc");
}

#[test]
fn trim_start_byte_long() {
    let s: Vec<u8> = b"xxxxxxxxxxxxxxxx".iter().chain(b"abc".iter()).copied().collect();
    assert_eq!(trim_start_byte(&s, b'x'), b"abc");
    let s: Vec<u8> = b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx".iter().chain(b"yz".iter()).copied().collect();
    assert_eq!(trim_start_byte(&s, b'x'), b"yz");
    let s: Vec<u8> = b"xxxxxxxxxxxxxxxxx".iter().chain(b"q".iter()).copied().collect();
    assert_eq!(trim_start_byte(&s, b'x'), b"q");
    let s = vec![b'x'; 64];
    assert_eq!(trim_start_byte(&s, b'x'), b"");
    let mut s = vec![b'x'; 16];
    s[15] = b'q';
    assert_eq!(trim_start_byte(&s, b'x'), b"q");
}

#[test]
fn trim_end_byte_basic() {
    assert_eq!(trim_end_byte(b"", b'x'), b"");
    assert_eq!(trim_end_byte(b"xxx", b'x'), b"");
    assert_eq!(trim_end_byte(b"axxx", b'x'), b"a");
    assert_eq!(trim_end_byte(b"xxxa", b'x'), b"xxxa");
    assert_eq!(trim_end_byte(b"abc", b'x'), b"abc");
}

#[test]
fn trim_end_byte_long() {
    let s: Vec<u8> = b"abc".iter().chain(b"xxxxxxxxxxxxxxxx".iter()).copied().collect();
    assert_eq!(trim_end_byte(&s, b'x'), b"abc");
    let s: Vec<u8> = b"yz".iter().chain(b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx".iter()).copied().collect();
    assert_eq!(trim_end_byte(&s, b'x'), b"yz");
    let s: Vec<u8> = b"q".iter().chain(b"xxxxxxxxxxxxxxxxx".iter()).copied().collect();
    assert_eq!(trim_end_byte(&s, b'x'), b"q");
    let s = vec![b'x'; 64];
    assert_eq!(trim_end_byte(&s, b'x'), b"");
    let mut s = vec![b'x'; 16];
    s[0] = b'q';
    assert_eq!(trim_end_byte(&s, b'x'), b"q");
}

#[test]
fn trim_byte_both_sides() {
    assert_eq!(trim_byte(b"xxxabcxxx", b'x'), b"abc");
    assert_eq!(trim_byte(b"xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxabcxxxxxxxxxxxxxxxx", b'x'), b"abc");
    assert_eq!(trim_byte(b"abc", b'x'), b"abc");
    assert_eq!(trim_byte(b"", b'x'), b"");
    assert_eq!(trim_byte(b"xxxx", b'x'), b"");
}
