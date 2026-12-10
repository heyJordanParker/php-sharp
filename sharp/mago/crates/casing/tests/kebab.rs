use mago_casing::kebab::is_kebab_case;
use mago_casing::kebab::to_kebab_case;

#[test]
fn converts_examples() {
    assert_eq!(to_kebab_case("foo-bar").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("FOO_BAR").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("foo_bar").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("Foo Bar").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("Foo bar").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("FooBar").as_ref(), b"foo-bar");
    assert_eq!(to_kebab_case("fooBar").as_ref(), b"foo-bar");
}

#[test]
fn checks_examples() {
    assert!(is_kebab_case("foo-bar-string-that-is-really-really-long"));
    assert!(!is_kebab_case("FooBarIsAReallyReallyLongString"));
    assert!(!is_kebab_case("fooBarIsAReallyReallyLongString"));
    assert!(!is_kebab_case("FOO_BAR_STRING_THAT_IS_REALLY_REALLY_LONG"));
    assert!(!is_kebab_case("foo_bar_string_that_is_really_really_long"));
    assert!(!is_kebab_case("Foo bar string that is really really long"));
    assert!(!is_kebab_case("Foo Bar Is A Really Really Long String"));
}

#[test]
fn supports_byte_input() {
    assert_eq!(to_kebab_case(b"foo_bar").as_ref(), b"foo-bar");
    assert!(is_kebab_case(b"foo-bar"));
}

#[test]
fn borrows_when_already_canonical() {
    let input = b"foo-bar";
    assert!(matches!(to_kebab_case(input), std::borrow::Cow::Borrowed(_)));
}
