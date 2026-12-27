//! `vendor/`, laid out as Composer lays it: each package's files, the autoloader that loads their classes, the record of
//! what is installed, and each package's programs in `vendor/bin`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_database::file::FileId;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::Node;
use mago_syntax::parser::parse_file_content;
use md5::Digest;
use md5::Md5;
use regex::Regex;
use serde_json::Map;
use serde_json::Value;

use crate::install::InstallError;
use crate::lock::Package;
use crate::version::Version;

const CLASS_LOADER: &str = include_str!("../assets/ClassLoader.php");
const INSTALLED_VERSIONS: &str = include_str!("../assets/InstalledVersions.php");
const LICENSE: &str = include_str!("../assets/LICENSE");
const AUTOLOAD: &str = include_str!("../assets/autoload.php");
const AUTOLOAD_REAL: &str = include_str!("../assets/autoload_real.php");
const BIN_PHP: &str = include_str!("../assets/bin-php");
const BIN_SH: &str = include_str!("../assets/bin-sh");

/// The fields of a package's `composer.json` that `vendor/composer/installed.json` repeats.
const INSTALLED_FIELDS: &[&str] = &[
    "abandoned",
    "authors",
    "autoload",
    "autoload-dev",
    "bin",
    "conflict",
    "description",
    "extra",
    "funding",
    "homepage",
    "include-path",
    "keywords",
    "license",
    "provide",
    "replace",
    "require",
    "require-dev",
    "suggest",
    "support",
    "target-dir",
    "type",
];

/// The project the packages are installed into.
#[derive(Clone, Copy)]
pub struct Root<'project> {
    pub name: &'project str,
    pub version: &'project str,
    /// Where the project's own classes are, in the form of a `composer.json`'s `autoload`.
    pub autoload: &'project Value,
}

/// One locked package and the folder of the cache that holds its files.
pub struct Fetched<'lock> {
    pub package: &'lock Package,
    pub files: &'lock Path,
    /// Whether `vendor/` links to the folder, so an edit there is an edit of the installed package.
    pub editable: bool,
    /// Whether the folder is a project of the same workspace, which `vendor/` holds as a copy kept up to date.
    pub mirrored: bool,
}

/// One package as it is being installed.
struct Installed<'lock> {
    package: &'lock Package,
    manifest: Map<String, Value>,
}

/// A path of an autoload map, from `vendor/` or from the project's folder.
#[derive(Clone, PartialEq, Eq)]
struct Location {
    in_vendor: bool,
    /// Empty, or opening with `/`.
    path: String,
}

impl Location {
    /// The path of `written`, a path of the `autoload` of `package`, or of the project's own.
    fn new(package: Option<&str>, written: &str) -> Self {
        let mut path = package.map(|name| format!("/{name}")).unwrap_or_default();
        for part in written.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".") {
            path.push('/');
            path.push_str(part);
        }

        Self { in_vendor: package.is_some(), path }
    }

    fn on_disk(&self, project: &Path) -> PathBuf {
        let from = if self.in_vendor { project.join("vendor") } else { project.to_path_buf() };

        from.join(self.path.trim_start_matches('/'))
    }

    /// As a map's own file writes it.
    fn php(&self) -> String {
        let from = if self.in_vendor { "$vendorDir" } else { "$baseDir" };
        let path = if self.path.is_empty() && !self.in_vendor { "/" } else { &self.path };

        format!("{from} . {}", quoted(path))
    }

    /// As `autoload_static.php` writes it.
    fn static_php(&self) -> String {
        let from = if self.in_vendor { "/.." } else { "/../.." };

        format!("__DIR__ . '{from}' . {}", quoted(if self.path.is_empty() { "/" } else { &self.path }))
    }
}

/// The `autoload` of the project, which has no name, or of a package.
type Autoloaded<'from> = (Option<&'from str>, Option<&'from Map<String, Value>>);

/// The autoload maps of every package and of the project.
#[derive(Default)]
struct Maps {
    psr4: BTreeMap<String, Vec<Location>>,
    psr0: BTreeMap<String, Vec<Location>>,
    classes: BTreeMap<String, Location>,
    files: Vec<(String, Location)>,
}

/// Writes `vendor/` of the project in `project` for the locked packages, and takes out what an earlier restore left of
/// any other.
///
/// # Errors
///
/// When a package's `composer.json` can't be read, or a file can't be written.
pub fn write(project: &Path, root: &Root<'_>, packages: &[Fetched<'_>], production: bool) -> Result<(), InstallError> {
    let vendor = project.join("vendor");
    let composer = vendor.join("composer");
    let before = installed_before(&composer);

    let mut installed = Vec::new();
    for fetched in packages {
        let Fetched { package, files, editable, mirrored } = fetched;
        let manifest = manifest(package, files)?;
        let folder = vendor.join(&package.name);
        // A folder an earlier restore filled with these very files stays as it is.
        // A folder source has no hash, so nothing says its files are the ones installed.
        let kept = !package.h1.is_empty()
            && before
                .get(&package.name)
                .is_some_and(|(version, url)| *version == package.version && *url == package.url && folder.is_dir());
        if *mirrored {
            mirror(files, &folder)?;
        } else if !kept {
            remove(&folder)?;
            if *editable {
                point(files, &folder, !Path::new(&package.url).is_absolute())?;
            } else {
                copy(files, &folder)?;
            }
        }

        installed.push(Installed { package, manifest });
    }

    for name in before.keys().filter(|name| !installed.iter().any(|one| &one.package.name == *name)) {
        remove(&vendor.join(name))?;
        if let Some((namespace, _)) = name.split_once('/') {
            // Fails, and is left, while another package of the namespace is in it.
            drop(fs::remove_dir(vendor.join(namespace)));
        }
    }

    let sorted = sort(installed);
    let maps = maps(project, root, &sorted)?;
    let suffix = suffix(root, &sorted);

    save(&vendor.join("autoload.php"), &AUTOLOAD.replace("{suffix}", &suffix))?;
    save(&composer.join("ClassLoader.php"), CLASS_LOADER)?;
    save(&composer.join("InstalledVersions.php"), INSTALLED_VERSIONS)?;
    save(&composer.join("LICENSE"), LICENSE)?;
    save(&composer.join("autoload_psr4.php"), &map_file("autoload_psr4.php", &prefixes(&maps.psr4)))?;
    save(&composer.join("autoload_namespaces.php"), &map_file("autoload_namespaces.php", &prefixes(&maps.psr0)))?;
    let classes = entries(maps.classes.iter().map(|(class, at)| (quoted(class), at)));
    save(&composer.join("autoload_classmap.php"), &map_file("autoload_classmap.php", &classes))?;
    let files_map = composer.join("autoload_files.php");
    if maps.files.is_empty() {
        remove(&files_map)?;
    } else {
        let files = entries(maps.files.iter().map(|(id, at)| (quoted(id), at)));
        save(&files_map, &map_file("autoload_files.php", &files))?;
    }

    save(&composer.join("autoload_static.php"), &static_file(&suffix, &maps))?;
    save(&composer.join("autoload_real.php"), &real_file(&suffix, !maps.files.is_empty()))?;
    save(&composer.join("installed.php"), &installed_php(root, &sorted, production))?;
    save(&composer.join("installed.json"), &installed_json(&sorted, production))?;
    // Laravel writes these from the packages installed, and its script for Composer's `post-autoload-dump` deletes them.
    if sorted.iter().any(|one| one.package.name == "laravel/framework") {
        for cache in ["config.php", "packages.php", "services.php"] {
            remove(&project.join("bootstrap/cache").join(cache))?;
        }
    }
    programs(&vendor, &sorted)
}

/// The `composer.json` of a package's files.
fn manifest(package: &Package, files: &Path) -> Result<Map<String, Value>, InstallError> {
    let refused = |cause: String| InstallError::Archive {
        url: package.url.clone(),
        cause: format!("its composer.json can't be read: {cause}"),
    };
    if let Some(manifest) = crate::source::sharp_manifest(files).map_err(refused)? {
        return Ok(manifest);
    }
    match fs::read(files.join("composer.json")) {
        Ok(text) => serde_json::from_slice(&text).map_err(|error| refused(error.to_string())),
        // A source with no `composer.json` is the files alone.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(error) => Err(refused(error.to_string())),
    }
}

/// The version and address of each package an earlier restore installed.
fn installed_before(composer: &Path) -> HashMap<String, (String, String)> {
    let written = fs::read(composer.join("installed.json")).ok();
    let written = written.and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let entry = |package: &Value| {
        let name = package.get("name")?.as_str()?;
        let version = package.get("version")?.as_str()?.to_owned();
        let url = package.get("dist")?.get("url")?.as_str()?.to_owned();

        crate::source::is_package_name(name).then(|| (name.to_owned(), (version, url)))
    };

    written
        .as_ref()
        .and_then(|written| written.get("packages"))
        .and_then(Value::as_array)
        .map(|packages| packages.iter().filter_map(entry).collect())
        .unwrap_or_default()
}

fn unwritten(path: &Path) -> impl FnOnce(io::Error) -> InstallError {
    let path = path.to_path_buf();

    move |cause| InstallError::Cache { path, cause }
}

fn save(path: &Path, text: &str) -> Result<(), InstallError> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(unwritten(folder))?;
    }

    // A file that holds it already stays, so nothing that watches `vendor/` sees a change.
    if fs::read(path).is_ok_and(|held| held == text.as_bytes()) {
        return Ok(());
    }

    fs::write(path, text).map_err(unwritten(path))
}

/// Removes a file or folder of `vendor/`, if it is there.
fn remove(path: &Path) -> Result<(), InstallError> {
    let removed = match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };

    match removed {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(unwritten(path)(error)),
        _ => Ok(()),
    }
}

/// What the copy of a neighbor in `vendor/` leaves out.
const LEFT_OUT: [&str; 4] = ["vendor", ".sharp", "tests", ".env"];

/// Makes `to` the copy of the project in `from`.
///
/// Each file whose size or time changed is copied, and each one the project no longer has is deleted. A copied file is
/// read-only, as a Go module's cache is, so no edit goes to it.
///
/// # Errors
///
/// When a file can't be read or written.
pub fn mirror(from: &Path, to: &Path) -> Result<(), InstallError> {
    if fs::symlink_metadata(to).is_ok_and(|found| !found.is_dir()) {
        remove(to)?;
    }
    mirror_folder(from, to, true)
}

fn mirror_folder(from: &Path, to: &Path, top: bool) -> Result<(), InstallError> {
    fs::create_dir_all(to).map_err(unwritten(to))?;
    let mut held = HashSet::default();
    for entry in fs::read_dir(from).map_err(unwritten(from))? {
        let entry = entry.map_err(unwritten(from))?;
        let name = entry.file_name();
        if top && LEFT_OUT.iter().any(|left| name == *left) {
            continue;
        }
        let (source, target) = (entry.path(), to.join(&name));
        held.insert(name);
        let kind = entry.file_type().map_err(unwritten(&source))?;
        if kind.is_dir() {
            if fs::symlink_metadata(&target).is_ok_and(|found| !found.is_dir()) {
                remove(&target)?;
            }
            mirror_folder(&source, &target, false)?;
            continue;
        }

        let found = fs::symlink_metadata(&source).map_err(unwritten(&source))?;
        let written = found.modified().map_err(unwritten(&source))?;
        let same = fs::symlink_metadata(&target).is_ok_and(|copy| {
            copy.file_type() == found.file_type()
                && copy.len() == found.len()
                && copy.modified().is_ok_and(|copied| copied == written)
        });
        if same {
            continue;
        }
        remove(&target)?;
        if kind.is_symlink() {
            link(&source, &target)?;
            continue;
        }
        fs::copy(&source, &target).map_err(unwritten(&target))?;
        let copy = fs::File::options().write(true).open(&target).map_err(unwritten(&target))?;
        copy.set_modified(written).map_err(unwritten(&target))?;
        let mut permissions = found.permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&target, permissions).map_err(unwritten(&target))?;
    }
    for entry in fs::read_dir(to).map_err(unwritten(to))? {
        let entry = entry.map_err(unwritten(to))?;
        if !held.contains(&entry.file_name()) {
            remove(&entry.path())?;
        }
    }

    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), InstallError> {
    fs::create_dir_all(to).map_err(unwritten(to))?;
    for entry in fs::read_dir(from).map_err(unwritten(from))? {
        let entry = entry.map_err(unwritten(from))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type().map_err(unwritten(&source))?;
        if kind.is_dir() {
            copy(&source, &target)?;
        } else if kind.is_symlink() {
            link(&source, &target)?;
        } else {
            fs::copy(&source, &target).map_err(unwritten(&target))?;
        }
    }

    Ok(())
}

#[cfg(unix)]
fn link(source: &Path, target: &Path) -> Result<(), InstallError> {
    let leads = fs::read_link(source).map_err(unwritten(source))?;

    std::os::unix::fs::symlink(leads, target).map_err(unwritten(target))
}

/// The cache holds no link where none can be made.
#[cfg(not(unix))]
fn link(source: &Path, target: &Path) -> Result<(), InstallError> {
    fs::copy(source, target).map_err(unwritten(target)).map(drop)
}

/// Makes `target` a link to the folder `source`. As Composer links a path repository, a folder the project names by a
/// relative path is linked by one, so the link holds wherever the two move together.
#[cfg(unix)]
fn point(source: &Path, target: &Path, relative: bool) -> Result<(), InstallError> {
    let mut leads = fs::canonicalize(source).map_err(unwritten(source))?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(unwritten(parent))?;
        if relative {
            let from = fs::canonicalize(parent).map_err(unwritten(parent))?;
            let shared = from.components().zip(leads.components()).take_while(|(one, other)| one == other).count();
            leads = from
                .components()
                .skip(shared)
                .map(|_| Component::ParentDir)
                .chain(leads.components().skip(shared))
                .collect();
        }
    }

    std::os::unix::fs::symlink(leads, target).map_err(unwritten(target))
}

/// Where a link can't be made, the folder's files are copied.
#[cfg(not(unix))]
fn point(source: &Path, target: &Path, _relative: bool) -> Result<(), InstallError> {
    copy(source, target)
}

/// Composer's order: a package comes after each one it requires, and packages no other requires come last.
fn sort(mut packages: Vec<Installed<'_>>) -> Vec<Installed<'_>> {
    fn weight<'name>(
        name: &'name str,
        users: &HashMap<&'name str, Vec<&'name str>>,
        known: &mut HashMap<&'name str, i64>,
        seen: &mut BTreeSet<&'name str>,
    ) -> i64 {
        if let Some(weight) = known.get(name) {
            return *weight;
        }
        if !seen.insert(name) {
            return 0;
        }

        let mut total = 0;
        for user in users.get(name).into_iter().flatten() {
            total -= 1 - weight(user, users, known, seen);
        }
        seen.remove(name);
        known.insert(name, total);

        total
    }

    packages.sort_by(|a, b| a.package.name.cmp(&b.package.name));
    let mut users: HashMap<&str, Vec<&str>> = HashMap::default();
    for one in &packages {
        for required in one.package.require.keys() {
            users.entry(required.as_str()).or_default().push(&one.package.name);
        }
    }

    let (mut known, mut seen) = (HashMap::default(), BTreeSet::new());
    let weights: HashMap<String, i64> = packages
        .iter()
        .map(|one| (one.package.name.clone(), weight(&one.package.name, &users, &mut known, &mut seen)))
        .collect();
    packages.sort_by_key(|one| weights.get(&one.package.name).copied().unwrap_or(0));

    packages
}

/// The strings of `value`, a path or a list of paths.
fn strings(value: Option<&Value>) -> Vec<&str> {
    match value {
        Some(Value::String(one)) => vec![one],
        Some(Value::Array(many)) => many.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn maps(project: &Path, root: &Root<'_>, sorted: &[Installed<'_>]) -> Result<Maps, InstallError> {
    let own = (None, root.autoload.as_object());
    let of = |one: &'_ Installed<'_>| (one.package.name.clone(), one.manifest.get("autoload").cloned());
    let packages: Vec<(String, Option<Value>)> = sorted.iter().map(of).collect();
    let packages =
        packages.iter().map(|(name, autoload)| (Some(name.as_str()), autoload.as_ref().and_then(Value::as_object)));
    // The project first, then each package before the ones it requires: the first to name a class or a folder wins.
    let mut every: Vec<Autoloaded<'_>> = packages.collect();
    every.reverse();
    every.insert(0, own);

    let excluded = excluded(project, &every);
    let mut maps = Maps::default();
    for (package, autoload) in &every {
        let Some(autoload) = autoload else {
            continue;
        };
        for (kind, map) in [("psr-4", &mut maps.psr4), ("psr-0", &mut maps.psr0)] {
            for (prefix, folders) in autoload.get(kind).and_then(Value::as_object).into_iter().flatten() {
                let folders = strings(Some(folders)).into_iter().map(|folder| Location::new(*package, folder));
                map.entry(prefix.clone()).or_default().extend(folders);
            }
        }
        for written in strings(autoload.get("classmap")) {
            scan(project, &Location::new(*package, written), excluded.as_ref(), &mut maps.classes)?;
        }
    }

    // A file is loaded after the files of every package it requires, so the project's come last.
    for (package, autoload) in every.iter().skip(1).rev().chain(std::iter::once(&every[0])) {
        for written in strings(autoload.and_then(|autoload| autoload.get("files"))) {
            let id = Md5::digest(format!("{}:{written}", package.unwrap_or(root.name)));
            let id = id.iter().fold(String::new(), |mut id, byte| {
                let _ = write!(id, "{byte:02x}");

                id
            });
            maps.files.push((id, Location::new(*package, written)));
        }
    }

    let versions = Location { in_vendor: true, path: "/composer/InstalledVersions.php".to_owned() };
    maps.classes.insert("Composer\\InstalledVersions".to_owned(), versions);

    Ok(maps)
}

/// The paths every `exclude-from-classmap` names, as one pattern. `*` stands for part of one name, and `**` for more.
fn excluded(project: &Path, every: &[Autoloaded<'_>]) -> Option<Regex> {
    let mut patterns = Vec::new();
    for (package, autoload) in every {
        let base = Location::new(*package, "").on_disk(project);
        for written in strings(autoload.and_then(|autoload| autoload.get("exclude-from-classmap"))) {
            let pattern = regex::escape(written.trim_matches('/')).replace(r"\*\*", ".+?").replace(r"\*", "[^/]+?");
            patterns.push(format!("{}/{pattern}", regex::escape(&base.to_string_lossy())));
        }
    }

    if patterns.is_empty() { None } else { Regex::new(&format!("^(?:{})(?:$|/)", patterns.join("|"))).ok() }
}

/// Adds the classes of the PHP files at `at`, a file or a folder, that no earlier one declared.
fn scan(
    project: &Path,
    at: &Location,
    excluded: Option<&Regex>,
    classes: &mut BTreeMap<String, Location>,
) -> Result<(), InstallError> {
    let path = at.on_disk(project);
    if excluded.is_some_and(|excluded| excluded.is_match(&path.to_string_lossy())) {
        return Ok(());
    }

    if path.is_dir() {
        let entries = fs::read_dir(&path).map_err(unwritten(&path))?;
        let mut names = entries
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()
            .map_err(unwritten(&path))?;
        names.sort();
        for name in names {
            let inside = Location { in_vendor: at.in_vendor, path: format!("{}/{name}", at.path) };
            scan(project, &inside, excluded, classes)?;
        }

        return Ok(());
    }

    if !path.extension().is_some_and(|extension| extension == "php" || extension == "inc" || extension == "hh") {
        return Ok(());
    }

    let source = fs::read(&path).map_err(unwritten(&path))?;
    for class in declared(&source) {
        classes.entry(class).or_insert_with(|| at.clone());
    }

    Ok(())
}

/// The full name of each class, interface, trait and enum `source` declares.
fn declared(source: &[u8]) -> Vec<String> {
    let arena = LocalArena::new();
    let program = parse_file_content(&arena, FileId::zero(), source);
    let mut classes = Vec::new();
    for statement in program.statements.iter() {
        let node = Node::Statement(statement);
        let namespace = node
            .filter_map(|node| match node {
                Node::Namespace(namespace) => namespace.name.as_ref().map(|name| name.value()),
                _ => None,
            })
            .first()
            .map(|name| format!("{}\\", String::from_utf8_lossy(name)))
            .unwrap_or_default();
        let names = node.filter_map(|node| match node {
            Node::Class(class) => Some(class.name.value),
            Node::Interface(interface) => Some(interface.name.value),
            Node::Trait(used) => Some(used.name.value),
            Node::Enum(cases) => Some(cases.name.value),
            _ => None,
        });
        classes.extend(names.into_iter().map(|name| format!("{namespace}{}", String::from_utf8_lossy(name))));
    }

    classes
}

/// The end of the names of this autoloader's classes, which keeps two projects' autoloaders apart.
fn suffix(root: &Root<'_>, sorted: &[Installed<'_>]) -> String {
    let mut of = Md5::new();
    of.update(root.name);
    for one in sorted {
        of.update(&one.package.h1);
    }

    of.finalize().iter().fold(String::new(), |mut suffix, byte| {
        let _ = write!(suffix, "{byte:02x}");

        suffix
    })
}

/// A PHP string literal.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

fn map_file(name: &str, entries: &str) -> String {
    format!(
        "<?php\n\n// {name} @generated by Composer\n\n$vendorDir = dirname(__DIR__);\n\
         $baseDir = dirname($vendorDir);\n\nreturn array(\n{entries});\n"
    )
}

/// The entries of a map of names to one path each.
fn entries<'maps>(paths: impl Iterator<Item = (String, &'maps Location)>) -> String {
    paths.fold(String::new(), |mut entries, (name, at)| {
        let _ = writeln!(entries, "    {name} => {},", at.php());

        entries
    })
}

/// The entries of a map of prefixes, the longer of two that share their start first.
fn prefixes(map: &BTreeMap<String, Vec<Location>>) -> String {
    map.iter().rev().fold(String::new(), |mut entries, (prefix, folders)| {
        let folders: Vec<String> = folders.iter().map(Location::php).collect();
        let _ = writeln!(entries, "    {} => array({}),", quoted(prefix), folders.join(", "));

        entries
    })
}

/// How a PHP array is laid out: as `var_export` does, which `autoload_static.php` holds, or with each array opening on
/// its key's line, which `installed.php` holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Exported,
    Installed,
}

/// A PHP array at `depth` spaces.
fn array(entries: &[(String, Entry)], depth: usize, layout: Layout) -> String {
    let pad = " ".repeat(depth);
    let exported = layout == Layout::Exported;
    let mut text = if exported { "array (\n" } else { "array(\n" }.to_owned();
    for (key, entry) in entries {
        let _ = match entry {
            Entry::Value(value) => writeln!(text, "{pad}    {key} => {value},"),
            Entry::Array(inside) => {
                let inside = array(inside, depth + 4, layout);
                if exported {
                    writeln!(text, "{pad}    {key} =>\n{pad}    {inside},")
                } else {
                    writeln!(text, "{pad}    {key} => {inside},")
                }
            }
        };
    }
    let _ = write!(text, "{pad})");

    text
}

enum Entry {
    Value(String),
    Array(Vec<(String, Entry)>),
}

fn list(folders: &[Location]) -> Entry {
    let numbered = folders.iter().enumerate();

    Entry::Array(numbered.map(|(at, folder)| (at.to_string(), Entry::Value(folder.static_php()))).collect())
}

/// The entries of a map of prefixes, grouped by the first character of each.
fn grouped(map: &BTreeMap<String, Vec<Location>>, entry: impl Fn(&str, &[Location]) -> Entry) -> Vec<(String, Entry)> {
    let mut groups: Vec<(String, Entry)> = Vec::new();
    for (prefix, folders) in map.iter().rev().filter(|(prefix, _)| !prefix.is_empty()) {
        let first = quoted(&prefix.chars().take(1).collect::<String>());
        if groups.last().is_none_or(|(key, _)| *key != first) {
            groups.push((first, Entry::Array(Vec::new())));
        }
        if let Some((_, Entry::Array(group))) = groups.last_mut() {
            group.push((quoted(prefix), entry(prefix, folders)));
        }
    }

    groups
}

fn static_file(suffix: &str, maps: &Maps) -> String {
    let psr4: Vec<(String, Entry)> = maps
        .psr4
        .iter()
        .rev()
        .filter(|(prefix, _)| !prefix.is_empty())
        .map(|(prefix, folders)| (quoted(prefix), list(folders)))
        .collect();
    let fallback = |map: &BTreeMap<String, Vec<Location>>| match map.get("").map(|folders| list(folders)) {
        Some(Entry::Array(folders)) => folders,
        _ => Vec::new(),
    };
    let files = maps.files.iter().map(|(id, at)| (format!("'{id}'"), Entry::Value(at.static_php())));
    let classes = maps.classes.iter().map(|(class, at)| (quoted(class), Entry::Value(at.static_php())));

    let properties = [
        ("prefixLengthsPsr4", grouped(&maps.psr4, |prefix, _| Entry::Value(prefix.len().to_string()))),
        ("prefixDirsPsr4", psr4),
        ("fallbackDirsPsr4", fallback(&maps.psr4)),
        ("prefixesPsr0", grouped(&maps.psr0, |_, folders| list(folders))),
        ("fallbackDirsPsr0", fallback(&maps.psr0)),
        ("classMap", classes.collect()),
    ];

    let mut text = format!(
        "<?php\n\n// autoload_static.php @generated by Composer\n\nnamespace Composer\\Autoload;\n\n\
         class ComposerStaticInit{suffix}\n{{\n"
    );
    let files: Vec<(String, Entry)> = files.collect();
    if !files.is_empty() {
        let _ = write!(text, "    public static $files = {};\n\n", array(&files, 4, Layout::Exported));
    }
    let properties: Vec<_> = properties.iter().filter(|(_, entries)| !entries.is_empty()).collect();
    for (name, entries) in &properties {
        let _ = write!(text, "    public static ${name} = {};\n\n", array(entries, 4, Layout::Exported));
    }
    text.push_str(
        "    public static function getInitializer(ClassLoader $loader)\n    {\n        \
         return \\Closure::bind(function () use ($loader) {\n",
    );
    for (name, _) in &properties {
        let _ = writeln!(text, "            $loader->{name} = ComposerStaticInit{suffix}::${name};");
    }
    text.push_str("\n        }, null, ClassLoader::class);\n    }\n}\n");

    text
}

/// `autoload_real.php`, without the step that loads files when no package has one.
fn real_file(suffix: &str, loads_files: bool) -> String {
    let real = AUTOLOAD_REAL.replace("{suffix}", suffix);
    if loads_files {
        return real;
    }

    match (real.find("        $filesToLoad"), real.find("        return $loader;\n    }\n}")) {
        (Some(from), Some(to)) => format!("{}{}", &real[..from], &real[to..]),
        _ => real,
    }
}

/// The alias a package's branch is released under.
fn aliases(package: &Package) -> Vec<String> {
    package.alias.iter().cloned().collect()
}

/// The version in the four numbers Composer compares.
fn normalized(written: &str) -> String {
    Version::parse(written).map_or_else(|| written.to_owned(), |version| version.normalized())
}

fn installed_php(root: &Root<'_>, sorted: &[Installed<'_>], production: bool) -> String {
    #[derive(Default)]
    struct Record {
        fields: Vec<(String, Entry)>,
        dev: bool,
        replaced: BTreeSet<String>,
        provided: BTreeSet<String>,
    }

    let text = |text: &str| Entry::Value(quoted(text));
    let aliased = |aliases: Vec<String>| {
        if aliases.is_empty() {
            return Entry::Value("array()".to_owned());
        }
        let numbered = aliases.iter().enumerate();

        Entry::Array(numbered.map(|(at, alias)| (at.to_string(), Entry::Value(quoted(alias)))).collect())
    };
    // `from` is the path of the folder from `vendor/composer/`.
    let described = |version: &str, kind: &str, from: &str, aliases: Vec<String>, commit: Option<&str>| {
        vec![
            ("'pretty_version'".to_owned(), text(version)),
            ("'version'".to_owned(), text(&normalized(version))),
            ("'reference'".to_owned(), Entry::Value(commit.map_or_else(|| "null".to_owned(), quoted))),
            ("'type'".to_owned(), text(kind)),
            ("'install_path'".to_owned(), Entry::Value(format!("__DIR__ . {}", quoted(from)))),
            ("'aliases'".to_owned(), aliased(aliases)),
        ]
    };

    let mut records: BTreeMap<&str, Record> = BTreeMap::new();
    records.entry(root.name).or_default().fields = described(root.version, "library", "/../../", Vec::new(), None);
    for Installed { package, manifest } in sorted {
        let kind = manifest.get("type").and_then(Value::as_str).unwrap_or("library");
        let from = format!("/../{}", package.name);
        let dev = !package.features.is_empty();
        let record = records.entry(&package.name).or_default();
        // A git package's commit is the reference `sharp.lock` holds.
        let commit = package.url.strip_prefix("git+").and_then(|url| url.split_once('#')).map(|(_, commit)| commit);
        record.fields = described(&package.version, kind, &from, aliases(package), commit);
        record.dev = dev;
    }
    for Installed { package, .. } in sorted {
        for (links, replaces) in [(&package.replace, true), (&package.provide, false)] {
            // A name with no `/` is the platform's, which no package is installed as.
            for (name, range) in links.iter().filter(|(name, _)| name.contains('/')) {
                let range = if range == "self.version" { &package.version } else { range };
                let dev = !package.features.is_empty();
                let new = !records.contains_key(name.as_str());
                let record = records.entry(name).or_default();
                // What any package of the project's own needs is no development requirement.
                record.dev = if new { dev } else { record.dev && dev };
                let ranges = if replaces { &mut record.replaced } else { &mut record.provided };
                ranges.insert(range.clone());
            }
        }
    }

    let dev = |dev: bool| ("'dev_requirement'".to_owned(), Entry::Value(dev.to_string()));
    let versions = records.into_iter().map(|(name, record)| {
        let mut fields = record.fields;
        fields.push(dev(record.dev));
        for (key, ranges) in [("'replaced'", record.replaced), ("'provided'", record.provided)] {
            if !ranges.is_empty() {
                fields.push((key.to_owned(), aliased(ranges.into_iter().collect())));
            }
        }

        (quoted(name), Entry::Array(fields))
    });

    let mut own = vec![("'name'".to_owned(), text(root.name))];
    own.extend(described(root.version, "library", "/../../", Vec::new(), None));
    own.push(("'dev'".to_owned(), Entry::Value((!production).to_string())));
    let whole = [("'root'".to_owned(), Entry::Array(own)), ("'versions'".to_owned(), Entry::Array(versions.collect()))];

    format!("<?php return {};\n", array(&whole, 0, Layout::Installed))
}

fn installed_json(sorted: &[Installed<'_>], production: bool) -> String {
    let mut sorted: Vec<&Installed<'_>> = sorted.iter().collect();
    sorted.sort_by(|a, b| a.package.name.cmp(&b.package.name));

    let packages: Vec<Value> = sorted
        .iter()
        .map(|Installed { package, manifest }| {
            let repeated = manifest.iter().filter(|(field, _)| INSTALLED_FIELDS.contains(&field.as_str()));
            let mut entry: Map<String, Value> = repeated.map(|(field, value)| (field.clone(), value.clone())).collect();
            entry.insert("name".to_owned(), Value::from(package.name.as_str()));
            entry.insert("version".to_owned(), Value::from(package.version.as_str()));
            entry.insert("version_normalized".to_owned(), Value::from(normalized(&package.version)));
            entry.insert("dist".to_owned(), serde_json::json!({ "type": "zip", "url": package.url }));
            entry.insert("installation-source".to_owned(), Value::from("dist"));
            entry.insert("install-path".to_owned(), Value::from(format!("../{}", package.name)));

            Value::Object(entry)
        })
        .collect();
    let features = sorted.iter().filter(|one| !one.package.features.is_empty());
    let whole = serde_json::json!({
        "packages": packages,
        "dev": !production,
        "dev-package-names": features.map(|one| one.package.name.as_str()).collect::<Vec<_>>(),
    });

    format!("{whole:#}\n")
}

/// Writes each package's programs into `vendor/bin`, each a proxy that runs the package's own file.
fn programs(vendor: &Path, sorted: &[Installed<'_>]) -> Result<(), InstallError> {
    let folder = vendor.join("bin");
    remove(&folder)?;
    for Installed { package, manifest } in sorted {
        for written in strings(manifest.get("bin")) {
            let inside = Location::new(Some(&package.name), written);
            let file = &inside.path[1..];
            let Some((parent, name)) = file.rsplit_once('/') else {
                continue;
            };
            // A program the archive lacks, or one outside its package, gets no proxy.
            if file.split('/').any(|part| part == "..") {
                continue;
            }
            let Ok(source) = fs::read(vendor.join(file)) else {
                continue;
            };

            let first = source.split(|&byte| byte == b'\n').next().unwrap_or_default();
            let is_php = source.starts_with(b"<?php") || (first.starts_with(b"#!") && first.ends_with(b"php"));
            let proxy = if is_php {
                BIN_PHP.replace("{file}", file)
            } else {
                BIN_SH.replace("{folder}", parent).replace("{name}", name)
            };
            let at = folder.join(name);
            save(&at, &proxy)?;
            executable(&at)?;
            // The proxy runs the package's own file, whose archive may not mark it as a program.
            executable(&vendor.join(file))?;
        }
    }

    Ok(())
}

#[cfg(unix)]
fn executable(path: &Path) -> Result<(), InstallError> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(unwritten(path))
}

#[cfg(not(unix))]
fn executable(_: &Path) -> Result<(), InstallError> {
    Ok(())
}
