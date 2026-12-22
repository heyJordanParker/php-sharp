//! `sharp restore` of a project whose `sharp.toml` lists its packages: it hands what the file says, and what the engine
//! is, to `mago-packages`.

use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use chrono::DateTime;
use chrono::NaiveDate;
use chrono::TimeDelta;
use chrono::Utc;
use mago_database::project::FILE;
use mago_database::project::From as Origin;
use mago_database::project::PackageDependency;
use mago_database::project::Packages;
use mago_database::project::read_packages;
use mago_database::project::read_sharp_toml;
use mago_packages::install::Store;
use mago_packages::lock::Lock;
use mago_packages::login::Logins;
use mago_packages::restore::LOCK;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::Restored;
use mago_packages::restore::Source;
use mago_packages::restore::Update;
use mago_packages::solve::Channel;
use mago_packages::solve::Cutoff;
use mago_packages::solve::Listed;
use mago_packages::solve::Prerelease;
use mago_packages::solve::Priority;
use mago_packages::solve::Request;
use mago_packages::solve::Strategy;
use mago_packages::solve::solve;
use mago_packages::source::PACKAGIST;
use mago_packages::source::Registry;
use mago_packages::vendor::Root;
use mago_packages::version::Version;
use mago_packages::why::why;
use serde_json::Map;
use serde_json::Value;
use toml_edit::DocumentMut;
use toml_edit::Item;
use toml_edit::Table;

use crate::commands::restore::Install;

/// Prints the engine's version and the version of each extension it has, named as packages require them.
const PLATFORM: &str = include_str!("platform.php");

/// Restores the project in `workspace`, whose `sharp.toml` says `packages`, and prints what it did.
///
/// # Errors
///
/// With what `sharp` prints when the project can't be restored.
pub fn restore(workspace: &Path, packages: &Packages, mode: Mode) -> Result<(), String> {
    report(&restored(workspace, packages, mode, Update::Nothing, false)?);

    Ok(())
}

/// Runs `ours` on a project whose packages `sharp.toml` lists, and Composer with `composers` on any other, and exits
/// as whichever ran did.
pub fn run(workspace: &Path, composers: &[&str], ours: impl FnOnce() -> Result<(), String>) -> ExitCode {
    let done = match is_composers(workspace) {
        Ok(true) => match Install::find() {
            Ok(install) => return install.composer(workspace, composers),
            Err(message) => Err(message),
        },
        Ok(false) => ours(),
        Err(message) => Err(message),
    };

    exit(done)
}

/// Exits as a command that did `done` does, with what it refused printed.
pub fn exit(done: Result<(), String>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            // `Install::find` words its own refusal as `sharp` prints it.
            eprintln!("error: {}", message.strip_prefix("error: ").unwrap_or(&message));

            ExitCode::FAILURE
        }
    }
}

/// Installs into `vendor/` what a published app loads: no package only a feature lists, and `InstalledVersions` then
/// reports no development install.
///
/// # Errors
///
/// With what `sharp` prints when the packages `sharp.lock` holds can't be installed.
pub fn leave_out_features(workspace: &Path) -> Result<(), String> {
    install_locked(workspace, true)
}

/// Puts `vendor/` back as `sharp restore` leaves it, after [`leave_out_features`].
///
/// # Errors
///
/// As [`leave_out_features`].
pub fn bring_back_features(workspace: &Path) -> Result<(), String> {
    install_locked(workspace, false)
}

/// Installs `sharp.lock` as it is, when the project has one, with or without what only a feature lists.
fn install_locked(workspace: &Path, production: bool) -> Result<(), String> {
    match read_packages(workspace)? {
        Some(listed) if workspace.join(LOCK).is_file() => {
            restored(workspace, &listed, Mode::Frozen, Update::Nothing, production)?;

            Ok(())
        }
        _ => Ok(()),
    }
}

/// Lists the package `name` in `sharp.toml`, in `feature`'s table when one is named, and installs it. With no range
/// asked, the one written is the newest version's.
///
/// # Errors
///
/// With what `sharp` prints when the package can't be installed, which leaves `sharp.toml` as it was.
pub fn add(workspace: &Path, name: &str, range: Option<&str>, feature: Option<&str>) -> Result<(), String> {
    let mut listed = listed(workspace)?;
    listed.dependencies.retain(|one| one.name != name || one.feature.as_deref() != feature);
    listed.dependencies.push(PackageDependency {
        name: name.to_owned(),
        feature: feature.map(str::to_owned),
        from: Origin::Channel { range: range.unwrap_or("*").to_owned(), channel: None },
    });
    // The newest version that fits, whatever an earlier lock held.
    let restored = restored(workspace, &listed, Mode::Update, Update::Only(vec![name.to_owned()]), false)?;
    let range = match range {
        Some(range) => range.to_owned(),
        None => {
            let path = workspace.join(LOCK);
            let text = std::fs::read_to_string(&path).map_err(|error| format!("sharp can't read {LOCK}: {error}."))?;
            let lock = Lock::parse(&text)?;
            let locked = lock.packages.iter().find(|package| package.name == name);
            caret(&locked.ok_or_else(|| format!("{name} is no package to add."))?.version)
        }
    };
    edit(workspace, |document| {
        let table = match feature {
            None => table(document.as_table_mut(), "dependencies")?,
            Some(feature) => table(table(table(document.as_table_mut(), "feature")?, feature)?, "dependencies")?,
        };
        table.insert(name, toml_edit::value(range.as_str()));

        Ok(())
    })?;
    println!("Added {name} {range} to sharp.toml.");
    report(&restored);

    Ok(())
}

/// Takes the package `name` out of `sharp.toml`, from `feature`'s table when one is named, and out of the project.
///
/// # Errors
///
/// With what `sharp` prints when the file lists no such package, or the rest can't be installed.
pub fn remove(workspace: &Path, name: &str, feature: Option<&str>) -> Result<(), String> {
    let mut listed = listed(workspace)?;
    let before = listed.dependencies.len();
    listed.dependencies.retain(|one| one.name != name || one.feature.as_deref() != feature);
    if listed.dependencies.len() == before {
        return Err(format!("sharp.toml has no package \"{name}\"."));
    }
    let restored = restored(workspace, &listed, Mode::Update, Update::Nothing, false)?;
    edit(workspace, |document| {
        let table = match feature {
            None => table(document.as_table_mut(), "dependencies")?,
            Some(feature) => table(table(table(document.as_table_mut(), "feature")?, feature)?, "dependencies")?,
        };
        table.remove(name);

        Ok(())
    })?;
    println!("Removed {name} from sharp.toml.");
    report(&restored);

    Ok(())
}

/// Locks the newest versions that fit, of the package `name` alone when one is named, and installs them.
///
/// # Errors
///
/// With what `sharp` prints when the project can't be restored.
pub fn update(workspace: &Path, name: Option<&str>) -> Result<(), String> {
    let listed = listed(workspace)?;
    let update = name.map_or(Update::Everything, |name| Update::Only(vec![name.to_owned()]));
    report(&restored(workspace, &listed, Mode::Update, update, false)?);

    Ok(())
}

/// Prints why the locked package `name` is installed.
///
/// # Errors
///
/// With what `sharp` prints when the project has no lock, or the lock no such package.
pub fn why_installed(workspace: &Path, name: &str) -> Result<(), String> {
    let listed = listed(workspace)?;
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();
    let project = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
    let lines = why(project, &request(project, &listed, Vec::new())?.requires, &lock(workspace)?, name);
    for line in lines.ok_or_else(|| format!("{LOCK} has no package \"{name}\"."))? {
        println!("{line}");
    }

    Ok(())
}

/// Prints each locked package with its version, and with `outdated` those behind, beside the newest version the
/// project's ranges allow and the newest there is.
///
/// # Errors
///
/// With what `sharp` prints when the project has no lock or a registry can't be read.
pub fn list(workspace: &Path, outdated: bool, vulnerable: bool) -> Result<(), String> {
    const NONE: &str = "sharp.toml has no packages.";
    if read_packages(workspace)?.is_some_and(|listed| listed.dependencies.is_empty()) {
        println!("{NONE}");

        return Ok(());
    }

    let lock = lock(workspace)?;
    if !outdated && !vulnerable {
        let rows = lock.packages.iter().map(|package| vec![package.name.clone(), package.version.clone()]);
        print_table(&["Package", "Locked"], rows.collect(), NONE);

        return Ok(());
    }

    let listed = listed(workspace)?;
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();
    let project = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
    let cache = cache()?;
    let channels = open(channels(&listed, DateTime::<Utc>::from(SystemTime::now()))?, &cache, &logins(project))
        .map_err(|error| error.to_string())?;
    let names: Vec<&str> = lock.packages.iter().map(|package| package.name.as_str()).collect();

    if vulnerable {
        let mut rows = Vec::new();
        for channel in &channels {
            let advised = channel.registry.advisories(&names).map_err(|error| error.to_string())?;
            for package in &lock.packages {
                let Some(version) = Version::parse(&package.version) else { continue };
                for advisory in advised.get(&package.name).into_iter().flatten() {
                    if advisory.affected.contains(&version) {
                        let severity = advisory.severity.clone().unwrap_or_else(|| "unknown".to_owned());
                        let named = advisory.link.as_ref().or(advisory.cve.as_ref()).unwrap_or(&advisory.id);
                        rows.push(vec![package.name.clone(), package.version.clone(), severity, named.clone()]);
                    }
                }
            }
        }
        rows.sort();
        rows.dedup();
        print_table(&["Package", "Locked", "Severity", "Advisory"], rows, "No package has a known advisory.");

        return Ok(());
    }

    // What a restore that keeps no locked version would pick.
    let allowed =
        solve(&request(project, &listed, platform(&cache)?)?, &channels).map_err(|error| error.to_string())?;
    let mut rows = Vec::new();
    for package in &lock.packages {
        let mut newest: Option<(Version, String)> = None;
        for channel in &channels {
            let releases = channel.registry.releases(&package.name, false).map_err(|error| error.to_string())?;
            for release in releases.into_iter().filter(|release| release.version.is_stable()) {
                if newest.as_ref().is_none_or(|(version, _)| *version < release.version) {
                    newest = Some((release.version, release.written));
                }
            }
        }
        let allowed = allowed.iter().find(|chosen| chosen.name == package.name);
        let allowed = allowed.map_or_else(|| package.version.clone(), |chosen| chosen.release.written.clone());
        let newest = newest.map_or_else(|| package.version.clone(), |(_, written)| written);
        if allowed != package.version || newest != package.version {
            rows.push(vec![package.name.clone(), package.version.clone(), allowed, newest]);
        }
    }
    print_table(&["Package", "Locked", "Allowed", "Newest"], rows, "Every package is at its newest version.");

    Ok(())
}

fn lock(workspace: &Path) -> Result<Lock, String> {
    match std::fs::read_to_string(workspace.join(LOCK)) {
        Ok(text) => Lock::parse(&text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(format!("this project has no {LOCK}. Run `sharp restore`, and commit it."))
        }
        Err(error) => Err(format!("sharp can't read {LOCK}: {error}.")),
    }
}

/// Prints `rows` under `heads`, each column as wide as what it holds, or `nothing` when there is no row.
fn print_table(heads: &[&str], rows: Vec<Vec<String>>, nothing: &str) {
    if rows.is_empty() {
        println!("{nothing}");

        return;
    }

    let mut widths: Vec<usize> = heads.iter().map(|head| head.len()).collect();
    for row in &rows {
        for (width, cell) in widths.iter_mut().zip(row) {
            *width = (*width).max(cell.len());
        }
    }
    let heads = heads.iter().map(|head| (*head).to_owned()).collect();
    for row in std::iter::once(heads).chain(rows) {
        let cells = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:width$}"));
        println!("{}", cells.collect::<Vec<_>>().join("  ").trim_end());
    }
}

fn cache() -> Result<PathBuf, String> {
    mago_sharp_lean::cache_root(&crate::config::process_environment())
        .map(|cache| cache.join("packages"))
        .map_err(|error| format!("sharp can't find its cache folder: {error}."))
}

/// The logins of the registries, read for the project called `project`.
fn logins(project: &str) -> Logins {
    let project = if project.is_empty() { "this project" } else { project };

    Logins::new(&crate::config::process_environment(), project).sent_as(crate::consts::VERSION)
}

fn open(
    channels: Vec<(String, String, Option<Cutoff>)>,
    cache: &Path,
    logins: &Logins,
) -> Result<Vec<Channel>, mago_packages::source::SourceError> {
    channels
        .into_iter()
        .map(|(name, address, cutoff)| {
            let registry = Registry::open(&address, cache.join("registry"), logins)?;

            Ok(Channel { name, registry, cutoff })
        })
        .collect()
}

/// Whether the project's packages are Composer's: its `composer.json` asks for some.
pub fn is_composers(workspace: &Path) -> Result<bool, String> {
    if read_sharp_toml(workspace)?.is_none() {
        return Ok(true);
    }
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();

    Ok(["require", "require-dev"].iter().any(|key| manifest.get(key).is_some()))
}

/// What `sharp.toml` says about packages, which for a file that says nothing is Packagist and no package.
fn listed(workspace: &Path) -> Result<Packages, String> {
    if let Some(listed) = read_packages(workspace)? {
        return Ok(listed);
    }

    mago_database::project::packages("[dependencies]\n")?.ok_or_else(|| "sharp.toml lists no package.".to_owned())
}

/// The range that takes `version` and each later one that keeps what it has: `^3.8` of `v3.8.1`.
fn caret(version: &str) -> String {
    let numbers = version.trim_start_matches(['v', 'V']).split('-').next().unwrap_or_default();
    let parts: Vec<&str> = numbers.split('.').collect();
    match parts.as_slice() {
        ["0", ..] if parts.iter().all(|part| part.parse::<u64>().is_ok()) => format!("^{numbers}"),
        [major, minor, ..] if major.parse::<u64>().is_ok() && minor.parse::<u64>().is_ok() => {
            format!("^{major}.{minor}")
        }
        _ => version.to_owned(),
    }
}

/// Changes `sharp.toml`, keeping its comments and its layout.
fn edit(workspace: &Path, change: impl FnOnce(&mut DocumentMut) -> Result<(), String>) -> Result<(), String> {
    let path = workspace.join(FILE);
    let text = std::fs::read_to_string(&path).map_err(|error| format!("sharp can't read {FILE}: {error}."))?;
    let mut document: DocumentMut = text.parse().map_err(|error| format!("Failed to parse {FILE}: {error}"))?;
    change(&mut document)?;

    std::fs::write(&path, document.to_string()).map_err(|error| format!("sharp can't write {FILE}: {error}."))
}

/// The table `name` inside `parent`, made when it is not there.
fn table<'parent>(parent: &'parent mut Table, name: &str) -> Result<&'parent mut Table, String> {
    let entry = parent.entry(name).or_insert_with(|| {
        let mut table = Table::new();
        // `[feature.test.dependencies]` alone, with no empty tables above it.
        table.set_implicit(name != "dependencies");

        Item::Table(table)
    });

    entry.as_table_mut().ok_or_else(|| format!("{FILE}'s {name} is a table."))
}

fn report(restored: &Restored) {
    let counted = |count: usize| format!("{count} package{}", if count == 1 { "" } else { "s" });
    if let Some(locked) = restored.locked {
        println!("Locked {} in sharp.lock.", counted(locked));
    }
    println!("Installed {}.", counted(restored.installed));
}

fn restored(
    workspace: &Path,
    packages: &Packages,
    mode: Mode,
    update: Update,
    production: bool,
) -> Result<Restored, String> {
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();
    let name = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
    let version = manifest.get("version").and_then(Value::as_str).unwrap_or("1.0.0+no-version-set");
    let autoload = autoload(&manifest);
    let cache = cache()?;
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
    let logins = logins(name);
    let project = Project {
        folder: workspace,
        root: Root { name, version, autoload: &autoload },
        request,
        sources,
        update,
        production,
    };
    project
        .restore(mode, &Store::new(cache.join("files")).logged_in(logins.clone()), || open(channels, &cache, &logins))
        .map_err(|error| error.to_string())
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
    fn an_added_package_is_written_with_the_range_of_its_newest_version() {
        for (version, range) in [
            ("v3.8.1", "^3.8"),
            ("3.0.2", "^3.0"),
            ("0.2.5", "^0.2.5"),
            ("2.0.0-beta1", "^2.0"),
            ("dev-main", "dev-main"),
        ] {
            assert_eq!(caret(version), range);
        }
    }

    #[test]
    fn each_line_that_picks_versions_reaches_the_solver() {
        let text = format!(
            "{WORKSPACE}channel-priority = \"disabled\"\nexclude-newer = \"7d\"\nprerelease-mode = \"allow\"\n\
             solve-strategy = \"lowest\"\n[dependencies]\n\"a/b\" = {{ version = \"^1\", channel = \"https://r.test\" }}\n\
             [constraints]\n\"a/c\" = \">=1\"\n[dependency-overrides]\n\"a/o\" = \"3.0.2\"\n\
             [advisories]\nignore = [\"CVE-1\"]\n"
        );
        let read = packages(&text).unwrap().unwrap();

        let request = request("acme/shop", &read, Vec::new()).unwrap();
        let channels = channels(&read, DateTime::<Utc>::from(SystemTime::UNIX_EPOCH)).unwrap();

        assert_eq!(request.priority, Priority::Disabled);
        assert_eq!(request.prerelease, Prerelease::Allow);
        assert_eq!(request.strategy, Strategy::Lowest);
        assert_eq!(request.requires[0].channel.as_deref(), Some("https://r.test"));
        assert_eq!(request.constraints, [("a/c".to_owned(), ">=1".to_owned())]);
        assert_eq!(request.overrides, [("a/o".to_owned(), "3.0.2".to_owned())]);
        assert_eq!(request.ignored_advisories, ["CVE-1"]);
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
