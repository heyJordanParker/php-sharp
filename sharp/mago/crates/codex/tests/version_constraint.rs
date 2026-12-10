use mago_codex::metadata::version_constraint::*;
use mago_php_version::PHPVersion;
use mago_php_version::PHPVersionRange;

fn v(major: u32, minor: u32, patch: u32) -> PHPVersion {
    PHPVersion::new(major, minor, patch)
}

#[test]
fn unconstrained_allows_everything() {
    let c = VersionConstraint::unconstrained();
    assert!(c.allows_version(v(7, 0, 0)));
    assert!(c.allows_version(v(8, 5, 0)));
    assert!(c.allows_version_range(PHPVersionRange::between(v(7, 0, 0), v(9, 0, 0))));
}

#[test]
fn since_only_open_on_the_right() {
    let mut c = VersionConstraint::unconstrained();
    c.push_since(v(8, 1, 0));
    assert!(!c.allows_version(v(8, 0, 0)));
    assert!(c.allows_version(v(8, 1, 0)));
    assert!(c.allows_version(v(8, 5, 0)));
}

#[test]
fn until_only_open_on_the_left() {
    let mut c = VersionConstraint::unconstrained();
    c.push_until(v(8, 3, 0));
    assert!(c.allows_version(v(7, 0, 0)));
    assert!(c.allows_version(v(8, 3, 0)));
    assert!(!c.allows_version(v(8, 4, 0)));
}

#[test]
fn since_then_until_closes_the_range() {
    let mut c = VersionConstraint::unconstrained();
    c.push_since(v(8, 1, 0));
    c.push_until(v(8, 3, 0));
    assert!(!c.allows_version(v(8, 0, 0)));
    assert!(c.allows_version(v(8, 1, 0)));
    assert!(c.allows_version(v(8, 3, 0)));
    assert!(!c.allows_version(v(8, 4, 0)));
}

#[test]
fn disjoint_ranges_compose() {
    let mut c = VersionConstraint::unconstrained();
    c.push_since(v(8, 1, 0));
    c.push_until(v(8, 3, 0));
    c.push_since(v(8, 5, 0));

    assert!(!c.allows_version(v(8, 0, 0)));
    assert!(c.allows_version(v(8, 1, 0)));
    assert!(c.allows_version(v(8, 3, 0)));
    assert!(!c.allows_version(v(8, 4, 0)));
    assert!(c.allows_version(v(8, 5, 0)));
    assert!(c.allows_version(v(9, 0, 0)));
}

#[test]
fn range_query_requires_full_coverage() {
    let mut c = VersionConstraint::unconstrained();
    c.push_since(v(8, 1, 0));
    c.push_until(v(8, 3, 0));
    c.push_since(v(8, 5, 0));

    // 8.0–8.7 has a gap at 8.4, so this fails.
    assert!(!c.allows_version_range(PHPVersionRange::between(v(8, 0, 0), v(8, 7, 0))));
    // 8.5+ is fully inside the open right range.
    assert!(c.allows_version_range(PHPVersionRange::between(v(8, 5, 0), v(8, 7, 0))));
    // 8.1–8.3 sits inside the first range.
    assert!(c.allows_version_range(PHPVersionRange::between(v(8, 1, 0), v(8, 3, 0))));
}
