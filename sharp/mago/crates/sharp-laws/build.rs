#![allow(clippy::expect_used)]

//! Names the Z3 library the law checker links, and hashes the checker's own sources into `SHARP_LAWS_SOURCES`, which a
//! law's recorded outcome is kept under: another checker can write another question, so it asks each law again.
//!
//! `sharp/bin/build-mago` builds the library from Z3's release beside the engine's, in `lib/libz3.a` of the folder
//! `MAGO_ENGINE` names, or of the one it installs the platform's engine in. A build that never links, as `cargo check`
//! and `cargo clippy` are, needs none.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use sha2::Digest;
use sha2::Sha256;

/// The Z3 release `sharp/bin/build-mago` builds.
const Z3: &str = "5.5.0";

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let target = std::env::var("CARGO_CFG_TARGET_OS").expect("cargo sets CARGO_CFG_TARGET_OS");

    let library = engine_folder(&manifest, &target).join("lib");
    println!("cargo::rerun-if-env-changed=MAGO_ENGINE");
    println!("cargo::rerun-if-changed={}", library.join("libz3.a").display());
    println!("cargo::rustc-link-search=native={}", library.display());
    println!("cargo::rustc-link-lib=static:-bundle=z3");
    println!("cargo::rustc-link-lib=dylib={}", if target == "macos" { "c++" } else { "stdc++" });

    let sources = manifest.join("src");
    println!("cargo::rerun-if-changed={}", sources.display());
    let mut files = Vec::new();
    source_files(&sources, &mut files);
    files.sort();
    let mut hasher = Sha256::new();
    hasher.update(Z3);
    for file in files {
        let text = fs::read(&file).expect("the crate's sources are readable");
        hasher.update(format!("\0{}\0{}\0", file.strip_prefix(&sources).unwrap_or(&file).display(), text.len()));
        hasher.update(text);
    }
    let digest = hasher.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    println!("cargo::rustc-env=SHARP_LAWS_SOURCES={digest}");
}

/// Each file under `folder`.
fn source_files(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).expect("the crate's sources are readable") {
        let path = entry.expect("the crate's sources are readable").path();
        if path.is_dir() {
            source_files(&path, files);
        } else {
            files.push(path);
        }
    }
}

/// The installed engine `MAGO_ENGINE` names, or else the one `sharp/bin/build-mago` installs for this platform, as
/// mago-engine's build script finds it.
fn engine_folder(manifest: &Path, target: &str) -> PathBuf {
    if let Some(folder) = std::env::var_os("MAGO_ENGINE") {
        return PathBuf::from(folder);
    }

    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").expect("cargo sets CARGO_CFG_TARGET_ARCH");
    let platform = match (target, arch.as_str()) {
        ("macos", "aarch64") => "darwin-arm64".to_owned(),
        ("macos", arch) => format!("darwin-{arch}"),
        (target, arch) => format!("{target}-{arch}"),
    };

    manifest.join("../../../build").join(format!("{platform}-engine")).join("install")
}
