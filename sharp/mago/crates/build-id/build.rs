#![allow(clippy::expect_used)]

use std::process::Command;

include!("src/digest.rs");

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let root = Path::new(&manifest).join("../..");
    for input in ["crates", "src", "Cargo.lock", "Cargo.toml", "build.rs"] {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
    }
    let engine = engine_folder(&root);
    println!("cargo:rerun-if-env-changed=MAGO_ENGINE");
    println!("cargo:rerun-if-changed={}", engine.join(ENGINE_ARCHIVE).display());

    let rustc = std::env::var("RUSTC").expect("cargo sets RUSTC");
    #[allow(
        clippy::disallowed_methods,
        reason = "cargo runs this build script as a process of its own with one thread, so no process starts beside it"
    )]
    let version = Command::new(&rustc).arg("-vV").output().expect("rustc runs");
    let toolchain = format!(
        "{}\n{}\n{}",
        String::from_utf8_lossy(&version.stdout),
        std::env::var("PROFILE").expect("cargo sets PROFILE"),
        std::env::var("TARGET").expect("cargo sets TARGET"),
    );

    let output = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("build_id.rs");
    std::fs::write(output, format!("{:#034x}", digest(&root, &engine, &toolchain))).expect("OUT_DIR is writable");
}

/// The installed engine mago links, as the `mago-engine` crate's build script finds it: the folder `MAGO_ENGINE` names, or
/// else sharp/build/<os>-<arch>-engine/install.
fn engine_folder(root: &Path) -> std::path::PathBuf {
    if let Some(folder) = std::env::var_os("MAGO_ENGINE") {
        return folder.into();
    }

    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("cargo sets CARGO_CFG_TARGET_OS");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").expect("cargo sets CARGO_CFG_TARGET_ARCH");
    let platform = match (os.as_str(), arch.as_str()) {
        ("macos", "aarch64") => "darwin-arm64".to_owned(),
        ("macos", arch) => format!("darwin-{arch}"),
        (os, arch) => format!("{os}-{arch}"),
    };

    root.join("../build").join(format!("{platform}-engine")).join("install")
}
