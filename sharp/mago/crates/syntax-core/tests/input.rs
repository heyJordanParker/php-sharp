use mago_database::file::FileId;

use mago_span::Position;

use mago_syntax_core::input::*;

#[test]
fn test_new() {
    let bytes = b"Hello, world!";
    let input = Input::new(FileId::zero(), bytes);

    assert_eq!(input.current_position(), Position::new(0));
    assert_eq!(input.len(), bytes.len());
    assert_eq!(input.read_remaining(), bytes);
}

#[test]
fn test_is_eof() {
    let bytes = b"";
    let input = Input::new(FileId::zero(), bytes);

    assert!(input.has_reached_eof());

    let bytes = b"data";
    let mut input = Input::new(FileId::zero(), bytes);

    assert!(!input.has_reached_eof());

    input.skip(4);

    assert!(input.has_reached_eof());
}

#[test]
fn test_next() {
    let bytes = b"a\nb\r\nc\rd";
    let mut input = Input::new(FileId::zero(), bytes);

    // 'a'
    input.next();
    assert_eq!(input.current_position(), Position::new(1));

    // '\n'
    input.next();
    assert_eq!(input.current_position(), Position::new(2));

    // 'b'
    input.next();
    assert_eq!(input.current_position(), Position::new(3));

    // '\r\n' should be treated as one newline
    input.next();
    assert_eq!(input.current_position(), Position::new(4));

    // 'c'
    input.next();
    assert_eq!(input.current_position(), Position::new(5));

    // '\r'
    input.next();
    assert_eq!(input.current_position(), Position::new(6));

    // 'd'
    input.next();
    assert_eq!(input.current_position(), Position::new(7));
}

#[test]
fn test_consume() {
    let bytes = b"abcdef";
    let mut input = Input::new(FileId::zero(), bytes);

    let consumed = input.consume(3);
    assert_eq!(consumed, b"abc");
    assert_eq!(input.current_position(), Position::new(3));

    let consumed = input.consume(3);
    assert_eq!(consumed, b"def");
    assert_eq!(input.current_position(), Position::new(6));

    let consumed = input.consume(1); // Should return empty slice at EOF
    assert_eq!(consumed, b"");
    assert!(input.has_reached_eof());
}

#[test]
fn test_consume_remaining() {
    let bytes = b"abcdef";
    let mut input = Input::new(FileId::zero(), bytes);

    input.skip(2);
    let remaining = input.consume_remaining();
    assert_eq!(remaining, b"cdef");
    assert!(input.has_reached_eof());
}

#[test]
fn test_read() {
    let bytes = b"abcdef";
    let input = Input::new(FileId::zero(), bytes);

    let read = input.read(3);
    assert_eq!(read, b"abc");
    assert_eq!(input.current_position(), Position::new(0));
    // Position should not change
}

#[test]
fn test_is_at() {
    let bytes = b"abcdef";
    let mut input = Input::new(FileId::zero(), bytes);

    assert!(input.is_at(b"abc", false));
    input.skip(2);
    assert!(input.is_at(b"cde", false));
    assert!(!input.is_at(b"xyz", false));
}

#[test]
fn test_is_at_ignore_ascii_case() {
    let bytes = b"AbCdEf";
    let mut input = Input::new(FileId::zero(), bytes);

    assert!(input.is_at(b"abc", true));
    input.skip(2);
    assert!(input.is_at(b"cde", true));
    assert!(!input.is_at(b"xyz", true));
}

#[test]
fn test_peek() {
    let bytes = b"abcdef";
    let input = Input::new(FileId::zero(), bytes);

    let peeked = input.peek(2, 3);
    assert_eq!(peeked, b"cde");
    assert_eq!(input.current_position(), Position::new(0));
    // Position should not change
}
