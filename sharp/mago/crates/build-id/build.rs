#![allow(clippy::expect_used)]

use std::process::Command;

include!("src/digest.rs");

fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let root = Path::new(&manifest).join("../..");
    for input in ["crates", "src", "Cargo.lock", "Cargo.toml", "build.rs", "../runtime/browser"] {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
    }
    let engine = std::env::var("DEP_PHP_ARCHIVE").expect("mago-engine's build script names the archive it links");
    println!("cargo:rerun-if-changed={engine}");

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
    std::fs::write(output, format!("{:#034x}", digest(&root, Path::new(&engine), &toolchain)))
        .expect("OUT_DIR is writable");
    let layout = Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("layout_id.rs");
    std::fs::write(layout, format!("{:#034x}", layout_digest(&root))).expect("OUT_DIR is writable");
}
