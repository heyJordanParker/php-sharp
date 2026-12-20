//! The optional extensions an app's build tells php-http to load: `extensions.json`, written beside `server.json`.
//!
//! The image holds gd, igbinary, imagick, pgsql and redis and loads none of them by itself. An app loads an extension
//! when a file of the project or of a package in `vendor/` calls a function the extension owns, names one of its
//! classes, or names the function, the class or the extension in a string, or when `composer.json` or a package of
//! `composer.lock` requires `ext-<name>`, as `ld --as-needed` links a library only when a symbol the link resolves
//! lives in it.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_database::loader::EntryKind;
use mago_database::loader::ListedFolders;
use mago_database::loader::Status;
use mago_hash::HashMap;
use mago_names::resolver::NameResolver;
use mago_sharp_bridge::unit;
use mago_syntax::cst::LiteralString;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_syntax::walker::Walker;
use rayon::prelude::*;

include!(concat!(env!("OUT_DIR"), "/extension_symbols.rs"));

pub(crate) const EXTENSIONS: &str = "extensions.json";

pub(crate) const SCAN: &str = "extension-scan";

const OPTIONAL: [&str; 5] = ["gd", "igbinary", "imagick", "pgsql", "redis"];

const SKIPPED_FOLDERS: [&str; 3] = [".sharp", ".git", "node_modules"];

const SOURCE_EXTENSIONS: [&str; 5] = ["php", "sharp", "inc", "phtml", "module"];

struct Owners {
    classes: HashMap<&'static str, &'static str>,
    functions_and_constants: HashMap<&'static str, &'static str>,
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

        Self { classes, functions_and_constants }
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

fn entries_of(folders: &ListedFolders, path: &Path) -> Vec<(String, EntryKind)> {
    if let Some(listed) = path.to_str().and_then(|key| folders.get(key)) {
        return listed.entries().to_vec();
    }
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    read.flatten()
        .filter_map(|entry| {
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
        })
        .collect()
}

fn is_source(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension))
}

fn source_folders(root: &Path, folders: &ListedFolders) -> Vec<Folder> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(path) = pending.pop() {
        let mut files = Vec::new();
        for (name, kind) in entries_of(folders, &path) {
            if kind == EntryKind::Folder {
                if !SKIPPED_FOLDERS.contains(&name.as_str()) {
                    pending.push(path.join(name));
                }
            } else if is_source(&name) {
                files.push(name);
            }
        }
        if !files.is_empty() {
            files.sort_unstable();
            let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().into_owned();
            found.push(Folder { relative, path, files });
        }
    }
    found.sort_unstable_by(|left, right| left.relative.cmp(&right.relative));

    found
}

fn required_extensions(manifest: &serde_json::Value, into: &mut BTreeSet<&'static str>) {
    let Some(requires) = manifest.get("require").and_then(serde_json::Value::as_object) else {
        return;
    };
    for name in requires.keys() {
        if let Some(extension) =
            name.strip_prefix("ext-").and_then(|extension| OPTIONAL.iter().find(|optional| **optional == extension))
        {
            into.insert(*extension);
        }
    }
}

fn required_by_composer(root: &Path) -> BTreeSet<&'static str> {
    let mut required = BTreeSet::new();
    if let Ok(bytes) = std::fs::read(root.join("composer.json"))
        && let Ok(manifest) = serde_json::from_slice::<serde_json::Value>(&bytes)
    {
        required_extensions(&manifest, &mut required);
    }
    if let Ok(bytes) = std::fs::read(root.join("composer.lock"))
        && let Ok(lock) = serde_json::from_slice::<serde_json::Value>(&bytes)
        && let Some(packages) = lock.get("packages").and_then(serde_json::Value::as_array)
    {
        for package in packages {
            required_extensions(package, &mut required);
        }
    }

    required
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

struct Previous<'bytes> {
    folders: HashMap<&'bytes [u8], ([u8; 16], u8)>,
}

fn previous_scan<'bytes>(bytes: Option<&'bytes [u8]>, checker: [u8; 16]) -> Previous<'bytes> {
    let mut folders = HashMap::default();
    let Some(mut rest) = bytes.and_then(|bytes| bytes.strip_prefix(checker.as_slice())) else {
        return Previous { folders };
    };
    while rest.len() >= 4 {
        let (length, after) = rest.split_at(4);
        let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]) as usize;
        if after.len() < length + 17 {
            return Previous { folders: HashMap::default() };
        }
        let (path, after) = after.split_at(length);
        let mut digest = [0; 16];
        digest.copy_from_slice(&after[..16]);
        folders.insert(path, (digest, after[16]));
        rest = &after[17..];
    }

    Previous { folders }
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

fn digest_of(folder: &Folder, started: i64) -> Option<[u8; 16]> {
    let mut bytes = Vec::new();
    for name in &folder.files {
        let status = Status::of(&std::fs::metadata(folder.path.join(name)).ok()?);
        if status.1 >= started {
            return None;
        }
        bytes.extend_from_slice(name.as_bytes());
        bytes.push(0);
        for part in [status.0, status.1.cast_unsigned(), status.2, status.3] {
            bytes.extend_from_slice(&part.to_le_bytes());
        }
    }

    Some(unit::source_hash(&bytes))
}

fn scan_folder(owners: &Owners, previous: &Previous<'_>, folder: &Folder, started: i64) -> Scanned {
    let digest = digest_of(folder, started);
    if let Some(digest) = digest
        && let Some((held, uses)) = previous.folders.get(folder.relative.as_bytes())
        && *held == digest
    {
        return Scanned { relative: folder.relative.clone(), digest, uses: *uses };
    }
    let mut used = BTreeSet::new();
    for name in &folder.files {
        let path = folder.path.join(name);
        if let Ok(source) = std::fs::read(&path) {
            used.extend(used_in(owners, &path.to_string_lossy(), &source));
        }
    }

    Scanned { relative: folder.relative.clone(), digest: digest.unwrap_or([0; 16]), uses: mask_of(&used) }
}

/// The [`EXTENSIONS`] file of the project at `root`: the optional extensions, and the ones its build loads, with the
/// scan of this build. A folder whose files' statuses are the ones `previous`, the scan of the last build made under
/// `checker`, holds keeps the uses it holds, and every other folder's files are read again. `folders` are the folders
/// the build's walk listed, whose entries the scan reads in place of walking them again.
///
/// # Errors
///
/// Returns the error of serializing the table.
pub(crate) fn extensions_json(
    root: &Path,
    folders: &ListedFolders,
    previous: Option<&[u8]>,
    checker: [u8; 16],
) -> Result<ExtensionList, serde_json::Error> {
    let owners = Owners::new();
    let started = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_nanos()).unwrap_or(i64::MAX));
    let previous = previous_scan(previous, checker);
    let scanned: Vec<Scanned> = source_folders(root, folders)
        .par_iter()
        .map(|folder| scan_folder(&owners, &previous, folder, started))
        .collect();
    let mut load = required_by_composer(root);
    let mut scan = checker.to_vec();
    for folder in &scanned {
        load.extend(uses_of(folder.uses));
        scan.extend_from_slice(&u32::try_from(folder.relative.len()).unwrap_or(u32::MAX).to_le_bytes());
        scan.extend_from_slice(folder.relative.as_bytes());
        scan.extend_from_slice(&folder.digest);
        scan.push(folder.uses);
    }
    let mut json = serde_json::to_vec_pretty(&serde_json::json!({"managed": OPTIONAL, "load": load}))?;
    json.push(b'\n');

    Ok(ExtensionList { json, scan })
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

    #[test]
    fn a_build_after_an_edit_lists_the_extensions_the_files_use_now() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "app/a.php", "<?php\necho 1;\n");
        write(root, "app/b.phtml", "<?php\necho 2;\n");
        let first = extensions_json(root, &folders, None, CHECKER).unwrap();
        assert!(loaded(&first).is_empty());

        write(root, "app/b.phtml", "<?php\n$image = imagecreate(1, 1);\n");
        let second = extensions_json(root, &folders, Some(&first.scan), CHECKER).unwrap();
        assert_eq!(loaded(&second), ["gd"]);

        let third = extensions_json(root, &folders, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["gd"]);
        assert_eq!(third.scan, second.scan);

        write(root, "app/b.phtml", "<?php\necho 3;\n\n");
        let fourth = extensions_json(root, &folders, Some(&third.scan), CHECKER).unwrap();
        assert!(loaded(&fourth).is_empty());
    }

    #[test]
    fn a_new_file_and_a_removed_folder_change_the_list() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let folders = ListedFolders::default();
        write(root, "app/a.php", "<?php\necho 1;\n");
        write(root, "vendor/pkg/use.php", "<?php\nnew \\Redis();\n");
        let first = extensions_json(root, &folders, None, CHECKER).unwrap();
        assert_eq!(loaded(&first), ["redis"]);

        write(root, "app/c.inc", "<?php\npg_connect('x');\n");
        let second = extensions_json(root, &folders, Some(&first.scan), CHECKER).unwrap();
        assert_eq!(loaded(&second), ["pgsql", "redis"]);

        std::fs::remove_dir_all(root.join("vendor")).unwrap();
        let third = extensions_json(root, &folders, Some(&second.scan), CHECKER).unwrap();
        assert_eq!(loaded(&third), ["pgsql"]);
    }
}
