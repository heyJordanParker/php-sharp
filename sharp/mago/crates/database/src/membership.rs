//! Single-path membership test: would a given file be part of the database
//! under a [`DatabaseConfiguration`]?
//!
//! The loader discovers files by walking the configured `paths` / `includes`
//! roots and filtering by extension and `excludes`.
//!
//! The decision mirrors [`crate::loader`] exactly: a path is tracked iff it lies
//! under a configured root, carries a configured extension, and is not excluded.
//! Excludes apply to `includes` roots too, just as they do during a full scan.

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs::Metadata;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use globset::GlobSet;
use mago_hash::HashMap;
use mago_hash::HashSet;

use crate::DatabaseConfiguration;
use crate::error::DatabaseError;
use crate::exclusion::Exclusion;
use crate::file::FileType;
use crate::loader::calculate_pattern_specificity;
use crate::loader::resolve_file_type;
use crate::matcher::build_glob_set;
use crate::utils::bytes_to_os_str;
use crate::utils::bytes_to_path;

/// Resolves whether a single path belongs to the workspace database and, if so,
/// as which [`FileType`]. Built once from a [`DatabaseConfiguration`]; cheap to
/// query per path.
#[derive(Debug, Clone)]
pub struct WorkspaceMatcher {
    workspace: PathBuf,
    extensions: HashSet<OsString>,
    glob_excludes: GlobSet,
    path_excludes: Vec<PathBuf>,
    /// Each configured root, with the highest specificity of the patterns it is the root of, so a file finds its
    /// roots among its own ancestors whatever the number of roots.
    host_bases: HashMap<PathBuf, usize>,
    include_bases: HashMap<PathBuf, usize>,
    patch_bases: HashMap<PathBuf, usize>,
}

/// The real path of each file one run classifies, and of each folder it classifies a file in.
///
/// Each is resolved the first time the run asks for it, as `Stamps` takes each input once in a run, and a folder's is
/// shared by every file in the folder. A run makes a map of its own, so it sees each file and folder as it is when the
/// run first looks at it, and no map is kept after its run.
#[derive(Debug, Default)]
pub struct CanonicalFolders {
    real: Mutex<HashMap<PathBuf, PathBuf>>,
    metadata: Mutex<HashMap<PathBuf, Metadata>>,
}

impl CanonicalFolders {
    /// The metadata of `file`, following a link as [`std::fs::metadata`] does: the run's own lstat of the file when it
    /// resolved a file that is no link, which gives the same metadata, or a new stat otherwise.
    ///
    /// # Errors
    ///
    /// Returns the error of the stat when the file can't be read.
    pub fn metadata(&self, file: &Path) -> std::io::Result<Metadata> {
        if let Some(metadata) = self.metadata.lock().unwrap_or_else(PoisonError::into_inner).get(file) {
            return Ok(metadata.clone());
        }

        std::fs::metadata(file)
    }

    /// The real path of `file`, resolved the first time the run asks for it.
    fn real_path(&self, file: &Path) -> PathBuf {
        if let Some(real) = self.real.lock().unwrap_or_else(PoisonError::into_inner).get(file) {
            return real.clone();
        }
        let real = self.resolve(file);
        self.real.lock().unwrap_or_else(PoisonError::into_inner).insert(file.to_path_buf(), real.clone());

        real
    }

    /// The real path of `path`, a file or a folder: its folder's real path joined with its name, each folder resolved
    /// once the same way. A path that is itself a link, one with no folder in its path, and one whose status can't be
    /// read resolve whole. The status of a file that is no link is kept for [`Self::metadata`].
    fn resolve(&self, path: &Path) -> PathBuf {
        let status = path.symlink_metadata();
        let (Ok(status), Some(folder), Some(name)) = (status, path.parent(), path.file_name()) else {
            return path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        };
        if status.file_type().is_symlink() || folder.as_os_str().is_empty() {
            return path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        }
        if status.is_file() {
            self.metadata.lock().unwrap_or_else(PoisonError::into_inner).insert(path.to_path_buf(), status);
        }

        self.real_path(folder).join(name)
    }
}

impl WorkspaceMatcher {
    /// Builds a matcher from a database configuration.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if an exclude glob pattern fails to compile.
    pub fn from_configuration(configuration: &DatabaseConfiguration<'_>) -> Result<Self, DatabaseError> {
        let workspace = configuration.workspace.as_ref();
        let workspace = workspace.canonicalize().unwrap_or_else(|_| workspace.to_path_buf());

        let extensions: HashSet<OsString> = if configuration.extensions.is_empty() {
            std::iter::once(OsString::from("php")).collect()
        } else {
            configuration.extensions.iter().map(|s| bytes_to_os_str(s.as_ref()).into_owned()).collect()
        };

        let glob_patterns: Vec<&str> = configuration
            .excludes
            .iter()
            .filter_map(|ex| match ex {
                Exclusion::Pattern(pattern) => Some(pattern.as_ref()),
                Exclusion::Path(_) => None,
            })
            .collect();

        let glob_excludes = build_glob_set(glob_patterns.iter().copied(), configuration.glob)?;
        let path_excludes: Vec<PathBuf> = configuration
            .excludes
            .iter()
            .filter_map(|ex| match ex {
                Exclusion::Path(path) => {
                    let path =
                        if path.is_absolute() { path.as_ref().to_path_buf() } else { workspace.join(path.as_ref()) };
                    Some(path.canonicalize().unwrap_or(path))
                }
                Exclusion::Pattern(_) => None,
            })
            .collect();

        let make_bases = |patterns: &[Cow<'_, [u8]>]| -> HashMap<PathBuf, usize> {
            let mut bases = HashMap::default();
            for pattern in patterns {
                let specificity = calculate_pattern_specificity(pattern.as_ref());
                let base = extract_base_path(pattern.as_ref());
                let absolute = if base.is_absolute() { base } else { workspace.join(base) };
                let highest = bases.entry(absolute.canonicalize().unwrap_or(absolute)).or_insert(specificity);
                *highest = specificity.max(*highest);
            }

            bases
        };

        // An empty `paths` means "scan the whole workspace", matching the loader.
        let host_bases = if configuration.paths.is_empty() {
            HashMap::from_iter([(
                workspace.clone(),
                calculate_pattern_specificity(workspace.to_string_lossy().as_bytes()),
            )])
        } else {
            make_bases(&configuration.paths)
        };

        let include_bases = make_bases(&configuration.includes);
        let patch_bases = make_bases(&configuration.patches);

        Ok(Self { workspace, extensions, glob_excludes, path_excludes, host_bases, include_bases, patch_bases })
    }

    /// Returns the [`FileType`] for `file` if it would be part of the database,
    /// or `None` if the path lies outside every configured root or is excluded.
    /// `folders` is the run's map of each folder's real path.
    #[must_use]
    pub fn classify(&self, file: &Path, folders: &CanonicalFolders) -> Option<FileType> {
        let canonical = folders.real_path(file);
        let roots = |path: &Path| {
            let of = |bases| max_specificity(bases, path);

            (of(&self.host_bases), of(&self.include_bases), of(&self.patch_bases))
        };
        let (mut host, mut include, mut patch) = roots(&canonical);
        // A file reached through a link lies under the roots of the path it was reached by, as a walk that follows
        // links lists it: a package `vendor/` links to its own folder.
        if host.is_none() && include.is_none() && patch.is_none() {
            (host, include, patch) = roots(file);
        }
        if host.is_none() && include.is_none() && patch.is_none() {
            return None;
        }

        if self.is_excluded(&canonical) {
            return None;
        }

        let extension_ok = canonical.extension().is_some_and(|ext| self.extensions.contains(ext));
        let exact_base = [&self.host_bases, &self.include_bases, &self.patch_bases]
            .iter()
            .any(|bases| bases.contains_key(&canonical));
        if !extension_ok && !exact_base {
            return None;
        }

        Some(resolve_file_type(host, include, patch))
    }

    /// Returns `true` if `path` would be part of the database, with `folders` the run's map of each folder's real path.
    #[must_use]
    pub fn contains(&self, path: &Path, folders: &CanonicalFolders) -> bool {
        self.classify(path, folders).is_some()
    }

    fn is_excluded(&self, canonical: &Path) -> bool {
        if !self.glob_excludes.is_empty() {
            if self.glob_excludes.is_match(canonical) {
                return true;
            }

            if let Ok(relative) = canonical.strip_prefix(&self.workspace)
                && self.glob_excludes.is_match(relative)
            {
                return true;
            }
        }

        self.path_excludes.iter().any(|excluded| canonical.starts_with(excluded))
    }
}

fn max_specificity(bases: &HashMap<PathBuf, usize>, path: &Path) -> Option<usize> {
    path.ancestors().filter_map(|ancestor| bases.get(ancestor)).copied().max()
}

/// Extracts the literal directory portion of a path pattern, dropping any
/// trailing glob segment. Mirrors the loader's view of a configured root: a
/// glob like `src/**/*.php` is rooted at `src`, while a plain `tests/fixtures`
/// is returned unchanged.
fn extract_base_path(pattern: &[u8]) -> PathBuf {
    let is_glob = pattern.iter().any(|&b| matches!(b, b'*' | b'?' | b'[' | b'{'));
    if !is_glob {
        return bytes_to_path(pattern).into_owned();
    }

    let first_glob = pattern.iter().position(|&b| matches!(b, b'*' | b'?' | b'[' | b'{')).unwrap_or(pattern.len());
    let mut end = first_glob;
    while end > 0 && matches!(pattern[end - 1], b'/' | b'\\') {
        end -= 1;
    }

    let base = &pattern[..end];
    if base.is_empty() { PathBuf::from(".") } else { bytes_to_path(base).into_owned() }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::borrow::Cow;

    use tempfile::TempDir;

    use crate::GlobSettings;

    use super::*;

    fn touch(dir: &TempDir, relative: &str) {
        let path = dir.path().join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, "<?php\n").unwrap();
    }

    fn config(
        dir: &TempDir,
        paths: &[&str],
        includes: &[&str],
        excludes: Vec<Exclusion<'static>>,
    ) -> DatabaseConfiguration<'static> {
        DatabaseConfiguration {
            workspace: Cow::Owned(dir.path().to_path_buf()),
            paths: paths.iter().map(|s| Cow::Owned(s.as_bytes().to_vec())).collect(),
            includes: includes.iter().map(|s| Cow::Owned(s.as_bytes().to_vec())).collect(),
            patches: Vec::new(),
            excludes,
            extensions: vec![Cow::Borrowed(b"php")],
            glob: GlobSettings::default(),
        }
    }

    fn matcher(configuration: &DatabaseConfiguration<'_>) -> WorkspaceMatcher {
        WorkspaceMatcher::from_configuration(configuration).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn a_file_under_a_link_in_an_include_is_tracked_as_vendored() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "database/Factory.php");
        std::fs::create_dir_all(dir.path().join("vendor/acme")).unwrap();
        std::os::unix::fs::symlink("../../database", dir.path().join("vendor/acme/database")).unwrap();
        let configuration = config(&dir, &["app"], &["vendor"], Vec::new());
        let workspace = dir.path().canonicalize().unwrap();

        let linked = workspace.join("vendor/acme/database/Factory.php");

        assert_eq!(matcher(&configuration).classify(&linked, &CanonicalFolders::default()), Some(FileType::Vendored));
    }

    #[test]
    fn file_under_a_configured_path_is_tracked_as_host() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/Foo.php");
        let matcher = matcher(&config(&dir, &["src"], &[], vec![]));

        assert_eq!(
            matcher.classify(&dir.path().join("src/Foo.php"), &CanonicalFolders::default()),
            Some(FileType::Host)
        );
    }

    #[test]
    fn a_root_two_patterns_name_keeps_the_more_specific_one() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/Foo.php");
        let matcher = matcher(&config(&dir, &["src/**/*.php", "src/"], &["src/**/*.php"], vec![]));

        assert_eq!(
            matcher.classify(&dir.path().join("src/Foo.php"), &CanonicalFolders::default()),
            Some(FileType::Host)
        );
    }

    #[test]
    fn each_of_many_file_roots_tracks_only_its_own_file() {
        let dir = TempDir::new().unwrap();
        let files: Vec<String> = (0..500).map(|index| format!("app/Area{index}/Thing.php")).collect();
        for file in &files {
            touch(&dir, file);
        }
        touch(&dir, "app/Other.php");
        let roots: Vec<&str> = files.iter().map(String::as_str).collect();
        let matcher = matcher(&config(&dir, &roots, &[], vec![]));

        assert!(
            files
                .iter()
                .all(|file| matcher.classify(&dir.path().join(file), &CanonicalFolders::default())
                    == Some(FileType::Host))
        );
        assert_eq!(matcher.classify(&dir.path().join("app/Other.php"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn file_outside_every_configured_path_is_not_tracked() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/Foo.php");
        touch(&dir, "scripts/build.php");
        let matcher = matcher(&config(&dir, &["src"], &[], vec![]));

        assert_eq!(matcher.classify(&dir.path().join("scripts/build.php"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn glob_excluded_file_is_not_tracked() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/Foo.php");
        touch(&dir, "src/generated/Bar.php");
        let excludes = vec![Exclusion::Pattern(Cow::Borrowed("src/generated/**"))];
        let matcher = matcher(&config(&dir, &["src"], &[], excludes));

        assert_eq!(
            matcher.classify(&dir.path().join("src/Foo.php"), &CanonicalFolders::default()),
            Some(FileType::Host)
        );
        assert_eq!(matcher.classify(&dir.path().join("src/generated/Bar.php"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn path_excluded_directory_is_not_tracked() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "app/Foo.php");
        touch(&dir, "app/cache/Bar.php");
        let excludes = vec![Exclusion::Path(Cow::Owned(dir.path().join("app/cache")))];
        let matcher = matcher(&config(&dir, &["app"], &[], excludes));

        assert_eq!(matcher.classify(&dir.path().join("app/cache/Bar.php"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn included_path_is_tracked_as_vendored() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "vendor/foo/Lib.php");
        let matcher = matcher(&config(&dir, &["src"], &["vendor/foo"], vec![]));

        assert_eq!(
            matcher.classify(&dir.path().join("vendor/foo/Lib.php"), &CanonicalFolders::default()),
            Some(FileType::Vendored)
        );
    }

    #[test]
    fn excludes_apply_to_included_paths_too() {
        // Matches the loader: an `includes` root does not override `excludes`.
        let dir = TempDir::new().unwrap();
        touch(&dir, "vendor/foo/Lib.php");
        let excludes = vec![Exclusion::Pattern(Cow::Borrowed("vendor/**"))];
        let matcher = matcher(&config(&dir, &["src"], &["vendor/foo"], excludes));

        assert_eq!(matcher.classify(&dir.path().join("vendor/foo/Lib.php"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn patch_path_is_tracked_as_patch() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "stubs/Override.php");
        let mut configuration = config(&dir, &["src"], &[], vec![]);
        configuration.patches = vec![Cow::Owned(b"stubs".to_vec())];
        let matcher = matcher(&configuration);

        assert_eq!(
            matcher.classify(&dir.path().join("stubs/Override.php"), &CanonicalFolders::default()),
            Some(FileType::Patch)
        );
    }

    #[test]
    fn patch_beats_vendored_at_equal_specificity() {
        // Mirrors the loader's USER_DEFINED > PATCH > BUILT_IN > VENDORED tier order: a file
        // covered by both `includes` and `patches` at the same specificity resolves to Patch.
        let dir = TempDir::new().unwrap();
        touch(&dir, "lib/Lib.php");
        let mut configuration = config(&dir, &["src"], &["lib"], vec![]);
        configuration.patches = vec![Cow::Owned(b"lib".to_vec())];
        let matcher = matcher(&configuration);

        assert_eq!(
            matcher.classify(&dir.path().join("lib/Lib.php"), &CanonicalFolders::default()),
            Some(FileType::Patch)
        );
    }

    #[test]
    fn wrong_extension_is_not_tracked() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/notes.txt");
        let matcher = matcher(&config(&dir, &["src"], &[], vec![]));

        assert_eq!(matcher.classify(&dir.path().join("src/notes.txt"), &CanonicalFolders::default()), None);
    }

    #[test]
    fn empty_paths_track_the_whole_workspace() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "anywhere/Foo.php");
        let matcher = matcher(&config(&dir, &[], &[], vec![]));

        assert_eq!(
            matcher.classify(&dir.path().join("anywhere/Foo.php"), &CanonicalFolders::default()),
            Some(FileType::Host)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_under_a_linked_folder_and_a_file_that_is_a_link_classify_by_their_real_paths() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "src/Foo.php");
        touch(&dir, "lib/Lib.php");
        std::os::unix::fs::symlink(dir.path().join("src"), dir.path().join("linked")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("lib/Lib.php"), dir.path().join("src/Link.php")).unwrap();
        let matcher = matcher(&config(&dir, &["src"], &["lib"], vec![]));

        let folders = CanonicalFolders::default();

        assert_eq!(matcher.classify(&dir.path().join("src/Foo.php"), &folders), Some(FileType::Host));
        assert_eq!(matcher.classify(&dir.path().join("linked/Foo.php"), &folders), Some(FileType::Host));
        assert_eq!(matcher.classify(&dir.path().join("src/Link.php"), &folders), Some(FileType::Vendored));
        assert_eq!(matcher.classify(&dir.path().join("linked/Link.php"), &folders), Some(FileType::Vendored));
    }

    #[cfg(unix)]
    #[test]
    fn a_vendor_file_behind_a_linked_folder_resolves_to_its_real_path() {
        let dir = TempDir::new().unwrap();
        touch(&dir, "packages/pkg/src/Lib.php");
        std::fs::create_dir_all(dir.path().join("vendor/acme")).unwrap();
        std::os::unix::fs::symlink(dir.path().join("packages/pkg"), dir.path().join("vendor/acme/pkg")).unwrap();
        let matcher = matcher(&config(&dir, &["src"], &["packages"], vec![]));

        let folders = CanonicalFolders::default();

        assert_eq!(
            matcher.classify(&dir.path().join("vendor/acme/pkg/src/Lib.php"), &folders),
            Some(FileType::Vendored)
        );
    }
}
