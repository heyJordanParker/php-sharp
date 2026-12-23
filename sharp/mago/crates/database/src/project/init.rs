//! What `sharp init` writes for a `composer.json` project: its `sharp.toml`, the packages its `composer.lock` holds, a
//! `composer.json` in each other folder whose code it autoloads, and each thing it leaves out.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Map;
use serde_json::Value;

use super::FILE;

/// The package that pins the PHP# release a Composer project builds with, which no `sharp.toml` lists.
const PINNING_PACKAGE: &str = "heyjordanparker/php-sharp-composer";

/// The keys of `composer.json` that say nothing a build needs.
const DROPPED_KEYS: [&str; 3] = ["$schema", "config", "php"];

/// A moved project.
#[derive(Debug)]
pub struct Moved {
    /// The text of `sharp.toml`.
    pub sharp_toml: String,
    /// What `composer.json` keeps for Laravel, or none where nothing reads it.
    pub composer_json: Option<Value>,
    /// Each folder that becomes a package of the project, with the `composer.json` it gets.
    pub folders: Vec<(String, Value)>,
    /// Each package `composer.lock` holds, which `sharp.lock` keeps at its version.
    pub locked: Vec<Locked>,
    /// How many packages `[dependencies]` and the `test` feature list, without the folders'.
    pub packages: usize,
    /// A line for each thing left out, with what to write instead.
    pub left_out: Vec<String>,
}

/// One package as `composer.lock` holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locked {
    pub name: String,
    pub version: String,
    /// Whether only the tests take it.
    pub test: bool,
}

/// The entries of one folder's `composer.json`, by kind.
#[derive(Default)]
struct Folder {
    psr4: BTreeMap<String, Vec<String>>,
    psr0: BTreeMap<String, Vec<String>>,
    classmap: Vec<String>,
    files: Vec<String>,
    excluded: Vec<String>,
    /// Whether an entry is the project's own, not only its tests'.
    production: bool,
}

/// Moves the project at `root`, whose `composer.json` is `composer` and whose `composer.lock` is `lock`.
///
/// `release` is the running `sharp`'s, and `holds_class` says whether a PHP file at or under a folder declares a class.
///
/// # Errors
///
/// When `composer.json` has no `name`, or no one namespace for `app/`.
pub fn init(
    root: &Path,
    composer: &Value,
    lock: Option<&Value>,
    release: &str,
    holds_class: &dyn Fn(&Path) -> bool,
) -> Result<Moved, String> {
    let Some(composer) = composer.as_object() else {
        return Err("composer.json is a JSON object.".to_owned());
    };
    let name = composer
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| "composer.json has no `name`. A project needs one to move.".to_owned())?;
    let autoload = composer.get("autoload").and_then(Value::as_object);
    let namespace = autoload
        .and_then(|autoload| autoload.get("psr-4"))
        .and_then(Value::as_object)
        .and_then(|psr4| {
            psr4.iter().find(|(_, folders)| strings(folders).iter().any(|folder| relative(folder) == "app"))
        })
        .map(|(prefix, _)| prefix.trim_end_matches('\\').replace('\\', "."))
        .filter(|namespace| !namespace.is_empty())
        .ok_or_else(|| "composer.json's autoload psr-4 needs a namespace for app/ to move.".to_owned())?;

    let mut left_out = Vec::new();
    let mut folders: BTreeMap<String, Folder> = BTreeMap::new();
    let mut excluded = Vec::new();
    for (section, production) in [("autoload", true), ("autoload-dev", false)] {
        let Some(entries) = composer.get(section).and_then(Value::as_object) else {
            continue;
        };
        for (kind, value) in entries {
            sort(root, section, kind, value, production, holds_class, &mut folders, &mut excluded, &mut left_out);
        }
    }
    // An exclude of a folder that becomes a package goes to that package, and any other stays the project's.
    let mut kept_excludes = Vec::new();
    for path in excluded {
        match path.split_once('/').and_then(|(top, rest)| Some((folders.get_mut(top)?, rest))) {
            Some((folder, rest)) => folder.excluded.push(rest.to_owned()),
            None => kept_excludes.push(path),
        }
    }

    let vendor_name = name.split('/').next().unwrap_or(name);
    let project_name = name.rsplit('/').next().unwrap_or(name);
    let mut dependencies = toml::Table::new();
    let mut test_dependencies = toml::Table::new();
    let mut channels = Vec::new();
    let mut packagist = true;
    let mut repositories = Vec::new();
    for repository in match composer.get("repositories") {
        Some(Value::Array(list)) => list.iter().collect(),
        Some(Value::Object(map)) => map
            .iter()
            .filter_map(|(key, value)| {
                if (key == "packagist.org" || key == "packagist") && value == &Value::Bool(false) {
                    packagist = false;

                    return None;
                }

                Some(value)
            })
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    } {
        let kind = repository.get("type").and_then(Value::as_str);
        let url = repository.get("url").and_then(Value::as_str);
        match (kind, url) {
            (Some("composer"), Some(url)) => channels.push(toml::Value::String(url.to_owned())),
            (Some("vcs" | "git" | "github" | "gitlab"), Some(url)) => repositories.push(Repository::Git(url)),
            (Some("path"), Some(url)) => repositories.push(Repository::Folder(url)),
            // A `package` repository defines packages of its own, each with the archive it is fetched from.
            (Some("package"), _) => {
                let defined = match repository.get("package") {
                    Some(Value::Array(list)) => list.iter().collect(),
                    Some(one) => vec![one],
                    None => Vec::new(),
                };
                for package in defined {
                    let Some(name) = package.get("name").and_then(Value::as_str) else {
                        continue;
                    };
                    match package.pointer("/dist/url").and_then(Value::as_str) {
                        Some(url) => repositories.push(Repository::Archive(name, url)),
                        None => left_out.push(format!(
                            "composer.json's `package` repository of {name} has no `dist.url`. Give its entry in \
                             {FILE} a `git`, `path` or `url`."
                        )),
                    }
                }
            }
            _ if repository.get("packagist.org") == Some(&Value::Bool(false))
                || repository.get("packagist") == Some(&Value::Bool(false)) =>
            {
                packagist = false;
            }
            // Its address may hold a password, so only its type is printed.
            _ => left_out.push(format!(
                "composer.json's `{}` repository has no place in {FILE}. List each of its packages with its `git`, \
                 `path` or `url`.",
                kind.unwrap_or("unnamed")
            )),
        }
    }

    let locked_entries =
        |section: &str| lock.and_then(|lock| lock.get(section)).and_then(Value::as_array).cloned().unwrap_or_default();
    let mut locked = Vec::new();
    let mut entries: BTreeMap<String, Value> = BTreeMap::new();
    for (section, test) in [("packages", false), ("packages-dev", true)] {
        for package in locked_entries(section) {
            let text = |key: &str| package.get(key).and_then(Value::as_str);
            let (Some(package_name), Some(version)) = (text("name"), text("version")) else {
                continue;
            };
            if package_name != PINNING_PACKAGE {
                locked.push(Locked { name: package_name.to_owned(), version: version.to_owned(), test });
            }
            entries.insert(package_name.to_owned(), package.clone());
        }
    }

    let mut pinned = entries.contains_key(PINNING_PACKAGE);
    let mut packages = 0;
    for (section, table) in [("require", &mut dependencies), ("require-dev", &mut test_dependencies)] {
        let Some(required) = composer.get(section).and_then(Value::as_object) else {
            continue;
        };
        for (package, range) in required {
            if package == PINNING_PACKAGE {
                pinned = true;
                continue;
            }
            // PHP# brings PHP and Composer's APIs itself.
            if package == "php" || package.starts_with("php-") || package.starts_with("composer-") {
                continue;
            }
            let range = range.as_str().unwrap_or("*");
            table.insert(package.clone(), entry(root, package, range, entries.get(package), &repositories));
            packages += 1;
        }
    }

    let mut made = Vec::new();
    for (top, folder) in folders {
        let package = format!("{vendor_name}/{project_name}-{}", top.to_ascii_lowercase());
        let table = if folder.production { &mut dependencies } else { &mut test_dependencies };
        table.insert(package.clone(), inline([("path", top.clone())]));
        made.push((top, folder_manifest(&package, folder)));
    }

    let mut workspace = toml::Table::new();
    workspace.insert("name".to_owned(), toml::Value::String(name.to_owned()));
    if let Some(version) = composer.get("version").and_then(Value::as_str) {
        workspace.insert("version".to_owned(), toml::Value::String(version.to_owned()));
    }
    workspace.insert("namespace".to_owned(), toml::Value::String(namespace));
    if !kept_excludes.is_empty() {
        let paths = kept_excludes.into_iter().map(toml::Value::String).collect();
        workspace.insert("exclude".to_owned(), toml::Value::Array(paths));
    }
    match composer.get("type").and_then(Value::as_str) {
        Some("library") => {
            workspace.insert("library".to_owned(), toml::Value::Boolean(true));
        }
        None | Some("project") => {}
        Some(other) => left_out.push(format!("composer.json's `type` {other} has no place in {FILE}.")),
    }
    if pinned {
        workspace.insert("requires-sharp".to_owned(), toml::Value::String(release.to_owned()));
    }
    if !channels.is_empty() || !packagist {
        if packagist {
            channels.push(toml::Value::String("packagist".to_owned()));
        }
        workspace.insert("channels".to_owned(), toml::Value::Array(channels));
    }

    let mut rest = toml::Table::new();
    let extra = composer.get("extra").and_then(Value::as_object);
    for key in ["server", "extension-hosts"] {
        if let Some(value) = extra.and_then(|extra| extra.get("sharp")).and_then(|sharp| sharp.get(key)) {
            let value = toml::Value::try_from(value)
                .map_err(|error| format!("composer.json's `{key}` has no TOML form: {error}"))?;
            rest.insert(key.to_owned(), value);
        }
    }
    let workspace = toml::Table::from_iter([("workspace".to_owned(), toml::Value::Table(workspace))]);
    let write = |table: &toml::Table| toml::to_string(table).map_err(|error| error.to_string());
    let mut sharp_toml = write(&workspace)?;
    if !rest.is_empty() {
        sharp_toml = format!("{sharp_toml}\n{}", write(&rest)?);
    }
    // A project with no `[dependencies]` table is one Composer still installs, so a moved one always has it.
    sharp_toml = [sharp_toml, "\n[dependencies]\n".to_owned(), lines(dependencies)].concat();
    if !test_dependencies.is_empty() {
        sharp_toml = [sharp_toml, "\n[feature.test.dependencies]\n".to_owned(), lines(test_dependencies)].concat();
    }

    let laravel = composer.get("require").and_then(|require| require.get("laravel/framework")).is_some();
    for key in composer.keys() {
        let moved =
            ["name", "version", "type", "autoload", "autoload-dev", "require", "require-dev", "repositories", "extra"];
        // Composer's own defaults need nothing.
        let default = matches!(
            (key.as_str(), &composer[key]),
            ("minimum-stability", Value::String(stability)) if stability == "stable"
        ) || key == "prefer-stable";
        if default || moved.contains(&key.as_str()) || DROPPED_KEYS.contains(&key.as_str()) {
            continue;
        }
        left_out.push(match key.as_str() {
            "scripts" => format!("composer.json's `scripts` is left out. Write each as a task in {FILE}'s [tasks]."),
            "minimum-stability" => {
                format!("composer.json's `minimum-stability` is left out. Write [workspace] prerelease-mode in {FILE}.")
            }
            key => format!("composer.json's `{key}` is left out: {FILE} has no place for it."),
        });
    }
    let kept_extra = extra.map(|extra| {
        extra.iter().filter(|(key, _)| *key != "sharp").map(|(key, value)| (key.clone(), value.clone())).collect()
    });
    let kept_extra: Map<String, Value> = kept_extra.unwrap_or_default();
    let composer_json = if laravel {
        // Laravel reads the app's namespace and its packages' settings from composer.json.
        let prefix = autoload
            .and_then(|autoload| autoload.get("psr-4"))
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(_, folders)| strings(folders).iter().any(|folder| relative(folder) == "app"))
            .map(|(prefix, folders)| (prefix.clone(), folders.clone()))
            .collect::<Map<_, _>>();
        let mut kept = serde_json::json!({ "autoload": { "psr-4": prefix } });
        if !kept_extra.is_empty() {
            kept["extra"] = Value::Object(kept_extra);
        }

        Some(kept)
    } else {
        for key in kept_extra.keys() {
            left_out.push(format!("composer.json's `extra.{key}` is left out: {FILE} has no place for it."));
        }

        None
    };

    Ok(Moved { sharp_toml, composer_json, folders: made, locked, packages, left_out })
}

/// Puts the entries of one autoload `kind` of `section` into the folder each is in. An entry inside `app/` or `tests/` is
/// none, since the build maps each class there.
#[allow(clippy::too_many_arguments)]
fn sort(
    root: &Path,
    section: &str,
    kind: &str,
    value: &Value,
    production: bool,
    holds_class: &dyn Fn(&Path) -> bool,
    folders: &mut BTreeMap<String, Folder>,
    excluded: &mut Vec<String>,
    left_out: &mut Vec<String>,
) {
    if kind == "exclude-from-classmap" {
        excluded.extend(strings(value).into_iter().map(relative));

        return;
    }
    let entries: Vec<(Option<&str>, &str)> = match value {
        Value::Object(map) => map
            .iter()
            .flat_map(|(prefix, folders)| {
                strings(folders).into_iter().map(move |folder| (Some(prefix.as_str()), folder))
            })
            .collect(),
        value => strings(value).into_iter().map(|path| (None, path)).collect(),
    };
    for (prefix, written) in entries {
        let path = relative(written);
        let top = path.split('/').next().unwrap_or_default();
        if top == "app" || top == "tests" {
            if kind == "files" {
                left_out.push(format!(
                    "composer.json's {section}.files `{path}` is left out: {FILE} loads classes. Move its functions into \
                     a class."
                ));
            }
            continue;
        }
        let at = root.join(&path);
        if !at.exists() || (kind != "files" && !holds_class(&at)) {
            let found = if at.exists() { "holds no class" } else { "is gone" };
            left_out.push(format!("composer.json's {section}.{kind} `{path}` is left out: it {found}."));
            continue;
        }
        let Some((top, rest)) = path.split_once('/').or_else(|| at.is_dir().then_some((path.as_str(), ""))) else {
            left_out.push(format!(
                "composer.json's {section}.{kind} `{path}` is left out: a file at the project's root is in no package. \
                 Move it into a folder."
            ));
            continue;
        };
        if top.is_empty() || top == "." {
            left_out.push(format!(
                "composer.json's {section}.{kind} of the whole project is left out. List the folder that holds the code."
            ));
            continue;
        }
        let folder = folders.entry(top.to_owned()).or_default();
        folder.production |= production;
        let rest = rest.to_owned();
        match (kind, prefix) {
            ("psr-4", Some(prefix)) => {
                folder
                    .psr4
                    .entry(prefix.to_owned())
                    .or_default()
                    .push(format!("{rest}/").trim_start_matches('/').to_owned());
            }
            ("psr-0", Some(prefix)) => folder.psr0.entry(prefix.to_owned()).or_default().push(rest),
            ("files", _) => folder.files.push(rest),
            _ => folder.classmap.push(if rest.is_empty() { "./".to_owned() } else { rest }),
        }
    }
}

/// The `composer.json` of the package `name` that holds `folder`'s entries.
fn folder_manifest(name: &str, folder: Folder) -> Value {
    let mut autoload = Map::new();
    let prefixed = |map: BTreeMap<String, Vec<String>>| {
        Value::Object(map.into_iter().map(|(prefix, paths)| (prefix, one_or_all(paths))).collect())
    };
    if !folder.psr4.is_empty() {
        autoload.insert("psr-4".to_owned(), prefixed(folder.psr4));
    }
    if !folder.psr0.is_empty() {
        autoload.insert("psr-0".to_owned(), prefixed(folder.psr0));
    }
    for (kind, paths) in
        [("classmap", folder.classmap), ("files", folder.files), ("exclude-from-classmap", folder.excluded)]
    {
        if !paths.is_empty() {
            autoload.insert(kind.to_owned(), Value::from(paths));
        }
    }

    serde_json::json!({ "name": name, "version": "1.0.0", "autoload": autoload })
}

fn one_or_all(mut paths: Vec<String>) -> Value {
    match paths.len() {
        1 => Value::String(paths.remove(0)),
        _ => Value::from(paths),
    }
}

/// Where a package comes from, as `composer.json`'s `repositories` names it.
enum Repository<'composer> {
    Git(&'composer str),
    Folder(&'composer str),
    /// The archive a `package` repository defines the package of this name by.
    Archive(&'composer str, &'composer str),
}

/// The `[dependencies]` value of `package`, asked for in `range`: its range for a registry's, and its source for a
/// folder's, a git repository's or an archive's.
fn entry(
    root: &Path,
    package: &str,
    range: &str,
    locked: Option<&Value>,
    repositories: &[Repository<'_>],
) -> toml::Value {
    let text = |path: &str| locked.and_then(|locked| locked.pointer(path)).and_then(Value::as_str);
    if text("/dist/type") == Some("path")
        && let Some(url) = text("/dist/url")
    {
        return inline([("path", url.to_owned())]);
    }
    let address = |url: &str| url.trim_end_matches('/').trim_end_matches(".git").to_owned();
    for repository in repositories {
        match repository {
            Repository::Git(url) => {
                if text("/source/url").is_some_and(|source| address(source) == address(url)) {
                    let version = text("/version").unwrap_or_default();
                    let at = match (range.strip_prefix("dev-"), text("/source/reference")) {
                        (Some(branch), _) => ("branch", branch.to_owned()),
                        (None, Some(reference)) => ("rev", reference.to_owned()),
                        (None, None) => ("tag", version.to_owned()),
                    };

                    return inline([("git", format!("git+{url}")), at]);
                }
            }
            Repository::Archive(name, url) => {
                if *name == package {
                    return inline([("url", text("/dist/url").unwrap_or(url).to_owned())]);
                }
            }
            Repository::Folder(url) => {
                let held = std::fs::read(root.join(url).join("composer.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
                if held.and_then(|held| Some(held.get("name")?.as_str()? == package)) == Some(true) {
                    return inline([("path", (*url).to_owned())]);
                }
            }
        }
    }

    toml::Value::String(range.to_owned())
}

/// One line for each package, with its source inline.
fn lines(table: toml::Table) -> String {
    let line = |(name, value): (String, toml::Value)| {
        [toml::Value::String(name).to_string(), " = ".to_owned(), value.to_string(), "\n".to_owned()].concat()
    };

    table.into_iter().map(line).collect()
}

fn inline<const KEYS: usize>(keys: [(&str, String); KEYS]) -> toml::Value {
    toml::Value::Table(keys.into_iter().map(|(key, value)| (key.to_owned(), toml::Value::String(value))).collect())
}

/// The string `value` is, or each string it lists.
fn strings(value: &Value) -> Vec<&str> {
    match value {
        Value::String(text) => vec![text],
        Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

/// `path` from the project's folder, with no `./` before it and no `/` after it.
fn relative(path: &str) -> String {
    path.trim_start_matches("./").trim_end_matches('/').to_owned()
}
