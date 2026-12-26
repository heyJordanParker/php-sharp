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
use mago_database::project::listed_packages;
use mago_database::project::read_packages;
use mago_database::project::read_sharp_toml;
use mago_database::workspace::Member;
use mago_database::workspace::Scope;
use mago_database::workspace::Workspace;
use mago_database::workspace::normalized;
use mago_database::workspace::relative;
use mago_packages::install::Store;
use mago_packages::lock::Lock;
use mago_packages::login::Logins;
use mago_packages::npm;
use mago_packages::npm::BunRelease;
use mago_packages::npm::Npm;
use mago_packages::restore::LOCK;
use mago_packages::restore::Mode;
use mago_packages::restore::Project;
use mago_packages::restore::RestoreError;
use mago_packages::restore::Restored;
use mago_packages::restore::Source;
use mago_packages::restore::Update;
use mago_packages::restore::WorkspaceRestored;
use mago_packages::restore::restore_workspace;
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
use mago_packages::vendor::mirror;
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

/// The folder of each neighbor the member in `folder` uses, and the copy of it in `vendor/`.
///
/// Empty for any other folder.
///
/// # Errors
///
/// As [`restore`].
pub fn neighbors(folder: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let (found, index) = match mago_database::workspace::find(folder)? {
        Some(Scope::Member(found, index)) => (found, index),
        Some(Scope::Alone(project)) => return outside_folders(&project),
        _ => return Ok(Vec::new()),
    };
    let Some(member) = found.members.get(index) else {
        return Ok(Vec::new());
    };
    let taken = Taken::by(&found, index, &member_packages(&found, member)?)?;

    Ok(taken
        .sources
        .into_iter()
        .filter_map(|source| {
            let from = normalized(&member.folder.join(&source.address));
            let copied = taken.neighbors.contains(&source.name)
                || (source.folder == Some(false) && !from.starts_with(normalized(&member.folder)) && from.is_dir());

            copied.then(|| (from, member.folder.join("vendor").join(&source.name)))
        })
        .collect())
}

/// The `path` folders outside the project in `project` that `vendor/` holds a copy of, each with its copy.
fn outside_folders(project: &Path) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let Some(packages) = mago_database::project::read_packages(project)? else {
        return Ok(Vec::new());
    };

    Ok(packages
        .dependencies
        .iter()
        .filter_map(|dependency| match &dependency.from {
            Origin::Folder { path, editable: false } => {
                let from = normalized(&project.join(path));
                let outside = !from.starts_with(normalized(project)) && from.is_dir();

                outside.then(|| (from, project.join("vendor").join(&dependency.name)))
            }
            _ => None,
        })
        .collect())
}

/// Brings the copy of each neighbor in `vendor/` up to date, so a build reads what the neighbor holds now.
///
/// # Errors
///
/// As [`restore`], and when a file can't be copied.
pub fn refresh_neighbors(folder: &Path) -> Result<(), String> {
    for (neighbor, copy) in neighbors(folder)? {
        if copy.is_dir() {
            mirror(&neighbor, &copy).map_err(|error| error.to_string())?;
        }
    }

    Ok(())
}

/// Restores every member of the workspace `found`, or the member at `index` and those it uses.
///
/// # Errors
///
/// As [`restore`].
pub fn restore_members(found: &Workspace, index: Option<usize>, mode: Mode) -> Result<(), String> {
    let restored = match index.and_then(|at| Some((at, found.members.get(at)?))) {
        Some((at, member)) => {
            let packages = member_packages(found, member)?;
            restored_workspace(found, Some((at, &packages, Update::Nothing)), mode, &Update::Nothing, false)?
        }
        None => restored_workspace(found, None, mode, &Update::Nothing, false)?,
    };
    report(&Report::Many(restored));

    Ok(())
}

/// Runs `ours` on a project whose packages `sharp.toml` lists, and Composer with `composers` on any other, and exits
/// as whichever ran did.
pub fn run(workspace: &Path, composers: &[&str], ours: impl FnOnce() -> Result<(), String>) -> ExitCode {
    let composers_own = scope(workspace).and_then(|scope| match scope {
        Scope::Alone(_) => is_composers(workspace),
        _ => Ok(false),
    });
    let done = match composers_own {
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
    let (listed, locked) = match scope(workspace)? {
        Scope::Alone(_) => (read_packages(workspace)?, workspace.join(LOCK).is_file()),
        Scope::Root(found) | Scope::Member(found, _) => (Some(listed(workspace)?), found.root.join(LOCK).is_file()),
    };
    match listed {
        Some(listed) if locked => {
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
    refuse_at_the_root(workspace)?;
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
            let lock = lock(workspace)?;
            let locked = lock.packages.iter().find(|package| package.name == name);
            caret(&locked.ok_or_else(|| format!("{name} is no package to add."))?.version)
        }
    };
    let file = edit(workspace, feature, |document| {
        let table = match feature {
            None => table(document.as_table_mut(), "dependencies")?,
            Some(feature) => table(table(table(document.as_table_mut(), "feature")?, feature)?, "dependencies")?,
        };
        table.insert(name, toml_edit::value(range.as_str()));

        Ok(())
    })?;
    println!("Added {name} {range} to {file}.");
    report(&restored);

    Ok(())
}

/// Lists the npm package `name` in `sharp.toml`, in `feature`'s table when one is named, and installs it. With no
/// range asked, the one written is the newest version's.
///
/// # Errors
///
/// As [`add`].
pub fn add_npm(workspace: &Path, name: &str, range: Option<&str>, feature: Option<&str>) -> Result<(), String> {
    added_npm(workspace, name, range, feature, None)
}

/// [`add_npm`], for a package that is added because it draws the components of `draws`.
fn added_npm(
    workspace: &Path,
    name: &str,
    range: Option<&str>,
    feature: Option<&str>,
    draws: Option<&str>,
) -> Result<(), String> {
    refuse_at_the_root(workspace)?;
    if matches!(scope(workspace)?, Scope::Alone(_)) && is_composers(workspace)? {
        return Err("sharp.toml lists a project's npm packages. Run `sharp init` first.".to_owned());
    }
    let taking = |range: &str| -> Result<Packages, String> {
        let mut listed = listed(workspace)?;
        listed.dependencies.retain(|one| one.name != name || one.feature.as_deref() != feature);
        listed.dependencies.push(PackageDependency {
            name: name.to_owned(),
            feature: feature.map(str::to_owned),
            from: Origin::Npm(range.to_owned()),
        });

        Ok(listed)
    };
    let asked = range.unwrap_or("latest");
    let mut restored_as_asked = restored(workspace, &taking(asked)?, Mode::Update, Update::Nothing, false)?;
    let installed = installed_npm(workspace, name)?;
    let range = match range {
        Some(range) => range.to_owned(),
        None => {
            let range = major_caret(&installed);
            restored_as_asked = restored(workspace, &taking(&range)?, Mode::Update, Update::Nothing, false)?;

            range
        }
    };
    let file = edit(workspace, feature, |document| {
        let table = match feature {
            None => table(document.as_table_mut(), "dependencies")?,
            Some(feature) => table(table(table(document.as_table_mut(), "feature")?, feature)?, "dependencies")?,
        };
        let mut entry = toml_edit::InlineTable::new();
        entry.insert("npm", range.as_str().into());
        table.insert(name, toml_edit::value(entry));

        Ok(())
    })?;
    match draws {
        None => println!("Added {name} {range} to {file}."),
        Some(drawn) => println!("Added {name} {range} to {file}, which draws {drawn}."),
    }
    report(&restored_as_asked);
    if let Some(style) = stylesheet(name, &npm::manifest(workspace, name).map_err(|error| error.to_string())?) {
        println!("Its stylesheet goes in app/Web.css: @import \"{style}\";");
    }
    let listed = listed(workspace)?;
    let bun = npm(&listed, &cache()?);
    for integration in bun.integrations(workspace, name).map_err(|error| error.to_string())? {
        if !bun.dependencies.contains_key(&integration) {
            added_npm(workspace, &integration, None, feature, Some(name))?;
        }
    }

    Ok(())
}

/// The stylesheet the npm package `name` exports, as an `@import` names it: the shortest of its names for one.
fn stylesheet(name: &str, manifest: &Value) -> Option<String> {
    let exported = manifest.get("exports").and_then(Value::as_object).into_iter().flatten();

    exported
        .filter_map(|(path, _)| path.strip_prefix("./"))
        .filter(|path| path.ends_with(".css") && !path.ends_with(".module.css"))
        .min_by_key(|path| (path.len(), *path))
        .map(|path| format!("{name}/{path}"))
}

/// The version of the npm package `name` that the project in `workspace` holds.
fn installed_npm(workspace: &Path, name: &str) -> Result<String, String> {
    let manifest = npm::manifest(workspace, name).map_err(|error| error.to_string())?;

    Ok(manifest.get("version").and_then(Value::as_str).unwrap_or_default().to_owned())
}

/// The range that takes `version` and each later one of its major, as npm numbers them: `^9` of `9.4.1`.
fn major_caret(version: &str) -> String {
    match version.split_once('.') {
        Some((major, _)) if major != "0" && major.parse::<u64>().is_ok() => format!("^{major}"),
        _ => format!("^{version}"),
    }
}

/// Takes the package `name` out of `sharp.toml`, from `feature`'s table when one is named, and out of the project.
///
/// # Errors
///
/// With what `sharp` prints when the file lists no such package, or the rest can't be installed.
pub fn remove(workspace: &Path, name: &str, feature: Option<&str>) -> Result<(), String> {
    refuse_at_the_root(workspace)?;
    let mut listed = listed(workspace)?;
    let before = listed.dependencies.len();
    listed.dependencies.retain(|one| one.name != name || one.feature.as_deref() != feature);
    if listed.dependencies.len() == before {
        return Err(format!("sharp.toml has no package \"{name}\"."));
    }
    let restored = restored(workspace, &listed, Mode::Update, Update::Nothing, false)?;
    let file = edit(workspace, feature, |document| {
        let table = match feature {
            None => table(document.as_table_mut(), "dependencies")?,
            Some(feature) => table(table(table(document.as_table_mut(), "feature")?, feature)?, "dependencies")?,
        };
        table.remove(name);

        Ok(())
    })?;
    println!("Removed {name} from {file}.");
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
    match scope(workspace)? {
        Scope::Alone(_) => report(&restored(workspace, &listed, Mode::Update, update, false)?),
        // An update in a member is the whole lock's, as at the root.
        Scope::Root(found) | Scope::Member(found, _) => {
            report(&Report::Many(restored_workspace(&found, None, Mode::Update, &update, false)?));
        }
    }

    Ok(())
}

/// Prints why the locked package `name` is installed.
///
/// # Errors
///
/// With what `sharp` prints when the project has no lock, or the lock no such package.
pub fn why_installed(workspace: &Path, name: &str) -> Result<(), String> {
    // At the root, each member's chains, from its own part of the lock.
    let folders: Vec<PathBuf> = match scope(workspace)? {
        Scope::Root(found) => found.members.into_iter().map(|member| member.folder).collect(),
        _ => vec![workspace.to_path_buf()],
    };
    let mut lines: Vec<String> = Vec::new();
    for folder in &folders {
        let listed = listed(folder)?;
        let manifest = read_sharp_toml(folder)?.unwrap_or_default();
        let project = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
        let found = why(project, &request(project, &listed, Vec::new())?.requires, &lock(folder)?, name);
        for line in found.into_iter().flatten() {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }
    if lines.is_empty() {
        return Err(format!("{LOCK} has no package \"{name}\"."));
    }
    for line in lines {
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
    if listed(workspace)?.dependencies.is_empty() {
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
    let project = project_name(workspace)?;
    let project = project.as_str();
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
    let (folder, member) = match scope(workspace)? {
        Scope::Alone(_) => (workspace.to_path_buf(), None),
        Scope::Root(found) => (found.root, None),
        Scope::Member(found, index) => (found.root, found.members.into_iter().nth(index).map(|member| member.path)),
    };
    let path = folder.join(LOCK);
    let text = std::fs::read_to_string(&path).map_err(|_| RestoreError::Missing.to_string())?;
    let lock = Lock::parse(&text)?;

    match member {
        Some(path) => lock.environment(&path).ok_or_else(|| RestoreError::Behind.to_string()),
        None => Ok(lock),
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
    match scope(workspace)? {
        Scope::Alone(_) => match read_packages(workspace)? {
            Some(listed) => Ok(listed),
            None => no_packages(),
        },
        Scope::Root(found) => {
            let mut all = root_packages(&found)?;
            for member in &found.members {
                all.dependencies.extend(member_packages(&found, member)?.dependencies);
            }

            Ok(all)
        }
        Scope::Member(found, index) => {
            member_packages(&found, found.members.get(index).ok_or_else(|| "no such member".to_owned())?)
        }
    }
}

fn no_packages() -> Result<Packages, String> {
    mago_database::project::packages("[dependencies]\n")?.ok_or_else(|| "sharp.toml lists no package.".to_owned())
}

/// What the root's `sharp.toml` says about packages, for every member.
fn root_packages(found: &Workspace) -> Result<Packages, String> {
    match listed_packages(&found.settings.table)? {
        Some(listed) => Ok(listed),
        None => no_packages(),
    }
}

/// The packages `member` lists, picked as the root says.
fn member_packages(found: &Workspace, member: &Member) -> Result<Packages, String> {
    let mut packages = root_packages(found)?;
    packages.dependencies = listed_packages(&member.settings.table)?.map(|own| own.dependencies).unwrap_or_default();

    Ok(packages)
}

/// Where the packages of the project at `folder` are locked.
fn scope(folder: &Path) -> Result<Scope, String> {
    Ok(mago_database::workspace::find(folder)?.unwrap_or_else(|| Scope::Alone(folder.to_path_buf())))
}

fn project_name(folder: &Path) -> Result<String, String> {
    if let Scope::Root(found) = scope(folder)? {
        let workspace = found.settings.table.get("workspace").and_then(|table| table.get("name"));

        return Ok(workspace.and_then(|name| name.as_str()).unwrap_or_default().to_owned());
    }
    let manifest = read_sharp_toml(folder)?.unwrap_or_default();

    Ok(manifest.get("name").and_then(Value::as_str).unwrap_or_default().to_owned())
}

fn refuse_at_the_root(folder: &Path) -> Result<(), String> {
    if let Scope::Root(found) = scope(folder)? {
        let members = found.members.iter().map(|member| member.path.as_str()).collect::<Vec<_>>().join(", ");

        return Err(format!("the workspace's root holds no app. Run this in a member: {members}."));
    }

    Ok(())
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
/// Changes the file that holds the project's dependencies table of `feature`, `sharp.toml` or one it includes, and
/// gives that file's name.
fn edit(
    workspace: &Path,
    feature: Option<&str>,
    change: impl FnOnce(&mut DocumentMut) -> Result<(), String>,
) -> Result<String, String> {
    let read = |path: &Path| -> Result<DocumentMut, String> {
        let name = relative(workspace, path);
        let text = std::fs::read_to_string(path).map_err(|error| format!("sharp can't read {name}: {error}."))?;

        text.parse().map_err(|error| format!("Failed to parse {name}: {error}"))
    };
    let holds = |document: &DocumentMut| match feature {
        None => document.get("dependencies").is_some(),
        Some(feature) => document
            .get("feature")
            .and_then(|features| features.get(feature))
            .is_some_and(|feature| feature.get("dependencies").is_some()),
    };
    let mut path = workspace.join(FILE);
    for file in mago_database::workspace::settings(workspace)?.map(|settings| settings.files).unwrap_or_default() {
        if holds(&read(&file)?) {
            path = file;
            break;
        }
    }
    let mut document = read(&path)?;
    change(&mut document)?;
    let name = relative(workspace, &path);
    std::fs::write(&path, document.to_string()).map_err(|error| format!("sharp can't write {name}: {error}."))?;

    Ok(name)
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

/// What a restore did, of one project or of a workspace.
enum Report {
    One(Restored),
    Many(WorkspaceRestored),
}

fn counted(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

fn report(report: &Report) {
    let restored = match report {
        Report::One(restored) => {
            if let Some(locked) = restored.locked {
                println!("Locked {} in sharp.lock.", counted(locked, "package"));
            }
            println!("Installed {}.", counted(restored.installed, "package"));

            return;
        }
        Report::Many(restored) => restored,
    };
    for path in &restored.joined {
        println!("{path}: its sharp.lock moved into the root's.");
    }
    for (path, name, old, new) in &restored.moved {
        println!("{path}: {name} moved from {old} to {new}.");
    }
    if let Some(locked) = restored.locked {
        let projects = counted(restored.projects, "project");
        println!("Locked {} in sharp.lock for {projects}.", counted(locked, "package"));
    }
    for (path, installed) in &restored.installed {
        println!("{path}: installed {}.", counted(*installed, "package"));
    }
    for (name, held) in &restored.differ {
        let held: Vec<String> = held.iter().map(|(version, path)| format!("{version} in {path}")).collect();
        println!("note: {name} is {}.", held.join(" and "));
    }
}

fn restored(
    workspace: &Path,
    packages: &Packages,
    mode: Mode,
    update: Update,
    production: bool,
) -> Result<Report, String> {
    match scope(workspace)? {
        Scope::Alone(_) => {}
        Scope::Root(found) => {
            return restored_workspace(&found, None, mode, &update, production).map(Report::Many);
        }
        Scope::Member(found, index) => {
            let own = Some((index, packages, update));

            return restored_workspace(&found, own, mode, &Update::Nothing, production).map(Report::Many);
        }
    }
    let manifest = read_sharp_toml(workspace)?.unwrap_or_default();
    let name = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
    let version = manifest.get("version").and_then(Value::as_str).unwrap_or("1.0.0+no-version-set");
    let autoload = autoload(&manifest);
    let cache = cache()?;
    let request = request(name, packages, platform(&cache)?)?;
    let sources = packages.dependencies.iter().filter_map(source).collect();
    let channels = channels(packages, DateTime::<Utc>::from(SystemTime::now()))?;
    let logins = logins(name);
    let project = Project {
        folder: workspace,
        root: Root { name, version, autoload: &autoload },
        request,
        sources,
        neighbors: Vec::new(),
        update,
        production,
        npm: npm(packages, &cache),
    };
    project
        .restore(mode, &Store::new(cache.join("files")).logged_in(logins.clone()), || open(channels, &cache, &logins))
        .map(Report::One)
        .map_err(|error| error.to_string())
}

/// What the project takes from npm.
fn npm(packages: &Packages, cache: &Path) -> Npm {
    let dependencies = packages
        .dependencies
        .iter()
        .filter_map(|dependency| match &dependency.from {
            Origin::Npm(range) => Some((dependency.name.clone(), range.clone())),
            _ => None,
        })
        .collect();

    Npm { dependencies, bun: BunRelease::pinned(), cache: cache.to_path_buf() }
}

/// The source of a package the project takes from git, a folder or an archive.
fn source(dependency: &PackageDependency) -> Option<Source> {
    let (address, folder) = match &dependency.from {
        Origin::Channel { .. } | Origin::Npm(_) => return None,
        Origin::Git(address) | Origin::Archive(address) => (address.clone(), None),
        Origin::Folder { path, editable } => (path.clone(), Some(*editable)),
    };

    Some(Source { name: dependency.name.clone(), address, folder })
}

/// What a member takes from git, folders and archives, its neighbors' own among them.
#[derive(Default)]
struct Taken {
    sources: Vec<Source>,
    /// The names of those that are members of the workspace.
    neighbors: Vec<String>,
    /// The indices of the members it uses.
    used: Vec<usize>,
    /// The members on the way to the one being read, which tells a circle.
    chain: Vec<usize>,
}

impl Taken {
    fn by(found: &Workspace, index: usize, own: &Packages) -> Result<Self, String> {
        let mut taken = Self { chain: vec![index], ..Self::default() };
        if let Some(member) = found.members.get(index) {
            taken.read(found, &member.folder, &member.folder, own)?;
        }

        Ok(taken)
    }

    /// Adds what the project in `from` lists, read for the member in `app`.
    fn read(&mut self, found: &Workspace, app: &Path, from: &Path, packages: &Packages) -> Result<(), String> {
        let nested = from != app;
        for dependency in &packages.dependencies {
            // A neighbor's features are its own tests'.
            if nested && dependency.feature.is_some() {
                continue;
            }
            let Some(mut source) = source(dependency) else {
                continue;
            };
            let at = source.folder.map(|_| normalized(&from.join(&source.address)));
            let neighbor = at.as_ref().and_then(|at| found.members.iter().position(|member| member.folder == *at));
            if let Some(at) = &at
                && nested
            {
                source.address = relative(app, at);
            }
            if let Some(neighbor) = neighbor {
                if let Some(start) = self.chain.iter().position(|step| *step == neighbor) {
                    let circle: Vec<&str> = self
                        .chain
                        .iter()
                        .skip(start)
                        .chain([&neighbor])
                        .filter_map(|step| found.members.get(*step).map(|member| member.path.as_str()))
                        .collect();

                    return Err(format!("members use each other in a circle: {}.", circle.join(", ")));
                }
                self.neighbors.push(source.name.clone());
            }
            if !self.sources.iter().any(|other| other.name == source.name) {
                self.sources.push(source);
            }
            let Some((neighbor, member)) = neighbor.and_then(|at| Some((at, found.members.get(at)?))) else {
                continue;
            };
            if !self.used.contains(&neighbor) {
                self.used.push(neighbor);
            }
            self.chain.push(neighbor);
            let own = member_packages(found, member)?;
            self.read(found, app, &member.folder, &own)?;
            self.chain.pop();
        }

        Ok(())
    }
}

/// Restores the workspace `found`. `own` is the member the command runs in, with what it asks now and which of its
/// versions to let go of, and `everyone` which the other members let go of.
fn restored_workspace(
    found: &Workspace,
    own: Option<(usize, &Packages, Update)>,
    mode: Mode,
    everyone: &Update,
    production: bool,
) -> Result<WorkspaceRestored, String> {
    let cache = cache()?;
    let platform = platform(&cache)?;
    let mut asked = root_packages(found)?;
    let mut manifests = Vec::new();
    let mut projects = Vec::new();
    let mut installs: Vec<usize> = Vec::new();
    for (index, member) in found.members.iter().enumerate() {
        let (packages, update) = match &own {
            Some((at, packages, update)) if *at == index => ((*packages).clone(), update.clone()),
            _ => (member_packages(found, member)?, everyone.clone()),
        };
        let manifest = read_sharp_toml(&member.folder)?.unwrap_or_default();
        let autoload = autoload(&manifest);
        let Taken { sources, neighbors, used, .. } = Taken::by(found, index, &packages)?;
        if own.as_ref().is_none_or(|(at, ..)| *at == index) {
            installs.push(index);
            installs.extend(used);
        }
        asked.dependencies.extend(packages.dependencies.iter().cloned());
        manifests.push((manifest, autoload));
        projects.push((packages, sources, neighbors, update));
    }
    let channels = channels(&asked, DateTime::<Utc>::from(SystemTime::now()))?;
    let name = found.settings.table.get("workspace").and_then(|table| table.get("name"));
    let logins = logins(name.and_then(|name| name.as_str()).unwrap_or_default());

    let mut members = Vec::new();
    for (index, ((member, (manifest, autoload)), (packages, sources, neighbors, update))) in
        found.members.iter().zip(&manifests).zip(projects).enumerate()
    {
        let name = manifest.get("name").and_then(Value::as_str).unwrap_or_default();
        let version = manifest.get("version").and_then(Value::as_str).unwrap_or("1.0.0+no-version-set");
        members.push(mago_packages::restore::Member {
            path: member.path.clone(),
            installs: installs.contains(&index),
            project: Project {
                folder: &member.folder,
                root: Root { name, version, autoload },
                request: request(name, &packages, platform.clone())?,
                sources,
                neighbors,
                update,
                production,
                npm: npm(&packages, &cache),
            },
        });
    }
    for path in &found.skipped {
        println!("{path}: its composer.json lists its packages, so sharp leaves it as it is.");
    }

    let store = Store::new(cache.join("files")).logged_in(logins.clone());
    restore_workspace(&found.root, &members, mode, &store, || open(channels, &cache, &logins))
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
        .filter(|dependency| !matches!(dependency.from, Origin::Npm(_)))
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
    fn the_stylesheet_a_package_exports_is_named_once() {
        let manifest = serde_json::json!({"exports": {
            ".": "./a.js", "./src/style.css": "./s.css", "./style.css": "./s.css", "./a.module.css": "./m",
        }});

        assert_eq!(stylesheet("react-day-picker", &manifest).as_deref(), Some("react-day-picker/style.css"));
    }

    #[test]
    fn an_added_npm_package_is_written_with_the_range_of_its_newest_major() {
        for (version, range) in [("9.4.1", "^9"), ("0.34.2", "^0.34.2"), ("19.0.0-rc.1", "^19")] {
            assert_eq!(major_caret(version), range);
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
