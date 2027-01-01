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
use mago_database::project::PLATFORMS;
use mago_database::project::PackageDependency;
use mago_database::project::Packages;
use mago_database::project::check_platform;
use mago_database::project::closeness;
use mago_database::project::listed_packages;
use mago_database::project::read_packages;
use mago_database::project::read_sharp_toml;
use mago_database::project::this_platform;
use mago_database::script::namespace_of;
use mago_database::workspace::Member;
use mago_database::workspace::Scope;
use mago_database::workspace::Workspace;
use mago_database::workspace::normalized;
use mago_database::workspace::relative;
use mago_packages::install::Store;
use mago_packages::lock::Lock;
use mago_packages::login::Logins;
use mago_packages::npm::BunRelease;
use mago_packages::npm::Npm;
use mago_packages::npm::latest;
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
    report(&restored(workspace, packages, mode, Update::Nothing, false, this_platform())?);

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
        .filter(|source| closeness(source.platform.as_deref(), this_platform()).is_some())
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
        .on(this_platform())
        .into_iter()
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
            let own = Some((at, &packages, Update::Nothing));
            restored_workspace(found, own, mode, &Update::Nothing, false, this_platform())?
        }
        None => restored_workspace(found, None, mode, &Update::Nothing, false, this_platform())?,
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

/// Installs into `vendor/` what a published app loads on `platform`: no package only a feature lists, and
/// `InstalledVersions` then reports no development install.
///
/// # Errors
///
/// With what `sharp` prints when the packages `sharp.lock` holds can't be installed.
pub fn leave_out_features(workspace: &Path, platform: &str) -> Result<(), String> {
    install_locked(workspace, true, platform)
}

/// Puts `vendor/` back as `sharp restore` leaves it, after [`leave_out_features`].
///
/// # Errors
///
/// As [`leave_out_features`].
pub fn bring_back_features(workspace: &Path) -> Result<(), String> {
    install_locked(workspace, false, this_platform())
}

/// Installs `sharp.lock` as it is, when the project has one, with or without what only a feature lists.
fn install_locked(workspace: &Path, production: bool, platform: &str) -> Result<(), String> {
    let (listed, locked) = match scope(workspace)? {
        Scope::Alone(_) => (read_packages(workspace)?, workspace.join(LOCK).is_file()),
        Scope::Root(found) | Scope::Member(found, _) => (Some(listed(workspace)?), found.root.join(LOCK).is_file()),
    };
    match listed {
        Some(listed) if locked => {
            restored(workspace, &listed, Mode::Frozen, Update::Nothing, production, platform)?;

            Ok(())
        }
        _ => Ok(()),
    }
}

/// Lists the package `name` in `sharp.toml`, in the table of `feature` and of `platform` when they are named, and
/// installs it. With no range asked, the one written is the newest version's.
///
/// # Errors
///
/// With what `sharp` prints when the package can't be installed, which leaves `sharp.toml` as it was.
pub fn add(
    workspace: &Path,
    name: &str,
    range: Option<&str>,
    feature: Option<&str>,
    platform: Option<&str>,
) -> Result<(), String> {
    refuse_at_the_root(workspace)?;
    platform.map_or(Ok(()), check_platform)?;
    let mut listed = listed(workspace)?;
    listed.dependencies.retain(|one| !is_entry(one, name, feature, platform));
    listed.dependencies.push(PackageDependency {
        name: name.to_owned(),
        feature: feature.map(str::to_owned),
        platform: platform.map(str::to_owned),
        from: Origin::Channel { range: range.unwrap_or("*").to_owned(), channel: None },
    });
    // The newest version that fits, whatever an earlier lock held.
    let only = Update::Only(vec![name.to_owned()]);
    let restored = restored(workspace, &listed, Mode::Update, only, false, this_platform())?;
    let range = match range {
        Some(range) => range.to_owned(),
        None => {
            let taken = PLATFORMS.into_iter().find(|one| platform.is_some() && closeness(platform, one).is_some());
            let lock = lock(workspace)?.on(taken.unwrap_or_else(this_platform));
            let locked = lock.packages.iter().find(|package| package.name == name);
            caret(&locked.ok_or_else(|| format!("{name} is no package to add."))?.version)
        }
    };
    let file = edit(workspace, &table_path(feature, platform), |table| {
        table.insert(name, toml_edit::value(range.as_str()));
    })?;
    println!("Added {name} {range} to {file}.");
    report(&restored);

    Ok(())
}

/// A package of npm to add: its name, and the range asked for it.
pub type NpmAsked = (String, Option<String>);

/// Lists the npm packages in `sharp.toml`, in `feature`'s table when one is named, and installs them. With no range
/// asked, the one written is the newest version's. A component's package brings the packages that draw it, and one without
/// types the package that holds them.
///
/// # Errors
///
/// As [`add`].
pub fn add_npm(workspace: &Path, asked: &[NpmAsked], feature: Option<&str>) -> Result<(), String> {
    refuse_at_the_root(workspace)?;
    if matches!(scope(workspace)?, Scope::Alone(_)) && is_composers(workspace)? {
        return Err("sharp.toml lists a project's npm packages. Run `sharp init` first.".to_owned());
    }
    let mut packages = listed(workspace)?;
    let mut added: Vec<(String, String)> = Vec::new();
    let mut left: Vec<NpmAsked> = asked.iter().rev().cloned().collect();
    while let Some((name, range)) = left.pop() {
        if added.iter().any(|(held, _)| *held == name) {
            continue;
        }
        let manifest = latest(&name).map_err(|error| error.to_string())?;
        let manifest = manifest.ok_or_else(|| format!("npm has no package named {name}."))?;
        let range = range.unwrap_or_else(|| major_caret(manifest["version"].as_str().unwrap_or_default()));
        packages.dependencies.retain(|one| one.name != name || one.feature.as_deref() != feature);
        packages.dependencies.push(PackageDependency {
            name: name.clone(),
            feature: feature.map(str::to_owned),
            platform: None,
            from: Origin::Npm(range.clone()),
        });
        added.push((name.clone(), range));
        for other in drawn_with(&name, &manifest)?.into_iter().chain(typed_with(&name, &manifest)?) {
            if !packages.dependencies.iter().any(|one| one.name == other) {
                left.push((other, None));
            }
        }
    }
    let restored = restored(workspace, &packages, Mode::Update, Update::Nothing, false, this_platform())?;
    let file = edit(workspace, &table_path(feature, None), |table| {
        for (name, range) in &added {
            let mut entry = toml_edit::InlineTable::new();
            entry.insert("npm", range.as_str().into());
            table.insert(name, toml_edit::value(entry));
        }
    })?;
    for (name, range) in &added {
        // What a page imports the package as, which its name alone doesn't show.
        let import = if asked.iter().any(|(held, _)| held == name) {
            format!(" Import it as `{}`.", namespace_of(name))
        } else {
            String::new()
        };
        println!("Added npm:{name} {range} to {file}.{import}");
    }
    report(&restored);

    Ok(())
}

/// The packages that draw the components of `name`, or those written in it where it is a framework itself. Its
/// `package.json` is `manifest`. One puts its framework's components in a page, and one is the plugin of Vite that reads
/// the framework's files. Astro's integrations name both for each framework they have.
fn drawn_with(name: &str, manifest: &Value) -> Result<Vec<String>, String> {
    let of = |manifest: &Value, key: &str| -> Vec<String> {
        manifest[key].as_object().into_iter().flatten().map(|(name, _)| name.clone()).collect()
    };
    let optional = |peer: &str| manifest["peerDependenciesMeta"][peer]["optional"] == true;
    let read = |name: &str| latest(name).map_err(|error| error.to_string());
    let mut found = Vec::new();
    for framework in of(manifest, "peerDependencies").into_iter().chain([name.to_owned()]) {
        if framework.starts_with('@') || framework.ends_with("-dom") || framework == "vite" || optional(&framework) {
            continue;
        }
        let renderer = format!("@astrojs/{framework}-renderer");
        let (Some(draws), Some(integration)) = (read(&renderer)?, read(&format!("@astrojs/{framework}"))?) else {
            continue;
        };
        if renderer != name {
            found.push(renderer);
        }
        for part in of(&integration, "dependencies") {
            let plugs =
                read(&part)?.is_some_and(|part| of(&part, "peerDependencies").iter().any(|peer| peer == "vite"));
            if plugs {
                if !of(&draws, "dependencies").contains(&part) && part != name {
                    found.push(part);
                }
                break;
            }
        }
    }

    Ok(found)
}

/// The package that holds the types of `name`, whose `package.json` is `manifest`, where the package has none of its own:
/// DefinitelyTyped's, which npm names after it.
fn typed_with(name: &str, manifest: &Value) -> Result<Option<String>, String> {
    let own = ["types", "typings"].iter().any(|key| manifest[key].is_string())
        || manifest["exports"].to_string().contains(".d.")
        || name.starts_with("@types/");
    if own {
        return Ok(None);
    }
    let types = format!("@types/{}", name.trim_start_matches('@').replace('/', "__"));
    let found = latest(&types).map_err(|error| error.to_string())?;

    Ok(found.filter(|found| !found["deprecated"].is_string()).map(|_| types))
}

/// The range that takes `version` and each later one of its major, as npm numbers them: `^9` of `9.4.1`.
fn major_caret(version: &str) -> String {
    match version.split_once('.') {
        Some((major, _)) if major != "0" && major.parse::<u64>().is_ok() => format!("^{major}"),
        _ => format!("^{version}"),
    }
}

/// Takes the package `name` out of `sharp.toml`, from the table of `feature` and of `platform` when they are named,
/// and out of the project.
///
/// # Errors
///
/// With what `sharp` prints when the file lists no such package, or the rest can't be installed.
pub fn remove(workspace: &Path, name: &str, feature: Option<&str>, platform: Option<&str>) -> Result<(), String> {
    refuse_at_the_root(workspace)?;
    platform.map_or(Ok(()), check_platform)?;
    let mut listed = listed(workspace)?;
    let before = listed.dependencies.len();
    listed.dependencies.retain(|one| !is_entry(one, name, feature, platform));
    if listed.dependencies.len() == before {
        return Err(format!("sharp.toml has no package \"{name}\"."));
    }
    let restored = restored(workspace, &listed, Mode::Update, Update::Nothing, false, this_platform())?;
    let file = edit(workspace, &table_path(feature, platform), |table| {
        table.remove(name);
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
        Scope::Alone(_) => report(&restored(workspace, &listed, Mode::Update, update, false, this_platform())?),
        // An update in a member is the whole lock's, as at the root.
        Scope::Root(found) | Scope::Member(found, _) => {
            let restored = restored_workspace(&found, None, Mode::Update, &update, false, this_platform())?;
            report(&Report::Many(restored));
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
        let requires = request(project, &listed, Vec::new())?.on(this_platform()).requires;
        let found = why(project, &requires, &lock(folder)?.on(this_platform()), this_platform(), name);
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

    let lock = lock(workspace)?.on(this_platform());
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
    let asked = request(project, &listed, platform(&cache)?)?.on(this_platform());
    let allowed = solve(&asked, &channels).map_err(|error| error.to_string())?;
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

pub(crate) fn project_name(folder: &Path) -> Result<String, String> {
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

/// Whether `dependency` is the package `name` in the table of `feature` and `platform`.
fn is_entry(dependency: &PackageDependency, name: &str, feature: Option<&str>, platform: Option<&str>) -> bool {
    dependency.name == name && dependency.feature.as_deref() == feature && dependency.platform.as_deref() == platform
}

/// The names of the dependencies table of `feature` and `platform`, each inside the one before.
fn table_path<'name>(feature: Option<&'name str>, platform: Option<&'name str>) -> Vec<&'name str> {
    let feature = feature.map(|feature| ["feature", feature]);
    let platform = platform.map(|platform| ["target", platform]);

    feature.into_iter().flatten().chain(platform.into_iter().flatten()).chain(["dependencies"]).collect()
}

/// Changes the table at `path` in the file that holds it, `sharp.toml` or one it includes, keeping the file's comments
/// and layout, and gives that file's name.
fn edit(workspace: &Path, path: &[&str], change: impl FnOnce(&mut Table)) -> Result<String, String> {
    let read = |path: &Path| -> Result<DocumentMut, String> {
        let name = relative(workspace, path);
        let text = std::fs::read_to_string(path).map_err(|error| format!("sharp can't read {name}: {error}."))?;

        text.parse().map_err(|error| format!("Failed to parse {name}: {error}"))
    };
    let holds =
        |document: &DocumentMut| path.iter().try_fold(document.as_item(), |item, name| item.get(name)).is_some();
    let mut held = workspace.join(FILE);
    for file in mago_database::workspace::settings(workspace)?.map(|settings| settings.files).unwrap_or_default() {
        if holds(&read(&file)?) {
            held = file;
            break;
        }
    }
    let mut document = read(&held)?;
    change(path.iter().try_fold(document.as_table_mut(), |parent, name| table(parent, name))?);
    let name = relative(workspace, &held);
    std::fs::write(&held, document.to_string()).map_err(|error| format!("sharp can't write {name}: {error}."))?;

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
    platform_taken: &str,
) -> Result<Report, String> {
    match scope(workspace)? {
        Scope::Alone(_) => {}
        Scope::Root(found) => {
            return restored_workspace(&found, None, mode, &update, production, platform_taken).map(Report::Many);
        }
        Scope::Member(found, index) => {
            let own = Some((index, packages, update));

            return restored_workspace(&found, own, mode, &Update::Nothing, production, platform_taken)
                .map(Report::Many);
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
        platform: platform_taken,
        npm: npm(packages, &cache),
    };
    project
        .restore(mode, &Store::new(cache.join("files")).logged_in(logins.clone()), || open(channels, &cache, &logins))
        .map(Report::One)
        .map_err(|error| error.to_string())
}

/// The names of the npm packages the project in `workspace` lists.
///
/// # Errors
///
/// When its `sharp.toml` can't be read.
pub fn npm_names(workspace: &Path) -> Result<Vec<String>, String> {
    let npm = |one: PackageDependency| matches!(one.from, Origin::Npm(_)).then_some(one.name);

    Ok(listed(workspace)?.dependencies.into_iter().filter_map(npm).collect())
}

/// What the project in `workspace` takes from npm, or none where it has no list of its packages.
///
/// # Errors
///
/// When its `sharp.toml` can't be read, or this machine has no folder for what `sharp` downloads.
#[cfg(feature = "native")]
pub fn npm_of(workspace: &Path) -> Result<Npm, String> {
    Ok(npm(&listed(workspace)?, &cache()?))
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

    Some(Source { name: dependency.name.clone(), address, folder, platform: dependency.platform.clone() })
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
    platform_taken: &str,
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
                platform: platform_taken,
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

            Listed {
                name: dependency.name.clone(),
                range,
                channel,
                feature: dependency.feature.clone(),
                platform: dependency.platform.clone(),
            }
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
