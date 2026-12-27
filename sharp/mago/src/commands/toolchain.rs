//! The `sharp` a project pins. When `requires-sharp` names one release and another one runs, that release is
//! downloaded, checked against the SHA-256 it was published with, and takes this one's place.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;

use mago_packages::lock::sha256;
use mago_packages::version::Version;

use crate::commands::unused;

/// Where each release is published.
const RELEASES: &str = "https://github.com/heyJordanParker/php-sharp/releases/download";

/// The processor and system a release is built for, as its archive's name says it.
const TARGET: &str = if cfg!(target_os = "macos") {
    "aarch64-apple-darwin"
} else if cfg!(target_arch = "aarch64") {
    "aarch64-unknown-linux-gnu"
} else {
    "x86_64-unknown-linux-gnu"
};

/// Whether `pinned` names one release, as `0.24.1`, rather than a range of them.
pub fn names_one_release(pinned: &str) -> bool {
    pinned.starts_with(|first: char| first.is_ascii_digit())
        && pinned.split('.').count() == 3
        && Version::parse(pinned).is_some()
}

/// Runs the release `pinned` in this process's place, with this process's arguments. It returns only when it can't.
pub fn run_pinned(pinned: &str) -> String {
    let program = match installed(pinned) {
        Ok(program) => program,
        Err(error) => return format!("error: sharp {pinned}, which this project pins, can't be installed: {error}"),
    };
    let mut command = Command::new(&program);
    command.args(std::env::args_os().skip(1));
    #[allow(clippy::disallowed_methods, reason = "exec starts no second process, so SPAWNING has nothing to hold")]
    let error = command.exec();

    format!("error: {} can't be run: {error}.", program.display())
}

/// The `sharp` of the release `version` in the cache, which it downloads when it isn't there. One no project ran for 30
/// days is deleted.
fn installed(version: &str) -> Result<PathBuf, String> {
    let releases = mago_sharp_lean::cache_root(&crate::config::process_environment())
        .map_err(|error| format!("no cache: {error}."))?
        .join("releases");
    let folder = releases.join(version);
    let program = folder.join("bin/sharp");
    let marker = releases.join(format!("{version}.installed"));
    if program.is_file() && marker.is_file() {
        unused::used(&releases, version, SystemTime::now());

        return Ok(program);
    }
    let name = format!("sharp-{version}-{TARGET}.tar.gz");
    let download =
        |file: &str| mago_conda::download(&format!("{RELEASES}/v{version}/{file}")).map_err(|error| error.to_string());
    let sums = download(&format!("sharp-{version}-sha256sums.txt"))?;
    let archive = download(&name)?;
    check(&String::from_utf8_lossy(&sums), &name, &archive)?;
    unpack(&archive, &releases, &folder).map_err(|error| format!("{} can't be written: {error}.", folder.display()))?;
    std::fs::write(&marker, "").map_err(|error| format!("{} can't be written: {error}.", marker.display()))?;
    unused::used(&releases, version, SystemTime::now());
    println!("Installed sharp {version}.");

    Ok(program)
}

/// Refuses an `archive` whose SHA-256 is not the one `sums` gives `name`.
fn check(sums: &str, name: &str, archive: &[u8]) -> Result<(), String> {
    let published = sums.lines().find_map(|line| {
        let mut words = line.split_whitespace();

        words.next().filter(|_| words.next() == Some(name))
    });
    let got = sha256(archive);
    match published {
        Some(published) if published == got => Ok(()),
        Some(published) => Err(format!("{name} has the SHA-256 {got}, and the release published {published}.")),
        None => Err(format!("the release published no SHA-256 for {name}.")),
    }
}

/// Unpacks the release's `archive`, without its top folder, into `folder`. It is made beside its place and moved there
/// once whole, so an interrupted run leaves none.
fn unpack(archive: &[u8], releases: &Path, folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(releases)?;
    let unfinished = releases.join(format!(".{}", std::process::id()));
    tar::Archive::new(flate2::read::GzDecoder::new(archive)).unpack(&unfinished)?;
    let top = std::fs::read_dir(&unfinished)?.next().ok_or_else(|| std::io::Error::other("it is empty"))??.path();
    // Another run that installed it meanwhile holds its place.
    let moved = std::fs::rename(top, folder);
    std::fs::remove_dir_all(unfinished)?;

    if folder.join("bin/sharp").is_file() { Ok(()) } else { moved }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_is_taken_only_with_the_published_sum() {
        let sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  sharp-1.0.0.tar.gz\n";

        assert_eq!(check(sums, "sharp-1.0.0.tar.gz", b"abc"), Ok(()));
        assert!(check(sums, "sharp-1.0.0.tar.gz", b"abd").is_err_and(|error| error.contains("published ba78")));
        assert!(check(sums, "sharp-2.0.0.tar.gz", b"abc").is_err_and(|error| error.contains("published no SHA-256")));
    }

    #[test]
    fn only_a_whole_version_names_one_release() {
        assert!(names_one_release("0.24.1"));
        assert!(!names_one_release("^0.24.1"));
        assert!(!names_one_release("0.24"));
        assert!(!names_one_release(">=0.14 <0.16"));
    }
}
