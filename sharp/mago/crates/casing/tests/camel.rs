use mago_casing::camel::is_camel_case;
use mago_casing::camel::to_camel_case;

#[test]
fn converts_examples() {
    assert_eq!(to_camel_case("fooBar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("FOO_BAR").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("Foo Bar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("foo_bar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("Foo bar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("foo-bar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("FooBar").as_ref(), b"fooBar");
    assert_eq!(to_camel_case("FooBar3").as_ref(), b"fooBar3");
    assert_eq!(to_camel_case("Foo-Bar").as_ref(), b"fooBar");
}

#[test]
fn checks_examples() {
    assert!(is_camel_case("foo"));
    assert!(is_camel_case("fooBarIsAReallyReally3LongString"));
    assert!(is_camel_case("fooBarIsAReallyReallyLongString"));

    assert!(!is_camel_case("Foo"));
    assert!(!is_camel_case("foo-bar-string-that-is-really-really-long"));
    assert!(!is_camel_case("FooBarIsAReallyReallyLongString"));
    assert!(!is_camel_case("FOO_BAR_STRING_THAT_IS_REALLY_REALLY_LONG"));
    assert!(!is_camel_case("foo_bar_string_that_is_really_really_long"));
    assert!(!is_camel_case("Foo bar string that is really really long"));
    assert!(!is_camel_case("Foo Bar Is A Really Really Long String"));
}

#[test]
fn supports_byte_input() {
    assert_eq!(to_camel_case(b"foo_bar").as_ref(), b"fooBar");
    assert!(is_camel_case(b"fooBar"));
}

#[test]
fn borrows_when_already_canonical() {
    let input = b"fooBar";
    assert!(matches!(to_camel_case(input), std::borrow::Cow::Borrowed(_)));
}
