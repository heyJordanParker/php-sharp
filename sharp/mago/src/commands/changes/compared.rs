//! What the watch last knew of each path it reads on a shared folder, whose events come late or never, so it compares
//! them at intervals, as Syncthing scans besides listening to the file system.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use notify::EventKind;
use notify::event::CreateKind;
use notify::event::DataChange;
use notify::event::ModifyKind;
use notify::event::RemoveKind;

use mago_database::loader::Status;

use crate::commands::compile::status_of;

const INTERVAL: Duration = Duration::from_secs(1);

/// How long after a comparison that took `took` the next one starts: a second, or a hundred times as long as the last
/// took, so comparing never takes more than a hundredth of one core.
pub(super) fn interval(took: Duration) -> Duration {
    INTERVAL.max(took.saturating_mul(100))
}

#[derive(Default)]
pub(super) struct Compared {
    /// The status each path had when the watch last knew of it, or none for a path with no file.
    known: BTreeMap<PathBuf, Option<Status>>,
    /// The names each compared folder held then.
    listed: BTreeMap<PathBuf, BTreeSet<OsString>>,
}

impl Compared {
    pub(super) fn knows(&self, path: &Path) -> bool {
        self.known.contains_key(path)
    }

    /// Whether `path` differs from what the watch last knew of it.
    pub(super) fn differs(&self, path: &Path) -> bool {
        status_of(path) != self.known.get(path).copied().flatten()
    }

    pub(super) fn know(&mut self, path: PathBuf, status: Option<Status>) {
        self.known.insert(path, status);
    }

    pub(super) fn list(&mut self, folder: PathBuf, names: BTreeSet<OsString>) {
        self.listed.insert(folder, names);
    }

    /// Knows `path` as it is now.
    pub(super) fn note(&mut self, path: &Path) {
        let status = status_of(path);
        if let Some((names, name)) = path.parent().and_then(|folder| self.listed.get_mut(folder)).zip(path.file_name())
        {
            if status.is_some() {
                names.insert(name.to_owned());
            } else {
                names.remove(name);
            }
        }
        self.known.insert(path.to_path_buf(), status);
    }

    /// Knows `folder` and everything in it that `walked` takes, and returns each file there.
    pub(super) fn know_tree(&mut self, folder: &Path, walked: &dyn Fn(&Path, bool) -> bool) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut pending = vec![folder.to_path_buf()];
        while let Some(folder) = pending.pop() {
            self.known.insert(folder.clone(), status_of(&folder));
            let names = names(&folder);
            for name in &names {
                let path = folder.join(name);
                if path.is_dir() {
                    if walked(&path, true) {
                        pending.push(path);
                    }
                } else {
                    self.known.insert(path.clone(), status_of(&path));
                    files.push(path);
                }
            }
            self.listed.insert(folder, names);
        }

        files
    }

    /// Each path that differs from what the watch last knew of it, with what happened to it, which the watch then knows.
    /// A folder whose status changed is read, and gives the files it gained, those of a new folder included, and the
    /// files and folders it lost. A new folder that `walked` leaves out gives nothing.
    pub(super) fn changed(&mut self, walked: &dyn Fn(&Path, bool) -> bool) -> Vec<(PathBuf, EventKind)> {
        let mut changed = Vec::new();
        // A folder sorts before what it holds, so what it lost is known to be gone before it is compared.
        let paths: Vec<PathBuf> = self.known.keys().cloned().collect();
        for path in paths {
            let Some(&known) = self.known.get(&path) else { continue };
            let now = status_of(&path);
            if now == known {
                continue;
            }
            self.known.insert(path.clone(), now);
            if now.is_some() && self.listed.contains_key(&path) {
                self.compare_entries(&path, walked, &mut changed);
                continue;
            }
            let kind = match (known, now) {
                (None, _) => EventKind::Create(CreateKind::Any),
                (_, None) => EventKind::Remove(RemoveKind::Any),
                _ => EventKind::Modify(ModifyKind::Data(DataChange::Content)),
            };
            changed.push((path, kind));
        }

        changed
    }

    fn compare_entries(
        &mut self,
        folder: &Path,
        walked: &dyn Fn(&Path, bool) -> bool,
        changed: &mut Vec<(PathBuf, EventKind)>,
    ) {
        let now = names(folder);
        let before = self.listed.insert(folder.to_path_buf(), now.clone()).unwrap_or_default();
        for name in now.difference(&before) {
            let path = folder.join(name);
            if !path.is_dir() {
                self.known.insert(path.clone(), status_of(&path));
                changed.push((path, EventKind::Create(CreateKind::File)));
            } else if walked(&path, true) {
                let made = self.know_tree(&path, walked);
                changed.extend(made.into_iter().map(|file| (file, EventKind::Create(CreateKind::File))));
            }
        }
        for name in before.difference(&now) {
            let path = folder.join(name);
            let gone: Vec<PathBuf> = self
                .known
                .range(path.clone()..)
                .take_while(|(known, _)| known.starts_with(&path))
                .map(|(known, _)| known.clone())
                .collect();
            for gone in gone {
                self.listed.remove(&gone);
                if self.known.insert(gone.clone(), None).flatten().is_some() {
                    changed.push((gone, EventKind::Remove(RemoveKind::Any)));
                }
            }
        }
    }
}

/// The name of each entry of `folder`, or none when it can't be read.
fn names(folder: &Path) -> BTreeSet<OsString> {
    std::fs::read_dir(folder)
        .map(|entries| entries.filter_map(Result::ok).map(|entry| entry.file_name()).collect())
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn every(_: &Path, _: bool) -> bool {
        true
    }

    fn project() -> (tempfile::TempDir, PathBuf, Compared) {
        let directory = tempfile::tempdir().expect("a temporary folder should be made");
        let root = directory.path().canonicalize().expect("the temporary folder should have a real path");
        std::fs::create_dir_all(root.join("app")).expect("app should be made");
        for (name, contents) in [("sharp.toml", "a"), ("app/Till.sharp", "b"), ("app/Shop.sharp", "c")] {
            std::fs::write(root.join(name), contents).expect("the file should be written");
        }
        let mut compared = Compared::default();
        compared.know_tree(&root, &every);

        (directory, root, compared)
    }

    fn paths(changed: Vec<(PathBuf, EventKind)>) -> Vec<PathBuf> {
        changed.into_iter().map(|(path, _)| path).collect()
    }

    /// Each kind of save is found once: an edit in place, a rename over a file, a new file, a removed one and a changed
    /// `sharp.toml`.
    #[test]
    fn each_save_is_found_once() {
        let (_directory, root, mut compared) = project();
        let write = |name: &str, contents: &str| {
            std::fs::write(root.join(name), contents).expect("the file should be written");
        };
        let mut found = |save: &dyn Fn()| {
            save();
            let first = paths(compared.changed(&every));
            let second = paths(compared.changed(&every));
            assert!(second.is_empty(), "found twice: {second:?}");
            first
        };

        assert_eq!(found(&|| write("app/Till.sharp", "bb")), [root.join("app/Till.sharp")]);
        assert_eq!(
            found(&|| {
                write("app/Shop.tmp", "cc");
                std::fs::rename(root.join("app/Shop.tmp"), root.join("app/Shop.sharp")).expect("the rename");
            }),
            [root.join("app/Shop.sharp")]
        );
        assert_eq!(found(&|| write("app/Door.sharp", "d")), [root.join("app/Door.sharp")]);
        assert_eq!(
            found(&|| std::fs::remove_file(root.join("app/Door.sharp")).expect("the removal")),
            [root.join("app/Door.sharp")]
        );
        assert_eq!(found(&|| write("sharp.toml", "aa")), [root.join("sharp.toml")]);
        assert_eq!(
            found(&|| {
                std::fs::create_dir(root.join("app/Till")).expect("the folder");
                write("app/Till/Drawer.sharp", "e");
            }),
            [root.join("app/Till/Drawer.sharp")]
        );
        assert_eq!(
            found(&|| std::fs::remove_dir_all(root.join("app/Till")).expect("the removal")),
            [root.join("app/Till"), root.join("app/Till/Drawer.sharp")]
        );
    }

    /// An event that comes after the comparison found its change differs from nothing.
    #[test]
    fn a_late_event_of_a_found_change_differs_from_nothing() {
        let (_directory, root, mut compared) = project();
        let till = root.join("app/Till.sharp");

        std::fs::write(&till, "bb").expect("the file should be written");
        assert!(compared.differs(&till));
        compared.changed(&every);

        assert!(!compared.differs(&till));
    }

    #[test]
    fn a_comparison_takes_at_most_a_hundredth_of_one_core() {
        assert_eq!(interval(Duration::from_millis(1)), Duration::from_secs(1));
        assert_eq!(interval(Duration::from_millis(30)), Duration::from_secs(3));
    }
}
