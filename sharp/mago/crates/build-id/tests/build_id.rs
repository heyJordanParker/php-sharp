#![allow(clippy::unwrap_used)]

#[path = "../src/digest.rs"]
mod digest;

use std::path::Path;

use mago_build_id::BUILD_ID;

fn write(root: &Path, name: &str, contents: &str) {
    let path = root.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

fn workspace() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "Cargo.toml", "[workspace]\n");
    write(root.path(), "Cargo.lock", "version = 4\n");
    write(root.path(), "build.rs", "fn main() {}\n");
    write(root.path(), "crates/a/Cargo.toml", "[package]\n");
    write(root.path(), "crates/a/src/lib.rs", "pub fn a() {}\n");
    write(root.path(), "crates/prelude/assets/core.php", "<?php function strlen(string $s): int {}\n");
    write(root.path(), "crates/sharp-lean/lean/lakefile.toml", "name = \"sharp\"\n");
    write(root.path(), "crates/sharp-lean/lean/Sharp/Lean/Int.lean", "namespace Sharp\n");
    write(root.path(), "src/main.rs", "fn main() {}\n");
    root
}

#[test]
fn the_embedded_id_is_a_digest() {
    assert_ne!(BUILD_ID, 0);
}

#[test]
fn the_digest_changes_with_every_source_manifest_and_toolchain_input() {
    let root = workspace();
    let base = digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0");
    assert_eq!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0"));
    assert_ne!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.98.0"));

    for (name, contents) in [
        ("crates/a/src/lib.rs", "pub fn a() { }\n"),
        ("src/main.rs", "fn main() { }\n"),
        ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
        ("Cargo.lock", "version = 3\n"),
        ("Cargo.toml", "[workspace]\nmembers = []\n"),
        ("build.rs", "fn main() { }\n"),
        ("crates/prelude/assets/core.php", "<?php function strlen(string $string): int {}\n"),
        ("crates/sharp-lean/lean/lakefile.toml", "name = \"runtime\"\n"),
        ("crates/sharp-lean/lean/Sharp/Lean/Int.lean", "namespace Sharp.Int\n"),
        ("crates/sharp-lean/lean/lean-toolchain", "leanprover/lean4:v4.34.1\n"),
    ] {
        let root = workspace();
        write(root.path(), name, contents);
        assert_ne!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0"), "{name}");
    }
}

// A compile writes the engine's code into each file, so mago linking another engine build has another ID, and its
// compile rewrites each file the last build wrote, never one the engine refuses (#2887).
#[test]
fn the_digest_changes_with_the_engine_it_links() {
    let root = workspace();
    write(root.path(), "libphp.a", "one engine build\n");
    let base = digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0");
    assert_eq!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0"));

    write(root.path(), "libphp.a", "the engine built again\n");
    assert_ne!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0"));
}

#[test]
fn the_digest_ignores_files_that_do_not_build_the_binary() {
    let root = workspace();
    let base = digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0");

    write(root.path(), "crates/a/README.md", "notes\n");
    write(root.path(), "crates/a/target/debug/build.rs", "fn main() {}\n");
    write(root.path(), "docs/guide.rs", "fn guide() {}\n");
    write(root.path(), "crates/a/tests/cases/fixture.php", "<?php\n");
    write(root.path(), "crates/sharp-lean/lean/.lake/build/lib/lean/Sharp/Lean/Int.olean", "built\n");

    assert_eq!(base, digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0"));
}

#[test]
#[cfg(unix)]
#[should_panic(expected = "broken.rs")]
fn the_digest_names_a_source_it_cannot_read() {
    let root = workspace();
    std::os::unix::fs::symlink(root.path().join("missing.rs"), root.path().join("crates/a/src/broken.rs")).unwrap();

    let _ = digest::digest(root.path(), &root.path().join("libphp.a"), "rustc 1.97.0");
}

// A library a build stores is read by every binary built from one tree, so the layout digest changes with the stored
// entries' types alone, and never with another crate, the engine or the toolchain.
#[test]
fn the_layout_digest_changes_with_the_stored_entry_types_alone() {
    let root = workspace();
    write(root.path(), "crates/codex/src/metadata/function_like.rs", "pub struct FunctionLikeMetadata { a: u8 }\n");
    let base = digest::layout_digest(root.path());

    write(root.path(), "crates/a/src/lib.rs", "pub fn a() { }\n");
    write(root.path(), "src/main.rs", "fn main() { }\n");
    assert_eq!(base, digest::layout_digest(root.path()));

    write(
        root.path(),
        "crates/codex/src/metadata/function_like.rs",
        "pub struct FunctionLikeMetadata { a: u8, b: u8 }\n",
    );
    assert_ne!(base, digest::layout_digest(root.path()));
}
