#![allow(clippy::expect_used)]

//! Builds the law checker Mago embeds, as a `-sys` crate's build script builds its native library: it writes the Lean
//! package in `lean/` to `sharp-lean-checker/` in the profile's `build` folder, which holds `OUT_DIR`, runs `lake build`
//! there with the `lake` of elan's toolchain of the version `lean-toolchain` pins, strips the runner of the symbols it
//! never reads, and writes the build's `.lake/build/bin` and `.lake/build/lib` as `checker.tar.zst` in `OUT_DIR`, which `library.rs` embeds and unpacks on
//! the first compile that proves a law. It hands the archive's SHA-256 to the crate as `SHARP_CHECKER_SHA256`, which
//! names the checker's build, so no compile hashes the archive. Only a change to a file of `lean/` builds it again, and
//! `lake` builds again only the modules that change touches. Every run in one profile builds in that one folder, as
//! cargo builds a unit once per target folder: clippy's run, which cargo gives an `OUT_DIR` of its own, finds the
//! test-run build's `lake build` done. Cargo holds the target folder's lock for the whole build, so no two runs write
//! the folder at once.

use std::fmt::Write;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use sha2::Digest;
use sha2::Sha256;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    let source = manifest.join("lean");
    let package = out
        .parent()
        .and_then(Path::parent)
        .expect("cargo's OUT_DIR is out/ in the build script's folder under the profile's build folder")
        .join("sharp-lean-checker");

    let mut files = Vec::new();
    package_files(&source, Path::new(""), &mut files);
    for file in &files {
        println!("cargo::rerun-if-changed={}", source.join(file).display());
        let target = package.join(file);
        fs::create_dir_all(target.parent().unwrap_or(&package)).expect("cargo's build folder is writable");
        fs::copy(source.join(file), &target).expect("cargo's build folder is writable");
    }

    let lake = lake(&fs::read_to_string(source.join("lean-toolchain")).expect("lean/ holds lean-toolchain"));
    #[allow(
        clippy::disallowed_methods,
        reason = "cargo runs this build script as a process of its own with one thread, so no process starts beside it"
    )]
    let built = Command::new(&lake).arg("build").current_dir(&package).output().expect("elan's lake starts");
    assert!(
        built.status.success(),
        "lake build of the law checker failed:\n{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    strip(&package.join(".lake/build/bin").join(format!("sharp-lean{}", std::env::consts::EXE_SUFFIX)));

    let archive = out.join("checker.tar.zst");
    let file = fs::File::create(&archive).expect("cargo's OUT_DIR is writable");
    let mut tarball = tar::Builder::new(zstd::Encoder::new(file, 3).expect("zstd starts"));
    for folder in [".lake/build/bin", ".lake/build/lib"] {
        tarball.append_dir_all(folder, package.join(folder)).expect("lake build wrote the checker's build");
    }
    tarball.into_inner().and_then(zstd::Encoder::finish).expect("cargo's OUT_DIR is writable");

    let digest = Sha256::digest(fs::read(&archive).expect("the build script wrote the checker's archive"));
    let sha256 = digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    println!("cargo::rustc-env=SHARP_CHECKER_SHA256={sha256}");
}

/// Strips the symbols `runner` never reads, in place, as Cargo's `strip = "symbols"` strips an executable: `strip -x` on
/// macOS keeps the global symbols and `strip --strip-unneeded` elsewhere keeps the dynamic symbol table, where Lean's
/// interpreter finds the compiled code of each external declaration by its name. A full `strip` drops them, and the
/// runner fails on its first law with `Could not find native implementation of external declaration`.
fn strip(runner: &Path) {
    let option = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") { "-x" } else { "--strip-unneeded" };
    #[allow(
        clippy::disallowed_methods,
        reason = "cargo runs this build script as a process of its own with one thread, so no process starts beside it"
    )]
    let stripped = Command::new("strip").arg(option).arg(runner).output().expect("strip starts");
    assert!(
        stripped.status.success(),
        "strip {option} {} failed:\n{}{}",
        runner.display(),
        String::from_utf8_lossy(&stripped.stdout),
        String::from_utf8_lossy(&stripped.stderr)
    );
}

/// Each file under `folder`, as a path under it, the Lean package `library.rs`'s `PACKAGE` lists, without a `.lake`
/// folder a `lake` run in the source tree left.
fn package_files(folder: &Path, under: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder.join(under)).expect("lean/ is readable") {
        let entry = entry.expect("lean/ is readable");
        let path = under.join(entry.file_name());
        if entry.file_type().expect("lean/ is readable").is_dir() {
            if entry.file_name() != ".lake" {
                package_files(folder, &path, files);
            }
        } else {
            files.push(path);
        }
    }
}

/// The `lake` of elan's toolchain of `pinned`, the version `lean-toolchain` holds, in `$ELAN_HOME`, else `.elan` in
/// `$HOME`, as elan names the toolchain and `library.rs`'s `installed` finds it. A build without it fails naming the
/// command that installs it.
fn lake(pinned: &str) -> PathBuf {
    println!("cargo::rerun-if-env-changed=ELAN_HOME");
    let pinned = pinned.trim();
    let elan = std::env::var_os("ELAN_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".elan")));
    let toolchain = pinned.replace('/', "--").replace(':', "---");
    let program = format!("lake{}", std::env::consts::EXE_SUFFIX);
    let lake = elan.map(|elan| elan.join("toolchains").join(toolchain).join("bin").join(program)).unwrap_or_default();
    assert!(lake.is_file(), "the law checker builds with elan's {pinned}: run `elan toolchain install {pinned}`");

    lake
}
