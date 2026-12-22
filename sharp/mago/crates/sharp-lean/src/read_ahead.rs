//! Asks the system for each file the law checker reads before the checker reads it.
//!
//! The checker's import touches its files a page at a time, in the order of their names, so a first run whose files are
//! not in memory waits on the disk once a page. The system reads a file it is asked for front to back, and the call
//! comes back at once.

use std::fs::File;
use std::path::Path;
use std::path::PathBuf;
use std::thread;

use crate::library;

/// The modules the runner's import reads, each with its files, which the runner reads too.
const IMPORTS: &str = include_str!("../lean/Sharp/Lean/Imports.lean");

/// Each file the checker of `library` reads: its program, then the files of each module its import reads, PHP#'s own
/// from `library` and Lean's from `sysroot`.
pub(crate) fn files(library: &Path, sysroot: &Path) -> Vec<PathBuf> {
    let own = library.join(".lake/build/lib/lean");
    let lean = sysroot.join("lib/lean");
    let listed = IMPORTS
        .split_once("def library : String := \"\n")
        .and_then(|(_, rest)| rest.split_once("\n\""))
        .map_or("", |(list, _)| list);

    let mut files = vec![library::runner(library)];
    for line in listed.lines() {
        let mut words = line.split(' ');
        let Some(module) = words.next() else { continue };
        let folder = if module.starts_with("Sharp.") { &own } else { &lean };
        let base = folder.join(module.replace('.', "/")).into_os_string();
        files.extend(words.map(|part| {
            let mut file = base.clone();
            file.push(match part {
                "server" => ".olean.server".to_owned(),
                "private" => ".olean.private".to_owned(),
                part => format!(".{part}"),
            });

            PathBuf::from(file)
        }));
    }

    files
}

/// Asks the system, on a thread nothing waits for, for each file the checker of `library` reads. A file that is missing
/// or cannot be opened is passed over: the checker reports it in its own words when it needs it.
pub(crate) fn start(library: &Path) {
    let Ok(sysroot) = library::sysroot(library) else {
        return;
    };
    let files = files(library, &sysroot);
    tracing::debug!("Reading {} files of the law checker ahead.", files.len());
    let reading = thread::Builder::new().name("mago-read-ahead".to_owned()).spawn(move || {
        for file in files {
            if let Ok(file) = File::open(file) {
                ask(&file);
            }
        }
    });
    if let Err(error) = reading {
        tracing::debug!("The law checker's files are not read ahead: {error}");
    }
}

#[cfg(target_os = "macos")]
fn ask(file: &File) {
    use std::os::fd::AsRawFd;

    let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
        return;
    };
    let advice = libc::radvisory { ra_offset: 0, ra_count: libc::c_int::try_from(length).unwrap_or(libc::c_int::MAX) };
    // SAFETY: the descriptor is open for as long as `file` is, and the call only reads `advice`.
    unsafe {
        libc::fcntl(file.as_raw_fd(), libc::F_RDADVISE, &advice);
    }
}

/// Linux cuts a longer request to the disk's own read-ahead, so a file is asked for in chunks.
#[cfg(target_os = "linux")]
fn ask(file: &File) {
    use std::os::fd::AsRawFd;

    const CHUNK: libc::off_t = 128 * 1024;

    let Ok(length) = file.metadata().map(|metadata| metadata.len()) else {
        return;
    };
    let length = libc::off_t::try_from(length).unwrap_or(libc::off_t::MAX);
    let mut offset = 0;
    while offset < length {
        // SAFETY: the descriptor is open for as long as `file` is, and the call takes no pointer.
        unsafe {
            libc::posix_fadvise(file.as_raw_fd(), offset, CHUNK, libc::POSIX_FADV_WILLNEED);
        }
        offset = offset.saturating_add(CHUNK);
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn ask(_file: &File) {}
