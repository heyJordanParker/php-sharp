use sharp_runtime::tty::key_length;
use sharp_runtime::tty::name;

fn named(bytes: &[u8]) -> Option<String> {
    name(bytes).map(std::borrow::Cow::into_owned)
}

#[test]
fn each_key_has_its_name() {
    let keys: [(&[u8], &str); 9] = [
        (b"a", "a"),
        ("é".as_bytes(), "é"),
        (b"\x03", "ctrl+c"),
        (b"\x1b[A", "up"),
        (b"\x1bOA", "up"),
        (b"\x1b[1;5C", "ctrl+right"),
        (b"\x1b[3~", "delete"),
        (b"\x1bx", "alt+x"),
        (b"\x1b[13;2u", "shift+enter"),
    ];
    for (bytes, key) in keys {
        assert_eq!(named(bytes).as_deref(), Some(key));
    }
    assert_eq!(named(b"\x1b]11;rgb:0/0/0\x07"), None);
}

#[test]
fn one_whole_key_is_taken_at_a_time() {
    assert_eq!(key_length(b"ab"), Some(1));
    assert_eq!(key_length("é!".as_bytes()), Some(2));
    assert_eq!(key_length(b"\x1b[Ax"), Some(3));
    assert_eq!(key_length(b"\x1b[1;"), None);
    assert_eq!(key_length(b"\x1b"), Some(1));
    assert_eq!(key_length(b"\x1b]11;rgb:0/0/0\x07z"), Some(15));
    assert_eq!(key_length(b"\xc3"), None);
}
