use mago_casing::snake::is_snake_case;
use mago_casing::snake::to_snake_case;

#[test]
fn converts_examples() {
    assert_eq!(to_snake_case("foo_2_bar").as_ref(), b"foo_2_bar");
    assert_eq!(to_snake_case("foo_bar").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("HTTP Foo bar").as_ref(), b"http_foo_bar");
    assert_eq!(to_snake_case("HTTPFooBar").as_ref(), b"http_foo_bar");
    assert_eq!(to_snake_case("Foo bar").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("Foo Bar").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("FooBar").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("FOO_BAR").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("fooBar").as_ref(), b"foo_bar");
    assert_eq!(to_snake_case("fooBar3").as_ref(), b"foo_bar3");
    assert_eq!(to_snake_case("lower2upper").as_ref(), b"lower2upper");
}

#[test]
fn checks_examples() {
    assert!(is_snake_case("foo_2_bar"));
    assert!(is_snake_case("foo2bar"));
    assert!(is_snake_case("foo_bar"));
    assert!(is_snake_case("http_foo_bar"));
    assert!(is_snake_case("foo"));

    assert!(!is_snake_case("FooBar"));
    assert!(!is_snake_case("FooBarIsAReallyReallyLongString"));
    assert!(!is_snake_case("FooBarIsAReallyReallyLongStrings"));
    assert!(!is_snake_case("foo-bar-string-that-is-really-really-long"));
}

#[test]
fn supports_byte_input() {
    assert_eq!(to_snake_case(b"fooBar").as_ref(), b"foo_bar");
    assert!(is_snake_case(b"foo_bar"));
}

#[test]
fn borrows_when_already_canonical() {
    let input = b"foo_bar";
    assert!(matches!(to_snake_case(input), std::borrow::Cow::Borrowed(_)));
}
