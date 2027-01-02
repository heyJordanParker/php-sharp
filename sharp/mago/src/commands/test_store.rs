//! What `sharp test` keeps of each test that passed, so the next run skips one no edit can reach.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::path::Path;
use std::path::PathBuf;

use mago_analyzer::reach::TestHash;
use mago_database::loader::EntryKind;
use mago_database::loader::ListedFolders;
use mago_hash::HashMap;
use walkdir::WalkDir;

use crate::consts::VERSION;

/// The store's file in the project's compiled folder, which a build keeps.
pub(crate) const STORE: &str = "tests.bin";

/// What the store starts with, which another form of it changes.
const START: &[u8; 8] = b"passed 2";

/// How many of the states a test passed in the store keeps, the newest first: enough to go back and forth between a few
/// branches, or to take an edit back, with no test to run again.
const KEPT: usize = 8;

/// The files a change of which runs every test, beside the plain PHP files.
const PROJECT_FILES: [&str; 3] = ["sharp.toml", "sharp.lock", "composer.lock"];

/// The states the tests of a project passed in, each test by its `Class::method`. A state is the content of everything
/// the test can reach, so a test passed in it whenever its code is that again.
#[derive(Debug, Default)]
pub(crate) struct Passed {
    /// The hash of everything but the code the walk follows, as [`project_key`] makes it, which is part of each state.
    key: u64,
    tests: HashMap<String, Vec<Test>>,
    /// Whether the store holds something its file doesn't.
    changed: bool,
}

/// A state a test passed in: the hash of what it could reach, and how many cases it ran.
#[derive(Clone, Copy, Debug)]
struct Test {
    state: u64,
    cases: u32,
}

impl Passed {
    /// The store of the project at `root`.
    pub(crate) fn read(root: &Path) -> Self {
        let tests = std::fs::read(root.join(".sharp").join(STORE)).ok().and_then(|bytes| decoded(&bytes));

        Self { key: 0, tests: tests.unwrap_or_default(), changed: false }
    }

    /// The store of a project whose tests now run with `key`.
    pub(crate) fn with_key(self, key: u64) -> Self {
        Self { key, ..self }
    }

    /// The state of a test whose code hashes as `hash`, with everything else a test depends on.
    fn state(&self, hash: u64) -> u64 {
        let mut hasher = DefaultHasher::new();
        (self.key, hash).hash(&mut hasher);

        hasher.finish()
    }

    /// Each of `tests` that passed with the code it reaches as it is now, by its name, with its number of cases.
    pub(crate) fn unchanged<'tests>(&self, tests: &'tests [TestHash]) -> HashMap<&'tests str, usize> {
        tests
            .iter()
            .filter_map(|test| {
                let state = self.state(test.hash?);
                let passed = self.tests.get(&test.name)?.iter().find(|passed| passed.state == state)?;

                Some((test.name.as_str(), passed.cases as usize))
            })
            .collect()
    }

    /// Records a run: `ran` holds each test that ran, with its number of cases when all of them passed. A test that
    /// failed is forgotten in the state it failed in, and one `tests` no longer holds in every state.
    pub(crate) fn record(&mut self, tests: &[TestHash], ran: &BTreeMap<String, Option<usize>>) {
        let hashes: HashMap<&str, Option<u64>> = tests.iter().map(|test| (test.name.as_str(), test.hash)).collect();
        let held = self.tests.len();
        self.tests.retain(|name, _| hashes.contains_key(name.as_str()));
        self.changed |= self.tests.len() != held;
        for (name, cases) in ran {
            let Some(hash) = hashes.get(name.as_str()).copied().flatten() else {
                continue;
            };
            let state = self.state(hash);
            let cases = cases.and_then(|cases| u32::try_from(cases).ok());
            let states = self.tests.entry(name.clone()).or_default();
            if states.first().map(|first| (first.state, Some(first.cases))) == Some((state, cases)) {
                continue;
            }
            self.changed = true;
            states.retain(|passed| passed.state != state);
            if let Some(cases) = cases {
                states.insert(0, Test { state, cases });
                states.truncate(KEPT);
            }
        }
    }

    /// Writes the store, when it changed, under a temporary name, then renames it, so no run reads half of it.
    pub(crate) fn write(&self, root: &Path) -> std::io::Result<()> {
        if !self.changed {
            return Ok(());
        }
        let path = root.join(".sharp").join(STORE);
        let temporary = path.with_extension(format!("bin.{}", std::process::id()));
        std::fs::write(&temporary, encoded(&self.tests))?;

        std::fs::rename(temporary, path)
    }
}

/// The tests as the store's file holds them: after [`START`], each name as its length and its bytes, then the number of
/// its states and each of those. Every number is little-endian.
#[allow(clippy::little_endian_bytes)]
fn encoded(tests: &HashMap<String, Vec<Test>>) -> Vec<u8> {
    let mut bytes = START.to_vec();
    for (name, states) in tests.iter().filter(|(_, states)| !states.is_empty()) {
        bytes.extend(u32::try_from(name.len()).unwrap_or(0).to_le_bytes());
        bytes.extend(name.as_bytes());
        bytes.push(u8::try_from(states.len()).unwrap_or(0));
        for Test { state, cases } in states {
            bytes.extend(state.to_le_bytes());
            bytes.extend(cases.to_le_bytes());
        }
    }

    bytes
}

/// The tests [`encoded`] wrote, or none when `bytes` is no whole store.
#[allow(clippy::little_endian_bytes)]
fn decoded(bytes: &[u8]) -> Option<HashMap<String, Vec<Test>>> {
    let mut left = bytes.strip_prefix(START)?;
    let mut tests = HashMap::default();
    while let Some((length, rest)) = left.split_first_chunk() {
        let (name, rest) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
        let (count, mut rest) = rest.split_first()?;
        let mut states = Vec::with_capacity(usize::from(*count));
        for _ in 0..*count {
            let (state, after) = rest.split_first_chunk()?;
            let (cases, after) = after.split_first_chunk()?;
            states.push(Test { state: u64::from_le_bytes(*state), cases: u32::from_le_bytes(*cases) });
            rest = after;
        }
        tests.insert(String::from_utf8(name.to_vec()).ok()?, states);
        left = rest;
    }

    left.is_empty().then_some(tests)
}

/// The hash of what every test of the project at `root` depends on beside the code the walk follows: sharp's
/// version, the project's files that name its packages, each plain PHP file under `folders`, and each file of a linked
/// package.
pub(crate) fn project_key(root: &Path, folders: &[String], listed: &ListedFolders) -> u64 {
    // sharp's own generated PHP is in .sharp/, and composer.lock names what vendor/ holds.
    let is_left_out = |name: &str| name == "vendor" || (name.len() > 1 && name.starts_with('.'));
    let mut files: Vec<PathBuf> = linked_package_files(root).collect();
    let (named, mut pending): (Vec<PathBuf>, Vec<PathBuf>) =
        folders.iter().map(|folder| root.join(folder)).partition(|path| path.is_file());
    files.extend(named.into_iter().filter(|path| path.extension().is_some_and(|extension| extension == "php")));
    while let Some(folder) = pending.pop() {
        for (name, kind) in entries_of(&folder, listed) {
            if is_left_out(&name.to_string_lossy()) {
                continue;
            }
            let path = folder.join(name);
            if kind == EntryKind::Folder {
                pending.push(path);
            } else if path.extension().is_some_and(|extension| extension == "php") {
                files.push(path);
            }
        }
    }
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

/// The entries of `folder`, from `listed` when the build's walk listed it, and none when it can't be read.
fn entries_of(folder: &Path, listed: &ListedFolders) -> Vec<(OsString, EntryKind)> {
    if let Some(listed) = folder.to_str().and_then(|folder| listed.get(folder)) {
        return listed.entries().iter().map(|(name, kind)| (name.into(), *kind)).collect();
    }
    let entries = std::fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok);

    entries
        .filter_map(|entry| {
            let kind = entry.file_type().ok()?;

            Some((entry.file_name(), if kind.is_dir() { EntryKind::Folder } else { EntryKind::File }))
        })
        .collect()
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
            ("A::passes".to_owned(), Some(3)),
            ("A::fails".to_owned(), None),
            ("A::real".to_owned(), Some(1)),
        ]);
        let mut passed = Passed::default();
        passed.record(&tests, &ran);

        assert_eq!(passed.unchanged(&tests), HashMap::from_iter([("A::passes", 3)]));
        assert!(passed.unchanged(&[test("A::passes", Some(9))]).is_empty());
    }

    #[test]
    fn a_test_whose_edit_is_taken_back_is_unchanged_until_it_fails_there() {
        let passes = BTreeMap::from([("A::passes".to_owned(), Some(3))]);
        let mut passed = Passed::default();
        passed.record(&[test("A::passes", Some(1))], &passes);
        passed.record(&[test("A::passes", Some(2))], &BTreeMap::from([("A::passes".to_owned(), None)]));

        assert_eq!(passed.unchanged(&[test("A::passes", Some(1))]).len(), 1);
        assert!(passed.unchanged(&[test("A::passes", Some(2))]).is_empty());
        passed.key = 7;
        assert!(passed.unchanged(&[test("A::passes", Some(1))]).is_empty());
        passed.key = 0;
        passed.record(&[test("A::passes", Some(1))], &BTreeMap::from([("A::passes".to_owned(), None)]));
        assert!(passed.unchanged(&[test("A::passes", Some(1))]).is_empty());
    }

    #[test]
    fn the_store_reads_back_what_it_wrote_and_nothing_of_half_a_file() {
        let root = tempfile::tempdir().expect("a folder should be made");
        std::fs::create_dir(root.path().join(".sharp")).expect("the folder should be made");
        let tests: Vec<TestHash> = (1..20).map(|hash| test("A::passes", Some(hash))).collect();
        let mut passed = Passed::default();
        for state in &tests {
            passed.record(std::slice::from_ref(state), &BTreeMap::from([("A::passes".to_owned(), Some(1))]));
        }
        passed.write(root.path()).expect("the store should be written");

        let read = Passed::read(root.path());
        let kept = tests.iter().filter(|state| !read.unchanged(std::slice::from_ref(state)).is_empty()).count();
        assert_eq!(kept, KEPT);
        let bytes = encoded(&read.tests);
        assert!(decoded(&bytes[..bytes.len() - 1]).is_none());
    }
}
