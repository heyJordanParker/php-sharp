use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

/// Compiles the SAPI, http_sapi.c, against the headers of the installed thread-safe engine `php-config --includes`
/// names, and links the libphp that engine's build made: the shared libphp.so of Linux's debug engine, or the static
/// libphp.a `sharp/bin/build-mago` packs, with the libraries its system-libs names. ext/sharp's Rust functions come from
/// the `sharp` crate, which this binary links as a Rust library, as mago-engine does.
fn main() {
    let engine = engine_folder();
    let library = engine.join("lib");
    println!("cargo:rerun-if-env-changed=MAGO_ENGINE");
    println!("cargo:rerun-if-changed=http_sapi.c");
    println!("cargo:rerun-if-changed={}", library.display());

    let output = Command::new(engine.join("bin/php-config")).arg("--includes").output().unwrap_or_else(|error| {
        panic!(
            "{} runs: {error}. sharp/bin/build-mago --engine --debug installs it",
            engine.join("bin/php-config").display()
        )
    });
    assert!(output.status.success(), "php-config --includes failed: {}", String::from_utf8_lossy(&output.stderr));
    let includes = String::from_utf8(output.stdout).expect("php-config prints its include folders in UTF-8");
    let prefix = Command::new(engine.join("bin/php-config")).arg("--prefix").output().expect("php-config --prefix runs");
    let prefix = String::from_utf8(prefix.stdout).expect("php-config prints its prefix in UTF-8");
    let mut build = cc::Build::new();
    // The SAPI reads the engine's thread-local globals through the engine's own static cache, `_tsrm_ls_cache`, which
    // zend.c defines and exports, so each global it reads is a thread-local load rather than a `tsrm_get_ls_cache` call.
    build.file("http_sapi.c").define("ZEND_ENABLE_STATIC_TSRMLS_CACHE", "1").warnings_into_errors(true);
    for include in includes.split_whitespace() {
        build.include(sysroot(&engine, prefix.trim(), include.trim_start_matches("-I")));
    }
    // make installs no header of ext/sharp, so php_sharp.h, which declares the engine's calls the SAPI makes, comes from
    // the source tree the engine built from.
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    build.include(Path::new(&manifest).join("../../ext/sharp"));
    println!("cargo:rerun-if-changed={}", Path::new(&manifest).join("../../ext/sharp/php_sharp.h").display());
    build.compile("http_sapi");

    println!("cargo:rustc-link-search=native={}", library.display());
    if library.join("libphp.so").is_file() {
        println!("cargo:rustc-link-lib=dylib=php");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", library.display());
        return;
    }
    println!("cargo:rustc-link-lib=static=php");
    // Each shared extension php-http loads resolves the engine's symbols in the executable, which a static link exports
    // only with `--export-dynamic`, as `sharp/bin/build-mago` links bin/php (#2120).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,--export-dynamic");
        println!("cargo:rustc-link-arg-bins=-Wl,-z,pack-relative-relocs");
        let exports = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR")).join("exports.map");
        std::fs::write(&exports, "{ global: *; local: _ZN*; _R*; };\n").expect("OUT_DIR is writable");
        println!("cargo:rustc-link-arg-bins=-Wl,--version-script={}", exports.display());
        let architecture = std::env::var("CARGO_CFG_TARGET_ARCH").expect("cargo sets CARGO_CFG_TARGET_ARCH");
        let order = Path::new(&manifest).join(format!("text-order-{architecture}.txt"));
        println!("cargo:rerun-if-changed={}", order.display());
        println!("cargo:rustc-link-arg-bins=-fuse-ld=lld");
        println!("cargo:rustc-link-arg-bins=-Wl,--symbol-ordering-file={}", order.display());
        println!("cargo:rustc-link-arg-bins=-Wl,--fatal-warnings");
    }
    // libphp.a holds every library the engine's extensions need, and system-libs names those the system provides.
    if let Ok(system) = std::fs::read_to_string(library.join("system-libs")) {
        for name in system.lines().filter(|line| !line.is_empty()) {
            println!("cargo:rustc-link-lib={name}");
        }
    }
    // On macOS the engine's C compiles for an older macOS than its SDK, so its availability checks call
    // `__isPlatformVersionAtLeast`, which clang's runtime holds and clang's own driver links on Darwin (#832). system-libs
    // leaves out each framework the engine's link names, such as the CoreFoundation curl reads proxy settings with, which
    // `php-config --libs` lists and a server links as the engine's own link does.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-search=native={}", clang_runtime_folder().display());
        println!("cargo:rustc-link-lib=static=clang_rt.osx");
        let libs = Command::new(engine.join("bin/php-config")).arg("--libs").output().expect("php-config --libs runs");
        let libs = String::from_utf8(libs.stdout).expect("php-config prints its libraries in UTF-8");
        let mut words = libs.split_whitespace();
        while let Some(word) = words.next() {
            if word == "-framework"
                && let Some(framework) = words.next()
            {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
        }
    }
}

/// The path under the installed engine's folder that `php-config` prints under its prefix: an engine installed for
/// `/usr/local` is read as a sysroot, so each path it prints under its prefix is the same path under the folder
/// `MAGO_ENGINE` names, as pkg-config's `PKG_CONFIG_SYSROOT_DIR` does.
fn sysroot(engine: &Path, prefix: &str, path: &str) -> PathBuf {
    match Path::new(path).strip_prefix(prefix) {
        Ok(rest) => engine.join(rest),
        Err(_) => PathBuf::from(path),
    }
}

/// The folder of clang's runtime libraries for Darwin, `lib/darwin` under the resource folder
/// `xcrun clang -print-resource-dir` prints.
fn clang_runtime_folder() -> PathBuf {
    let output = Command::new("xcrun").args(["clang", "-print-resource-dir"]).output().expect("xcrun runs clang");
    assert!(
        output.status.success(),
        "xcrun clang -print-resource-dir failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let resource = String::from_utf8(output.stdout).expect("clang prints its resource folder in UTF-8");

    PathBuf::from(resource.trim()).join("lib/darwin")
}

/// The installed engine `MAGO_ENGINE` names, or else the debug engine `sharp/bin/build-mago --engine --debug` installs
/// for this platform: sharp/build/<os>-<arch>/install, named as `uname -s` and `uname -m` name them.
fn engine_folder() -> PathBuf {
    if let Some(folder) = std::env::var_os("MAGO_ENGINE") {
        return PathBuf::from(folder);
    }

    let os = std::env::var("CARGO_CFG_TARGET_OS").expect("cargo sets CARGO_CFG_TARGET_OS");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").expect("cargo sets CARGO_CFG_TARGET_ARCH");
    let platform = match (os.as_str(), arch.as_str()) {
        ("macos", "aarch64") => "darwin-arm64".to_owned(),
        ("macos", arch) => format!("darwin-{arch}"),
        (os, arch) => format!("{os}-{arch}"),
    };
    let manifest = std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");

    Path::new(&manifest).join("../../sharp/build").join(platform).join("install")
}
