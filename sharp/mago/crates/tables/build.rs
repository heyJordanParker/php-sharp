//! Links the rules of `sharp/mago/rules` into the check, as the archive `sharp/bin/build-mago` compiles them to and
//! names in `SHARP_RULES_ARCHIVE`. That variable is empty for the build of the compiler that compiles them.

#![allow(clippy::print_stdout, clippy::expect_used, reason = "a build script speaks to cargo, and fails by panicking")]

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(sharp_rules)");
    println!("cargo:rerun-if-env-changed=SHARP_RULES_ARCHIVE");
    let Some(archive) = std::env::var_os("SHARP_RULES_ARCHIVE").filter(|archive| !archive.is_empty()) else {
        return;
    };
    let archive = PathBuf::from(archive);
    println!("cargo:rerun-if-changed={}", archive.display());
    // A library, which what depends on this crate links too, as a link argument would not.
    println!("cargo:rustc-link-search=native={}", archive.parent().expect("the archive is a file").display());
    println!("cargo:rustc-link-lib=static=sharp_rules");
    println!("cargo:rustc-cfg=sharp_rules");
}
