//! A PHP# project's file, `sharp.toml`, and the one parsed manifest every part of the compiler reads.
//!
//! The project's settings sit in `sharp.toml`, as a Rust project's sit in `Cargo.toml`: `[workspace]` names the project,
//! its root namespace and what it leaves out, `[server]` holds php-http's settings, `[extension-hosts.<name>]` each
//! extension host and `[tasks]` each task `sharp task` runs. Its sources are `app/` and its tests `tests/`, with no map. A `composer.json` beside it holds
//! what Composer installs, as `require`, `require-dev`, `repositories` and `config`, with the `autoload` and `extra`
//! Laravel reads, and none of the other keys `sharp.toml` replaced.
//!
//! [`read_sharp_toml`] turns the two files into the manifest a Composer project writes, so the sites that read a
//! project's autoload folders, name, type and `extra.sharp` read one loaded project and never the file itself.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::Duration;

use serde_json::Map;
use serde_json::Value;

use crate::workspace;

mod init;
mod services;

pub use init::Locked;
pub use init::Moved;
pub use init::init;
pub use services::Program;
pub use services::RunsOn;
pub use services::Service;
pub use services::Source;
pub use services::read_runs_on;

/// The file that holds a PHP# project's settings.
pub const FILE: &str = "sharp.toml";

/// The file beside it that holds the version of each package it installs.
pub const LOCK: &str = "sharp.lock";

/// The tables `sharp.toml` takes.
const TABLES: [&str; 7] =
    ["workspace", "server", "extension-hosts", "tasks", "container", "services", "conda-dependencies"];

const TASK_KEYS: [&str; 12] = [
    "args",
    "clean-env",
    "cmd",
    "cores",
    "cwd",
    "depends-on",
    "description",
    "env",
    "env-file",
    "inputs",
    "limit",
    "outputs",
];

/// The keys of `sharp.toml`'s `[container]` table.
const CONTAINER_KEYS: [&str; 9] =
    ["base-image", "env", "labels", "platforms", "ports", "registry", "repository", "tags", "user"];

/// The keys of `sharp.toml`'s `[workspace]` table.
const WORKSPACE_KEYS: [&str; 13] = [
    "name",
    "version",
    "namespace",
    "exclude",
    "library",
    "root",
    "requires-sharp",
    "description",
    "license",
    "repository",
    "readme",
    "depends-on",
    "workers",
];

#[derive(Debug, Default)]
pub struct Task {
    pub command: Option<TaskCommandLine>,
    pub depends_on: Vec<Dependency>,
    pub args: Vec<TaskArgument>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    /// A file of `NAME=value` lines the command's environment takes, by its path from the project's folder.
    pub env_file: Option<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub description: Option<String>,
    pub clean_env: bool,
    /// The cores the task's time is meant for, one when it names none.
    pub cores: Option<NonZeroU32>,
    /// The time on an idle computer at which the task is ended.
    pub limit: Option<Duration>,
}

#[derive(Debug)]
pub enum TaskCommandLine {
    Line(String),
    Words(Vec<String>),
}

#[derive(Debug)]
pub struct Dependency {
    pub task: String,
    pub args: Vec<DependencyArgument>,
}

#[derive(Debug)]
pub enum DependencyArgument {
    Positional(String),
    Named(String, String),
}

#[derive(Debug)]
pub struct TaskArgument {
    pub name: String,
    pub default: Option<String>,
    pub choices: Option<Vec<String>>,
}

/// The tasks of the `sharp.toml` in `directory` on this platform, by name, none when it holds no `sharp.toml`.
///
/// # Errors
///
/// When `sharp.toml` can't be read or parsed, or a task of it can't.
pub fn read_tasks(directory: &Path) -> Result<BTreeMap<String, Task>, String> {
    match workspace::settings(directory)? {
        Some(settings) => tasks(&settings.table, this_platform()),
        None => Ok(BTreeMap::new()),
    }
}

/// The PHP# release or range of releases `sharp.toml`'s `[workspace] requires-sharp` in `directory` asks for, or none
/// when there is no `sharp.toml` or it asks for none.
///
/// # Errors
///
/// When `sharp.toml` can't be read or parsed, or `requires-sharp` is no string.
pub fn read_requires_sharp(directory: &Path) -> Result<Option<String>, String> {
    let Some(settings) = workspace::settings(directory)? else {
        return Ok(None);
    };
    let table = &settings.table;

    match table.get("workspace").and_then(toml::Value::as_table) {
        Some(workspace) => workspace_string(workspace, "requires-sharp"),
        None => Ok(None),
    }
}

/// The tables of `sharp.toml` that list packages and say how they are picked.
const PACKAGE_TABLES: [&str; 6] =
    ["dependencies", "target", "feature", "constraints", "dependency-overrides", "advisories"];

/// The platforms PHP# has a release for.
pub const PLATFORMS: [&str; 3] = ["linux-64", "linux-aarch64", "osx-arm64"];

/// What a `[target.<platform>]` table may name: one platform, or every platform of one system.
const SELECTORS: [&str; 5] = ["linux-64", "linux-aarch64", "osx-arm64", "linux", "osx"];

/// The platform of the machine `sharp` runs on.
#[must_use]
pub const fn this_platform() -> &'static str {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-64"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "linux-aarch64"
    } else {
        "osx-arm64"
    }
}

/// How closely the table of `selector` names `platform`, or `None` when it doesn't. `None` for `selector` is a table
/// every platform takes.
#[must_use]
pub fn closeness(selector: Option<&str>, platform: &str) -> Option<u8> {
    match selector {
        None => Some(0),
        Some(selector) if selector == platform => Some(2),
        Some(selector) => platform.strip_prefix(selector).filter(|rest| rest.starts_with('-')).map(|_| 1),
    }
}

/// Those of `entries` that `platform` takes. Of those with one `key`, the ones whose table names it most closely.
pub fn on_platform<'entries, Entry, Key>(
    entries: &'entries [Entry],
    platform: &str,
    selector: impl Fn(&Entry) -> Option<&str>,
    key: impl Fn(&Entry) -> Key,
) -> Vec<&'entries Entry>
where
    Key: PartialEq,
{
    let taken = |entry: &Entry| closeness(selector(entry), platform);

    entries
        .iter()
        .filter(|entry| {
            taken(entry).is_some_and(|own| {
                !entries.iter().any(|other| key(other) == key(entry) && taken(other).is_some_and(|other| other > own))
            })
        })
        .collect()
}

/// What is said of the table `table`, which names no platform.
#[must_use]
pub fn no_platform(table: &str) -> String {
    format!("{FILE}'s {table} is no platform. It takes: {}.", SELECTORS.join(", "))
}

/// Refuses a `platform` no table may name.
///
/// # Errors
///
/// With what is said of the table `[target.<platform>]`.
pub fn check_platform(platform: &str) -> Result<(), String> {
    if SELECTORS.contains(&platform) { Ok(()) } else { Err(no_platform(&format!("[target.{platform}]"))) }
}

/// The keys of `[workspace]` that say where packages come from and which are picked.
const PACKAGE_KEYS: [&str; 5] = ["channels", "channel-priority", "exclude-newer", "prerelease-mode", "solve-strategy"];

/// A registry the project takes packages from, as `channels` writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// `packagist` or an address.
    pub name: String,
    /// The registry's own `exclude-newer`, where `Some(None)` is `false`.
    pub exclude_newer: Option<Option<String>>,
}

/// Where one package of the project comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum From {
    Channel {
        range: String,
        channel: Option<String>,
    },
    /// A `git+` address, with the branch, tag, rev and subdirectory asked for.
    Git(String),
    Folder {
        path: String,
        editable: bool,
    },
    Archive(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDependency {
    pub name: String,
    /// The feature that lists it. `None` for `[dependencies]`.
    pub feature: Option<String>,
    /// What its `[target.<platform>]` table names. `None` for a table every platform takes.
    pub platform: Option<String>,
    pub from: From,
}

/// What `sharp.toml` says about packages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Packages {
    pub channels: Vec<Channel>,
    pub channel_priority: Option<String>,
    pub exclude_newer: Option<String>,
    pub prerelease_mode: Option<String>,
    pub solve_strategy: Option<String>,
    pub dependencies: Vec<PackageDependency>,
    pub constraints: Vec<(String, String)>,
    /// What replaces whatever any package asks of the one named: a range of versions, or a source.
    pub overrides: Vec<(String, From)>,
    pub ignored_advisories: Vec<String>,
}

impl Packages {
    /// The dependencies `platform` installs.
    #[must_use]
    pub fn on(&self, platform: &str) -> Vec<&PackageDependency> {
        on_platform(
            &self.dependencies,
            platform,
            |dependency| dependency.platform.as_deref(),
            |dependency| (dependency.name.clone(), dependency.feature.clone()),
        )
    }
}

/// The packages the `sharp.toml` in `directory` lists, or `None` when it says nothing about packages, and Composer's
/// files do.
///
/// # Errors
///
/// As [`read_sharp_toml`], and when a table of packages holds what it doesn't take.
pub fn read_packages(directory: &Path) -> Result<Option<Packages>, String> {
    match workspace::settings(directory)? {
        Some(settings) => listed_packages(&settings.table),
        None => Ok(None),
    }
}

/// The packages the `sharp.toml` whose text is `text` lists.
///
/// # Errors
///
/// As [`read_packages`].
pub fn packages(text: &str) -> Result<Option<Packages>, String> {
    listed_packages(&parsed(text)?)
}

fn parsed(text: &str) -> Result<toml::Table, String> {
    text.parse().map_err(|error| format!("Failed to parse {FILE}: {error}"))
}

/// The packages the settings `table` list.
///
/// # Errors
///
/// As [`read_packages`].
pub fn listed_packages(table: &toml::Table) -> Result<Option<Packages>, String> {
    let empty = toml::Table::new();
    let workspace = table.get("workspace").and_then(toml::Value::as_table).unwrap_or(&empty);
    // A `[target]` or a `[feature]` that lists only what the project runs on, or tasks, lists no packages.
    let said = PACKAGE_TABLES.iter().any(|name| match table.get(*name) {
        Some(value) if *name == "target" => !lists_only(value, &["tasks", "services", "conda-dependencies"]),
        Some(value) if *name == "feature" => !lists_only(value, &["services", "conda-dependencies"]),
        value => value.is_some(),
    }) || PACKAGE_KEYS.iter().any(|key| workspace.contains_key(*key));
    if !said {
        return Ok(None);
    }

    let channels = match workspace.get("channels") {
        None => vec![Channel { name: "packagist".to_owned(), exclude_newer: None }],
        Some(toml::Value::Array(channels)) => channels.iter().map(channel).collect::<Result<_, _>>()?,
        Some(_) => return Err(format!("{FILE}'s [workspace] channels is a list of registries.")),
    };

    let mut dependencies = Vec::new();
    listed(table.get("dependencies"), "[dependencies]", None, None, &mut dependencies)?;
    targets(table.get("target"), "", None, &mut dependencies)?;
    for (feature, tables) in section(table.get("feature"), "[feature]")?.into_iter().flatten() {
        let name = format!("[feature.{feature}]");
        let tables = section(Some(tables), &name)?.unwrap_or(&empty);
        let takes = ["dependencies", "target", "services"];
        if let Some(key) = tables.keys().find(|key| !takes.contains(&key.as_str())) {
            return Err(format!("{FILE}'s {name} has no `{key}`. It takes: {}.", takes.join(", ")));
        }
        let dependency_table = format!("[feature.{feature}.dependencies]");
        listed(tables.get("dependencies"), &dependency_table, Some(feature), None, &mut dependencies)?;
        targets(tables.get("target"), &format!("feature.{feature}."), Some(feature), &mut dependencies)?;
    }

    let advisories = section(table.get("advisories"), "[advisories]")?.unwrap_or(&empty);
    if let Some(key) = advisories.keys().find(|key| *key != "ignore") {
        return Err(format!("{FILE}'s [advisories] has no key `{key}`. It takes: ignore."));
    }
    let ignored_advisories = match advisories.get("ignore") {
        None => Vec::new(),
        Some(ids) => ids
            .as_array()
            .and_then(|ids| ids.iter().map(|id| id.as_str().map(str::to_owned)).collect())
            .ok_or_else(|| format!("{FILE}'s [advisories] ignore is a list of ids."))?,
    };

    Ok(Some(Packages {
        channels,
        channel_priority: one_of(workspace, "channel-priority", &["strict", "flexible", "disabled"])?,
        exclude_newer: workspace_string(workspace, "exclude-newer")?,
        prerelease_mode: one_of(
            workspace,
            "prerelease-mode",
            &["disallow", "allow", "if-necessary", "explicit", "if-necessary-or-explicit"],
        )?,
        solve_strategy: one_of(workspace, "solve-strategy", &["highest", "lowest", "lowest-direct"])?,
        dependencies,
        constraints: ranges(table.get("constraints"), "[constraints]")?,
        overrides: overrides(table.get("dependency-overrides"))?,
        ignored_advisories,
    }))
}

fn section<'toml>(value: Option<&'toml toml::Value>, name: &str) -> Result<Option<&'toml toml::Table>, String> {
    match value {
        None => Ok(None),
        Some(toml::Value::Table(table)) => Ok(Some(table)),
        Some(_) => Err(format!("{FILE}'s {name} is a table.")),
    }
}

/// The value of the `[workspace]` key `key`, one of `values`.
fn one_of(workspace: &toml::Table, key: &str, values: &[&str]) -> Result<Option<String>, String> {
    let value = workspace_string(workspace, key)?;
    if value.as_deref().is_some_and(|value| !values.contains(&value)) {
        return Err(format!("{FILE}'s [workspace] {key} is one of: {}.", values.join(", ")));
    }

    Ok(value)
}

fn channel(value: &toml::Value) -> Result<Channel, String> {
    let refused =
        || format!("{FILE}'s [workspace] channels takes \"packagist\", an address, or {{ channel, exclude-newer }}.");
    match value {
        toml::Value::String(name) => Ok(Channel { name: name.clone(), exclude_newer: None }),
        toml::Value::Table(table) => {
            let name = table.get("channel").and_then(toml::Value::as_str).ok_or_else(refused)?.to_owned();
            if table.keys().any(|key| key != "channel" && key != "exclude-newer") {
                return Err(refused());
            }
            let exclude_newer = match table.get("exclude-newer") {
                None => None,
                Some(toml::Value::Boolean(false)) => Some(None),
                Some(toml::Value::String(text)) => Some(Some(text.clone())),
                Some(_) => return Err(refused()),
            };

            Ok(Channel { name, exclude_newer })
        }
        _ => Err(refused()),
    }
}

/// What `[dependency-overrides]` writes for each package.
fn overrides(value: Option<&toml::Value>) -> Result<Vec<(String, From)>, String> {
    section(value, "[dependency-overrides]")?
        .into_iter()
        .flatten()
        .map(|(package, entry)| match from(package, entry)? {
            From::Channel { channel: Some(_), .. } => {
                Err(format!("{FILE}'s [dependency-overrides] \"{package}\" takes no channel."))
            }
            from => Ok((package.clone(), from)),
        })
        .collect()
}

/// Refuses an entry of `[workspace.dependencies]` that names no one source of a package.
pub(crate) fn check_dependency(name: &str, entry: &toml::Value) -> Result<(), String> {
    from(name, entry).map(|_| ())
}

fn ranges(value: Option<&toml::Value>, name: &str) -> Result<Vec<(String, String)>, String> {
    section(value, name)?
        .into_iter()
        .flatten()
        .map(|(package, range)| {
            let range = range.as_str().ok_or_else(|| format!("{FILE}'s {name} \"{package}\" is a version range."))?;

            Ok((package.clone(), range.to_owned()))
        })
        .collect()
}

/// Adds the packages the `[target.<platform>.dependencies]` tables of `value` list, `under` naming the table that holds
/// them.
fn targets(
    value: Option<&toml::Value>,
    under: &str,
    feature: Option<&str>,
    dependencies: &mut Vec<PackageDependency>,
) -> Result<(), String> {
    for (platform, tables) in section(value, &format!("[{under}target]"))?.into_iter().flatten() {
        let name = format!("[{under}target.{platform}]");
        if !SELECTORS.contains(&platform.as_str()) {
            return Err(no_platform(&name));
        }
        let Some(tables) = section(Some(tables), &name)? else {
            continue;
        };
        // A platform's tasks are the project's, so a feature's table takes none.
        let takes: &[&str] = if feature.is_none() {
            &["dependencies", "tasks", "conda-dependencies"]
        } else {
            &["dependencies", "conda-dependencies"]
        };
        if let Some(key) = tables.keys().find(|key| !takes.contains(&key.as_str())) {
            return Err(format!("{FILE}'s {name} has no `{key}`. It takes: {}.", takes.join(", ")));
        }
        let table = format!("[{under}target.{platform}.dependencies]");
        listed(tables.get("dependencies"), &table, feature, Some(platform), dependencies)?;
    }

    Ok(())
}

/// Whether `value` is a table that holds nothing but what the project runs on, however deep.
fn lists_only(value: &toml::Value, keys: &[&str]) -> bool {
    value.as_table().is_some_and(|tables| {
        !tables.is_empty() && tables.iter().all(|(key, value)| keys.contains(&key.as_str()) || lists_only(value, keys))
    })
}

/// Adds the packages the table `value`, called `table`, lists.
fn listed(
    value: Option<&toml::Value>,
    table: &str,
    feature: Option<&str>,
    platform: Option<&str>,
    dependencies: &mut Vec<PackageDependency>,
) -> Result<(), String> {
    for (name, entry) in section(value, table)?.into_iter().flatten() {
        dependencies.push(PackageDependency {
            name: name.clone(),
            feature: feature.map(str::to_owned),
            platform: platform.map(str::to_owned),
            from: from(name, entry)?,
        });
    }

    Ok(())
}

/// Where the entry of the package `name` says it comes from.
fn from(name: &str, entry: &toml::Value) -> Result<From, String> {
    if let toml::Value::String(range) = entry {
        return Ok(From::Channel { range: range.clone(), channel: None });
    }
    let entry = entry.as_table().ok_or_else(|| format!("\"{name}\" is a version range or a table."))?;
    // A member of a workspace has the root's entry in its place.
    if entry.contains_key("workspace") {
        return Err(format!("\"{name}\" takes the workspace's dependency, and this project is in no workspace."));
    }

    let sources: Vec<&str> =
        ["version", "git", "path", "url"].into_iter().filter(|key| entry.contains_key(*key)).collect();
    let source = match sources.as_slice() {
        [one] => *one,
        [one, two, ..] => return Err(format!("\"{name}\" names both {one} and {two}. A package has one source.")),
        [] => return Err(format!("\"{name}\" needs a version, git, path or url.")),
    };
    let takes: &[&str] = match source {
        "git" => &["git", "branch", "tag", "rev", "subdirectory"],
        "path" => &["path", "editable"],
        "url" => &["url"],
        _ => &["version", "channel"],
    };
    if let Some(key) = entry.keys().find(|key| !takes.contains(&key.as_str())) {
        return Err(format!("\"{name}\" has no key `{key}` beside {source}. It takes: {}.", takes.join(", ")));
    }
    let text = |key: &str| match entry.get(key) {
        None => Ok(None),
        Some(toml::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("\"{name}\"'s {key} is a string.")),
    };
    let named = text(source)?.unwrap_or_default();

    Ok(match source {
        "git" => {
            let at: Vec<&str> = ["branch", "tag", "rev"].into_iter().filter(|key| entry.contains_key(*key)).collect();
            if let [one, two, ..] = at.as_slice() {
                return Err(format!("\"{name}\" names both {one} and {two}. Name one."));
            }
            let mut query = Vec::new();
            for key in ["branch", "tag", "rev", "subdirectory"] {
                if let Some(value) = text(key)? {
                    query.push(format!("{key}={value}"));
                }
            }
            let query = if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) };

            From::Git(format!("git+{named}{query}"))
        }
        "path" => {
            let editable = match entry.get("editable") {
                None => false,
                Some(toml::Value::Boolean(editable)) => *editable,
                Some(_) => return Err(format!("\"{name}\"'s editable is true or false.")),
            };

            From::Folder { path: named, editable }
        }
        "url" => From::Archive(named),
        _ => From::Channel { range: named, channel: text("channel")? },
    })
}

/// The manifest of the project in `directory`, or `None` when it holds no `sharp.toml`.
///
/// The manifest has the shape Composer's `composer.json` holds. The error is the refusal's text.
///
/// # Errors
///
/// When `sharp.toml` or the `composer.json` beside it can't be read or parsed, when `sharp.toml` holds a table or a key
/// it doesn't take, or when `composer.json` holds a key that `sharp.toml` replaced.
pub fn read_sharp_toml(directory: &Path) -> Result<Option<Value>, String> {
    let Some(settings) = workspace::settings(directory)? else {
        return Ok(None);
    };
    let composer = match std::fs::read(directory.join("composer.json")) {
        Ok(bytes) => Some(
            serde_json::from_slice::<Value>(&bytes)
                .map_err(|error| format!("Failed to parse composer.json: {error}"))?,
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("Failed to read composer.json: {error}")),
    };

    manifest_of(&settings.table, composer.as_ref()).map(Some)
}

/// The manifest of the project whose `sharp.toml` is `text` and whose `composer.json` is `composer`, if it has one.
///
/// # Errors
///
/// As [`read_sharp_toml`].
pub fn manifest(text: &str, composer: Option<&Value>) -> Result<Value, String> {
    manifest_of(&parsed(text)?, composer)
}

fn manifest_of(table: &toml::Table, composer: Option<&Value>) -> Result<Value, String> {
    for name in table.keys() {
        if !TABLES.contains(&name.as_str()) && !PACKAGE_TABLES.contains(&name.as_str()) {
            let takes = [&TABLES[..], &PACKAGE_TABLES[..]].concat().join(", ");

            return Err(format!("{FILE} has no `{name}`. It takes: {takes}."));
        }
    }
    let Some(workspace) = table.get("workspace").and_then(toml::Value::as_table) else {
        return Err(format!("{FILE} needs a [workspace] table with `name` and `namespace`."));
    };
    for key in workspace.keys() {
        if !WORKSPACE_KEYS.contains(&key.as_str()) && !PACKAGE_KEYS.contains(&key.as_str()) {
            let takes = [&WORKSPACE_KEYS[..], &PACKAGE_KEYS[..]].concat().join(", ");

            return Err(format!("{FILE}'s [workspace] has no key `{key}`. It takes: {takes}."));
        }
    }
    let name = workspace_string(workspace, "name")?
        .ok_or_else(|| format!("{FILE}'s [workspace] needs `name`, the project's package name."))?;
    let namespace = workspace_string(workspace, "namespace")?.ok_or_else(|| {
        format!("{FILE}'s [workspace] needs `namespace`, the root namespace of app/, as `Acme.Shop`.")
    })?;
    if namespace.split('.').any(str::is_empty) {
        return Err(format!("{FILE}'s [workspace] namespace `{namespace}` is no namespace. Write it as `Acme.Shop`."));
    }
    // The tasks of every platform are checked on each, as the packages are.
    for platform in PLATFORMS {
        tasks(table, platform)?;
    }
    services::runs_on(table, this_platform())?;
    let library = match workspace.get("library") {
        None => false,
        Some(toml::Value::Boolean(library)) => *library,
        Some(_) => return Err(format!("{FILE}'s [workspace] library is true or false.")),
    };
    let version = workspace_string(workspace, "version")?;
    let exclude = match workspace.get("exclude") {
        None => Vec::new(),
        Some(toml::Value::Array(paths)) => paths
            .iter()
            .map(|path| path.as_str().map(|path| Value::String(path.to_owned())))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| format!("{FILE}'s [workspace] exclude is a list of paths."))?,
        Some(_) => return Err(format!("{FILE}'s [workspace] exclude is a list of paths.")),
    };

    let mut manifest = Map::new();
    manifest.insert("name".to_owned(), Value::String(name));
    if let Some(version) = version {
        manifest.insert("version".to_owned(), Value::String(version));
    }
    // What a library says of itself to those who install it, under Composer's names.
    for key in ["description", "license", "readme"] {
        if let Some(text) = workspace_string(workspace, key)? {
            manifest.insert(key.to_owned(), Value::String(text));
        }
    }
    if let Some(repository) = workspace_string(workspace, "repository")? {
        let mut support = Map::new();
        support.insert("source".to_owned(), Value::String(repository));
        manifest.insert("support".to_owned(), Value::Object(support));
    }
    let kind = if library { "library" } else { "project" };
    manifest.insert("type".to_owned(), Value::String(kind.to_owned()));
    let mut autoload = Map::new();
    autoload.insert("psr-4".to_owned(), psr4(&format!("{}\\", namespace.replace('.', "\\")), "app/"));
    if !exclude.is_empty() {
        autoload.insert("exclude-from-classmap".to_owned(), Value::Array(exclude));
    }
    manifest.insert("autoload".to_owned(), Value::Object(autoload));
    let mut autoload_dev = Map::new();
    autoload_dev.insert("psr-4".to_owned(), psr4("Tests\\", "tests/"));
    manifest.insert("autoload-dev".to_owned(), Value::Object(autoload_dev));

    if let Some(container) = table.get("container") {
        let Some(container) = container.as_table() else {
            return Err(format!("{FILE}'s [container] is a table."));
        };
        for key in container.keys() {
            if !CONTAINER_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "{FILE}'s [container] has no key `{key}`. It takes: {}.",
                    CONTAINER_KEYS.join(", ")
                ));
            }
        }
    }

    let mut sharp = Map::new();
    for name in ["server", "extension-hosts", "container"] {
        if let Some(value) = table.get(name) {
            if !value.is_table() {
                return Err(format!("{FILE}'s [{name}] is a table."));
            }
            sharp.insert(
                name.to_owned(),
                serde_json::to_value(value).map_err(|error| format!("Failed to read {FILE}'s [{name}]: {error}"))?,
            );
        }
    }
    if !sharp.is_empty() {
        let mut extra = Map::new();
        extra.insert("sharp".to_owned(), Value::Object(sharp));
        manifest.insert("extra".to_owned(), Value::Object(extra));
    }

    if let Some(composer) = composer {
        let Some(composer) = composer.as_object() else {
            return Err("composer.json is a JSON object.".to_owned());
        };
        let lists = listed_packages(table)?.is_some();
        for (key, value) in composer {
            if lists && ["require", "require-dev"].contains(&key.as_str()) {
                return Err("this project lists packages in both sharp.toml and composer.json. Keep one.".to_owned());
            }
            if let Some(refusal) = composer_refusal(key) {
                return Err(refusal);
            }
            match key.as_str() {
                // Laravel reads these two from composer.json. The sources are app/ and tests/ whatever `autoload` says.
                "autoload" => {}
                "extra" => extra(&mut manifest, value)?,
                _ => {
                    if manifest.insert(key.clone(), value.clone()).is_some() {
                        return Err(format!(
                            "composer.json's `{key}` is set in {FILE} too. Delete it from composer.json."
                        ));
                    }
                }
            }
        }
    }

    Ok(Value::Object(manifest))
}

/// The tasks the settings hold for `platform`: `[tasks]`, and over it each `[target.<platform>.tasks]` that names the
/// platform, the closest last.
fn tasks(table: &toml::Table, platform: &str) -> Result<BTreeMap<String, Task>, String> {
    let mut tables = vec![(0, "[tasks]".to_owned(), table.get("tasks"))];
    for (selector, target) in section(table.get("target"), "[target]")?.into_iter().flatten() {
        check_platform(selector)?;
        let written = format!("[target.{selector}]");
        let listed = section(Some(target), &written)?.and_then(|target| target.get("tasks"));
        if let Some(closeness) = closeness(Some(selector), platform) {
            tables.push((closeness, format!("[target.{selector}.tasks]"), listed));
        }
    }
    tables.sort_by_key(|(closeness, ..)| *closeness);
    let mut tasks = BTreeMap::new();
    for (_, written, listed) in tables {
        for (name, value) in section(listed, &written)?.into_iter().flatten() {
            tasks.insert(name.clone(), task(name, value)?);
        }
    }
    let names = tasks.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
    for (name, task) in &tasks {
        if let Some(dependency) = task.depends_on.iter().find(|dependency| !tasks.contains_key(&dependency.task)) {
            return Err(format!(
                "{FILE}'s task `{name}` depends on `{}`, which is no task. It has: {names}.",
                dependency.task
            ));
        }
    }
    let mut checked = Vec::new();
    for name in tasks.keys() {
        refuse_cycle(&tasks, name, &mut Vec::new(), &mut checked)?;
    }

    Ok(tasks)
}

fn refuse_cycle<'tasks>(
    tasks: &'tasks BTreeMap<String, Task>,
    name: &'tasks str,
    path: &mut Vec<&'tasks str>,
    checked: &mut Vec<&'tasks str>,
) -> Result<(), String> {
    if let Some(start) = path.iter().position(|step| *step == name) {
        let cycle = path.iter().skip(start).copied().chain([name]).collect::<Vec<_>>().join(", ");

        return Err(format!("{FILE}'s tasks depend on each other: {cycle}."));
    }
    if checked.contains(&name) {
        return Ok(());
    }
    path.push(name);
    for dependency in tasks.get(name).map(|task| task.depends_on.as_slice()).unwrap_or_default() {
        refuse_cycle(tasks, &dependency.task, path, checked)?;
    }
    path.pop();
    checked.push(name);

    Ok(())
}

fn task(name: &str, value: &toml::Value) -> Result<Task, String> {
    let table = match value {
        toml::Value::String(line) => {
            return Ok(Task { command: Some(TaskCommandLine::Line(line.clone())), ..Task::default() });
        }
        toml::Value::Array(items) => {
            return Ok(Task { depends_on: dependencies(name, items)?, ..Task::default() });
        }
        toml::Value::Table(table) => table,
        _ => return Err(format!("{FILE}'s task `{name}` is a command, a list of tasks or a table.")),
    };
    if let Some(key) = table.keys().find(|key| !TASK_KEYS.contains(&key.as_str())) {
        return Err(format!("{FILE}'s task `{name}` has no key `{key}`. It takes: {}.", TASK_KEYS.join(", ")));
    }
    let wrong = |key: &str, shape: &str| format!("{FILE}'s task `{name}` needs {shape} as its `{key}`.");
    let string = |key: &str| match table.get(key) {
        None => Ok(None),
        Some(value) => value.as_str().map(|text| Some(text.to_owned())).ok_or_else(|| wrong(key, "a string")),
    };
    let strings = |key: &str| match table.get(key) {
        None => Ok(Vec::new()),
        Some(value) => string_list(value).ok_or_else(|| wrong(key, "a list of strings")),
    };
    let command = match table.get("cmd") {
        None => None,
        Some(toml::Value::String(line)) => Some(TaskCommandLine::Line(line.clone())),
        Some(value) => Some(TaskCommandLine::Words(
            string_list(value).ok_or_else(|| wrong("cmd", "a string or a list of strings"))?,
        )),
    };
    let depends_on = match table.get("depends-on") {
        None => Vec::new(),
        Some(toml::Value::String(task)) => vec![Dependency { task: task.clone(), args: Vec::new() }],
        Some(toml::Value::Array(items)) => dependencies(name, items)?,
        Some(_) => return Err(wrong("depends-on", "a task or a list of tasks")),
    };
    if command.is_none()
        && let Some(key) = table.keys().find(|key| !["args", "depends-on", "description"].contains(&key.as_str()))
    {
        return Err(format!("{FILE}'s task `{name}` has no `cmd`, so it takes no `{key}`."));
    }
    let env = match table.get("env") {
        None => Vec::new(),
        Some(value) => value
            .as_table()
            .and_then(|env| {
                env.iter()
                    .map(|(variable, value)| value.as_str().map(|value| (variable.clone(), value.to_owned())))
                    .collect::<Option<Vec<_>>>()
            })
            .ok_or_else(|| wrong("env", "a table of strings"))?,
    };
    let env_file = string("env-file")?;
    let clean_env = match table.get("clean-env") {
        None => false,
        Some(value) => value.as_bool().ok_or_else(|| wrong("clean-env", "true or false"))?,
    };

    Ok(Task {
        command,
        depends_on,
        args: task_arguments(name, table.get("args"))?,
        cwd: string("cwd")?,
        env,
        env_file,
        inputs: strings("inputs")?,
        outputs: strings("outputs")?,
        description: string("description")?,
        clean_env,
        cores: table
            .get("cores")
            .map(|value| {
                value
                    .as_integer()
                    .and_then(|cores| u32::try_from(cores).ok())
                    .and_then(NonZeroU32::new)
                    .ok_or_else(|| wrong("cores", "a whole number above 0"))
            })
            .transpose()?,
        limit: table
            .get("limit")
            .map(|value| {
                value
                    .as_str()
                    .and_then(limit)
                    .ok_or_else(|| wrong("limit", "a time such as \"500ms\", \"30s\" or \"5m\""))
            })
            .transpose()?,
    })
}

/// A time above 0 written as a whole number of milliseconds, seconds or minutes.
fn limit(text: &str) -> Option<Duration> {
    let (number, unit) = text.split_at(text.find(|digit: char| !digit.is_ascii_digit())?);
    let number = number.parse::<u64>().ok().filter(|number| *number > 0)?;
    match unit {
        "ms" => Some(Duration::from_millis(number)),
        "s" => Some(Duration::from_secs(number)),
        "m" => number.checked_mul(60).map(Duration::from_secs),
        _ => None,
    }
}

fn string_list(value: &toml::Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect()
}

fn dependencies(name: &str, items: &[toml::Value]) -> Result<Vec<Dependency>, String> {
    let wrong = || format!("{FILE}'s task `{name}` depends on tasks, each a name or `{{ task = , args = }}`.");

    items
        .iter()
        .map(|item| match item {
            toml::Value::String(task) => Ok(Dependency { task: task.clone(), args: Vec::new() }),
            toml::Value::Table(table) if table.keys().all(|key| ["task", "args"].contains(&key.as_str())) => {
                let task = table.get("task").and_then(toml::Value::as_str).ok_or_else(wrong)?.to_owned();
                let args = match table.get("args") {
                    None => Vec::new(),
                    Some(value) => value
                        .as_array()
                        .ok_or_else(wrong)?
                        .iter()
                        .map(|argument| match argument {
                            toml::Value::String(value) => Ok(DependencyArgument::Positional(value.clone())),
                            toml::Value::Table(named) if named.len() == 1 => named
                                .iter()
                                .next()
                                .and_then(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                                .map(|(key, value)| DependencyArgument::Named(key, value))
                                .ok_or_else(wrong),
                            _ => Err(wrong()),
                        })
                        .collect::<Result<Vec<_>, _>>()?,
                };

                Ok(Dependency { task, args })
            }
            _ => Err(wrong()),
        })
        .collect()
}

fn task_arguments(name: &str, value: Option<&toml::Value>) -> Result<Vec<TaskArgument>, String> {
    let wrong =
        || format!("{FILE}'s task `{name}` takes `args`, each a name or `{{ arg = , default = , choices = }}`.");
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let arguments = value
        .as_array()
        .ok_or_else(wrong)?
        .iter()
        .map(|item| match item {
            toml::Value::String(argument) => {
                Ok(TaskArgument { name: argument.clone(), default: None, choices: None })
            }
            toml::Value::Table(table) if table.keys().all(|key| ["arg", "default", "choices"].contains(&key.as_str())) => {
                let argument = table.get("arg").and_then(toml::Value::as_str).ok_or_else(wrong)?.to_owned();
                let default = match table.get("default") {
                    None => None,
                    Some(value) => Some(value.as_str().ok_or_else(wrong)?.to_owned()),
                };
                let choices = match table.get("choices") {
                    None => None,
                    Some(value) => Some(string_list(value).ok_or_else(wrong)?),
                };
                if let (Some(default), Some(choices)) = (&default, &choices)
                    && !choices.contains(default)
                {
                    return Err(format!(
                        "{FILE}'s task `{name}` has the default `{default}` for `{argument}`, which is none of its choices."
                    ));
                }

                Ok(TaskArgument { name: argument, default, choices })
            }
            _ => Err(wrong()),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if arguments.iter().skip_while(|argument| argument.default.is_none()).any(|argument| argument.default.is_none()) {
        return Err(format!("{FILE}'s task `{name}` needs a default for each argument after one that has a default."));
    }

    Ok(arguments)
}

/// Adds `composer.json`'s `extra`, `value`, to `manifest`'s, whose `sharp` key `sharp.toml`'s tables write.
fn extra(manifest: &mut Map<String, Value>, value: &Value) -> Result<(), String> {
    let Some(written) = value.as_object() else {
        return Err("composer.json's `extra` is a JSON object.".to_owned());
    };
    if written.contains_key("sharp") {
        return Err(format!(
            "composer.json's `extra.sharp` moved to {FILE}'s [server] and [extension-hosts.<name>] tables. Delete it."
        ));
    }
    let held = manifest.entry("extra").or_insert_with(|| Value::Object(Map::new()));
    if let Some(held) = held.as_object_mut() {
        held.extend(written.clone());
    }

    Ok(())
}

/// The refusal of the `composer.json` key `key` beside a `sharp.toml`, naming the table that replaced it, or none when
/// Composer installs from the key.
fn composer_refusal(key: &str) -> Option<String> {
    let refusal = match key {
        "name" => format!("composer.json's `name` moved to {FILE}'s [workspace] name. Delete it from composer.json."),
        "version" => format!("composer.json's `version` moved to {FILE}'s [workspace] version. Delete it."),
        "type" => {
            format!("composer.json's `type` has no place beside {FILE}, since the project is a project. Delete it.")
        }
        "autoload-dev" => format!(
            "composer.json's `autoload-dev` has no place beside {FILE}, since tests/ is the test folder. Delete it."
        ),
        _ => return None,
    };

    Some(refusal)
}

/// The string `key` of the `[workspace]` table `workspace`, or none when it has no such key.
fn workspace_string(workspace: &toml::Table, key: &str) -> Result<Option<String>, String> {
    match workspace.get(key) {
        None => Ok(None),
        Some(toml::Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(format!("{FILE}'s [workspace] {key} is a string.")),
    }
}

/// `{"psr-4": ...}`'s map of `prefix` to `folder`.
fn psr4(prefix: &str, folder: &str) -> Value {
    let mut map = Map::new();
    map.insert(prefix.to_owned(), Value::String(folder.to_owned()));

    Value::Object(map)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const WORKSPACE: &str = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n";

    #[test]
    fn an_override_takes_any_source_and_no_channel() {
        let text = format!(
            "{WORKSPACE}[dependency-overrides]\n\"a/git\" = {{ git = \"https://example.test/a\", rev = \"abc\" }}\n\
             \"a/path\" = {{ path = \"../a\" }}\n"
        );

        let read = packages(&text).unwrap().unwrap();

        assert_eq!(
            read.overrides,
            [
                ("a/git".to_owned(), From::Git("git+https://example.test/a?rev=abc".to_owned())),
                ("a/path".to_owned(), From::Folder { path: "../a".to_owned(), editable: false }),
            ]
        );
        let pinned = format!("{WORKSPACE}[dependency-overrides]\n\"a/b\" = {{ version = \"1\", channel = \"c\" }}\n");
        assert_eq!(packages(&pinned).unwrap_err(), "sharp.toml's [dependency-overrides] \"a/b\" takes no channel.");
    }

    #[test]
    fn a_platforms_tasks_stand_over_the_tasks_the_closest_last_and_say_nothing_about_packages() {
        let text = format!(
            "{WORKSPACE}[tasks]\nbuild = \"base\"\nserve = \"base\"\n[target.linux.tasks]\nbuild = \"linux\"\n\
             serve = \"linux\"\n[target.linux-64.tasks]\nbuild = \"linux-64\"\n"
        );
        let table: toml::Table = text.parse().unwrap();
        let line = |platform: &str, name: &str| match &tasks(&table, platform).unwrap()[name].command {
            Some(TaskCommandLine::Line(line)) => line.clone(),
            other => panic!("{other:?}"),
        };

        assert_eq!(line("linux-64", "build"), "linux-64");
        assert_eq!(line("linux-64", "serve"), "linux");
        assert_eq!(line("linux-aarch64", "build"), "linux");
        assert_eq!(line("osx-arm64", "build"), "base");
        assert_eq!(listed_packages(&table).unwrap(), None);
    }

    #[test]
    fn a_library_says_what_it_is_to_those_who_install_it() {
        let text = format!(
            "{WORKSPACE}library = true\ndescription = \"Money\"\nlicense = \"MIT\"\nreadme = \"README.md\"\n\
             repository = \"https://example.test/money\"\n"
        );

        let read = manifest(&text, None).unwrap();

        assert_eq!(read["description"], "Money");
        assert_eq!(read["license"], "MIT");
        assert_eq!(read["readme"], "README.md");
        assert_eq!(read["support"]["source"], "https://example.test/money");
        let composer = serde_json::json!({ "license": "GPL-2.0" });
        assert_eq!(
            manifest(&text, Some(&composer)).unwrap_err(),
            "composer.json's `license` is set in sharp.toml too. Delete it from composer.json."
        );
    }

    #[test]
    fn each_line_of_the_package_tables_is_read() {
        let text = format!(
            "{WORKSPACE}channels = [\"packagist\", {{ channel = \"https://repo.acme.test\", exclude-newer = false }}]\n\
             channel-priority = \"flexible\"\nexclude-newer = \"7d\"\nprerelease-mode = \"allow\"\n\
             solve-strategy = \"lowest\"\n\
             [dependencies]\n\"a/range\" = \"^1\"\n\
             \"a/pinned\" = {{ version = \"^2\", channel = \"https://repo.acme.test\" }}\n\
             \"a/git\" = {{ git = \"https://acme.test/g\", tag = \"v1\", subdirectory = \"php\" }}\n\
             \"a/path\" = {{ path = \"../p\", editable = true }}\n\"a/url\" = {{ url = \"https://acme.test/a.zip\" }}\n\
             [feature.test.dependencies]\n\"a/test\" = \"*\"\n[constraints]\n\"a/c\" = \">=1\"\n\
             [dependency-overrides]\n\"a/o\" = \"3.0.2\"\n[advisories]\nignore = [\"CVE-1\"]\n"
        );

        manifest(&text, None).unwrap();
        let read = packages(&text).unwrap().unwrap();

        let of = |name: &str| read.dependencies.iter().find(|one| one.name == name).unwrap().clone();
        assert_eq!(read.channels[0], Channel { name: "packagist".to_owned(), exclude_newer: None });
        assert_eq!(read.channels[1].exclude_newer, Some(None));
        assert_eq!(read.channel_priority.as_deref(), Some("flexible"));
        assert_eq!(read.exclude_newer.as_deref(), Some("7d"));
        assert_eq!(read.prerelease_mode.as_deref(), Some("allow"));
        assert_eq!(read.solve_strategy.as_deref(), Some("lowest"));
        assert_eq!(of("a/range").from, From::Channel { range: "^1".to_owned(), channel: None });
        let pinned = From::Channel { range: "^2".to_owned(), channel: Some("https://repo.acme.test".to_owned()) };
        assert_eq!(of("a/pinned").from, pinned);
        assert_eq!(of("a/git").from, From::Git("git+https://acme.test/g?tag=v1&subdirectory=php".to_owned()));
        assert_eq!(of("a/path").from, From::Folder { path: "../p".to_owned(), editable: true });
        assert_eq!(of("a/url").from, From::Archive("https://acme.test/a.zip".to_owned()));
        assert_eq!(of("a/test").feature.as_deref(), Some("test"));
        assert_eq!(read.constraints, [("a/c".to_owned(), ">=1".to_owned())]);
        assert_eq!(read.overrides, [("a/o".to_owned(), From::Channel { range: "3.0.2".to_owned(), channel: None })]);
        assert_eq!(read.ignored_advisories, ["CVE-1"]);
    }

    #[test]
    fn each_platform_takes_its_own_tables_and_the_closest_wins_a_name() {
        let text = format!(
            "{WORKSPACE}[dependencies]\n\"a/all\" = \"^1\"\n\"a/both\" = \"^1\"\n\
             [target.linux.dependencies]\n\"a/both\" = \"^2\"\n\"a/linux\" = \"*\"\n\
             [target.linux-64.dependencies]\n\"a/both\" = \"^3\"\n\
             [target.linux-aarch64.dependencies]\n\"a/arm\" = \"*\"\n\
             [target.osx.dependencies]\n\"a/mac\" = \"*\"\n\
             [target.osx-arm64.dependencies]\n\"a/silicon\" = \"*\"\n\
             [feature.test.target.linux-64.dependencies]\n\"a/test\" = \"*\"\n"
        );

        manifest(&text, None).unwrap();
        let read = packages(&text).unwrap().unwrap();

        let on = |platform: &str| {
            let mut taken: Vec<String> = read
                .on(platform)
                .into_iter()
                .map(|one| match &one.from {
                    From::Channel { range, .. } => format!("{} {range}", one.name),
                    _ => one.name.clone(),
                })
                .collect();
            taken.sort();

            taken
        };
        assert_eq!(on("linux-64"), ["a/all ^1", "a/both ^3", "a/linux *", "a/test *"]);
        assert_eq!(on("linux-aarch64"), ["a/all ^1", "a/arm *", "a/both ^2", "a/linux *"]);
        assert_eq!(on("osx-arm64"), ["a/all ^1", "a/both ^1", "a/mac *", "a/silicon *"]);
    }

    #[test]
    fn a_table_for_no_platform_and_a_table_a_platform_does_not_take_are_refused() {
        let refusal = |tables: &str| packages(&format!("{WORKSPACE}{tables}")).unwrap_err();

        assert_eq!(
            refusal("[target.linux64.dependencies]\n"),
            "sharp.toml's [target.linux64] is no platform. It takes: linux-64, linux-aarch64, osx-arm64, linux, osx."
        );
        assert_eq!(
            refusal("[feature.test.target.win-64.dependencies]\n"),
            "sharp.toml's [feature.test.target.win-64] is no platform. It takes: linux-64, linux-aarch64, osx-arm64, \
             linux, osx."
        );
        assert_eq!(
            refusal("[target.linux-64.constraints]\n"),
            "sharp.toml's [target.linux-64] has no `constraints`. It takes: dependencies, tasks, conda-dependencies."
        );
        assert_eq!(
            refusal("[feature.test.tasks]\n"),
            "sharp.toml's [feature.test] has no `tasks`. It takes: dependencies, target, services."
        );
    }

    #[test]
    fn a_package_with_two_sources_or_listed_in_both_files_is_refused() {
        let two = format!("{WORKSPACE}[dependencies]\n\"acme/fork\" = {{ git = \"g\", path = \"p\" }}\n");
        assert_eq!(packages(&two).unwrap_err(), "\"acme/fork\" names both git and path. A package has one source.");

        let listed = format!("{WORKSPACE}[dependencies]\n\"a/b\" = \"^1\"\n");
        let composer = serde_json::json!({"require": {"c/d": "1"}});
        assert_eq!(
            manifest(&listed, Some(&composer)).unwrap_err(),
            "this project lists packages in both sharp.toml and composer.json. Keep one."
        );
        manifest(WORKSPACE, Some(&composer)).unwrap();
        assert_eq!(packages(WORKSPACE).unwrap(), None);
    }

    #[test]
    fn a_workspace_namespace_is_the_psr_4_prefix_of_app() {
        let manifest = manifest("[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n", None).unwrap();

        assert_eq!(manifest.pointer("/autoload/psr-4/Acme\\Shop\\").and_then(Value::as_str), Some("app/"));
        assert_eq!(manifest.pointer("/autoload-dev/psr-4/Tests\\").and_then(Value::as_str), Some("tests/"));
    }

    #[test]
    fn a_container_table_reaches_the_manifest_and_an_unknown_key_is_refused() {
        let head = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme.Shop\"\n";

        let manifest = manifest(&format!("{head}[container]\nports = [8080]\n"), None).unwrap();
        let refusal = super::manifest(&format!("{head}[container]\nport = 8080\n"), None).unwrap_err();

        assert_eq!(manifest.pointer("/extra/sharp/container/ports/0").and_then(Value::as_i64), Some(8080));
        assert_eq!(
            refusal,
            "sharp.toml's [container] has no key `port`. It takes: base-image, env, labels, platforms, ports, registry, \
             repository, tags, user."
        );
    }

    #[test]
    fn a_composer_project_moves_its_packages_folders_and_settings() {
        let root = tempfile::tempdir().unwrap();
        for folder in ["database/seeders", "bootstrap"] {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        let composer = serde_json::json!({
            "name": "acme/shop", "type": "project", "scripts": {},
            "require": {"php": "^8.4", "ext-redis": "*", "laravel/framework": "^13.0",
                "heyjordanparker/php-sharp-composer": "0.1.0", "acme/paid": "^3.2.0"},
            "require-dev": {"phpunit/phpunit": "^12.0"},
            "autoload": {"psr-4": {"App\\": "app/", "Database\\Seeders\\": "database/seeders/",
                "Database\\Factories\\": "database/factories/"}, "classmap": ["bootstrap/"],
                "exclude-from-classmap": ["app/Generated/"]},
            "autoload-dev": {"psr-4": {"Tests\\Lib\\": "tests/lib/"}},
            "repositories": [{"type": "package", "package": {"name": "acme/paid", "version": "3.2.0",
                "dist": {"type": "zip", "url": "https://example.com/paid.zip"}}}],
            "extra": {"laravel": {"dont-discover": []}, "sharp": {"server": {"listen": "0.0.0.0:80"}}}
        });
        let lock = serde_json::json!({"packages": [{"name": "laravel/framework", "version": "v13.1.0"}]});
        let holds_class = |path: &std::path::Path| !path.ends_with("bootstrap");

        let moved = init(root.path(), &composer, Some(&lock), "0.24.1", &holds_class).unwrap();

        let table: toml::Table = moved.sharp_toml.parse().unwrap();
        assert_eq!(table["workspace"]["requires-sharp"].as_str(), Some("0.24.1"));
        assert_eq!(table["workspace"]["exclude"][0].as_str(), Some("app/Generated"));
        assert_eq!(table["server"]["listen"].as_str(), Some("0.0.0.0:80"));
        assert_eq!(table["dependencies"]["ext-redis"].as_str(), Some("*"));
        assert_eq!(table["dependencies"]["acme/shop-database"]["path"].as_str(), Some("database"));
        assert_eq!(table["feature"]["test"]["dependencies"]["phpunit/phpunit"].as_str(), Some("^12.0"));
        assert!(table["dependencies"].get("php").is_none());
        assert_eq!(moved.packages, 4);
        assert_eq!(table["dependencies"]["acme/paid"]["url"].as_str(), Some("https://example.com/paid.zip"));
        assert_eq!(moved.folders.len(), 1);
        assert_eq!(moved.folders[0].1["autoload"]["psr-4"]["Database\\Seeders\\"], "seeders/");
        assert_eq!(moved.locked[0].version, "v13.1.0");
        let kept = moved.composer_json.unwrap();
        assert_eq!(kept["autoload"]["psr-4"], serde_json::json!({"App\\": "app/"}));
        assert!(kept["extra"].get("sharp").is_none());
        let left_out = moved.left_out.join("\n");
        assert!(left_out.contains("`database/factories` is left out: it is gone"), "{left_out}");
        assert!(left_out.contains("`bootstrap` is left out: it holds no class"), "{left_out}");
        assert!(left_out.contains("`scripts`"), "{left_out}");
        manifest(&moved.sharp_toml, Some(&kept)).unwrap();
    }

    #[test]
    fn a_composer_json_beside_sharp_toml_keeps_the_autoload_and_extra_laravel_reads() {
        let text = "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\n[server]\nlisten = \"0.0.0.0:80\"\n";
        let composer = serde_json::json!({
            "autoload": {"psr-4": {"App\\": "app/"}},
            "extra": {"laravel": {"dont-discover": ["a/b"]}},
        });

        let moved = manifest(text, Some(&composer)).unwrap();

        assert_eq!(moved["extra"]["laravel"]["dont-discover"][0], "a/b");
        assert_eq!(moved["extra"]["sharp"]["server"]["listen"], "0.0.0.0:80");
        let refused = manifest(text, Some(&serde_json::json!({"extra": {"sharp": {}}}))).unwrap_err();
        assert!(refused.contains("extra.sharp"), "{refused}");
    }
}
