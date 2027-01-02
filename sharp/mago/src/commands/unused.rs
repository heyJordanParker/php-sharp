//! What `sharp` downloaded and no project used for 30 days is deleted: a server's programs, and a `sharp`.
//!
//! Each download is a folder `<name>` of a shared folder, beside `<name>.installed`, which is written once it is whole
//! and whose time of change is that of its last use.

use std::fs;
use std::fs::File;
use std::path::Path;
use std::time::Duration;
use std::time::SystemTime;

/// How long a download stays after its last use.
const KEPT: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Marks the download `name` of `shared` as used at `now`, and deletes each other one nothing used for [`KEPT`].
///
/// A download that can't be marked or deleted stays, since the run that uses `name` needs neither.
pub fn used(shared: &Path, name: &str, now: SystemTime) {
    let marker = |name: &str| shared.join(format!("{name}.installed"));
    if let Ok(marked) = File::options().write(true).open(marker(name)) {
        let _ = marked.set_modified(now);
    }
    let Ok(entries) = fs::read_dir(shared) else {
        return;
    };
    let old = |name: &str| {
        let used = fs::metadata(marker(name)).and_then(|marker| marker.modified());

        used.is_ok_and(|used| now.duration_since(used).is_ok_and(|age| age > KEPT))
    };
    for entry in entries.filter_map(Result::ok) {
        let file = entry.file_name();
        let Some(other) = file.to_str().and_then(|file| file.strip_suffix(".installed")) else {
            continue;
        };
        if other == name || !old(other) {
            continue;
        }
        let lock = File::options().create(true).truncate(false).write(true).open(shared.join(format!("{other}.lock")));
        // One another run holds is in use. It is looked at again once held, since that run may have just used it.
        let Ok(lock) = lock else {
            continue;
        };
        if lock.try_lock().is_err() || !old(other) {
            continue;
        }
        // The marker goes first, so what is left of an interrupted delete is downloaded again.
        if fs::remove_file(marker(other)).is_ok() {
            let _ = fs::remove_dir_all(shared.join(other));
            let _ = fs::remove_dir_all(shared.join(format!("{other}.empty")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn a_download_nothing_used_for_30_days_is_deleted_at_the_next_use_of_another() {
        let shared = tempfile::tempdir().unwrap();
        let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        for name in ["kept", "0.24.1"] {
            fs::create_dir_all(shared.path().join(name)).unwrap();
            fs::write(shared.path().join(format!("{name}.installed")), "").unwrap();
            used(shared.path(), name, start);
        }
        fs::create_dir_all(shared.path().join("0.24.1.empty")).unwrap();
        let left = || ["kept", "0.24.1", "0.24.1.empty"].map(|name| shared.path().join(name).is_dir());

        used(shared.path(), "kept", start + KEPT);
        assert_eq!(left(), [true, true, true]);

        used(shared.path(), "kept", start + KEPT + Duration::from_secs(1));
        assert_eq!(left(), [true, false, false]);
    }
}
