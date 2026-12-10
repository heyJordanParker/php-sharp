use mago_allocator::LocalArena;

use mago_syntax_core::utils::*;

macro_rules! parse_int {
    ($input:expr, $expected:expr) => {
        assert_eq!(parse_literal_integer($input), $expected);
    };
}

#[test]
fn test_unicode_escape_in_double_quoted() {
    let arena = LocalArena::new();

    assert_eq!(parse_literal_string_in(&arena, b"A\\u{1F600}", Some(b'"'), false), Some(&b"A\xF0\x9F\x98\x80"[..]),);
    assert_eq!(parse_literal_string_in(&arena, b"\\u{41}", Some(b'"'), false), Some(&b"A"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\u{E9}", Some(b'"'), false), Some(&b"\xC3\xA9"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\u{D800}", Some(b'"'), false), Some(&b"\xED\xA0\x80"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\u{}", Some(b'"'), false), None);
    assert_eq!(parse_literal_string_in(&arena, b"\\u{12", Some(b'"'), false), None);
    assert_eq!(parse_literal_string_in(&arena, b"\\u{ZZ}", Some(b'"'), false), None);
    assert_eq!(parse_literal_string_in(&arena, b"\\u{110000}", Some(b'"'), false), None);
    assert_eq!(parse_literal_string_in(&arena, b"\\uABC", Some(b'"'), false), Some(&b"\\uABC"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\u{41}", Some(b'\''), false), Some(&b"\\u{41}"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\x", Some(b'"'), false), Some(&b"\\x"[..]));
    assert_eq!(parse_literal_string_in(&arena, b"\\q", Some(b'"'), false), Some(&b"\\q"[..]));
}

#[test]
fn test_template_literal_takes_javascript_escapes() {
    let arena = LocalArena::new();
    let decode = |s: &'static [u8]| parse_template_literal_in(&arena, s);

    assert_eq!(decode(b"plain $name {$name}"), Ok(&b"plain $name {$name}"[..]));
    assert_eq!(decode(b"\\n\\r\\t\\v\\b\\f\\0"), Ok(&b"\n\r\t\x0B\x08\x0C\0"[..]));
    assert_eq!(decode(b"\\\\\\'\\\"\\`\\$\\{\\q"), Ok(&b"\\'\"`${q"[..]));
    assert_eq!(decode(b"\\x41\\xe9"), Ok(&b"A\xC3\xA9"[..]));
    assert_eq!(decode(b"\\u0041\\u{1F600}\\u{0000043}"), Ok(&b"A\xF0\x9F\x98\x80C"[..]));
    assert_eq!(decode(b"\\uD83D\\uDE00"), Ok(&b"\xF0\x9F\x98\x80"[..]));
    assert_eq!(decode(b"\\uD800\\u0041"), Ok(&b"\xED\xA0\x80A"[..]));
    assert_eq!(decode(b"a\\\nb\\\r\nc\\\rd\\\xE2\x80\xA8e"), Ok(&b"abcde"[..]));
    assert_eq!(decode(b"a\r\nb\rc"), Ok(&b"a\nb\nc"[..]));
    assert_eq!(decode(b"\\00"), Err(0));
    assert_eq!(decode(b"ab\\1"), Err(2));
    assert_eq!(decode(b"\\x4"), Err(0));
    assert_eq!(decode(b"\\xG0"), Err(0));
    assert_eq!(decode(b"\\u12"), Err(0));
    assert_eq!(decode(b"\\u{}"), Err(0));
    assert_eq!(decode(b"\\u{12"), Err(0));
    assert_eq!(decode(b"\\u{110000}"), Err(0));
}

#[test]
fn test_parse_literal_integer() {
    parse_int!(b"123", Some(123));
    parse_int!(b"0", Some(0));
    parse_int!(b"0b1010", Some(10));
    parse_int!(b"0o17", Some(15));
    parse_int!(b"0x1A3F", Some(6719));
    parse_int!(b"0XFF", Some(255));
    parse_int!(b"0_1_2_3", Some(83));
    parse_int!(b"0b1_0_1_0", Some(10));
    parse_int!(b"0o1_7", Some(15));
    parse_int!(b"0x1_A_3_F", Some(6719));
    parse_int!(b"", None);
    parse_int!(b"0xGHI", None);
    parse_int!(b"0b102", None);
    parse_int!(b"0o89", None);
}

#[test]
fn test_parse_literal_integer_as_float() {
    assert_eq!(parse_literal_integer_as_float(b"0"), Some(0.0));
    assert_eq!(parse_literal_integer_as_float(b"255"), Some(255.0));
    assert_eq!(parse_literal_integer_as_float(b"0xff"), Some(255.0));
    assert_eq!(parse_literal_integer_as_float(b"0o17"), Some(15.0));
    assert_eq!(parse_literal_integer_as_float(b"017"), Some(15.0));
    assert_eq!(parse_literal_integer_as_float(b"0b101"), Some(5.0));
    assert_eq!(parse_literal_integer_as_float(b"1_000"), Some(1000.0));
    assert_eq!(parse_literal_integer_as_float(b"111111111111111111111"), Some(1.111_111_111_111_111_1e20));
    assert_eq!(parse_literal_integer_as_float(b"0xFFFFFFFFFFFFFFFF0"), Some(2.951_479_051_793_528_3e20));
    assert_eq!(parse_literal_integer_as_float(&[b'9'; 400]), Some(f64::INFINITY));
    assert_eq!(parse_literal_integer_as_float(b""), None);
    assert_eq!(parse_literal_integer_as_float(b"0xGHI"), None);
    assert_eq!(parse_literal_integer_as_float(b"0b102"), None);
}
