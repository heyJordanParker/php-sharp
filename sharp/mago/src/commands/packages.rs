//! `sharp restore` of a project whose `sharp.toml` lists its packages: it hands what the file says, and what the engine
//! is, to `mago-packages`.

use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

use chrono::DateTime;
use chrono::NaiveDate;
use chrono::TimeDelta;
use chrono::Utc;
use mago_database::project::From as Origin;
use mago_database::project::Packages;
use mago_database::project::read_sharp_toml;
use mago_packages::install::Store;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::Source;
use mago_packages::solve::Channel;
use mago_packages::solve::Cutoff;
use mago_packages::solve::Listed;
use mago_packages::solve::Prerelease;
use mago_packages::solve::Priority;
use mago_packages::solve::Request;
use mago_packages::solve::Strategy;
use mago_packages::source::PACKAGIST;
use mago_packages::source::Registry;
use mago_packages::vendor::Root;
use mago_packages::version::Version;
use serde_json::Map;
use serde_json::Value;

use crate::commands::restore::Install;

/// Prints the engine's version and the version of each extension it has, named as packages require them.
const PLATFORM: &str = include_str!("platform.php");

/// Restores the project in `workspace`, whose `sharp.toml` says `packages`, and prints what it did.
///
/// # Errors
///
/// With what `sharp` prints when the project can't be restored.
pub fn restore(workspace: &Path, packages: &Packages, mode: Mode) -> Result<(), String> {
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();
    let name = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
    let version = manifest.get("version").and_then(Value::as_str).unwrap_or("1.0.0+no-version-set");
    let autoload = autoload(&manifest);
    let cache = mago_sharp_lean::cache_root(&crate::config::process_environment())
        .map_err(|error| format!("sharp can't find its cache folder: {error}."))?
        .join("packages");
    let request = request(name, packages, platform(&cache)?)?;
    let sources = packages
        .dependencies
        .iter()
        .filter_map(|dependency| {
            let (address, folder) = match &dependency.from {
                Origin::Channel { .. } => return None,
                Origin::Git(address) | Origin::Archive(address) => (address.clone(), None),
                Origin::Folder { path, editable } => (path.clone(), Some(*editable)),
            };

            Some(Source { name: dependency.name.clone(), address, folder })
        })
        .collect();
    let channels = channels(packages, DateTime::<Utc>::from(SystemTime::now()))?;
    let project = Project { folder: workspace, root: Root { name, version, autoload: &autoload }, request, sources };
    let restored = project
        .restore(mode, &Store::new(cache.join("files")), || {
            channels
                .into_iter()
                .map(|(name, address, cutoff)| {
                    let registry = Registry::open(&address, cache.join("registry"), None)?;

                    Ok(Channel { name, registry, cutoff })
                })
                .collect()
        })
        .map_err(|error| error.to_string())?;

    let counted = |count: usize| format!("{count} package{}", if count == 1 { "" } else { "s" });
    if let Some(locked) = restored.locked {
        println!("Locked {} in sharp.lock.", counted(locked));
    }
    println!("Installed {}.", counted(restored.installed));

    Ok(())
}

/// Where the project's own classes are, its tests' among them.
fn autoload(manifest: &Value) -> Value {
    let mut autoload = manifest.get("autoload").and_then(Value::as_object).cloned().unwrap_or_default();
    let tests = manifest.pointer("/autoload-dev/psr-4").and_then(Value::as_object);
    if let Some(tests) = tests {
        let psr4 = autoload.entry("psr-4").or_insert_with(|| Value::Object(Map::new()));
        if let Some(psr4) = psr4.as_object_mut() {
            psr4.extend(tests.clone());
        }
    }

    Value::Object(autoload)
}

fn request(project: &str, packages: &Packages, platform: Vec<(String, Version)>) -> Result<Request, String> {
    let requires = packages
        .dependencies
        .iter()
        .map(|dependency| {
            let (range, channel) = match &dependency.from {
                Origin::Channel { range, channel } => (range.clone(), channel.clone()),
                _ => ("*".to_owned(), None),
            };

            Listed { name: dependency.name.clone(), range, channel, feature: dependency.feature.clone() }
        })
        .collect();

    Ok(Request {
        project: project.to_owned(),
        requires,
        constraints: packages.constraints.clone(),
        overrides: packages.overrides.clone(),
        platform,
        ignored_advisories: packages.ignored_advisories.clone(),
        prerelease: match packages.prerelease_mode.as_deref() {
            Some("disallow") => Prerelease::Disallow,
            Some("allow") => Prerelease::Allow,
            Some("if-necessary") => Prerelease::IfNecessary,
            Some("explicit") => Prerelease::Explicit,
            _ => Prerelease::IfNecessaryOrExplicit,
        },
        strategy: match packages.solve_strategy.as_deref() {
            Some("lowest") => Strategy::Lowest,
            Some("lowest-direct") => Strategy::LowestDirect,
            _ => Strategy::Highest,
        },
        priority: match packages.channel_priority.as_deref() {
            Some("flexible") => Priority::Flexible,
            Some("disabled") => Priority::Disabled,
            _ => Priority::Strict,
        },
        ..Request::default()
    })
}

/// Each registry's name, its address and what it holds back.
fn channels(packages: &Packages, now: DateTime<Utc>) -> Result<Vec<(String, String, Option<Cutoff>)>, String> {
    let pinned = packages.dependencies.iter().filter_map(|dependency| match &dependency.from {
        Origin::Channel { channel, .. } => channel.as_ref(),
        _ => None,
    });
    let mut listed: Vec<(String, Option<Option<String>>)> =
        packages.channels.iter().map(|channel| (channel.name.clone(), channel.exclude_newer.clone())).collect();
    // A package pinned to a registry the list leaves out is still read from it.
    for name in pinned {
        if !listed.iter().any(|(listed, _)| listed == name) {
            listed.push((name.clone(), None));
        }
    }

    listed
        .into_iter()
        .map(|(name, own)| {
            let address = if name == "packagist" { PACKAGIST.to_owned() } else { name.clone() };
            let written = own.unwrap_or_else(|| packages.exclude_newer.clone());
            let cutoff = written.map(|written| cutoff(&written, now)).transpose()?;

            Ok((name, address, cutoff))
        })
        .collect()
}

/// What `exclude-newer` holds back: an age, as `7d`, or everything after a date, as `2026-12-01`.
fn cutoff(written: &str, now: DateTime<Utc>) -> Result<Cutoff, String> {
    let age = written.char_indices().last().and_then(|(at, unit)| {
        let count: i64 = written[..at].parse().ok()?;
        match unit {
            'h' => TimeDelta::try_hours(count),
            'd' => TimeDelta::try_days(count),
            'w' => TimeDelta::try_weeks(count),
            _ => None,
        }
    });
    if let Some(age) = age {
        return Ok(Cutoff::Age { age, now });
    }

    NaiveDate::parse_from_str(written, "%Y-%m-%d")
        .ok()
        .and_then(|date| date.and_hms_opt(23, 59, 59))
        .map(|end| Cutoff::Date(end.and_utc()))
        .ok_or_else(|| format!("sharp.toml's exclude-newer \"{written}\" is not an age, as \"7d\", or a date."))
}

/// The engine's version and extensions, which every package's requirements of them are met by.
fn platform(cache: &Path) -> Result<Vec<(String, Version)>, String> {
    let install = Install::find()?;
    let script: PathBuf = cache.join("platform.php");
    std::fs::create_dir_all(cache)
        .and_then(|()| std::fs::write(&script, PLATFORM))
        .map_err(|error| format!("sharp can't write {}: {error}.", script.display()))?;
    let failed = |cause: String| format!("sharp can't ask its engine for its version: {cause}.");
    let ran =
        mago_database::process::output(install.program().arg(&script)).map_err(|error| failed(error.to_string()))?;
    let answer: Map<String, Value> = serde_json::from_slice(&ran.stdout).map_err(|error| failed(error.to_string()))?;
    let engine = answer.get("php").and_then(Value::as_str).and_then(Version::parse);
    let engine = engine.ok_or_else(|| failed("it names no php version".to_owned()))?;

    Ok(answer
        .into_iter()
        .map(|(name, version)| {
            // An extension whose version is no version is there all the same.
            let version = version.as_str().and_then(Version::parse).unwrap_or_else(|| engine.clone());

            (name, version)
        })
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use mago_database::project::packages;

    use std::time::SystemTime;

    use super::*;

    const WORKSPACE: &str = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n";

    #[test]
    fn each_line_that_picks_versions_reaches_the_solver() {
        let text = format!(
            "{WORKSPACE}channel-priority = \"disabled\"\nexclude-newer = \"7d\"\nprerelease-mode = \"allow\"\n\
             solve-strategy = \"lowest\"\n[dependencies]\n\"a/b\" = {{ version = \"^1\", channel = \"https://r.test\" }}\n"
        );
        let read = packages(&text).unwrap().unwrap();

        let request = request("acme/shop", &read, Vec::new()).unwrap();
        let channels = channels(&read, DateTime::<Utc>::from(SystemTime::UNIX_EPOCH)).unwrap();

        assert_eq!(request.priority, Priority::Disabled);
        assert_eq!(request.prerelease, Prerelease::Allow);
        assert_eq!(request.strategy, Strategy::Lowest);
        assert_eq!(request.requires[0].channel.as_deref(), Some("https://r.test"));
        assert_eq!(
            channels.iter().map(|(_, address, _)| address.as_str()).collect::<Vec<_>>(),
            [PACKAGIST, "https://r.test"]
        );
        assert!(matches!(channels[0].2, Some(Cutoff::Age { age, .. }) if age == TimeDelta::days(7)));
        assert!(matches!(cutoff("2026-12-01", DateTime::<Utc>::from(SystemTime::UNIX_EPOCH)), Ok(Cutoff::Date(_))));
        assert_eq!(
            cutoff("soon", DateTime::<Utc>::from(SystemTime::UNIX_EPOCH)).unwrap_err(),
            "sharp.toml's exclude-newer \"soon\" is not an age, as \"7d\", or a date."
        );
    }
}
