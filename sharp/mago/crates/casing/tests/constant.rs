use mago_casing::constant::is_constant_case;
use mago_casing::constant::to_constant_case;

#[test]
fn converts_examples() {
    assert_eq!(to_constant_case("foo_bar").as_ref(), b"FOO_BAR");
    assert_eq!(to_constant_case("HTTP Foo bar").as_ref(), b"HTTP_FOO_BAR");
    assert_eq!(to_constant_case("Foo bar").as_ref(), b"FOO_BAR");
    assert_eq!(to_constant_case("Foo Bar").as_ref(), b"FOO_BAR");
    assert_eq!(to_constant_case("FooBar").as_ref(), b"FOO_BAR");
    assert_eq!(to_constant_case("fooBar").as_ref(), b"FOO_BAR");
    assert_eq!(to_constant_case("fooBar3").as_ref(), b"FOO_BAR_3");
}

#[test]
fn checks_examples() {
    assert!(is_constant_case("FOO_BAR_STRING_THAT_IS_REALLY_REALLY_LONG"));
    assert!(is_constant_case("FOO_BAR1_STRING_THAT_IS_REALLY_REALLY_LONG"));
    assert!(is_constant_case("FOO_BAR_1_STRING_THAT_IS_REALLY_REALLY_LONG"));

    assert!(!is_constant_case("Foo bar string that is really really long"));
    assert!(!is_constant_case("foo-bar-string-that-is-really-really-long"));
    assert!(!is_constant_case("FooBarIsAReallyReallyLongString"));
    assert!(!is_constant_case("Foo Bar Is A Really Really Long String"));
    assert!(!is_constant_case("fooBarIsAReallyReallyLongString"));
}

#[test]
fn supports_byte_input() {
    assert_eq!(to_constant_case(b"foo_bar").as_ref(), b"FOO_BAR");
    assert!(is_constant_case(b"FOO_BAR"));
}

#[test]
fn borrows_when_already_canonical() {
    let input = b"FOO_BAR";
    assert!(matches!(to_constant_case(input), std::borrow::Cow::Borrowed(_)));
}
