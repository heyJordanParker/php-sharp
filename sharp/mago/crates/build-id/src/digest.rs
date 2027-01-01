use std::path::Path;
use std::path::PathBuf;

/// Hashes the workspace at `root`, the engine archive `engine` it links, and `toolchain`.
///
/// The engine's code is in each file a compile writes, so a binary that links another engine build compiles every
/// file again.
///
/// The inputs, hashed in path order, are every Rust source under `crates/` and `src/`, every
/// `Cargo.toml`, `Cargo.lock`, the root `build.rs`, the prelude stubs under
/// `crates/prelude/assets/` that it embeds, the scripts of `../runtime/browser` that it embeds, and every file of the Lean runtime library under
/// `crates/sharp-lean/lean/` that it embeds, leaving out Lake's build output in `.lake/`.
///
/// # Panics
///
/// Panics when a directory or file under `root` cannot be read.
#[must_use]
pub fn digest(root: &Path, engine: &Path, toolchain: &str) -> u128 {
    let mut files = vec![root.join("Cargo.toml"), root.join("Cargo.lock"), root.join("build.rs")];
    collect(&root.join("crates"), Some("rs"), &mut files);
    collect(&root.join("src"), Some("rs"), &mut files);
    collect(&root.join("crates/prelude/assets"), Some("php"), &mut files);
    collect(&root.join("crates/sharp-lean/lean"), None, &mut files);
    for extension in ["js", "mjs"] {
        collect(&root.join("../runtime/browser"), Some(extension), &mut files);
    }
    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hash_files(root, files, &mut hasher);

    if let Ok(archive) = std::fs::read(engine) {
        hasher.update(&archive);
    }
    hasher.update(toolchain.as_bytes());
    hasher.digest128()
}

/// Hashes the sources at `root` that define the layout of the entries a build stores.
///
/// They are every Rust source under `crates/codex/src/`, so every binary built from one tree shares the hash, and a
/// change to a stored entry's type changes it.
///
/// # Panics
///
/// Panics when a directory or file under `root` cannot be read.
#[must_use]
pub fn layout_digest(root: &Path) -> u128 {
    let mut files = Vec::new();
    collect(&root.join("crates/codex/src"), Some("rs"), &mut files);

    let mut hasher = xxhash_rust::xxh3::Xxh3::new();
    hash_files(root, files, &mut hasher);
    hasher.digest128()
}

/// Adds `files` to `hasher` in path order, each by its path under `root`, its length and its bytes.
fn hash_files(root: &Path, mut files: Vec<PathBuf>, hasher: &mut xxhash_rust::xxh3::Xxh3) {
    files.sort();
    files.dedup();
    for file in files {
        let contents = std::fs::read(&file).unwrap_or_else(|error| panic!("cannot read {}: {error}", file.display()));

        let name = file.strip_prefix(root).unwrap_or(&file);
        hasher.update(format!("{}\0{}\0", name.display(), contents.len()).as_bytes());
        hasher.update(&contents);
    }
}

/// Adds every file under `directory` with the extension `extension`, or every file when it is
/// none, and every `Cargo.toml`. It skips the build output folders `target/` and `.lake/`.
fn collect(directory: &Path, extension: Option<&str>, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };

    for entry in entries {
        let path = entry.unwrap_or_else(|error| panic!("cannot read {}: {error}", directory.display())).path();
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target" && name != ".lake") {
                collect(&path, extension, files);
            }
        } else if extension.is_none_or(|extension| path.extension().is_some_and(|found| found == extension))
            || path.file_name().is_some_and(|name| name == "Cargo.toml")
        {
            files.push(path);
        }
    }
}
