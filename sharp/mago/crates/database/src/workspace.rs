//! Where a command runs: its project, the workspace the project is in, and the settings each `sharp.toml` holds with
//! the files it includes.
//!
//! A workspace is Cargo's virtual workspace: a root whose `sharp.toml` lists `members` and holds no app, and members
//! that share its one `sharp.lock`. A member finds its root above it, takes what the root's
//! `[workspace.dependencies]` holds with `{ workspace = true }`, and takes the root's `requires-sharp`.

use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use toml::Table;
use toml::Value;

use crate::project::FILE;
use crate::project::LOCK;

/// The top-level key of `sharp.toml` that lists the files it includes.
pub const INCLUDE: &str = "include";

/// The keys of `[workspace]` the root of a workspace takes.
const ROOT_KEYS: [&str; 10] = [
    "name",
    "members",
    "exclude",
    "dependencies",
    "requires-sharp",
    "channels",
    "channel-priority",
    "exclude-newer",
    "prerelease-mode",
    "solve-strategy",
];

/// The tables the root of a workspace takes.
const ROOT_TABLES: [&str; 6] = ["workspace", "tasks", "target", "constraints", "dependency-overrides", "advisories"];

/// The keys and tables that are written at the root alone, and hold for every member.
const AT_THE_ROOT: [&str; 8] = [
    "channels",
    "channel-priority",
    "exclude-newer",
    "prerelease-mode",
    "solve-strategy",
    "constraints",
    "dependency-overrides",
    "advisories",
];

/// What one project's `sharp.toml` says, with each file it includes joined in.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub table: Table,
    /// The files the settings came from: the `sharp.toml`, then each it includes.
    pub files: Vec<PathBuf>,
}

impl Settings {
    fn workspace(&self) -> Option<&Table> {
        self.table.get("workspace").and_then(Value::as_table)
    }

    fn key(&self, key: &str) -> Option<&Value> {
        self.workspace().and_then(|workspace| workspace.get(key))
    }
}

/// A project that shares its workspace's lock.
#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    /// Its folder.
    pub folder: PathBuf,
    /// Its folder from the root's, with `/` between the parts, which names its environment in `sharp.lock`.
    pub path: String,
    pub settings: Settings,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    /// The folder that holds `sharp.lock`.
    pub root: PathBuf,
    pub settings: Settings,
    /// In path order.
    pub members: Vec<Member>,
    /// The folders `members` matches that still list their packages in `composer.json`, by their paths from the root.
    pub skipped: Vec<String>,
}

impl Workspace {
    /// The folders of the members that use the member in `folder` as a `path` package, directly or through another.
    #[must_use]
    pub fn users_of(&self, folder: &Path) -> Vec<PathBuf> {
        let mut used = vec![folder.to_path_buf()];
        let mut next = 0;
        while let Some(used_folder) = used.get(next).cloned() {
            for member in &self.members {
                if !used.contains(&member.folder)
                    && names_the_path(&member.settings.table, &member.folder, &used_folder)
                {
                    used.push(member.folder.clone());
                }
            }
            next += 1;
        }
        used.remove(0);

        used
    }
}

/// Whether a `path` in `table`, the settings of the project in `from`, is the folder `to`.
fn names_the_path(table: &Table, from: &Path, to: &Path) -> bool {
    table.iter().any(|(key, value)| match value {
        Value::String(path) => key == "path" && normalized(&from.join(path)) == to,
        Value::Table(table) => names_the_path(table, from, to),
        _ => false,
    })
}

/// What a command runs on.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// A project in no workspace, at its folder.
    Alone(PathBuf),
    /// Every member of a workspace.
    Root(Workspace),
    /// The member of a workspace whose index in `members` is the second value.
    Member(Workspace, usize),
}

/// The settings of the `sharp.toml` in `folder`, or `None` when it holds none, with what a member takes from its
/// workspace's root in place.
///
/// # Errors
///
/// When a file can't be read or parsed, or a key is set in two of them.
pub fn settings(folder: &Path) -> Result<Option<Settings>, String> {
    let Some(mut own) = read(folder)? else {
        return Ok(None);
    };
    if own.key("members").is_none() && !lists_composer_packages(folder) {
        let folder = absolute(folder)?;
        if let Some((root, settings)) = root_of(&folder, &own)? {
            inherit(&root, &settings, &folder, &mut own.table)?;
        }
    }

    Ok(Some(own))
}

/// The settings as the files in `folder` write them.
fn read(folder: &Path) -> Result<Option<Settings>, String> {
    let file = folder.join(FILE);
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Failed to read {FILE}: {error}")),
    };
    let mut table: Table = text.parse().map_err(|error| format!("Failed to parse {FILE}: {error}"))?;
    let included = match table.remove(INCLUDE) {
        None => Vec::new(),
        Some(value) => strings(&value).ok_or_else(|| format!("{FILE}'s {INCLUDE} is a list of files."))?,
    };

    let mut files = vec![file];
    // The file each entry came from, for the error that names both.
    let mut origins: Vec<(Vec<String>, String)> = entries(&table).into_iter().map(|key| (key, FILE.into())).collect();
    for name in included {
        let path = folder.join(&name);
        let text = std::fs::read_to_string(&path).map_err(|error| format!("Failed to read {name}: {error}"))?;
        let part: Table = text.parse().map_err(|error| format!("Failed to parse {name}: {error}"))?;
        if part.contains_key(INCLUDE) {
            return Err(format!("{name} has `{INCLUDE}`, which {FILE} alone takes."));
        }
        for key in entries(&part) {
            if let Some((_, first)) = origins.iter().find(|(other, _)| overlaps(other, &key)) {
                return Err(format!("{} is set in {first} and in {name}. Keep one.", written(&key)));
            }
            origins.push((key, name.clone()));
        }
        join(&mut table, part);
        files.push(path);
    }

    Ok(Some(Settings { table, files }))
}

/// The keys a file sets, each by its path: one per entry of a table, as `tasks.seed` or
/// `feature.test.dependencies.phpunit/phpunit`, and one per top-level value.
fn entries(table: &Table) -> Vec<Vec<String>> {
    fn walk(table: &Table, path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
        for (key, value) in table {
            path.push(key.clone());
            let deeper = match path.first().map(String::as_str) {
                Some("feature") => path.len() < 4,
                _ => path.len() < 2,
            };
            match value.as_table() {
                Some(inner) if deeper => walk(inner, path, out),
                _ => out.push(path.clone()),
            }
            path.pop();
        }
    }
    let mut out = Vec::new();
    walk(table, &mut Vec::new(), &mut out);

    out
}

/// Whether one path sets what the other does.
fn overlaps(first: &[String], second: &[String]) -> bool {
    first.iter().zip(second).all(|(a, b)| a == b)
}

/// The path of a key as a developer finds it in the file: `[tasks] seed`.
fn written(path: &[String]) -> String {
    match path.split_last() {
        Some((key, tables)) if !tables.is_empty() => format!("[{}] {key}", tables.join(".")),
        _ => path.concat(),
    }
}

fn join(into: &mut Table, part: Table) {
    for (key, value) in part {
        match (into.get_mut(&key), value) {
            (Some(Value::Table(into)), Value::Table(part)) => join(into, part),
            (_, value) => {
                into.insert(key, value);
            }
        }
    }
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(|item| item.as_str().map(str::to_owned)).collect()
}

/// What a command run in `from` runs on, or `None` when no folder at or above it holds a `sharp.toml` or a
/// `composer.json`.
///
/// # Errors
///
/// When a `sharp.toml` can't be read, or the workspace it names or lists is not whole.
pub fn find(from: &Path) -> Result<Option<Scope>, String> {
    let from = absolute(from)?;
    let Some(folder) = project_above(&from) else {
        return Ok(None);
    };
    let Some(own) = read(&folder)? else {
        return Ok(Some(Scope::Alone(folder)));
    };
    if own.key("members").is_some() {
        return Ok(Some(Scope::Root(workspace(folder, own)?)));
    }
    if lists_composer_packages(&folder) {
        return Ok(Some(Scope::Alone(folder)));
    }
    let Some((above, settings)) = root_of(&folder, &own)? else {
        let Some(root) = own.key("root").and_then(Value::as_str) else {
            return Ok(Some(Scope::Alone(folder)));
        };
        let above = normalized(&folder.join(root));
        if read(&above)?.is_some_and(|settings| settings.key("members").is_some()) {
            if excluded(&above, &folder)? {
                return Ok(Some(Scope::Alone(folder)));
            }

            return Err(format!(
                "{FILE}'s [workspace] root is {root}, and the members of that {FILE} don't list this folder."
            ));
        }
        let path = folder.strip_prefix(&above).map_or_else(|_| folder.display().to_string(), slashed);

        return Err(format!(
            "{path} is part of the workspace at {root}, and no {FILE} is there.\n  Build the image from the \
             workspace's folder, which holds sharp.lock."
        ));
    };
    let workspace = workspace(above, settings)?;
    let Some(index) = workspace.members.iter().position(|member| member.folder == folder) else {
        return Ok(Some(Scope::Alone(folder)));
    };

    Ok(Some(Scope::Member(workspace, index)))
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    std::path::absolute(path)
        .map(|path| normalized(&path))
        .map_err(|error| format!("sharp can't read {}: {error}.", path.display()))
}

/// The root of the workspace the project in `folder`, with the settings `own`, is a member of: the one its
/// `[workspace] root` names, or else the nearest folder above whose `members` lists it.
fn root_of(folder: &Path, own: &Settings) -> Result<Option<(PathBuf, Settings)>, String> {
    let above: Vec<PathBuf> = match own.key("root") {
        Some(root) => {
            let root = root.as_str().ok_or_else(|| format!("{FILE}'s [workspace] root is a folder."))?;

            vec![normalized(&folder.join(root))]
        }
        None => folder.ancestors().skip(1).map(Path::to_path_buf).collect(),
    };
    for root in above {
        let Some(settings) = read(&root)?.filter(|settings| settings.key("members").is_some()) else {
            continue;
        };
        if lists(&root, &settings, folder)? {
            return Ok(Some((root, settings)));
        }
    }

    Ok(None)
}

/// Whether the `members` of the root `root` name `folder` and its `exclude` doesn't.
fn lists(root: &Path, settings: &Settings, folder: &Path) -> Result<bool, String> {
    for entry in settings.key("members").and_then(strings).unwrap_or_default() {
        if matching(root, &entry)?.iter().any(|found| found == folder) {
            return Ok(!left_out(root, settings, folder)?);
        }
    }

    Ok(false)
}

/// Whether the root in `root` leaves `folder` out of its workspace.
fn excluded(root: &Path, folder: &Path) -> Result<bool, String> {
    match read(root)? {
        Some(settings) => left_out(root, &settings, folder),
        None => Ok(false),
    }
}

/// Whether `[workspace] exclude` of the root's `settings` names `folder` or a folder above it.
fn left_out(root: &Path, settings: &Settings, folder: &Path) -> Result<bool, String> {
    let Some(value) = settings.key("exclude") else {
        return Ok(false);
    };
    let entries = strings(value).ok_or_else(|| format!("{FILE}'s [workspace] exclude is a list of folders."))?;
    for entry in entries {
        if matching(root, &entry)?.iter().any(|found| folder.starts_with(found)) {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Puts into `table`, the settings of the member in `folder`, what it takes from its root's `settings`.
fn inherit(root: &Path, settings: &Settings, folder: &Path, table: &mut Table) -> Result<(), String> {
    if let Some(requires) = settings.key("requires-sharp")
        && let Some(workspace) = table.entry("workspace").or_insert_with(|| Value::Table(Table::new())).as_table_mut()
    {
        workspace.insert("requires-sharp".to_owned(), requires.clone());
    }
    let shared = settings.key("dependencies").and_then(Value::as_table);

    take(root, shared, folder, table, "")
}

/// Puts the root's entry of `shared` in place of each `{ workspace = true }` in the dependency tables of `table`, which
/// sit under `under`.
fn take(root: &Path, shared: Option<&Table>, folder: &Path, table: &mut Table, under: &str) -> Result<(), String> {
    for (key, value) in table.iter_mut() {
        let Some(value) = value.as_table_mut() else {
            continue;
        };
        match key.as_str() {
            "dependencies" => {
                for (name, entry) in value.iter_mut() {
                    if !entry.as_table().is_some_and(|entry| entry.contains_key("workspace")) {
                        continue;
                    }
                    let written = format!("[{under}dependencies] \"{name}\"");
                    if entry
                        .as_table()
                        .is_none_or(|entry| entry.len() != 1 || entry.get("workspace") != Some(&Value::Boolean(true)))
                    {
                        return Err(format!("{FILE}'s {written} takes the workspace's as {{ workspace = true }}."));
                    }
                    let mut taken = shared.and_then(|shared| shared.get(name)).cloned().ok_or_else(|| {
                        format!(
                            "{FILE}'s {written} takes the workspace's, and the root's {FILE} has no \"{name}\" in \
                             [workspace.dependencies]."
                        )
                    })?;
                    // A path of the root starts at the root's folder.
                    if let Some(Value::String(path)) = taken.as_table_mut().and_then(|taken| taken.get_mut("path")) {
                        *path = relative(folder, &normalized(&root.join(&*path)));
                    }
                    *entry = taken;
                }
            }
            "feature" | "target" => take(root, shared, folder, value, &format!("{under}{key}."))?,
            // The names of features and platforms.
            _ if !under.is_empty() => take(root, shared, folder, value, &format!("{under}{key}."))?,
            _ => {}
        }
    }

    Ok(())
}

/// The nearest folder at or above `from` that holds a project.
#[must_use]
pub fn project_above(from: &Path) -> Option<PathBuf> {
    from.ancestors().find(|folder| is_a_project(folder)).map(Path::to_path_buf)
}

/// The files that hold what the project in `folder` is set to.
///
/// Those are its `sharp.toml` and what that includes, and for a member of a workspace the root's, with its
/// `sharp.lock`. A workspace that can't be read gives none.
#[must_use]
pub fn files_read(folder: &Path) -> Vec<PathBuf> {
    let Ok(Some(own)) = settings(folder) else {
        return Vec::new();
    };
    let mut files = own.files;
    if let Ok(Some(Scope::Member(found, _))) = find(folder) {
        files.extend(found.settings.files);
        files.push(found.root.join(LOCK));
    }

    files
}

fn is_a_project(folder: &Path) -> bool {
    folder.join(FILE).is_file() || folder.join("composer.json").is_file()
}

/// Whether the `composer.json` in `folder` asks for packages, so Composer still installs them.
fn lists_composer_packages(folder: &Path) -> bool {
    std::fs::read(folder.join("composer.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .is_some_and(|composer| ["require", "require-dev"].iter().any(|key| composer.get(key).is_some()))
}

/// The workspace of the root `root`, whose settings have `members`.
fn workspace(root: PathBuf, settings: Settings) -> Result<Workspace, String> {
    check_the_root(&settings)?;
    let listed = settings
        .key("members")
        .and_then(strings)
        .ok_or_else(|| format!("{FILE}'s [workspace] members is a list of folders."))?;

    let mut members: Vec<Member> = Vec::new();
    let mut skipped = Vec::new();
    for entry in &listed {
        let is_pattern = entry.contains('*');
        for folder in matching(&root, entry)? {
            let path = folder.strip_prefix(&root).map_or_else(|_| folder.display().to_string(), slashed);
            if left_out(&root, &settings, &folder)?
                || members.iter().any(|member| member.folder == folder)
                || skipped.contains(&path)
            {
                continue;
            }
            if lists_composer_packages(&folder) {
                skipped.push(path);
                continue;
            }
            let Some(mut own) = read(&folder)? else {
                if is_pattern {
                    continue;
                }

                return Err(format!("{FILE}'s [workspace] members lists {entry}, and no {FILE} is there."));
            };
            check_a_member(&root, &settings, &folder, &path, &own)?;
            inherit(&root, &settings, &folder, &mut own.table)?;
            members.push(Member { folder, path, settings: own });
        }
    }
    members.sort_by(|a, b| a.path.cmp(&b.path));
    skipped.sort();

    Ok(Workspace { root, settings, members, skipped })
}

fn check_the_root(settings: &Settings) -> Result<(), String> {
    let refused = |key: &str| format!("{FILE} has `members`, so it holds no app. Write `{key}` in a member.");
    if let Some(table) = settings.table.keys().find(|key| !ROOT_TABLES.contains(&key.as_str())) {
        return Err(refused(table));
    }
    for (platform, tables) in settings.table.get("target").and_then(Value::as_table).into_iter().flatten() {
        if let Some(key) = tables.as_table().into_iter().flatten().map(|(key, _)| key).find(|key| *key != "tasks") {
            return Err(refused(&format!("[target.{platform}.{key}]")));
        }
    }
    for (name, entry) in settings.key("dependencies").and_then(Value::as_table).into_iter().flatten() {
        crate::project::check_dependency(name, entry)?;
    }
    let workspace = settings.workspace().into_iter().flatten();
    for (key, _) in workspace {
        if !ROOT_KEYS.contains(&key.as_str()) {
            return Err(refused(key));
        }
    }
    if settings.key("name").is_none() {
        return Err(format!("{FILE}'s [workspace] needs `name`."));
    }

    Ok(())
}

fn check_a_member(root: &Path, above: &Settings, folder: &Path, path: &str, settings: &Settings) -> Result<(), String> {
    if settings.key("members").is_some() {
        return Err(format!("{path}/{FILE} is a member of a workspace, so it has no `members`."));
    }
    let named = settings.key("root").and_then(Value::as_str);
    if named.is_some_and(|named| normalized(&folder.join(named)) != root) {
        let up = vec![".."; path.split('/').count()].join("/");

        return Err(format!(
            "{path}/{FILE}'s [workspace] root is another folder, and the root's {FILE} lists it as a member. Write \
             \"{up}\", or leave `root` out."
        ));
    }
    if above.key("requires-sharp").is_some() && settings.key("requires-sharp").is_some() {
        return Err(format!("{path}/{FILE} has `requires-sharp`, which the root's {FILE} sets for every member."));
    }
    let at_the_root = AT_THE_ROOT.iter().find(|key| settings.table.contains_key(**key) || settings.key(key).is_some());
    if let Some(key) = at_the_root {
        return Err(format!("{path}/{FILE} has `{key}`, which the root's {FILE} sets for every member."));
    }

    Ok(())
}

/// The folders below `root` that `entry` names, in name order. A part that holds `*` matches the folders of its name.
fn matching(root: &Path, entry: &str) -> Result<Vec<PathBuf>, String> {
    let mut folders = vec![root.to_path_buf()];
    for part in entry.split('/').filter(|part| !part.is_empty() && *part != ".") {
        if !part.contains('*') {
            folders = folders.into_iter().map(|folder| normalized(&folder.join(part))).collect();
            continue;
        }

        let pattern = globset::Glob::new(part)
            .map_err(|error| format!("{FILE}'s [workspace] members has `{entry}`: {error}."))?
            .compile_matcher();
        let mut found = Vec::new();
        for folder in folders {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            for child in entries.flatten() {
                let name = child.file_name();
                let hidden = name.as_encoded_bytes().starts_with(b".");
                if !hidden && child.path().is_dir() && pattern.is_match(&name) {
                    found.push(child.path());
                }
            }
        }
        found.sort();
        folders = found;
    }

    Ok(folders)
}

/// `path` with each `.` and `..` worked out from its parts.
#[must_use]
pub fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }

    out
}

/// The path from the folder `from` to `to`, both normalized, with `/` between the parts.
#[must_use]
pub fn relative(from: &Path, to: &Path) -> String {
    let shared = from.components().zip(to.components()).take_while(|(a, b)| a == b).count();
    let up = from.components().skip(shared).map(|_| Component::ParentDir);
    let path: PathBuf = up.chain(to.components().skip(shared)).collect();

    slashed(&path)
}

fn slashed(path: &Path) -> String {
    let parts: Vec<_> = path.components().map(|part| part.as_os_str().to_string_lossy()).collect();

    parts.join("/")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn folder(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }

        folder
    }

    const ROOT: &str = "[workspace]\nname = \"acme/shop\"\nmembers = [\"services/*\"]\n";

    fn member(name: &str) -> String {
        format!("[workspace]\nname = \"acme/{name}\"\nnamespace = \"Acme\"\nroot = \"../..\"\n")
    }

    #[test]
    fn a_folder_inside_a_member_runs_on_that_member_of_the_workspace() {
        let shop = folder(&[
            ("sharp.toml", ROOT),
            ("services/billing/sharp.toml", &member("billing")),
            ("services/api/sharp.toml", &member("api")),
            ("services/api/app/Web.sharp", ""),
            ("services/notes/README.md", ""),
            ("services/old/composer.json", r#"{"require": {"psr/log": "^3"}}"#),
        ]);

        let Some(Scope::Member(workspace, index)) = find(&shop.path().join("services/api/app")).unwrap() else {
            panic!("not a member");
        };

        assert_eq!(workspace.root, shop.path());
        assert_eq!(
            workspace.members.iter().map(|one| one.path.as_str()).collect::<Vec<_>>(),
            ["services/api", "services/billing"]
        );
        assert_eq!(workspace.members[index].path, "services/api");
        assert_eq!(workspace.skipped, ["services/old"]);
        assert!(matches!(find(shop.path()).unwrap(), Some(Scope::Root(_))));
    }

    #[test]
    fn a_project_in_no_workspace_is_alone() {
        let shop = folder(&[("sharp.toml", "[workspace]\nname = \"a/b\"\nnamespace = \"A\"\n"), ("app/x", "")]);

        assert_eq!(find(&shop.path().join("app")).unwrap(), Some(Scope::Alone(shop.path().to_path_buf())));
    }

    #[test]
    fn a_member_copied_alone_names_the_missing_workspace() {
        let copy = folder(&[("services/api/sharp.toml", &member("api"))]);

        assert_eq!(
            find(&copy.path().join("services/api")).unwrap_err(),
            "services/api is part of the workspace at ../.., and no sharp.toml is there.\n  Build the image from the \
             workspace's folder, which holds sharp.lock."
        );
    }

    #[test]
    fn a_workspace_that_is_not_whole_says_what_to_write() {
        let cases = [
            (
                format!("{ROOT}namespace = \"Acme\"\n"),
                member("api"),
                "sharp.toml has `members`, so it holds no app. Write `namespace` in a member.",
            ),
            (
                ROOT.to_owned(),
                "[workspace]\nname = \"acme/api\"\nnamespace = \"Acme\"\nroot = \"..\"\n".to_owned(),
                "services/api/sharp.toml's [workspace] root is another folder, and the root's sharp.toml lists it as a \
                 member. Write \"../..\", or leave `root` out.",
            ),
            (
                format!("{ROOT}requires-sharp = \"0.25\"\n"),
                format!("{}requires-sharp = \"0.24\"\n", member("api")),
                "services/api/sharp.toml has `requires-sharp`, which the root's sharp.toml sets for every member.",
            ),
            (
                format!("{ROOT}[target.linux.dependencies]\n\"a/b\" = \"^1\"\n"),
                member("api"),
                "sharp.toml has `members`, so it holds no app. Write `[target.linux.dependencies]` in a member.",
            ),
            (
                ROOT.to_owned(),
                format!("{}[dependencies]\n\"a/b\" = {{ workspace = true }}\n", member("api")),
                "sharp.toml's [dependencies] \"a/b\" takes the workspace's, and the root's sharp.toml has no \"a/b\" \
                 in [workspace.dependencies].",
            ),
            (
                ROOT.to_owned(),
                format!("{}[constraints]\n\"a/b\" = \"^1\"\n", member("api")),
                "services/api/sharp.toml has `constraints`, which the root's sharp.toml sets for every member.",
            ),
            (
                "[workspace]\nname = \"acme/shop\"\nmembers = [\"services/api\", \"tools/gone\"]\n".to_owned(),
                member("api"),
                "sharp.toml's [workspace] members lists tools/gone, and no sharp.toml is there.",
            ),
        ];
        for (root, api, error) in cases {
            let shop = folder(&[("sharp.toml", &root), ("services/api/sharp.toml", &api)]);

            assert_eq!(find(shop.path()).unwrap_err(), error);
        }
    }

    #[test]
    fn a_member_takes_the_roots_dependencies_and_requires_sharp_and_finds_the_root_itself() {
        let root = format!(
            "{ROOT}requires-sharp = \"0.25\"\n[workspace.dependencies]\n\"a/http\" = \"^1.2\"\n\"a/log\" = {{ path = \
             \"libs/log\" }}\n"
        );
        let api =
            "[workspace]\nname = \"acme/api\"\nnamespace = \"Acme\"\n[dependencies]\n\"a/http\" = {{ workspace = \
                   true }}\n[target.linux.dependencies]\n\"a/log\" = {{ workspace = true }}\n"
                .replace("{{", "{")
                .replace("}}", "}");
        let shop = folder(&[("sharp.toml", &root), ("services/api/sharp.toml", &api)]);
        let api = shop.path().join("services/api");

        let table = settings(&api).unwrap().unwrap().table;

        assert_eq!(table["workspace"]["requires-sharp"].as_str(), Some("0.25"));
        assert_eq!(table["dependencies"]["a/http"].as_str(), Some("^1.2"));
        assert_eq!(table["target"]["linux"]["dependencies"]["a/log"]["path"].as_str(), Some("../../libs/log"));
        let Some(Scope::Member(found, index)) = find(&api).unwrap() else {
            panic!("not a member");
        };
        assert_eq!(found.members[index].settings.table, table);
    }

    #[test]
    fn the_root_excludes_member_folders() {
        let root = format!("{ROOT}exclude = [\"services/wip\"]\n");
        let wip = "[workspace]\nname = \"acme/wip\"\nnamespace = \"Acme\"\n";
        let shop = folder(&[
            ("sharp.toml", &root),
            ("services/api/sharp.toml", &member("api")),
            ("services/wip/sharp.toml", wip),
        ]);

        let Some(Scope::Root(found)) = find(shop.path()).unwrap() else {
            panic!("not the root");
        };

        assert_eq!(found.members.iter().map(|one| one.path.as_str()).collect::<Vec<_>>(), ["services/api"]);
        let wip = shop.path().join("services/wip");
        assert_eq!(find(&wip).unwrap(), Some(Scope::Alone(wip.clone())));
    }

    #[test]
    fn included_files_join_the_settings_and_a_key_set_twice_names_both() {
        let head = "include = [\"config/tasks.toml\"]\n[workspace]\nname = \"a/b\"\n[tasks]\nbuild = \"b\"\n";
        let shop = folder(&[("sharp.toml", head), ("config/tasks.toml", "[tasks]\nseed = \"s\"\n")]);

        let joined = settings(shop.path()).unwrap().unwrap();

        assert_eq!(joined.table["tasks"].as_table().unwrap().keys().collect::<Vec<_>>(), ["build", "seed"]);
        assert_eq!(joined.files, [shop.path().join("sharp.toml"), shop.path().join("config/tasks.toml")]);

        std::fs::write(shop.path().join("config/tasks.toml"), "[tasks]\nbuild = \"c\"\n").unwrap();

        assert_eq!(
            settings(shop.path()).unwrap_err(),
            "[tasks] build is set in sharp.toml and in config/tasks.toml. Keep one."
        );
    }
}
