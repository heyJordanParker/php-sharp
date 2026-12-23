//! Project-version pin parsing and compatibility checking.
//!
//! A project pins the PHP# release it builds with in `sharp.toml`'s `requires-sharp`, as a version or a range, or in
//! its `composer.lock`, as the version of `heyjordanparker/php-sharp-composer`. This module reads that pin and refuses a
//! run whose binary is another release.

use mago_packages::version::Version;
use mago_packages::version::constraint;

/// The Composer package whose version in a project's `composer.lock` pins the PHP# release the project builds with.
const PINNING_PACKAGE: &str = "heyjordanparker/php-sharp-composer";

/// The PHP# release a project's `composer.lock` pins, without a leading `v`, or none when the lock names no
/// [`PINNING_PACKAGE`], names a branch of it, or is no lock.
#[must_use]
pub fn composer_lock_pin(lock: &str) -> Option<String> {
    let lock: serde_json::Value = serde_json::from_str(lock).ok()?;
    let packages = ["packages", "packages-dev"].into_iter().filter_map(|list| lock.get(list)?.as_array());
    for package in packages.flatten() {
        if package.get("name").and_then(serde_json::Value::as_str) == Some(PINNING_PACKAGE) {
            let version = package.get("version")?.as_str()?;
            let version = version.strip_prefix('v').unwrap_or(version);

            // A branch, as `dev-master`, is a checkout of the plugin and pins no release.
            return version.starts_with(|first: char| first.is_ascii_digit()).then(|| version.to_owned());
        }
    }

    None
}

/// What `sharp` prints when the project pins a release, or a range of releases, that doesn't hold the one running.
///
/// # Errors
///
/// When `pinned` is no version or range.
pub fn pin_refusal(pinned: &str, running: &str) -> Result<Option<String>, String> {
    let releases = constraint(pinned).ok_or_else(|| format!("`{pinned}` is no version or range of PHP#."))?;
    let held = pinned == running || Version::parse(running).is_some_and(|running| releases.contains(&running));

    Ok((!held).then(|| {
        format!("error: this project pins PHP# {pinned}, and this sharp is {running}. Install sharp {pinned}.")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"{"packages":[{"name":"psr/log","version":"3.0.0"},{"name":"heyjordanparker/php-sharp-composer","version":"v0.14.1"}],"packages-dev":[]}"#;

    #[test]
    fn a_lock_pins_the_release_of_the_composer_package() {
        assert_eq!(composer_lock_pin(LOCK).as_deref(), Some("0.14.1"));
    }

    #[test]
    fn a_lock_without_the_composer_package_pins_nothing() {
        assert_eq!(composer_lock_pin(r#"{"packages":[{"name":"psr/log","version":"3.0.0"}]}"#), None);
        assert_eq!(composer_lock_pin("not json"), None);
        let branch = r#"{"packages-dev":[{"name":"heyjordanparker/php-sharp-composer","version":"dev-master"}]}"#;
        assert_eq!(composer_lock_pin(branch), None);
    }

    #[test]
    fn a_project_pinned_to_another_release_is_refused_with_the_release_to_install() {
        assert_eq!(
            pin_refusal("0.14.1", "0.14.2"),
            Ok(Some(
                "error: this project pins PHP# 0.14.1, and this sharp is 0.14.2. Install sharp 0.14.1.".to_owned()
            ))
        );
        assert_eq!(pin_refusal("0.14.2", "0.14.2"), Ok(None));
    }

    #[test]
    fn a_range_takes_each_release_it_holds() {
        assert_eq!(pin_refusal(">=0.14 <0.16", "0.15.0"), Ok(None));
        assert!(pin_refusal("^0.14.1", "0.15.0").is_ok_and(|refusal| refusal.is_some()));
        assert_eq!(pin_refusal("newest", "0.15.0"), Err("`newest` is no version or range of PHP#.".to_owned()));
    }
}
