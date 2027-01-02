//! The optional extensions an app's build tells php-http to load: `extensions.json`, written beside `server.json`.
//!
//! The image holds gd, igbinary, imagick, pgsql and redis and loads none of them by itself. An app loads an extension
//! when a file of the project or of a package in `vendor/` calls a function the extension owns, names one of its
//! classes, or names the function, the class or the extension in a string, or when `composer.json` or a package of
//! `composer.lock` requires `ext-<name>`, as `ld --as-needed` links a library only when a symbol the link resolves
//! lives in it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::loader::EntryKind;
use mago_database::loader::ListedFolders;
use mago_database::loader::Status;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_sharp_bridge::unit;
use mago_syntax::cst::LiteralString;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_syntax::walker::Walker;
use rayon::prelude::*;

use crate::utils::temp_file_in;

include!(concat!(env!("OUT_DIR"), "/extension_symbols.rs"));

pub(crate) const EXTENSIONS: &str = "extensions.json";

pub(crate) const SCAN: &str = "extension-scan";

const OPTIONAL: [&str; 5] = ["gd", "igbinary", "imagick", "pgsql", "redis"];

const PACKAGES: &str = "vendor";

const SKIPPED_FOLDERS: [&str; 3] = [".sharp", ".git", "node_modules"];

const SOURCE_EXTENSIONS: [&str; 5] = ["php", "sharp", "inc", "phtml", "module"];

struct Owners {
    classes: HashMap<&'static str, &'static str>,
    functions_and_constants: HashMap<&'static str, &'static str>,
    /// The last word of each name above, and each extension's own name.
    words: HashSet<&'static [u8]>,
}

impl Owners {
    fn new() -> Self {
        let mut classes = HashMap::default();
        for (symbol, extension) in CLASSES {
            classes.insert(*symbol, *extension);
        }
        let mut functions_and_constants = HashMap::default();
        for (symbol, extension) in FUNCTIONS.iter().chain(CONSTANTS) {
            functions_and_constants.insert(*symbol, *extension);
        }

        let words = classes
            .keys()
            .chain(functions_and_constants.keys())
            .chain(&OPTIONAL)
            .filter_map(|name| name.rsplit('\\').next())
            .map(str::as_bytes)
            .collect();

        Self { classes, functions_and_constants, words }
    }

    /// Whether `source` holds a word that may name what an extension owns, so a file that holds none, as almost every
    /// file does, is never parsed. A name stands in the source whole, apart from a string's escape that writes a
    /// letter.
    fn may_be_named_in(&self, source: &[u8]) -> bool {
        let writes_a_letter =
            |pair: &[u8]| pair[0] == b'\\' && (matches!(pair[1], b'x' | b'X' | b'u') || pair[1].is_ascii_digit());
        let in_a_word = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_' || !byte.is_ascii();
        let mut word = Vec::new();

        source.windows(2).any(writes_a_letter)
            || source.split(|byte| !in_a_word(byte)).filter(|found| !found.is_empty()).any(|found| {
                word.clear();
                word.extend(found.iter().map(u8::to_ascii_lowercase));

                self.words.contains(word.as_slice())
            })
    }

    fn note_name(&self, used: &mut BTreeSet<&'static str>, name: &[u8]) {
        let Ok(name) = std::str::from_utf8(name) else {
            return;
        };
        let name = name.to_ascii_lowercase();
        let last = name.rsplit('\\').next().unwrap_or(&name);
        if let Some(extension) = self.classes.get(name.as_str()).or_else(|| self.functions_and_constants.get(last)) {
            used.insert(*extension);
        }
    }

    fn note_string(&self, used: &mut BTreeSet<&'static str>, value: &[u8]) {
        let Ok(value) = std::str::from_utf8(value) else {
            return;
        };
        let name = value.strip_prefix('\\').unwrap_or(value).to_ascii_lowercase();
        if let Some(extension) = self
            .classes
            .get(name.as_str())
            .or_else(|| self.functions_and_constants.get(name.as_str()))
            .or_else(|| OPTIONAL.iter().find(|optional| **optional == name))
        {
            used.insert(*extension);
        }
    }
}

struct Strings<'owners>(&'owners Owners);

impl<'ast, 'arena> Walker<'ast, 'arena, BTreeSet<&'static str>> for Strings<'_> {
    fn walk_in_literal_string(&self, string: &'ast LiteralString<'arena>, used: &mut BTreeSet<&'static str>) {
        if let Some(value) = string.value {
            self.0.note_string(used, value);
        }
    }
}

fn used_in(owners: &Owners, name: &str, source: &[u8]) -> BTreeSet<&'static str> {
    if !owners.may_be_named_in(source) {
        return BTreeSet::new();
    }

    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Owned(name.as_bytes().to_vec()), Cow::Owned(source.to_vec()));
    let program = parse_file_with_settings(&arena, &file, ParserSettings::default());
    let mut used = BTreeSet::new();
    for (_, _, name, _) in NameResolver::new(&arena).resolve(program).iter() {
        owners.note_name(&mut used, name);
    }
    Strings(owners).walk_program(program, &mut used);

    used
}

struct Folder {
    relative: String,
    path: PathBuf,
    files: Vec<String>,
}

/// A folder's status before a build read it, and the names of its folders and of its source files, which the next build
/// takes in place of opening it while its status holds.
#[derive(Clone)]
struct Kept {
    status: Status,
    folders: Vec<String>,
    files: Vec<String>,
}

fn named(entries: impl IntoIterator<Item = (String, EntryKind)>) -> (Vec<String>, Vec<String>) {
    let mut folders = Vec::new();
    let mut files = Vec::new();
    for (name, kind) in entries {
        if kind == EntryKind::Folder {
            if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                folders.push(name);
            }
        } else if is_source(&name) {
            files.push(name);
        }
    }
    folders.sort_unstable();
    files.sort_unstable();

    (folders, files)
}

fn read_folder(path: &Path) -> (Vec<String>, Vec<String>) {
    let Ok(read) = std::fs::read_dir(path) else {
        return (Vec::new(), Vec::new());
    };

    named(read.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let kind = entry.file_type().ok()?;
        let kind = if kind.is_symlink() {
            EntryKind::Link
        } else if kind.is_dir() {
            EntryKind::Folder
        } else {
            EntryKind::File
        };

        Some((name, kind))
    }))
}

fn is_source(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension))
}

/// What a walk of `top`, a folder of the project at `root`, finds: each folder with a source file, and what the next
/// build keeps of each folder `listed`, the build's walk, doesn't hold. A folder whose status is the one `last` holds is
/// not opened. `skipped` is left out, with what it holds.
struct Walk<'walk> {
    root: &'walk Path,
    listed: &'walk ListedFolders,
    last: &'walk HashMap<&'walk str, Kept>,
    started: &'walk Started<'walk>,
}

impl Walk<'_> {
    fn folders(&self, top: &Path, skipped: Option<&Path>) -> (Vec<Folder>, BTreeMap<String, Kept>) {
        let mut found = Vec::new();
        let mut kept = BTreeMap::new();
        let mut pending = vec![top.to_path_buf()];
        while let Some(path) = pending.pop() {
            if skipped == Some(path.as_path()) {
                continue;
            }
            let relative = path.strip_prefix(self.root).unwrap_or(&path).to_string_lossy().into_owned();
            let (folders, files) = if let Some(listed) = path.to_str().and_then(|key| self.listed.get(key)) {
                named(listed.entries().iter().cloned())
            } else if let Ok(metadata) = std::fs::metadata(&path) {
                let status = Status::of(&metadata);
                match self.last.get(relative.as_str()) {
                    Some(last) if last.status == status => {
                        kept.insert(relative.clone(), last.clone());

                        (last.folders.clone(), last.files.clone())
                    }
                    _ => {
                        let is_settled = status.is_older_than(self.started.get());
                        let (folders, files) = read_folder(&path);
                        if is_settled {
                            let held = Kept { status, folders: folders.clone(), files: files.clone() };
                            kept.insert(relative.clone(), held);
                        }

                        (folders, files)
                    }
                }
            } else {
                continue;
            };
            pending.extend(folders.iter().map(|name| path.join(name)));
            if !files.is_empty() {
                found.push(Folder { relative, path, files });
            }
        }
        found.sort_unstable_by(|left, right| left.relative.cmp(&right.relative));

        (found, kept)
    }
}

/// The hash of the set of packages installed at `root`, as `composer.lock` and Composer's record of what it installed
/// say, or none where Composer installed none.
fn installed_packages(root: &Path) -> Option<[u8; 16]> {
    let installed = std::fs::read(root.join(PACKAGES).join("composer/installed.json")).ok()?;
    let mut bytes = std::fs::read(root.join("composer.lock")).unwrap_or_default();
    bytes.push(0);
    bytes.extend(installed);

    Some(unit::source_hash(&bytes))
}

fn required_extensions(manifest: &serde_json::Value, into: &mut BTreeSet<&'static str>) {
    let Some(requires) = manifest.get("require").and_then(serde_json::Value::as_object) else {
        return;
    };
    into.extend(requires.keys().filter_map(|name| optional(name)));
}

/// The extensions the project's `sharp.toml` or `composer.json`, or a package a production install holds, asks for. A
/// file no one can read asks for none, since the build that reads it for its sources refuses it.
fn required(root: &Path) -> BTreeSet<&'static str> {
    let mut required = BTreeSet::new();
    let json = |path: &Path| serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).ok()?).ok();
    if let Some(manifest) = json(&root.join("composer.json")) {
        required_extensions(&manifest, &mut required);
    }
    if let Ok(Some(packages)) = mago_database::project::read_packages(root) {
        required.extend(packages.dependencies.iter().filter_map(|dependency| optional(&dependency.name)));
    }
    if let Some(lock) = json(&root.join("composer.lock"))
        && let Some(packages) = lock.get("packages").and_then(serde_json::Value::as_array)
    {
        for package in packages {
            required_extensions(package, &mut required);
        }
    }
    if let Some(installed) = json(&root.join(PACKAGES).join("composer/installed.json"))
        && let Some(packages) = installed.get("packages").and_then(serde_json::Value::as_array)
    {
        let development = installed.get("dev-package-names").and_then(serde_json::Value::as_array);
        let is_development = |package: &serde_json::Value| {
            package.get("name").is_some_and(|name| development.is_some_and(|names| names.contains(name)))
        };
        for package in packages.iter().filter(|package| !is_development(package)) {
            required_extensions(package, &mut required);
        }
    }

    required
}

/// The optional extension the requirement `name`, as `ext-redis`, asks for.
fn optional(name: &str) -> Option<&'static str> {
    let extension = name.strip_prefix("ext-")?;

    OPTIONAL.iter().find(|optional| **optional == extension).copied()
}

/// The [`EXTENSIONS`] file of a project and the scan that gives the next build its folders' uses.
pub(crate) struct ExtensionList {
    pub(crate) json: Vec<u8>,
    pub(crate) scan: Vec<u8>,
}

struct Scanned {
    relative: String,
    digest: [u8; 16],
    uses: u8,
}

/// What the last build kept: the hash of the installed packages with the extensions they use, each folder's names, and
/// each folder's files' digest with the extensions they use.
#[derive(Default)]
struct Previous<'bytes> {
    packages: Option<([u8; 16], u8)>,
    kept: HashMap<&'bytes str, Kept>,
    folders: HashMap<&'bytes str, ([u8; 16], u8)>,
}

fn take<'bytes>(rest: &mut &'bytes [u8], length: usize) -> Option<&'bytes [u8]> {
    let (taken, after) = rest.split_at_checked(length)?;
    *rest = after;

    Some(taken)
}

fn take_array<const LENGTH: usize>(rest: &mut &[u8]) -> Option<[u8; LENGTH]> {
    take(rest, LENGTH)?.try_into().ok()
}

fn take_count(rest: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take_array(rest)?) as usize)
}

fn take_text<'bytes>(rest: &mut &'bytes [u8]) -> Option<&'bytes str> {
    let length = take_count(rest)?;

    std::str::from_utf8(take(rest, length)?).ok()
}

fn take_names(rest: &mut &[u8]) -> Option<Vec<String>> {
    (0..take_count(rest)?).map(|_| take_text(rest).map(str::to_owned)).collect()
}

fn decode_scan(mut rest: &[u8]) -> Option<Previous<'_>> {
    let rest = &mut rest;
    let mut previous = Previous::default();
    if take_array::<1>(rest)? == [1] {
        previous.packages = Some((take_array(rest)?, take_array::<1>(rest)?[0]));
    }
    for _ in 0..take_count(rest)? {
        let path = take_text(rest)?;
        let size = u64::from_le_bytes(take_array(rest)?);
        let modified = i64::from_le_bytes(take_array(rest)?);
        let inode = u64::from_le_bytes(take_array(rest)?);
        let device = u64::from_le_bytes(take_array(rest)?);
        let status = Status(size, modified, inode, device);
        previous.kept.insert(path, Kept { status, folders: take_names(rest)?, files: take_names(rest)? });
    }
    while !rest.is_empty() {
        let path = take_text(rest)?;
        previous.folders.insert(path, (take_array(rest)?, take_array::<1>(rest)?[0]));
    }

    Some(previous)
}

fn put_count(into: &mut Vec<u8>, count: usize) {
    into.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
}

fn put_text(into: &mut Vec<u8>, text: &str) {
    put_count(into, text.len());
    into.extend_from_slice(text.as_bytes());
}

fn put_names(into: &mut Vec<u8>, names: &[String]) {
    put_count(into, names.len());
    for name in names {
        put_text(into, name);
    }
}

fn encode_scan(
    checker: [u8; 16],
    packages: Option<([u8; 16], u8)>,
    kept: &BTreeMap<String, Kept>,
    scanned: &[Scanned],
) -> Vec<u8> {
    let mut scan = checker.to_vec();
    scan.push(u8::from(packages.is_some()));
    if let Some((hash, uses)) = packages {
        scan.extend_from_slice(&hash);
        scan.push(uses);
    }
    put_count(&mut scan, kept.len());
    for (path, folder) in kept {
        put_text(&mut scan, path);
        scan.extend_from_slice(&folder.status.0.to_le_bytes());
        scan.extend_from_slice(&folder.status.1.to_le_bytes());
        scan.extend_from_slice(&folder.status.2.to_le_bytes());
        scan.extend_from_slice(&folder.status.3.to_le_bytes());
        put_names(&mut scan, &folder.folders);
        put_names(&mut scan, &folder.files);
    }
    for folder in scanned {
        put_text(&mut scan, &folder.relative);
        scan.extend_from_slice(&folder.digest);
        scan.push(folder.uses);
    }

    scan
}

fn mask_of(used: &BTreeSet<&'static str>) -> u8 {
    OPTIONAL
        .iter()
        .enumerate()
        .filter(|(_, name)| used.contains(**name))
        .fold(0, |mask, (index, _)| mask | (1 << index))
}

fn uses_of(mask: u8) -> impl Iterator<Item = &'static str> {
    OPTIONAL.iter().enumerate().filter(move |(index, _)| mask & (1 << index) != 0).map(|(_, name)| *name)
}

/// The status the build's walk read of the file at a path from the project's root, none for a file it didn't list.
pub(crate) type Statuses<'build> = &'build (dyn Fn(&str) -> Option<Status> + Sync);

/// The hash of the names and the statuses of the source files of `folder`, and the time the last of them changed, or
/// none when one can't be read.
fn digest_of(folder: &Folder, statuses: Statuses<'_>) -> Option<([u8; 16], i64)> {
    let mut bytes = Vec::new();
    let mut changed = i64::MIN;
    for name in &folder.files {
        let relative = if folder.relative.is_empty() { name.clone() } else { format!("{}/{name}", folder.relative) };
        let status = match statuses(&relative) {
            Some(status) => status,
            None => Status::of(&std::fs::metadata(folder.path.join(name)).ok()?),
        };
        changed = changed.max(status.1);
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        for part in [status.0, status.1.cast_unsigned(), status.2, status.3] {
            bytes.extend_from_slice(&part.to_le_bytes());
        }
    }

    Some((unit::source_hash(&bytes), changed))
}

fn scan_folder(
    owners: &Owners,
    previous: &Previous<'_>,
    folder: &Folder,
    statuses: Statuses<'_>,
    started: &Started<'_>,
) -> Scanned {
    let digest = digest_of(folder, statuses);
    if let Some((digest, _)) = digest
        && let Some((held, uses)) = previous.folders.get(folder.relative.as_str())
        && *held == digest
    {
        return Scanned { relative: folder.relative.clone(), digest, uses: *uses };
    }
    let digest = digest.filter(|(_, changed)| *changed < started.get()).map(|(digest, _)| digest);

    Scanned { relative: folder.relative.clone(), digest: digest.unwrap_or([0; 16]), uses: uses_in(owners, folder) }
}

fn uses_in(owners: &Owners, folder: &Folder) -> u8 {
    let mut used = BTreeSet::new();
    for name in &folder.files {
        let path = folder.path.join(name);
        if let Ok(source) = std::fs::read(&path) {
            used.extend(used_in(owners, &path.to_string_lossy(), &source));
        }
    }

    mask_of(&used)
}

/// The [`EXTENSIONS`] file of the project at `root`: the optional extensions, and the ones its build loads, with the
/// scan of this build. `previous` is the scan of the last build made under `checker`. While the installed packages are
/// the ones it holds, no folder of a package is opened. A folder of the project whose files' statuses are the ones it
/// holds keeps the uses it holds, and every other folder's files are read again. `folders` are the folders the build's
/// walk listed, whose entries the scan reads in place of walking them again, and `statuses` gives the status that walk
/// read of a file, by its path from `root`.
///
/// # Errors
///
/// Returns the error of serializing the table.
pub(crate) fn extensions_json(
    root: &Path,
    folders: &ListedFolders,
    statuses: Statuses<'_>,
    previous: Option<&[u8]>,
    checker: [u8; 16],
) -> Result<ExtensionList, serde_json::Error> {
    let owners = Owners::new();
    let started = Started { root, at: OnceLock::new() };
    let previous =
        previous.and_then(|bytes| bytes.strip_prefix(checker.as_slice())).and_then(decode_scan).unwrap_or_default();
    let walk = Walk { root, listed: folders, last: &previous.kept, started: &started };
    let installed = installed_packages(root);
    let vendor = root.join(PACKAGES);
    let (found, kept) = walk.folders(root, installed.is_some().then_some(vendor.as_path()));
    let scanned: Vec<Scanned> =
        found.par_iter().map(|folder| scan_folder(&owners, &previous, folder, statuses, &started)).collect();
    let packages = installed.map(|hash| {
        let uses = match previous.packages {
            Some((held, uses)) if held == hash => uses,
            _ => {
                let (found, _) = walk.folders(&vendor, None);

                found.par_iter().map(|folder| uses_in(&owners, folder)).reduce(|| 0, |left, right| left | right)
            }
        };

        (hash, uses)
    });
    let mut load = required(root);
    load.extend(packages.iter().flat_map(|(_, uses)| uses_of(*uses)));
    load.extend(scanned.iter().flat_map(|folder| uses_of(folder.uses)));
    let mut json = serde_json::to_vec_pretty(&serde_json::json!({"managed": OPTIONAL, "load": load}))?;
    json.push(b'\n');

    Ok(ExtensionList { json, scan: encode_scan(checker, packages, &kept, &scanned) })
}

/// When a scan of the project at `root` starts to read what the last one doesn't hold, so a scan that finds nothing new
/// writes nothing.
struct Started<'scan> {
    root: &'scan Path,
    at: OnceLock<i64>,
}

impl Started<'_> {
    /// The modification time of a file written in the project's `.sharp` folder at the first call, which the file system
    /// stamps by the clock it stamps the scanned files with, or 0, which keeps nothing of the scan, when the file can't
    /// be written. Each file and folder is read after that call, so one that changes once it was read is never taken for
    /// the one that was read.
    fn get(&self) -> i64 {
        *self.at.get_or_init(|| {
            let folder = self.root.join(unit::COMPILED_FOLDER);

            std::fs::create_dir_all(&folder)
                .and_then(|()| temp_file_in(&folder))
                .and_then(|file| file.as_file().metadata())
                .map_or(0, |metadata| Status::of(&metadata).1)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(name: &str, source: &str) -> BTreeSet<&'static str> {
        used_in(&Owners::new(), name, source.as_bytes())
    }

    #[test]
    fn a_file_of_only_declarations_of_gd_functions_uses_no_extension() {
        let source = "namespace Sharp.Internal;\n\nextern global.imagecreatetruecolor uses none;\nextern global.imagecreate\n    uses none;\n";

        assert!(used("Builtins.sharp", source).is_empty());
    }

    #[test]
    fn a_file_that_declares_a_function_and_calls_a_gd_function_uses_gd() {
        let source = "<?php\nfunction make() { return imagecreate(1, 1); }\n";

        assert_eq!(used("make.php", source), BTreeSet::from(["gd"]));
    }

    #[test]
    fn a_comment_and_a_sentence_in_a_string_use_no_extension() {
        let source = "<?php\n// Redis' reply, imagecreate\n/* pg_connect */\n$text = 'Redis: cannot connect';\n";

        assert!(used("comment.php", source).is_empty());
    }

    #[test]
    fn a_class_name_and_a_whole_string_name_use_their_extension() {
        assert_eq!(used("new.php", "<?php\nnew \\Redis();\n"), BTreeSet::from(["redis"]));
        assert_eq!(used("string.php", "<?php\nextension_loaded('imagick');\n"), BTreeSet::from(["imagick"]));
    }

    #[test]
    fn a_name_in_another_case_or_written_with_escapes_uses_its_extension() {
        assert_eq!(used("case.php", "<?php\nImageCreate(1, 1);\n"), BTreeSet::from(["gd"]));
        assert_eq!(used("hex.php", "<?php\nextension_loaded(\"\\x69magick\");\n"), BTreeSet::from(["imagick"]));
        assert_eq!(used("octal.php", "<?php\nextension_loaded(\"\\151magick\");\n"), BTreeSet::from(["imagick"]));
        assert_eq!(used("code.php", "<?php\nextension_loaded(\"\\u{69}magick\");\n"), BTreeSet::from(["imagick"]));
    }

    #[test]
    fn a_method_named_like_a_gd_function_uses_no_extension() {
        assert!(used("method.php", "<?php\n$image->imagecreate(1, 1);\n").is_empty());
    }

    const CHECKER: [u8; 16] = [7; 16];

    fn loaded(list: &ExtensionList) -> Vec<String> {
        let table: serde_json::Value = serde_json::from_slice(&list.json).unwrap();

        table["load"].as_array().unwrap().iter().map(|name| name.as_str().unwrap().to_owned()).collect()
    }

    fn write(root: &Path, name: &str, source: &str) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }

    /// Dates `path` and all it holds a second back, so a scan that starts now takes none of them for a change in its
    /// own tick.
    fn settle(path: &Path) {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).unwrap() {
                settle(&entry.unwrap().path());
            }
        }
        let earlier = std::time::SystemTime::now() - std::time::Duration::from_secs(1);
        std::fs::File::open(path).unwrap().set_modified(earlier).unwrap();
    }

    #[test]
    fn a_build_after_an_edit_lists_the_extensions_the_files_use_now() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "app/a.php", "<?php\necho 1;\n");
        write(root, "app/b.phtml", "<?php\necho 2;\n");
        let first = extensions_json(root, &folders, &|_| None, None, CHECKER).unwrap();
        assert!(loaded(&first).is_empty());

        write(root, "app/b.phtml", "<?php\n$image = imagecreate(1, 1);\n");
        settle(root);
        let second = extensions_json(root, &folders, &|_| None, Some(&first.scan), CHECKER).unwrap();
        assert_eq!(loaded(&second), ["gd"]);

        let third = extensions_json(root, &folders, &|_| None, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["gd"]);
        assert_eq!(third.scan, second.scan);

        write(root, "app/b.phtml", "<?php\necho 3;\n\n");
        let fourth = extensions_json(root, &folders, &|_| None, Some(&third.scan), CHECKER).unwrap();
        assert!(loaded(&fourth).is_empty());
    }

    #[test]
    fn an_extension_sharp_toml_or_an_installed_package_asks_for_is_loaded() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let toml = "[workspace]\nname = \"acme/shop\"\nnamespace = \"Acme\"\n\
                    [dependencies]\n\"ext-redis\" = \"*\"\n[feature.test.dependencies]\n\"ext-pgsql\" = \"*\"\n";
        write(root, "sharp.toml", toml);
        let installed = r#"{"packages":[{"name":"acme/kv","require":{"ext-gd":"*","ext-mbstring":"*"}},
            {"name":"acme/dev","require":{"ext-imagick":"*"}}],"dev-package-names":["acme/dev"]}"#;
        write(root, "vendor/composer/installed.json", installed);

        let list = extensions_json(root, &ListedFolders::default(), &|_| None, None, CHECKER).unwrap();

        assert_eq!(loaded(&list), ["gd", "pgsql", "redis"]);
    }

    #[test]
    fn a_package_file_changes_the_list_once_the_installed_packages_change() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "composer.lock", "{}\n");
        write(root, "vendor/composer/installed.json", "{}\n");
        write(root, "vendor/acme/kv/src/Kv.php", "<?php\necho 1;\n");
        let first = extensions_json(root, &folders, &|_| None, None, CHECKER).unwrap();
        assert!(loaded(&first).is_empty());

        write(root, "vendor/acme/kv/src/Kv.php", "<?php\nnew \\Redis();\n");
        let second = extensions_json(root, &folders, &|_| None, Some(&first.scan), CHECKER).unwrap();
        assert!(loaded(&second).is_empty());

        write(root, "vendor/composer/installed.json", "{\"packages\": []}\n");
        settle(root);
        let third = extensions_json(root, &folders, &|_| None, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["redis"]);

        let fourth = extensions_json(root, &folders, &|_| None, Some(&third.scan), CHECKER).unwrap();
        assert_eq!(loaded(&fourth), ["redis"]);
        assert_eq!(fourth.scan, third.scan);
    }

    #[test]
    fn a_file_added_in_a_folder_the_listing_does_not_cover_changes_the_list() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "tools/deep/a.php", "<?php\necho 1;\n");
        let first = extensions_json(root, &folders, &|_| None, None, CHECKER).unwrap();
        assert!(loaded(&first).is_empty());

        write(root, "tools/deep/made.php", "<?php\nimagecreate(1, 1);\n");
        let second = extensions_json(root, &folders, &|_| None, Some(&first.scan), CHECKER).unwrap();
        assert_eq!(loaded(&second), ["gd"]);

        write(root, "tools/deep/er/kv.php", "<?php\nnew \\Redis();\n");
        let third = extensions_json(root, &folders, &|_| None, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["gd", "redis"]);
    }

    #[test]
    fn a_file_added_in_the_tick_a_build_starts_in_changes_the_list() {
        for _ in 0..200 {
            let project = tempfile::tempdir().unwrap();
            let root = project.path();
            let folders = ListedFolders::default();
            write(root, "tools/deep/a.php", "<?php\necho 1;\n");
            let first = extensions_json(root, &folders, &|_| None, None, CHECKER).unwrap();

            write(root, "tools/deep/made.php", "<?php\nimagecreate(1, 1);\n");
            let second = extensions_json(root, &folders, &|_| None, Some(&first.scan), CHECKER).unwrap();

            assert_eq!(loaded(&second), ["gd"]);
        }
    }

    #[test]
    fn a_new_file_and_a_removed_folder_change_the_list() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "app/a.php", "<?php\necho 1;\n");
        write(root, "vendor/pkg/use.php", "<?php\nnew \\Redis();\n");
        let first = extensions_json(root, &folders, &|_| None, None, CHECKER).unwrap();
        assert_eq!(loaded(&first), ["redis"]);

        write(root, "app/c.inc", "<?php\npg_connect('x');\n");
        let second = extensions_json(root, &folders, &|_| None, Some(&first.scan), CHECKER).unwrap();
        assert_eq!(loaded(&second), ["pgsql", "redis"]);

        std::fs::remove_dir_all(root.join("vendor")).unwrap();
        let third = extensions_json(root, &folders, &|_| None, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["pgsql"]);
    }
}
