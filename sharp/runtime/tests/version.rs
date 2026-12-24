use sharp_runtime::ValueError;
use sharp_runtime::version::version_compare;
use sharp_runtime::version::version_satisfies;

#[test]
fn version_compare_orders_releases() {
    let cases = [
        ("1.0", "1.0", 0),
        ("1.0", "1.0.0", -1),
        ("1.0-dev", "1.0alpha1", -1),
        ("1.0a", "1.0b", -1),
        ("1.0RC1", "1.0", -1),
        ("1.0", "1.0pl1", -1),
        ("8.10", "8.9", 1),
        ("", "1", -1),
        ("5.3.0-dev", "5.3", 1),
    ];
    for (first, second, order) in cases {
        assert_eq!(version_compare(first.as_bytes(), second.as_bytes()), order, "{first} {second}");
    }
    assert_eq!(version_satisfies(b"8.5", b"8.4", b">="), Ok(true));
    assert_eq!(
        version_satisfies(b"1", b"2", b"=<"),
        Err(ValueError("version_compare(): Argument #3 ($operator) must be a valid comparison operator"))
    );
}
