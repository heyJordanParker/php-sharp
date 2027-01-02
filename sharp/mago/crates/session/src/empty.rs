//! A new data folder is a copy of an empty one, which each computer makes once for the programs that read it. A copy
//! takes a fraction of the time, and on a file system that can, it shares its blocks with the one it copies.

use std::fs;
use std::io;
use std::path::Path;

use crate::unprivileged::RunAs;

/// Fills the folder `target`, which isn't there, with a copy of the empty data folder of `programs`, which `make`
/// makes in the folder it is given when this computer has none. `finish` then makes the copy this server's own.
///
/// Each folder is made beside its place and moved there once whole, so a run that was interrupted leaves none.
pub(crate) fn copy(
    programs: &Path,
    target: &Path,
    run_as: RunAs,
    make: impl FnOnce(&Path) -> io::Result<()>,
    finish: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let empty = programs.with_extension("empty");
    if !empty.is_dir() {
        // Each process makes its own, since two can start at once, and the first one moved into place is kept.
        let unfinished = programs.with_extension(format!("empty-{}", std::process::id()));
        fresh(&unfinished, run_as)?;
        make(&unfinished)?;
        if let Err(error) = fs::rename(&unfinished, &empty) {
            fs::remove_dir_all(&unfinished)?;
            if !empty.is_dir() {
                return Err(error);
            }
        }
    }
    let unfinished = target.with_extension("unfinished");
    fresh(&unfinished, run_as)?;
    fill(&empty, &unfinished, run_as)?;
    finish(&unfinished)?;

    fs::rename(unfinished, target)
}

/// Makes `folder` anew, as the server's user's own.
fn fresh(folder: &Path, run_as: RunAs) -> io::Result<()> {
    if folder.exists() {
        fs::remove_dir_all(folder)?;
    }
    fs::create_dir_all(folder)?;

    run_as.hand_over(folder)
}

/// Copies what `from` holds into the folder `to`, with each file's and folder's permissions.
fn fill(from: &Path, to: &Path, run_as: RunAs) -> io::Result<()> {
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&target)?;
            fill(&entry.path(), &target, run_as)?;
        } else {
            // It clones the file's blocks where the file system can.
            fs::copy(entry.path(), &target)?;
        }
        run_as.hand_over(&target)?;
    }

    fs::set_permissions(to, fs::metadata(from)?.permissions())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn each_folder_is_a_copy_of_one_empty_folder_made_once() {
        let folder = tempfile::tempdir().unwrap();
        let programs = folder.path().join("programs");
        let count = Cell::new(0);
        let data = |name: &str| {
            let target = folder.path().join(name);
            let make = |empty: &Path| {
                count.set(count.get() + 1);
                fs::set_permissions(empty, fs::Permissions::from_mode(0o700)).unwrap();
                fs::create_dir_all(empty.join("base")).unwrap();

                fs::write(empty.join("base/version"), "19")
            };
            copy(&programs, &target, RunAs::server(), make, |copied| fs::write(copied.join("owner"), name)).unwrap();

            target
        };

        for target in [data("first"), data("second")] {
            assert_eq!(fs::read_to_string(target.join("base/version")).unwrap(), "19");
            assert_eq!(fs::metadata(&target).unwrap().permissions().mode() & 0o777, 0o700);
        }
        assert_eq!(fs::read_to_string(folder.path().join("second/owner")).unwrap(), "second");
        assert_eq!(count.get(), 1);
    }
}
