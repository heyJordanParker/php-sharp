use mago_packages::version::Version;
use mago_packages::version::constraint;

fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|| panic!("{text} is not read as a version"))
}

#[test]
fn versions_sort_as_packagist_releases_them() {
    let ascending = [
        "dev-main",
        "1.0.0-dev",
        "1.0.0-alpha",
        "1.0.0-alpha2",
        "1.0.0-beta.1",
        "1.0.0-RC1",
        "1.0.0",
        "1.0.0-p1",
        "1.0.0.1",
        "1.0.1",
        "1.2.0",
        "1.x-dev",
        "10.0.0",
    ];

    for (lower, higher) in ascending.iter().zip(ascending.iter().skip(1)) {
        assert!(version(lower) < version(higher), "{lower} is not below {higher}");
    }
}

#[test]
fn a_version_written_in_two_ways_is_one_version() {
    assert_eq!(version("v1.2"), version("1.2.0.0"));
    assert_eq!(version("1.0.0+build.5"), version("1.0.0"));
    assert_eq!(version("2.0b3"), version("2.0.0-beta.3"));
}

#[test]
fn a_range_takes_the_versions_composer_takes() {
    let cases: &[(&str, &[&str], &[&str])] = &[
        ("^1.2", &["1.2.0", "1.9.9", "1.x-dev"], &["1.1.9", "2.0.0", "2.0.0-beta1", "dev-main"]),
        ("^0.3", &["0.3.0", "0.3.9"], &["0.4.0", "0.2.0"]),
        ("^0.0.3", &["0.0.3"], &["0.0.4"]),
        ("~1.2", &["1.2.0", "1.9.0"], &["2.0.0", "1.1.0"]),
        ("~1.2.3", &["1.2.3", "1.2.9"], &["1.3.0", "1.2.2"]),
        ("1.2.*", &["1.2.0", "1.2.7", "1.2.0-beta1"], &["1.3.0", "1.1.9"]),
        ("2.x", &["2.0.0", "2.9.0"], &["3.0.0"]),
        ("*", &["0.0.1", "99.0.0", "dev-main"], &[]),
        ("1.2.3", &["1.2.3", "v1.2.3.0"], &["1.2.4", "1.2.3-RC1"]),
        (">=1.0 <2.0", &["1.0.0", "1.0.0-beta1", "1.9.9"], &["2.0.0", "2.0.0-RC1", "0.9.0"]),
        (">= 1.0, < 2.0", &["1.5.0"], &["2.0.0"]),
        (">1.0", &["1.0.1"], &["1.0.0", "1.0.0-RC1"]),
        ("<=2.0", &["2.0.0", "1.0.0"], &["2.0.1"]),
        ("!=1.5.0", &["1.4.0", "dev-main"], &["1.5.0"]),
        ("^1.0 || ^3.0", &["1.1.0", "3.1.0"], &["2.0.0"]),
        ("^1.0|^2.0", &["1.1.0", "2.1.0"], &["3.0.0"]),
        ("1.0 - 2.0", &["1.0.0", "2.0.9"], &["2.1.0"]),
        ("1.0.0 - 2.1.0", &["2.1.0"], &["2.1.1"]),
        (">=1.2-beta", &["1.2.0-beta1", "1.2.0"], &["1.2.0-alpha1"]),
        ("^2.0@beta", &["2.0.0-beta1"], &["3.0.0"]),
        ("dev-main", &["dev-main"], &["dev-next", "1.0.0"]),
        ("dev-main as 1.0.0", &["dev-main"], &["1.0.0"]),
        ("^2.x-dev", &["2.x-dev"], &["2.5.0", "3.0.0"]),
    ];

    for (range, inside, outside) in cases {
        let taken = constraint(range).unwrap_or_else(|| panic!("{range} is not read as a range"));
        for text in *inside {
            assert!(taken.contains(&version(text)), "{range} takes {text}");
        }
        for text in *outside {
            assert!(!taken.contains(&version(text)), "{range} refuses {text}");
        }
    }
}

#[test]
fn text_that_is_no_version_or_range_is_refused() {
    for text in ["", "abc", "1.2.3.4.5", "1.0.0-gamma"] {
        assert_eq!(Version::parse(text), None, "{text:?}");
    }
    for text in ["", "abc", ">=", "^1.0 || nope", "~> 1.0"] {
        assert!(constraint(text).is_none(), "{text:?}");
    }
}

#[test]
fn a_version_prints_in_its_full_form() {
    for (text, printed) in [
        ("v1.2", "1.2.0"),
        ("1.2.3.4", "1.2.3.4"),
        ("2.0b3", "2.0.0-beta3"),
        ("1.x-dev", "1.x-dev"),
        ("dev-main", "dev-main"),
    ] {
        assert_eq!(version(text).to_string(), printed);
    }
}
