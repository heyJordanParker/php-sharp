use mago_casing::class::is_class_case;
use mago_casing::class::to_class_case;

#[test]
fn converts_examples() {
    assert_eq!(to_class_case("UInt").as_ref(), b"UInt");
    assert_eq!(to_class_case("Uint").as_ref(), b"Uint");
    assert_eq!(to_class_case("Http2Client").as_ref(), b"Http2Client");
    assert_eq!(to_class_case("Fl3xxSomething").as_ref(), b"Fl3xxSomething");
    assert_eq!(to_class_case("IsUT8Test").as_ref(), b"IsUT8Test");
    assert_eq!(to_class_case("HTTP2Client").as_ref(), b"HTTP2Client");
    assert_eq!(to_class_case("FooBar").as_ref(), b"FooBar");
    assert_eq!(to_class_case("FooBars").as_ref(), b"FooBars");
    assert_eq!(to_class_case("foo_bars").as_ref(), b"FooBars");
    assert_eq!(to_class_case("Foo Bar").as_ref(), b"FooBar");
    assert_eq!(to_class_case("foo-bar").as_ref(), b"FooBar");
    assert_eq!(to_class_case("fooBar").as_ref(), b"FooBar");
    assert_eq!(to_class_case("Foo_Bar").as_ref(), b"FooBar");
    assert_eq!(to_class_case("Foo bar").as_ref(), b"FooBar");
}

#[test]
fn checks_examples() {
    assert!(is_class_case("Foo"));
    assert!(is_class_case("FooBarIsAReallyReallyLongString"));
    assert!(is_class_case("FooBarIsAReallyReallyLongStrings"));
    assert!(is_class_case("UInt"));
    assert!(is_class_case("Uint"));
    assert!(is_class_case("Http2Client"));
    assert!(is_class_case("Fl3xxSomething"));
    assert!(is_class_case("IsUT8Test"));
    assert!(is_class_case("HTTP2Client"));

    assert!(!is_class_case("foo"));
    assert!(!is_class_case("foo-bar-string-that-is-really-really-long"));
    assert!(!is_class_case("foo_bar_is_a_really_really_long_strings"));
    assert!(!is_class_case("fooBarIsAReallyReallyLongString"));
    assert!(!is_class_case("FOO_BAR_STRING_THAT_IS_REALLY_REALLY_LONG"));
    assert!(!is_class_case("foo_bar_string_that_is_really_really_long"));
    assert!(!is_class_case("Foo bar string that is really really long"));
    assert!(!is_class_case("Foo Bar Is A Really Really Long String"));
}

#[test]
fn supports_byte_input() {
    assert_eq!(to_class_case(b"foo_bar").as_ref(), b"FooBar");
    assert!(is_class_case(b"FooBar"));
}

#[test]
fn borrows_when_already_canonical() {
    let input = b"HTTP2Client";
    assert!(matches!(to_class_case(input), std::borrow::Cow::Borrowed(_)));
}
