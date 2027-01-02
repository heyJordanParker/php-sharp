//! What `sharp test` keeps of each test that passed, so the next run skips one no edit can reach.

use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use mago_analyzer::reach::TestHash;
use walkdir::WalkDir;

use crate::consts::VERSION;

/// The store's file in the project's compiled folder.
/// Where `sharp test` keeps what passed, which a build keeps.
pub(crate) const STORE: &str = "tests.json";

/// The files a change of which runs every test, beside the plain PHP files.
const PROJECT_FILES: [&str; 3] = ["sharp.toml", "sharp.lock", "composer.lock"];

/// The tests of a project that passed, each by its `Class::method`.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Passed {
    /// The hash of everything but the code the walk follows, as [`project_key`] makes it.
    key: u64,
    tests: BTreeMap<String, Test>,
}

/// One test that passed: the hash of what it could reach, how many cases it ran, and how many microseconds they took.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Test {
    hash: u64,
    cases: usize,
    took: u64,
}

impl Passed {
    /// The store of the project at `root`, which holds nothing when its key is no longer `key`.
    pub(crate) fn read(root: &Path, key: u64) -> Self {
        std::fs::read(root.join(".sharp").join(STORE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|passed| passed.key == key)
            .unwrap_or_else(|| Self { key, tests: BTreeMap::new() })
    }

    /// Each of `tests` that passed with the code it reaches as it is now, by its name, with its number of cases.
    pub(crate) fn unchanged(&self, tests: &[TestHash]) -> BTreeMap<String, usize> {
        tests
            .iter()
            .filter_map(|test| {
                let passed = self.tests.get(&test.name)?;

                (test.hash == Some(passed.hash)).then(|| (test.name.clone(), passed.cases))
            })
            .collect()
    }

    /// How long the test `name` took when it last passed, whatever it reaches now.
    pub(crate) fn took(&self, name: &str) -> Option<Duration> {
        self.tests.get(name).map(|test| Duration::from_micros(test.took))
    }

    /// Records a run: `ran` holds each test that ran, with its number of cases and how long they took when all of them
    /// passed. A test that failed, and one `tests` no longer holds, is forgotten.
    pub(crate) fn record(&mut self, tests: &[TestHash], ran: &BTreeMap<String, Option<(usize, Duration)>>) {
        let hashes: BTreeMap<&str, Option<u64>> = tests.iter().map(|test| (test.name.as_str(), test.hash)).collect();
        self.tests.retain(|name, _| hashes.contains_key(name.as_str()));
        for (name, cases) in ran {
            match (cases, hashes.get(name.as_str()).copied().flatten()) {
                (Some((cases, took)), Some(hash)) => {
                    let took = u64::try_from(took.as_micros()).unwrap_or(u64::MAX);
                    self.tests.insert(name.clone(), Test { hash, cases: *cases, took });
                }
                _ => {
                    self.tests.remove(name);
                }
            }
        }
    }

    /// Writes the store under a temporary name, then renames it, so no run reads half of it.
    pub(crate) fn write(&self, root: &Path) -> std::io::Result<()> {
        let path = root.join(".sharp").join(STORE);
        let temporary = path.with_extension(format!("json.{}", std::process::id()));
        std::fs::write(&temporary, serde_json::to_vec(self)?)?;

        std::fs::rename(temporary, path)
    }
}

/// The hash of what every test of the project at `root` depends on beside the code the walk follows: sharp's
/// version, the project's files that name its packages, each plain PHP file under `folders`, and each file of a linked
/// package.
pub(crate) fn project_key(root: &Path, folders: &[String]) -> u64 {
    let mut files: Vec<PathBuf> = folders
        .iter()
        .flat_map(|folder| {
            // sharp's own generated PHP is in .sharp/, and composer.lock names what vendor/ holds.
            WalkDir::new(root.join(folder)).into_iter().filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                entry.depth() == 0 || !(name == "vendor" || (name.len() > 1 && name.starts_with('.')))
            })
        })
        .filter_map(Result::ok)
        .map(walkdir::DirEntry::into_path)
        .filter(|path| path.extension().is_some_and(|extension| extension == "php"))
        .chain(linked_package_files(root))
        .collect();
    files.sort_unstable();
    files.extend(PROJECT_FILES.iter().map(|name| root.join(name)));
    let mut hasher = DefaultHasher::new();
    VERSION.hash(&mut hasher);
    for file in files {
        file.strip_prefix(root).unwrap_or(&file).hash(&mut hasher);
        std::fs::read(&file).ok().hash(&mut hasher);
    }

    hasher.finish()
}

/// Each source file of a package `vendor/` links to a folder, which no lock file changes with and whose code the walk
/// doesn't follow.
fn linked_package_files(root: &Path) -> impl Iterator<Item = PathBuf> {
    let linked = WalkDir::new(root.join("vendor")).min_depth(2).max_depth(2).into_iter().filter_map(Result::ok);

    linked
        .filter(walkdir::DirEntry::path_is_symlink)
        .flat_map(|package| {
            WalkDir::new(package.into_path()).into_iter().filter_entry(|entry| {
                let name = entry.file_name().to_string_lossy();
                entry.depth() == 0 || !(name == "vendor" || (name.len() > 1 && name.starts_with('.')))
            })
        })
        .filter_map(Result::ok)
        .map(walkdir::DirEntry::into_path)
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "php" || extension == "sharp" || extension == "sharphtml")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mago_database::file::FileId;

    fn test(name: &str, hash: Option<u64>) -> TestHash {
        TestHash { name: name.to_owned(), hash, file: FileId::zero(), takes_arguments: false }
    }

    #[test]
    fn only_a_test_that_passed_with_the_same_hash_is_unchanged() {
        let tests = [test("A::passes", Some(1)), test("A::fails", Some(2)), test("A::real", None)];
        let ran = BTreeMap::from([
            ("A::passes".to_owned(), Some((3, Duration::from_millis(40)))),
            ("A::fails".to_owned(), None),
            ("A::real".to_owned(), Some((1, Duration::ZERO))),
        ]);
        let mut passed = Passed::default();
        passed.record(&tests, &ran);

        assert_eq!(passed.unchanged(&tests), BTreeMap::from([("A::passes".to_owned(), 3)]));
        assert!(passed.unchanged(&[test("A::passes", Some(9))]).is_empty());
        assert_eq!(passed.took("A::passes"), Some(Duration::from_millis(40)));
        assert_eq!(passed.took("A::fails"), None);
    }
}
