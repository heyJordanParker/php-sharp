//! With the `llvm` feature, compiles the C++ of src and links the lld libraries of the LLVM sharp/llvm/build installs,
//! which `LLVM_SYS_231_PREFIX` names. llvm-sys links LLVM's own.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/lld.cpp");
    println!("cargo::rerun-if-changed=src/bitcode.cpp");
    println!("cargo::rerun-if-changed=src/divisions.cpp");
    println!("cargo::rerun-if-changed=src/loops.cpp");
    println!("cargo::rerun-if-changed=src/factors.cpp");
    println!("cargo::rerun-if-changed=src/forwards.cpp");
    println!("cargo::rerun-if-changed=src/fronts.cpp");
    println!("cargo::rerun-if-changed=src/halves.cpp");
    println!("cargo::rerun-if-changed=src/merges.cpp");
    println!("cargo::rerun-if-changed=src/arms.cpp");
    println!("cargo::rerun-if-changed=src/bools.cpp");
    println!("cargo::rerun-if-changed=src/cases.cpp");
    println!("cargo::rerun-if-changed=src/exits.cpp");
    println!("cargo::rerun-if-changed=src/owns.cpp");
    println!("cargo::rerun-if-changed=src/parts.cpp");
    println!("cargo::rerun-if-changed=src/signs.cpp");
    println!("cargo::rerun-if-changed=src/registers.cpp");
    println!("cargo::rerun-if-changed=src/widths.cpp");
    println!("cargo::rerun-if-changed=src/loops.h");
    println!("cargo::rerun-if-env-changed=LLVM_SYS_231_PREFIX");
    #[cfg(feature = "llvm")]
    lld();
}

#[cfg(feature = "llvm")]
fn lld() {
    let Some(prefix) = std::env::var_os("LLVM_SYS_231_PREFIX").map(std::path::PathBuf::from) else {
        println!("cargo::error=LLVM_SYS_231_PREFIX is not set. Set it to the folder sharp/llvm/build installs into.");
        return;
    };
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .opt_level(2)
        .flag("-fno-exceptions")
        .flag("-fno-rtti")
        .flag("-isystem")
        .flag(prefix.join("include"))
        .file("src/lld.cpp")
        .file("src/bitcode.cpp")
        .file("src/loops.cpp")
        .file("src/factors.cpp")
        .file("src/forwards.cpp")
        .file("src/fronts.cpp")
        .file("src/halves.cpp")
        .file("src/merges.cpp")
        .file("src/arms.cpp")
        .file("src/bools.cpp")
        .file("src/cases.cpp")
        .file("src/exits.cpp")
        .file("src/owns.cpp")
        .file("src/parts.cpp")
        .file("src/signs.cpp")
        .file("src/registers.cpp")
        .file("src/widths.cpp")
        .file("src/divisions.cpp")
        .compile("sharp-lld");
    println!("cargo::rustc-link-search=native={}", prefix.join("lib").display());
    for library in ["lldELF", "lldMachO", "lldCommon"] {
        println!("cargo::rustc-link-lib=static={library}");
    }
}
