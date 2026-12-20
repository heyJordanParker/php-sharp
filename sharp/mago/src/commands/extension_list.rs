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
use mago_hash::HashMap;
use mago_names::resolver::NameResolver;
use mago_syntax::cst::LiteralString;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_syntax::walker::Walker;
use rayon::prelude::*;

include!(concat!(env!("OUT_DIR"), "/extension_symbols.rs"));

pub(crate) const EXTENSIONS: &str = "extensions.json";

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

fn source_files(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !entry.file_name().to_str().is_some_and(|name| SKIPPED_FOLDERS.contains(&name)) {
                    folders.push(path);
                }
            } else if path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension))
            {
                files.push(path);
            }
        }
    }

    files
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

/// The bytes of the [`EXTENSIONS`] file of the project at `root`: the optional extensions, and the ones its build
/// loads.
///
/// # Errors
///
/// Returns the error of serializing the table.
pub(crate) fn extensions_json(root: &Path) -> Result<Vec<u8>, serde_json::Error> {
    let owners = Owners::new();
    let mut load = required_by_composer(root);
    let found = source_files(root)
        .par_iter()
        .map(|path| {
            std::fs::read(path).map(|source| used_in(&owners, &path.to_string_lossy(), &source)).unwrap_or_default()
        })
        .reduce(BTreeSet::new, |mut all, some| {
            all.extend(some);
            all
        });
    load.extend(found);
    let mut bytes = serde_json::to_vec_pretty(&serde_json::json!({"managed": OPTIONAL, "load": load}))?;
    bytes.push(b'\n');

    Ok(bytes)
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
}
