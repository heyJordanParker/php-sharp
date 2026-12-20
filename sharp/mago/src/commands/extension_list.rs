//! The optional extensions an app's build tells php-http to load: `extensions.json`, written beside `server.json`.
//!
//! The image holds gd, igbinary, imagick, pgsql and redis and loads none of them by itself. An app loads an extension
//! when a file of the project or of a package in `vendor/` calls a function the extension owns, names one of its
//! classes, or names the function, the class or the extension in a string, or when `composer.json` or a package of
//! `composer.lock` requires `ext-<name>`, as `ld --as-needed` links a library only when a symbol the link resolves
//! lives in it.

use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;

use mago_hash::HashMap;
use rayon::prelude::*;

include!(concat!(env!("OUT_DIR"), "/extension_symbols.rs"));

pub(crate) const EXTENSIONS: &str = "extensions.json";

const OPTIONAL: [&str; 5] = ["gd", "igbinary", "imagick", "pgsql", "redis"];

const SKIPPED_FOLDERS: [&str; 3] = [".sharp", ".git", "node_modules"];

const SOURCE_EXTENSIONS: [&str; 5] = ["php", "sharp", "inc", "phtml", "module"];

struct Owners {
    symbols: HashMap<&'static str, &'static str>,
}

impl Owners {
    fn new() -> Self {
        let mut symbols = HashMap::default();
        for (symbol, extension) in FUNCTIONS.iter().chain(CLASSES).chain(CONSTANTS) {
            symbols.insert(*symbol, *extension);
        }

        Self { symbols }
    }

    fn note(&self, used: &mut BTreeSet<&'static str>, word: &[u8], in_string: bool) {
        let Ok(word) = std::str::from_utf8(word) else {
            return;
        };
        let word = word.strip_prefix('\\').unwrap_or(word);
        let name = word.to_ascii_lowercase();
        if let Some(extension) = self.symbols.get(name.as_str()) {
            let capitalized = word.starts_with(|first: char| first.is_ascii_uppercase());
            if in_string || capitalized || !OPTIONAL.contains(&name.as_str()) {
                used.insert(*extension);
            }
        } else if in_string && let Some(extension) = OPTIONAL.iter().find(|optional| **optional == name) {
            used.insert(*extension);
        }
    }
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'\\' || byte >= 0x80
}

fn without_declarations(source: &[u8]) -> Vec<u8> {
    let mut kept = Vec::with_capacity(source.len());
    let mut skipping = false;
    for line in source.split_inclusive(|byte| *byte == b'\n') {
        if !skipping && line.trim_ascii_start().starts_with(b"extern ") {
            skipping = true;
        }
        if !skipping {
            kept.extend_from_slice(line);
        } else if line.contains(&b';') {
            skipping = false;
        }
    }

    kept
}

fn skip_to(source: &[u8], from: usize, end: &[u8]) -> usize {
    source[from..].windows(end.len()).position(|window| window == end).map_or(source.len(), |at| from + at + end.len())
}

fn used_in(owners: &Owners, source: &[u8]) -> BTreeSet<&'static str> {
    let source = &without_declarations(source)[..];
    let mut used = BTreeSet::new();
    let mut index = 0;
    while index < source.len() {
        let byte = source[index];
        let next = source.get(index + 1).copied();
        if (byte == b'/' && next == Some(b'/')) || (byte == b'#' && next != Some(b'[')) {
            index = skip_to(source, index, b"\n");
        } else if byte == b'/' && next == Some(b'*') {
            index = skip_to(source, index + 2, b"*/");
        } else if matches!(byte, b'\'' | b'"' | b'`') {
            let mut close = index + 1;
            while close < source.len() && source[close] != byte {
                close += if source[close] == b'\\' { 2 } else { 1 };
            }
            let content = source.get(index + 1..close.min(source.len())).unwrap_or_default();
            owners.note(&mut used, content, true);
            index = close + 1;
        } else if is_identifier_byte(byte) {
            let mut end = index;
            while end < source.len() && is_identifier_byte(source[end]) {
                end += 1;
            }
            owners.note(&mut used, &source[index..end], false);
            index = end;
        } else {
            index += 1;
        }
    }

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
        .map(|path| std::fs::read(path).map(|source| used_in(&owners, &source)).unwrap_or_default())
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

    #[test]
    fn a_file_of_only_declarations_of_gd_functions_uses_no_extension() {
        let source = b"namespace Sharp.Internal;\n\nextern global.imagecreatetruecolor uses none;\nextern global.imagecreate\n    uses none;\n";

        assert!(used_in(&Owners::new(), source).is_empty());
    }

    #[test]
    fn a_file_that_declares_and_calls_a_gd_function_uses_gd() {
        let source =
            b"<?php\n\nextern global.imagecreate uses none;\n\nfunction make() { return imagecreate(1, 1); }\n";

        assert_eq!(used_in(&Owners::new(), source), BTreeSet::from(["gd"]));
    }

    #[test]
    fn a_comment_and_a_sentence_in_a_string_use_no_extension() {
        let source = b"// Redis' reply, imagecreate\n/* pg_connect */\nthrow new IOException(`Redis: cannot connect`);\nimport Pdo.Pgsql;\nthis.redis.command();\n";

        assert!(used_in(&Owners::new(), source).is_empty());
    }

    #[test]
    fn a_class_name_and_a_whole_string_name_use_their_extension() {
        assert_eq!(used_in(&Owners::new(), b"new \\Redis();"), BTreeSet::from(["redis"]));
        assert_eq!(used_in(&Owners::new(), b"extension_loaded('imagick');"), BTreeSet::from(["imagick"]));
    }
}
