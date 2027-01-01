//! What `sharp test` keeps of each test that passed, so the next run skips one no edit can reach.

use std::collections::BTreeMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::Path;
use std::path::PathBuf;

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

/// One test that passed: the hash of what it could reach, and how many cases it ran.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
struct Test {
    hash: u64,
    cases: usize,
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

    /// Records a run: `ran` holds each test that ran, with its number of cases when all of them passed. A test that
    /// failed, and one `tests` no longer holds, is forgotten.
    pub(crate) fn record(&mut self, tests: &[TestHash], ran: &BTreeMap<String, Option<usize>>) {
        let hashes: BTreeMap<&str, Option<u64>> = tests.iter().map(|test| (test.name.as_str(), test.hash)).collect();
        self.tests.retain(|name, _| hashes.contains_key(name.as_str()));
        for (name, cases) in ran {
            match (cases, hashes.get(name.as_str()).copied().flatten()) {
                (Some(cases), Some(hash)) => {
                    self.tests.insert(name.clone(), Test { hash, cases: *cases });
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

/// Gives each test that opens a page a hash that changes with the files of the public folder of the project at `root`,
/// such as its scripts and styles, which the page loads and no code names.
pub(crate) fn with_public_files(mut tests: Vec<TestHash>, root: &Path) -> Vec<TestHash> {
    if !tests.iter().any(|test| test.opens_pages) {
        return tests;
    }
    let mut public = DefaultHasher::new();
    let files = WalkDir::new(root.join("public")).sort_by_file_name().into_iter().filter_map(Result::ok);
    for file in files.filter(|file| file.file_type().is_file()) {
        file.path().strip_prefix(root).unwrap_or(file.path()).hash(&mut public);
        std::fs::read(file.path()).ok().hash(&mut public);
    }
    for hash in tests.iter_mut().filter(|test| test.opens_pages).filter_map(|test| test.hash.as_mut()) {
        let mut both = public.clone();
        hash.hash(&mut both);
        *hash = both.finish();
    }

    tests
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
        TestHash { name: name.to_owned(), hash, file: FileId::zero(), takes_arguments: false, opens_pages: false }
    }

    #[test]
    fn only_a_test_that_passed_with_the_same_hash_is_unchanged() {
        let tests = [test("A::passes", Some(1)), test("A::fails", Some(2)), test("A::real", None)];
        let ran = BTreeMap::from([
            ("A::passes".to_owned(), Some(3)),
            ("A::fails".to_owned(), None),
            ("A::real".to_owned(), Some(1)),
        ]);
        let mut passed = Passed::default();
        passed.record(&tests, &ran);

        assert_eq!(passed.unchanged(&tests), BTreeMap::from([("A::passes".to_owned(), 3)]));
        assert!(passed.unchanged(&[test("A::passes", Some(9))]).is_empty());
    }
}
