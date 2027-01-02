//! The stylesheet of a web project: `app/Web.css`, which Tailwind compiles with the classes the project's PHP# and its
//! views write, into `public/build/web.css`.
//!
//! Tailwind is its own standalone program, one file with no Node, at the one version [`VERSION`] names. The first build
//! of a project with a stylesheet fetches it into the checker's cache folder, checks it against the digest its release
//! names, and every later build of any project runs that copy.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use mago_database::process;
use sha2::Digest;
use sha2::Sha256;

/// The project's stylesheet, as its author writes it.
const SOURCE: &str = "app/Web.css";

/// The stylesheet a page links, as `<link rel="stylesheet" href="/build/web.css">`.
const COMPILED: &str = "public/build/web.css";

/// What the last stylesheet was compiled from, so a build whose classes changed in no file compiles none.
const KEY: &str = ".sharp/styles.key";

const VERSION: &str = "4.3.5";

/// Each platform's program of Tailwind's release [`VERSION`], with its SHA-256.
const PROGRAMS: [(&str, &str, &str, &str); 4] = [
    ("macos", "aarch64", "tailwindcss-macos-arm64", "f3f4f5d1727e2b693b8f1c9a1492b5dd87008c86ea286bee1589cb458e6235fc"),
    ("macos", "x86_64", "tailwindcss-macos-x64", "a63702686a3ed048b3135d84a73be49ea9d47f880c9b20e54b3ef60934ad8cdf"),
    (
        "linux",
        "aarch64",
        "tailwindcss-linux-arm64-musl",
        "564dad3028c029b0c69042c66a7a79873ed7289b73fcb7b37973fbf79cb9a32f",
    ),
    (
        "linux",
        "x86_64",
        "tailwindcss-linux-x64-musl",
        "bb050edd13f15006d872a9bb1772b908618a8df6806d30bf095cba26a09e640b",
    ),
];

/// Compiles the stylesheet of the project in `root`, when it has one and something it is made of changed.
///
/// # Errors
///
/// Returns what to tell the developer when Tailwind can't be fetched or refuses the stylesheet.
pub fn compile(root: &Path, environment: &BTreeMap<OsString, OsString>) -> Result<(), String> {
    let source = root.join(SOURCE);
    if !source.is_file() {
        return Ok(());
    }

    let key = key(root).map_err(|error| format!("error: {SOURCE} can't be compiled: {error}."))?;
    let compiled = root.join(COMPILED);
    let kept = root.join(KEY);
    if compiled.is_file() && std::fs::read_to_string(&kept).is_ok_and(|last| last == key) {
        return Ok(());
    }

    let program = program(environment)?;
    let output = process::output(
        Command::new(&program)
            .arg("--input")
            .arg(&source)
            .arg("--output")
            .arg(&compiled)
            .arg("--minify")
            .arg("--cwd")
            .arg(root.join("app")),
    )
    .map_err(|error| format!("error: Tailwind can't start at {}: {error}.", program.display()))?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        let said = said.trim().trim_start_matches(&format!("≈ tailwindcss v{VERSION}")).trim();

        return Err(format!("error: Tailwind refuses {SOURCE}:\n{said}"));
    }

    kept.parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&kept, key))
        .map_err(|error| format!("error: {KEY} can't be written: {error}."))
}

/// The digest of everything the stylesheet is made of: the version of Tailwind, and each stylesheet, PHP# file and view
/// under `app/`, by its path.
fn key(root: &Path) -> std::io::Result<String> {
    let mut files = Vec::new();
    let mut folders = vec![root.join("app")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|kind| ["css", "sharp", "sharphtml"].iter().any(|read| kind == *read))
            {
                files.push(path);
            }
        }
    }
    files.sort_unstable();

    let mut digest = Sha256::new();
    digest.update(VERSION);
    for file in files {
        digest.update(file.strip_prefix(root).unwrap_or(&file).as_os_str().as_encoded_bytes());
        digest.update([0]);
        digest.update(std::fs::read(&file)?);
        digest.update([0]);
    }

    Ok(hexadecimal(&digest.finalize()))
}

/// Tailwind's program in the cache folder, fetched when it isn't there.
fn program(environment: &BTreeMap<OsString, OsString>) -> Result<PathBuf, String> {
    let (system, processor) = (std::env::consts::OS, std::env::consts::ARCH);
    let Some((_, _, name, digest)) =
        PROGRAMS.iter().find(|(of, built_for, _, _)| *of == system && *built_for == processor)
    else {
        return Err(format!(
            "error: Tailwind has no program for {system} on {processor}, so {SOURCE} can't be compiled."
        ));
    };
    let folder = mago_sharp_lean::cache_root(environment)
        .map_err(|error| format!("error: Tailwind can't be kept: {error}."))?
        .join("tailwindcss")
        .join(VERSION);
    let program = folder.join(name);
    if program.is_file() {
        return Ok(program);
    }

    let address = format!("https://github.com/tailwindlabs/tailwindcss/releases/download/v{VERSION}/{name}");
    tracing::info!("Fetching Tailwind {VERSION}.");
    let refused = |why: &str| format!("error: Tailwind {VERSION} can't be fetched from {address}: {why}.");
    let mut bytes = Vec::new();
    ureq::get(&address)
        .config()
        .timeout_global(Some(Duration::from_secs(300)))
        .build()
        .call()
        .map_err(|error| refused(&error.to_string()))?
        .into_body()
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|error| refused(&error.to_string()))?;
    let found = hexadecimal(&Sha256::digest(&bytes));
    if found != *digest {
        return Err(refused(&format!("its SHA-256 is {found}, and the release's is {digest}")));
    }

    // Two builds that fetch it at once each write a file of their own, and the last rename leaves a whole one.
    let part = folder.join(format!("{name}.{}", std::process::id()));
    std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(&part, &bytes))
        .and_then(|()| executable(&part))
        .and_then(|()| std::fs::rename(&part, &program))
        .map_err(|error| format!("error: Tailwind can't be kept in {}: {error}.", folder.display()))?;

    Ok(program)
}

#[cfg(unix)]
fn executable(file: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn executable(_file: &Path) -> std::io::Result<()> {
    Ok(())
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
