//! Database loader for scanning and loading project files.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;

use globset::GlobSet;
use mago_hash::HashMap;
use mago_hash::HashSet;
use rayon::prelude::*;

use crate::Database;
use crate::DatabaseConfiguration;
use crate::error::DatabaseError;
use crate::error::IOAction;
use crate::exclusion::Exclusion;
use crate::file::DevPackage;
use crate::file::File;
use crate::file::FileId;
use crate::file::FileType;
use crate::file::FolderNamespace;
use crate::file::nanos_since_epoch;
use crate::markup::is_sharp_name;
use crate::matcher::build_glob_set;
use crate::utils::bytes_to_os_str;
use crate::utils::bytes_to_path;
use crate::utils::bytes_to_string_lossy;
use crate::utils::file_from;

/// A file's highest specificity in each tier whose roots list it, as `(paths, includes, patches)`, scored by
/// [`calculate_pattern_specificity`], or none in a tier that doesn't list it. The tiers resolve a file matched by more
/// than one, as [`resolve_file_type`] says, where a higher specificity is a more specific match: an exact file path
/// over a folder pattern.
type TierSpecs = (Option<usize>, Option<usize>, Option<usize>);

/// Builder for loading files into a Database from the filesystem and memory.
pub struct DatabaseLoader<'config> {
    database: Option<Database<'config>>,
    configuration: DatabaseConfiguration<'config>,
    memory_sources: Vec<(&'static [u8], &'static [u8], FileType)>,
    stdin_override: Option<(Cow<'config, [u8]>, Vec<u8>)>,
}

impl<'config> DatabaseLoader<'config> {
    #[inline]
    #[must_use]
    pub fn new(configuration: DatabaseConfiguration<'config>) -> Self {
        Self { configuration, memory_sources: vec![], database: None, stdin_override: None }
    }

    #[inline]
    #[must_use]
    pub fn with_database(mut self, database: Database<'config>) -> Self {
        self.database = Some(database);
        self
    }

    /// When set, the file with this logical name (workspace-relative path) will use the given
    /// content instead of being read from disk. The logical name is used for baseline and reporting.
    ///
    /// `content` is raw bytes: PHP source is binary-safe, so a buffer piped in via `--stdin-input`
    /// may not be valid UTF-8.
    #[inline]
    #[must_use]
    pub fn with_stdin_override(mut self, logical_name: impl AsRef<[u8]>, content: Vec<u8>) -> Self {
        self.stdin_override = Some((Cow::Owned(logical_name.as_ref().to_vec()), content));
        self
    }

    #[inline]
    pub fn add_memory_source(&mut self, name: &'static str, contents: &'static str, file_type: FileType) {
        self.memory_sources.push((name.as_bytes(), contents.as_bytes(), file_type));
    }

    /// Loads files from disk into the database: the files [`Self::list`] finds, read as [`Self::load_listed`] reads
    /// them.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if:
    /// - A glob pattern is invalid
    /// - File system operations fail (reading directories, files)
    /// - A file exceeds the maximum supported size
    #[inline]
    pub fn load(self) -> Result<Database<'config>, DatabaseError> {
        let listing = self.list(&ListedFolders::default())?;

        self.load_listed(&listing)
    }

    /// Walks the configured roots and lists every file [`Self::load`] reads, each with its metadata, taken before any
    /// file is read, and reads none of them. A caller that keeps a record of each file's status, as `mago compile`
    /// does, reads it from the listing, so the walk that finds the files is the one the load reads them from.
    ///
    /// Each folder the walk reaches whose status is the one `last` holds for it keeps the entries `last` holds, as an
    /// edit of a file's bytes changes no folder's entries, and every other folder is read. The listing holds each
    /// folder the walk read or kept, for the next walk's `last`.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if an `excludes` or a `paths` glob pattern is invalid.
    pub fn list(&self, last: &ListedFolders) -> Result<Listing, DatabaseError> {
        let extensions_set: HashSet<OsString> =
            self.configuration.extensions.iter().map(|s| bytes_to_os_str(s.as_ref()).into_owned()).collect();
        let glob_excludes = self.glob_excludes()?;
        let excluded_folders = ExcludedFolders::from_configuration(&self.configuration)?;
        let roots = [
            (&self.configuration.paths, FileType::Host),
            (&self.configuration.includes, FileType::Vendored),
            (&self.configuration.patches, FileType::Patch),
        ];
        let (files, folders) = self.list_paths(&roots, &extensions_set, &glob_excludes, &excluded_folders, last)?;

        Ok(Listing { workspace: excluded_folders.workspace, files, folders })
    }

    /// Reads the files `listing` names, as [`Self::list`] gave it, into the database, with the files in memory.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if an `excludes` glob pattern is invalid, a listed file can't be read, or one
    /// exceeds the maximum supported size.
    pub fn load_listed(mut self, listing: &Listing) -> Result<Database<'config>, DatabaseError> {
        let mut db = self.database.take().unwrap_or_else(|| Database::new(self.configuration.clone()));

        // Update database configuration to use the loader's configuration
        // (fixes workspace path when merging with prelude database)
        db.configuration = self.configuration.clone();

        let glob_excludes = self.glob_excludes()?;
        let path_excludes: HashSet<_> = self
            .configuration
            .excludes
            .iter()
            .filter_map(|ex| match ex {
                Exclusion::Path(p) => Some(p),
                Exclusion::Pattern(_) => None,
            })
            .collect();
        // The listing names each file once, so each read file is one of the database's.
        let mut read = listing
            .files
            .par_iter()
            .filter_map(|listed| {
                self.read(&listing.workspace, listed).map(|file| file.map(|file| (file, listed.specificities)))
            })
            .collect::<Result<Vec<(File, TierSpecs)>, DatabaseError>>()?;

        // When stdin override is set, ensure that the file is in the database
        // (covers new/unsaved files, not on disk). Excluded paths are skipped
        // so that editor integrations using `--stdin-input` honor the same
        // exclude rules as a regular filesystem scan.
        if let Some((name, content)) = &self.stdin_override {
            let virtual_path = self.configuration.workspace.join(bytes_to_path(name.as_ref()).as_ref());
            let virtual_path_canonical = virtual_path.canonicalize().unwrap_or_else(|_| virtual_path.clone());
            let virtual_path_str = virtual_path_canonical.to_string_lossy();

            let matched_glob = !glob_excludes.is_empty()
                && (glob_excludes.is_match(virtual_path_canonical.as_path())
                    || glob_excludes.is_match(bytes_to_path(name.as_ref()).as_ref()));

            let matched_path = path_excludes.iter().any(|excl| {
                let canonical = if Path::new(excl.as_ref()).is_absolute() {
                    excl.as_ref().to_path_buf()
                } else {
                    self.configuration.workspace.join(excl.as_ref())
                };
                let canonical = canonical.canonicalize().unwrap_or(canonical);
                let canonical_str = canonical.to_string_lossy();

                virtual_path_str.starts_with(canonical_str.as_ref())
                    && matches!(virtual_path_str.as_bytes().get(canonical_str.len()), None | Some(&b'/' | &b'\\'))
            });

            if !matched_glob && !matched_path {
                let file = File::ephemeral(Cow::Owned(name.as_ref().to_vec()), Cow::Owned(content.clone()));
                match read.iter_mut().find(|(listed, _)| listed.id == file.id) {
                    Some((listed, specs)) if specs.0.is_none() => {
                        *listed = file;
                        bump_spec(&mut specs.0, usize::MAX);
                    }
                    Some(_) => {}
                    None => read.push((file, (Some(usize::MAX), None, None))),
                }
            }
        }

        db.reserve(read.len() + self.memory_sources.len());

        let mut manifests = Manifests::default();
        let mut names: HashMap<FileId, Cow<'static, [u8]>> = HashMap::default();
        for (mut file, (host_spec, vendored_spec, patch_spec)) in read {
            file.file_type = resolve_file_type(host_spec, vendored_spec, patch_spec);
            mark_package(&mut file, &self.configuration.workspace, &mut manifests);
            if let Some(other) = names.insert(file.id, file.name.clone())
                && other != file.name
            {
                let (first, second) = if other < file.name { (other, file.name) } else { (file.name, other) };

                return Err(DatabaseError::FileReachedTwice(
                    bytes_to_path(&first).into_owned(),
                    bytes_to_path(&second).into_owned(),
                ));
            }
            db.add(file);
        }

        for (name, contents, file_type) in self.memory_sources {
            let file = File::new(Cow::Borrowed(name), file_type, None, Cow::Borrowed(contents));

            db.add(file);
        }

        Ok(db)
    }

    /// The set of the configuration's `excludes` glob patterns, which exclude each file they match.
    fn glob_excludes(&self) -> Result<GlobSet, DatabaseError> {
        let patterns = self.configuration.excludes.iter().filter_map(|exclusion| match exclusion {
            Exclusion::Pattern(pattern) => Some(pattern.as_ref()),
            Exclusion::Path(_) => None,
        });

        build_glob_set(patterns, self.configuration.glob)
    }

    /// The file `listed` names, read as a file of the workspace at `workspace`, or the stdin override's contents when
    /// its name is the override's. None when the file is gone since the listing.
    fn read(&self, workspace: &Path, listed: &Listed) -> Option<Result<File, DatabaseError>> {
        let Listed { path, file_type, metadata, exact, .. } = listed;
        if let Some((override_name, override_content)) = &self.stdin_override
            && override_name.as_ref() == File::logical_name(workspace, path).as_slice()
        {
            let name = Cow::Owned(File::logical_name(workspace, path));

            return Some(Ok(File::new(name, *file_type, Some(path.clone()), Cow::Owned(override_content.clone()))));
        }
        let modified = if *exact { None } else { metadata.modified().ok() };
        if let Some(source_hash) = listed.source_hash {
            let name = Cow::Owned(File::logical_name(workspace, path));
            let mut file = File::recorded(name, *file_type, path.clone(), metadata.len() as u32, source_hash);
            file.modified_ns = modified.map(nanos_since_epoch);

            return Some(Ok(file));
        }

        read_listed_file(workspace, path, *file_type, metadata.len(), modified)
    }

    /// Lists every file under the roots of each tier in `roots`, in parallel: a root that names a file, whatever its
    /// extension, each file of one of `extensions` a root folder holds below a folder `excluded_folders` doesn't hold,
    /// and each file a glob pattern matches. A file `glob_excludes` matches or an `excludes` path holds is left out.
    /// Each folder root is walked once, and none that another root's folder holds is walked again, so each file is
    /// listed once, read once and has its metadata read once, read before any file is. Each listed file carries, for
    /// each tier, the highest specificity of that tier's roots that name it or hold it, for conflict resolution. The
    /// walk follows links, and gives each folder it reached with its entries, kept from `last` while the folder's status
    /// is the one `last` holds, as [`Self::list`] says.
    fn list_paths(
        &self,
        roots: &[(&Vec<Cow<'config, [u8]>>, FileType)],
        extensions: &HashSet<OsString>,
        glob_excludes: &GlobSet,
        excluded_folders: &ExcludedFolders,
        last: &ListedFolders,
    ) -> Result<(Vec<Listed>, ListedFolders), DatabaseError> {
        // Canonicalize the workspace once. Every walked root is canonicalized before the walk, so the paths below it
        // inherit the canonical prefix without any per-file syscalls.
        let canonical_workspace = &excluded_folders.workspace;
        let canonical_excludes = &excluded_folders.paths;

        // The bool flags a path that was named exactly (a literal file on disk) rather than
        // discovered by walking a configured directory. Such paths bypass the extension filter.
        let mut paths_to_process: Vec<(PathBuf, PathBuf, TierSpecs, bool)> = Vec::new();
        // Each root that names a folder, canonical, with its tier and specificity.
        let mut folder_roots: Vec<(PathBuf, FileType, usize)> = Vec::new();
        // Each pattern that names files below a folder at any depth, which a walk of that folder finds.
        let mut pattern_roots: Vec<PatternRoot> = Vec::new();

        for (tier_roots, file_type) in roots {
            for root in tier_roots.iter() {
                // Check if this is a glob pattern (contains glob metacharacters).
                // First check if it's an actual file/directory on disk. if so, treat it
                // as a literal path even if the name contains glob metacharacters like `[]`.
                let root_path = bytes_to_path(root.as_ref());
                let resolved_path = if root_path.is_absolute() {
                    root_path.as_ref().to_path_buf()
                } else {
                    self.configuration.workspace.join(root_path.as_ref())
                };

                let is_glob_pattern = !resolved_path.exists()
                    && (root.contains(&b'*') || root.contains(&b'?') || root.contains(&b'[') || root.contains(&b'{'));

                let specificity = calculate_pattern_specificity(root.as_ref());
                let specs = tier_specs(*file_type, specificity);
                if is_glob_pattern {
                    // Handle as glob pattern
                    let pattern = if root_path.is_absolute() {
                        bytes_to_string_lossy(root.as_ref()).into_owned()
                    } else {
                        // Make relative patterns absolute by prepending workspace
                        self.configuration.workspace.join(root_path.as_ref()).to_string_lossy().to_string()
                    };

                    if let Some(root) = PatternRoot::of(&pattern, specs) {
                        pattern_roots.push(root);
                        continue;
                    }
                    match glob::glob(&pattern) {
                        Ok(entries) => {
                            for entry in entries {
                                match entry {
                                    Ok(path) => {
                                        if path.is_file() {
                                            // Canonicalize so the path shares the same prefix as
                                            // `canonical_workspace` (important on macOS where
                                            // TempDir / glob return /var/… but canonicalize gives
                                            // /private/var/…).  Fall back to the original on error.
                                            let canonical = path.canonicalize().unwrap_or(path);
                                            paths_to_process.push((canonical.clone(), canonical, specs, false));
                                        }
                                    }
                                    Err(e) => {
                                        tracing::warn!("Failed to read glob entry: {}", e);
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            return Err(DatabaseError::Glob(e.to_string()));
                        }
                    }
                } else {
                    let canonical_root = resolved_path.canonicalize().unwrap_or(resolved_path);

                    // A path that resolves to a regular file was named explicitly rather than
                    // discovered by walking a directory. Honor it verbatim, bypassing the extension
                    // filter so extensionless PHP files (e.g. `bin/console`) can be loaded.
                    if canonical_root.is_file() {
                        paths_to_process.push((canonical_root.clone(), canonical_root, specs, true));
                        continue;
                    }

                    folder_roots.push((canonical_root, *file_type, specificity));
                }
            }
        }

        // The specificities of the folder roots that hold the file at `path`, as each of their walks would list it.
        let held_by = |path_of: &Path| {
            let path = path_of.as_os_str().as_encoded_bytes();
            let mut specs = (None, None, None);
            for (root, file_type, specificity) in &folder_roots {
                let root = root.as_os_str().as_encoded_bytes();
                let root = root.strip_suffix(b"/").unwrap_or(root);
                if path.starts_with(root) && matches!(path.get(root.len()), None | Some(&b'/' | &b'\\')) {
                    merge_specs(&mut specs, tier_specs(*file_type, *specificity));
                }
            }
            for root in &pattern_roots {
                if root.names(path_of) {
                    merge_specs(&mut specs, root.specificities);
                }
            }
            specs
        };
        let mut walked_roots: Vec<&PathBuf> = folder_roots
            .iter()
            .map(|(root, _, _)| root)
            .filter(|root| !folder_roots.iter().any(|(other, _, _)| other != *root && root.starts_with(other)))
            .collect();
        walked_roots.sort();
        walked_roots.dedup();

        let mut directory_roots: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut roots_reader = FolderReader::new(last);
        for root in &pattern_roots {
            let mut found = Vec::new();
            roots_reader.named(root, &root.folder, &walked_roots, excluded_folders, &mut Vec::new(), &mut found);
            found.sort_unstable();
            paths_to_process.extend(found.into_iter().map(|path| (path.clone(), path, root.specificities, false)));
        }
        // A pattern names a linked file by its real path, beside the path a folder root's walk gives it.
        let linked = |path: &Path, real: &Path| {
            let named = real != path && pattern_roots.iter().any(|root| root.names(path));
            let mut specs = (None, None, None);
            for root in pattern_roots.iter().filter(|root| named && root.names(path)) {
                merge_specs(&mut specs, root.specificities);
            }

            named.then(|| (real.to_path_buf(), real.to_path_buf(), specs, false))
        };
        for canonical_root in walked_roots {
            let entries = match roots_reader.entries(canonical_root) {
                Ok(entries) => entries,
                Err(error) => {
                    warn_walk_error(canonical_root, &error);
                    continue;
                }
            };
            for (path, kind) in entries {
                let Some(is_folder) = followed_is_folder(&path, kind) else {
                    continue;
                };
                let is_link = kind == EntryKind::Link;
                let real = real_path(&path, is_link, &[]);
                if is_folder {
                    if is_link && real == *canonical_root {
                        warn_link_loop(&path, canonical_root);
                    } else if !excluded_folders.contains(&path) {
                        directory_roots.push((path, real));
                    }
                } else {
                    let specs = held_by(&path);
                    paths_to_process.extend(linked(&path, &real));
                    paths_to_process.push((path, real, specs, false));
                }
            }
        }

        let has_path_excludes = !canonical_excludes.is_empty();
        let has_glob_excludes = !glob_excludes.is_empty();
        // Whether the file at `path` is listed, by its path alone, so a file the listing leaves out costs no metadata
        // read: one a root names exactly, whatever an exclude covers, as `tsc` compiles a file its command line names
        // whatever `exclude` says, or one of `extensions` that no exclude leaves out.
        let is_listed = |path: &Path, real: &Path, exact: bool| {
            if exact {
                return true;
            }
            if has_glob_excludes
                && (glob_excludes.is_match(path)
                    || glob_excludes.is_match(workspace_relative_string(path, canonical_workspace.as_path())))
            {
                return false;
            }

            if !path.extension().is_some_and(|extension| extensions.contains(extension)) {
                return false;
            }

            // A file is left out by its path or by its real path, as a package Composer links from a path repository is
            // reached through the link and lives in its real folder.
            let excluded = |path: &Path| {
                path.to_str().is_some_and(|s| {
                    canonical_excludes.iter().any(|excl| {
                        s.starts_with(excl.as_str())
                            && matches!(s.as_bytes().get(excl.len()), None | Some(&b'/' | &b'\\'))
                    })
                })
            };

            !has_path_excludes || !(excluded(path) || excluded(real))
        };
        let list_path = |(path, real, specificities, exact): (PathBuf, PathBuf, TierSpecs, bool),
                         metadata: Option<std::fs::Metadata>| {
            // A file gone since the walk found it is no file, as a read that finds it gone leaves it out.
            let metadata = metadata.or_else(|| std::fs::metadata(&path).ok())?;
            let file_type = first_tier(specificities);

            Some(Listed { path, real, metadata, file_type, specificities, exact, source_hash: None })
        };

        let (mut listed, directory_files) = rayon::join(
            || {
                paths_to_process
                    .into_par_iter()
                    .filter(|(path, real, _, exact)| is_listed(path, real, *exact))
                    .filter_map(|path| list_path(path, None))
                    .collect::<Vec<Listed>>()
            },
            || {
                directory_roots
                    .into_par_iter()
                    .map(|(root, real_root)| {
                        let mut reader = FolderReader::new(last);
                        let mut files = Vec::new();
                        let mut links = Vec::new();
                        reader.walk(&root, real_root, excluded_folders, &mut |path, real, is_link| {
                            links.extend(
                                linked(path, &real)
                                    .filter(|(path, real, _, _)| is_listed(path, real, false))
                                    .and_then(|link| list_path(link, None)),
                            );
                            if !is_listed(path, &real, false) {
                                return;
                            }
                            // A link's metadata is its target's, and any other file's is its own, as a walk that
                            // follows links reads it.
                            let metadata =
                                if is_link { std::fs::metadata(path) } else { std::fs::symlink_metadata(path) }.ok();
                            let specs = held_by(path);
                            if let Some(listed) = list_path((path.to_path_buf(), real, specs, false), metadata) {
                                files.push(listed);
                            }
                        });

                        (links, files, reader.read)
                    })
                    .collect::<Vec<(Vec<Listed>, Vec<Listed>, ListedFolders)>>()
            },
        );

        let mut folders = roots_reader.read;
        let mut walked = Vec::with_capacity(directory_files.len());
        for (links, files, read) in directory_files {
            listed.extend(links);
            walked.push((files, read));
        }
        let direct = listed.len();
        for (files, read) in walked {
            listed.extend(files);
            folders.extend(read);
        }
        keep_one_per_path(&mut listed, direct);

        Ok((listed, folders))
    }
}

/// The specificities of a root of `file_type` at `specificity`, alone in its tier's slot.
fn tier_specs(file_type: FileType, specificity: usize) -> TierSpecs {
    match file_type {
        FileType::Vendored => (None, Some(specificity), None),
        FileType::Patch => (None, None, Some(specificity)),
        _ => (Some(specificity), None, None),
    }
}

/// A pattern such as `**/*.php`, which names each file of a folder, at any depth, whose name matches its last part.
struct PatternRoot {
    /// The canonical folder.
    folder: PathBuf,
    name: glob::Pattern,
    specificities: TierSpecs,
}

impl PatternRoot {
    /// The root the absolute `pattern` gives, or none when it is of another form.
    fn of(pattern: &str, specificities: TierSpecs) -> Option<Self> {
        let (folder, name) = pattern.split_once("/**/")?;
        if folder.contains(['*', '?', '[']) || name.contains('/') || name.contains("**") {
            return None;
        }

        Some(Self {
            folder: Path::new(folder).canonicalize().ok()?,
            name: glob::Pattern::new(name).ok()?,
            specificities,
        })
    }

    /// Whether it names the file at `path`.
    fn names(&self, path: &Path) -> bool {
        path.file_name().and_then(OsStr::to_str).is_some_and(|name| self.name.matches(name))
            && path.starts_with(&self.folder)
    }
}

/// Keeps in each of `specs`' tiers the higher of its specificity and `more`'s.
fn merge_specs(specs: &mut TierSpecs, more: TierSpecs) {
    for (slot, specificity) in [(&mut specs.0, more.0), (&mut specs.1, more.1), (&mut specs.2, more.2)] {
        if let Some(specificity) = specificity {
            bump_spec(slot, specificity);
        }
    }
}

/// The first tier, in the order paths, includes, patches, whose roots list a file of `specs`.
fn first_tier(specs: TierSpecs) -> FileType {
    match specs {
        (Some(_), _, _) | (None, None, None) => FileType::Host,
        (None, Some(_), _) => FileType::Vendored,
        (None, None, Some(_)) => FileType::Patch,
    }
}

/// Keeps each path of `listed` once, with the specificities of every entry for it, and the rest of the entry of its
/// first tier, in the order paths, includes, patches, and the listing's order within a tier. Its first `direct` entries
/// are the files roots name directly, and the rest the walks' files: a walk lists each path once, and no walked root
/// holds another, so a path repeats only where a root names it directly.
fn keep_one_per_path(listed: &mut Vec<Listed>, direct: usize) {
    // Each entry whose path an earlier entry has, with that entry's index.
    let repeats: Vec<(usize, usize)> = {
        let mut at: HashMap<&[u8], usize> = HashMap::default();
        let mut repeats = Vec::new();
        for (index, entry) in listed.iter().enumerate() {
            let path = entry.path.as_os_str().as_encoded_bytes();
            if index < direct {
                let first = *at.entry(path).or_insert(index);
                if first != index {
                    repeats.push((index, first));
                }
            } else if at.is_empty() {
                break;
            } else if let Some(&first) = at.get(path) {
                repeats.push((index, first));
            }
        }
        repeats
    };
    for &(index, first) in &repeats {
        let (kept, rest) = listed.split_at_mut(index);
        let (kept, entry) = (&mut kept[first], &mut rest[0]);
        if entry.file_type < kept.file_type {
            std::mem::swap(kept, entry);
        }
        merge_specs(&mut kept.specificities, entry.specificities);
    }
    let mut repeated = repeats.iter().map(|(index, _)| *index).peekable();
    let mut index = 0;
    listed.retain(|_| {
        index += 1;
        repeated.next_if_eq(&(index - 1)).is_none()
    });
}

/// The real path of the file or folder at `path`, which a walk reached: its own target when it is a link, as the disk
/// resolves it, or else its path below the real path of the deepest of `links`, each linked folder above it with its
/// real path, that holds it.
fn real_path(path: &Path, is_link: bool, links: &[(PathBuf, PathBuf)]) -> PathBuf {
    if is_link {
        return path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    }

    links
        .iter()
        .rev()
        .find_map(|(link, real)| path.strip_prefix(link).ok().map(|below| real.join(below)))
        .unwrap_or_else(|| path.to_path_buf())
}

/// Whether the entry at `path` of `kind` is a folder once its link is followed, or none when it is a link whose target
/// can't be read, which is warned about and left out, as a walk that follows links leaves it out.
fn followed_is_folder(path: &Path, kind: EntryKind) -> Option<bool> {
    match kind {
        EntryKind::Folder => Some(true),
        EntryKind::File => Some(false),
        EntryKind::Link => match std::fs::metadata(path) {
            Ok(metadata) => Some(metadata.is_dir()),
            Err(error) => {
                warn_walk_error(path, &error);
                None
            }
        },
    }
}

/// Reads the folders of a walk: each folder `last` holds whose status is unchanged keeps the entries it holds, and any
/// other is read from disk. `read` gathers each folder the walk read or kept, with its status before it was read.
struct FolderReader<'last> {
    last: &'last ListedFolders,
    read: ListedFolders,
}

impl<'last> FolderReader<'last> {
    fn new(last: &'last ListedFolders) -> Self {
        Self { last, read: ListedFolders::new() }
    }

    /// The path and kind of each entry of the folder at `path`, a link followed. Its status is taken before it is
    /// read, so a folder that changes as it is read differs from the status it keeps, and the next walk reads it again.
    /// A folder whose path or an entry's name is not UTF-8 is read and kept by no record.
    fn entries(&mut self, path: &Path) -> std::io::Result<Vec<(PathBuf, EntryKind)>> {
        let status = Status::of(&std::fs::metadata(path)?);
        let key = path.to_str();
        if let Some(key) = key
            && let Some(recorded) = self.last.get(key)
            && recorded.status == status
        {
            self.read.insert(key.to_owned(), recorded.clone());

            return Ok(recorded.entries.iter().map(|(name, kind)| (path.join(name), *kind)).collect());
        }

        let mut entries = Vec::new();
        let mut names = Some(Vec::new());
        for entry in std::fs::read_dir(path)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let kind = if file_type.is_symlink() {
                EntryKind::Link
            } else if file_type.is_dir() {
                EntryKind::Folder
            } else {
                EntryKind::File
            };
            names = names.and_then(|mut names| {
                names.push((entry.file_name().into_string().ok()?, kind));
                Some(names)
            });
            entries.push((entry.path(), kind));
        }
        if let (Some(key), Some(entries)) = (key, names) {
            self.read.insert(key.to_owned(), ListedFolder { status, entries });
        }

        Ok(entries)
    }

    /// Adds to `found` the real path of each file `root` names in `folder`, a canonical one, and in each folder below it,
    /// links followed, but those `excluded_folders` holds and those of `walked`, whose own walk finds their files. A
    /// link that leads nowhere, or back to one of the folders `above`, holds no file.
    fn named(
        &mut self,
        root: &PatternRoot,
        folder: &Path,
        walked: &[&PathBuf],
        excluded_folders: &ExcludedFolders,
        above: &mut Vec<PathBuf>,
        found: &mut Vec<PathBuf>,
    ) {
        if walked.iter().any(|walked| folder.starts_with(walked)) || above.iter().any(|above| above == folder) {
            return;
        }
        let Ok(entries) = self.entries(folder) else {
            return;
        };
        if excluded_folders.holds_other_checkout(folder, || entries.iter().any(|(path, _)| path.ends_with(".git"))) {
            return;
        }
        above.push(folder.to_path_buf());
        for (path, kind) in entries {
            let (real, is_folder) = match kind {
                EntryKind::Folder => (path.clone(), true),
                EntryKind::File => (path.clone(), false),
                EntryKind::Link => match path.canonicalize() {
                    Ok(real) => (real.clone(), real.is_dir()),
                    Err(_) => continue,
                },
            };
            if is_folder {
                if !excluded_folders.contains(&path) && !excluded_folders.contains(&real) {
                    self.named(root, &real, walked, excluded_folders, above, found);
                }
            } else if path.file_name().and_then(OsStr::to_str).is_some_and(|name| root.name.matches(name)) {
                found.push(real);
            }
        }
        above.pop();
    }

    /// Walks the folder `root`, whose real path is `real_root`, and each folder below it but those `excluded_folders`
    /// holds, links followed, depth first in the order each folder gives its entries, and calls `found` with each file:
    /// its path, its real path, and whether it is a link. A folder a link reaches that is one of the folders above it
    /// is warned about and left out, as a link that loops back would walk forever.
    fn walk(
        &mut self,
        root: &Path,
        real_root: PathBuf,
        excluded_folders: &ExcludedFolders,
        found: &mut impl FnMut(&Path, PathBuf, bool),
    ) {
        // Each linked folder above the folder walked, with its real path, so a file below one names its real path.
        let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
        if real_root != root {
            links.push((root.to_path_buf(), real_root.clone()));
        }
        let mut above = vec![(root.to_path_buf(), real_root)];
        self.walk_below(root, excluded_folders, &mut links, &mut above, found);
    }

    fn walk_below(
        &mut self,
        folder: &Path,
        excluded_folders: &ExcludedFolders,
        links: &mut Vec<(PathBuf, PathBuf)>,
        above: &mut Vec<(PathBuf, PathBuf)>,
        found: &mut impl FnMut(&Path, PathBuf, bool),
    ) {
        let entries = match self.entries(folder) {
            Ok(entries) => entries,
            Err(error) => {
                warn_walk_error(folder, &error);
                return;
            }
        };
        if excluded_folders.holds_other_checkout(folder, || {
            entries.iter().any(|(path, _)| path.file_name().is_some_and(|name| name == ".git"))
        }) {
            return;
        }
        for (path, kind) in entries {
            let Some(is_folder) = followed_is_folder(&path, kind) else {
                continue;
            };
            let is_link = kind == EntryKind::Link;
            let real = real_path(&path, is_link, links);
            if !is_folder {
                found(&path, real, is_link);
                continue;
            }
            if excluded_folders.contains(&path) {
                continue;
            }
            if is_link {
                if let Some((ancestor, _)) = above.iter().find(|(_, above)| *above == real) {
                    warn_link_loop(&path, ancestor);
                    continue;
                }
                links.push((path.clone(), real.clone()));
            }
            above.push((path.clone(), real));
            self.walk_below(&path, excluded_folders, links, above, found);
            above.pop();
            if is_link {
                links.pop();
            }
        }
    }
}

/// Every file a walk of a [`DatabaseConfiguration`]'s roots found, as [`DatabaseLoader::list`] gives them, which
/// [`DatabaseLoader::load_listed`] reads.
#[derive(Debug, Clone, Default)]
pub struct Listing {
    /// The canonical workspace the files are named relative to.
    workspace: PathBuf,
    files: Vec<Listed>,
    folders: ListedFolders,
}

impl Listing {
    /// Each file the walk found, once, whichever root tiers found it.
    #[must_use]
    pub fn files(&self) -> &[Listed] {
        &self.files
    }

    /// Each folder the walk read or kept from the last walk's, which the next walk keeps while its status holds.
    #[must_use]
    pub fn folders(&self) -> &ListedFolders {
        &self.folders
    }

    /// The [`Self::folders`] alone.
    #[must_use]
    pub fn into_folders(self) -> ListedFolders {
        self.folders
    }

    /// Gives each listed file the hash `recorded` gives it, which a record of an earlier run holds for the file while
    /// its metadata matches the record's, so [`DatabaseLoader::load_listed`] takes that hash and reads the file only
    /// when its contents are needed, as git trusts the hash its index holds for a file whose status matches.
    pub fn reuse_source_hashes(&mut self, recorded: impl Fn(&Listed) -> Option<[u8; 16]>) {
        for listed in &mut self.files {
            listed.source_hash = recorded(listed);
        }
    }
}

/// A file a walk found, before any file was read: the path it is named by, its real path, and its metadata, with the
/// specificity of the roots of each tier that found it.
#[derive(Debug, Clone)]
pub struct Listed {
    /// The path the database names the file by: through a linked folder as the walk reached it, and its real path
    /// for a file a glob pattern matches.
    pub path: PathBuf,
    /// The file's real path, with every link resolved.
    pub real: PathBuf,
    /// The file's metadata, its link followed, read before any file was read.
    pub metadata: std::fs::Metadata,
    /// The first tier, in the order paths, includes, patches, whose roots list the file.
    file_type: FileType,
    /// The file's highest specificity in each tier whose roots list it.
    specificities: TierSpecs,
    /// Whether a root names the file itself, which keeps no modification time.
    exact: bool,
    /// The hash of the file's bytes a record of an earlier run holds, which the load takes in place of reading them.
    source_hash: Option<[u8; 16]>,
}

/// Each folder a walk read, by its path as the walk reached it.
pub type ListedFolders = BTreeMap<String, ListedFolder>;

/// A folder a walk read: its status before the walk read it, and the name and kind of each entry it held, in the order
/// the folder gave them.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ListedFolder {
    status: Status,
    entries: Vec<(String, EntryKind)>,
}

impl ListedFolder {
    /// The folder's status before the walk read it.
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The name and kind of each entry the folder held, in the order the folder gave them.
    #[must_use]
    pub fn entries(&self) -> &[(String, EntryKind)] {
        &self.entries
    }
}

/// What an entry of a folder is, as the folder lists it: a link is a link, whatever it points to, so a walk that keeps
/// the entry follows it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum EntryKind {
    Folder,
    File,
    Link,
}

/// A file's or a folder's size, modification time in nanoseconds since the epoch, inode and device, as Git's index keeps
/// them with `core.trustctime=false`.
///
/// A file whose status is unchanged and whose modification time is older than a moment holds the bytes it held then,
/// and a folder the entries. The status change time is never read, since a bind mount doesn't record every write in it.
/// The one case this accepts is the one `git status` accepts: a rewrite of the same size whose modification time is set
/// back by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Status(pub u64, pub i64, pub u64, pub u64);

impl Status {
    /// The status of a file or a folder from its `metadata`.
    #[cfg(unix)]
    #[must_use]
    pub fn of(metadata: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;

        let nanoseconds = |seconds: i64, fraction: i64| seconds.saturating_mul(1_000_000_000).saturating_add(fraction);

        Self(metadata.size(), nanoseconds(metadata.mtime(), metadata.mtime_nsec()), metadata.ino(), metadata.dev())
    }

    #[cfg(not(unix))]
    #[must_use]
    pub fn of(metadata: &std::fs::Metadata) -> Self {
        Self(metadata.len(), 0, 0, 0)
    }

    /// Whether the modification time is older than `marker`. A file modified in the marker's tick may have changed
    /// again since without a change to its status, as Git's racy-clean rule finds, so its bytes are read.
    #[must_use]
    pub fn is_older_than(self, marker: i64) -> bool {
        self.1 < marker
    }
}

fn workspace_relative_string(path: &Path, workspace: &Path) -> String {
    let relative = path.strip_prefix(workspace).unwrap_or(path).to_string_lossy();
    #[cfg(windows)]
    {
        relative.replace('\\', "/")
    }
    #[cfg(not(windows))]
    {
        relative.into_owned()
    }
}

/// Reads the file at `path`, of `size` bytes when its walk read its metadata, or none when it is gone. The file keeps
/// `modified`, the modification time its walk read before the read, which a file a root names by itself has none of.
fn read_listed_file(
    workspace: &Path,
    path: &Path,
    file_type: FileType,
    size: u64,
    modified: Option<std::time::SystemTime>,
) -> Option<Result<File, DatabaseError>> {
    let bytes = match read_of_size(path, size) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => return Some(Err(DatabaseError::io(IOAction::ReadFile, path, error))),
    };

    Some(file_from(workspace, path, file_type, bytes).map(|mut file| {
        file.modified_ns = modified.map(nanos_since_epoch);
        file
    }))
}

/// The bytes of the file at `path`, read into a buffer of `size` bytes, the size its walk read, and grown only when the
/// file grew since. It takes no metadata of its own, as `std::fs::read` takes to size its buffer.
fn read_of_size(path: &Path, size: u64) -> std::io::Result<Vec<u8>> {
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut bytes = vec![0; usize::try_from(size).unwrap_or(usize::MAX - 1) + 1];
    let mut filled = 0;
    loop {
        if filled == bytes.len() {
            bytes.resize(filled * 2, 0);
        }
        match file.read(&mut bytes[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    bytes.truncate(filled);

    Ok(bytes)
}

/// The bytes of the file a listing named at `path`, or none when no file is there any more.
///
/// A file deleted or moved since the listing is not part of the run's tree, as if the run started after the delete.
///
/// # Errors
///
/// Returns a [`DatabaseError::IOError`] naming `path` when a file is there that can't be read.
pub fn read_listed(path: &Path) -> Result<Option<Vec<u8>>, DatabaseError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(DatabaseError::io(IOAction::ReadFile, path, error)),
    }
}

/// The folders a walk of the workspace skips, as [`DatabaseLoader::load`] skips them.
///
/// Each one an `excludes` path names, and each one an `excludes` pattern names before a trailing `/**/*`, `/**` or
/// `/*`. Built once from a [`DatabaseConfiguration`]; cheap to query per folder.
#[derive(Debug, Clone)]
pub struct ExcludedFolders {
    /// The canonical workspace, which a pattern is matched against relative to.
    workspace: PathBuf,
    /// The canonical path of each `excludes` path that exists, as a string, so a plain byte prefix check matches it.
    paths: Vec<String>,
    /// The `excludes` patterns that name a folder's contents, each without its trailing wildcard.
    globs: GlobSet,
    /// The folders that keep each package they hold, even one with its own `.git`, as Composer's source installs leave
    /// it: the `includes` folders and the workspace's `vendor/`, each as the configuration names it and canonical.
    kept: Vec<PathBuf>,
}

impl ExcludedFolders {
    /// Builds the folders a walk skips from a database configuration.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if an exclude glob pattern fails to compile.
    pub fn from_configuration(configuration: &DatabaseConfiguration<'_>) -> Result<Self, DatabaseError> {
        let workspace =
            configuration.workspace.canonicalize().unwrap_or_else(|_| configuration.workspace.to_path_buf());
        let mut paths = Vec::new();
        let mut patterns = Vec::new();
        for exclusion in &configuration.excludes {
            match exclusion {
                Exclusion::Path(path) => {
                    let path = if path.is_absolute() {
                        path.as_ref().to_path_buf()
                    } else {
                        configuration.workspace.join(path.as_ref())
                    };
                    if let Some(path) =
                        path.canonicalize().ok().and_then(|path| path.into_os_string().into_string().ok())
                    {
                        paths.push(path);
                    }
                }
                Exclusion::Pattern(pattern) => {
                    let folder = pattern
                        .strip_suffix("/**/*")
                        .or_else(|| pattern.strip_suffix("/**"))
                        .or_else(|| pattern.strip_suffix("/*"));
                    if let Some(folder) =
                        folder.filter(|folder| !folder.is_empty() && *folder != "*" && *folder != "**")
                    {
                        patterns.push(folder);
                    }
                }
            }
        }
        let globs = build_glob_set(patterns, configuration.glob)?;
        let mut kept = Vec::new();
        let includes = configuration.includes.iter().map(|include| bytes_to_path(include.as_ref()).into_owned());
        for include in includes.chain(std::iter::once(PathBuf::from("vendor"))) {
            let include = if include.is_absolute() { include } else { configuration.workspace.join(include) };
            kept.extend(include.canonicalize().ok());
            kept.push(include);
        }

        Ok(Self { workspace, paths, globs, kept })
    }

    /// Returns `true` if the folder `path` below the workspace holds its own `.git`, so it is another checkout, whose
    /// files are none of the project's. A folder of `vendor/` or of an `includes` folder never is, as it keeps each
    /// package it holds.
    #[must_use]
    pub fn is_nested_checkout(&self, path: &Path) -> bool {
        self.holds_other_checkout(path, || crate::exclusion::holds_own_git(path))
    }

    /// As [`Self::is_nested_checkout`], where `holds_git` tells whether the folder holds a `.git`, which a walk that has
    /// read the folder's entries answers from them, with no read of the disk.
    fn holds_other_checkout(&self, path: &Path, holds_git: impl FnOnce() -> bool) -> bool {
        path != self.workspace && !self.kept.iter().any(|kept| path.starts_with(kept)) && holds_git()
    }

    /// Returns `true` if an `excludes` entry has a walk of the workspace skip the folder `path`, which is canonical,
    /// and everything in it. A folder that holds its own checkout is skipped too, as [`Self::is_nested_checkout`] says.
    #[must_use]
    pub fn contains(&self, path: &Path) -> bool {
        if let Some(path) = path.to_str()
            && self.paths.iter().any(|excluded| {
                path.starts_with(excluded.as_str())
                    && matches!(path.as_bytes().get(excluded.len()), None | Some(&b'/' | &b'\\'))
            })
        {
            return true;
        }

        !self.globs.is_empty()
            && (self.globs.is_match(path) || self.globs.is_match(workspace_relative_string(path, &self.workspace)))
    }
}

/// What a walk of a [`DatabaseConfiguration`] lists, asked of a file another walk found.
///
/// A file is admitted when it has one of the configuration's extensions, no `excludes` entry leaves it out, and no
/// folder it sits in is skipped. A command that reads the files of the walk before it asks this of each, and reads the
/// ones its own walk would have listed.
#[derive(Debug)]
pub struct Admits {
    extensions: HashSet<OsString>,
    globs: GlobSet,
    excluded: ExcludedFolders,
}

impl Admits {
    /// What the walk of `configuration` lists.
    ///
    /// # Errors
    ///
    /// Returns a [`DatabaseError`] if an `excludes` glob pattern is invalid.
    pub fn new(configuration: &DatabaseConfiguration<'_>) -> Result<Self, DatabaseError> {
        let extensions =
            configuration.extensions.iter().map(|extension| bytes_to_os_str(extension.as_ref()).into_owned()).collect();
        let patterns = configuration.excludes.iter().filter_map(|exclusion| match exclusion {
            Exclusion::Pattern(pattern) => Some(pattern.as_ref()),
            Exclusion::Path(_) => None,
        });

        Ok(Self {
            extensions,
            globs: build_glob_set(patterns, configuration.glob)?,
            excluded: ExcludedFolders::from_configuration(configuration)?,
        })
    }

    /// Whether the walk lists the file at `path`, as the walk reaches it.
    #[must_use]
    pub fn admits(&self, path: &Path) -> bool {
        if !path.extension().is_some_and(|extension| self.extensions.contains(extension)) {
            return false;
        }

        if !self.globs.is_empty()
            && (self.globs.is_match(path)
                || self.globs.is_match(workspace_relative_string(path, &self.excluded.workspace)))
        {
            return false;
        }

        !path.ancestors().any(|folder| self.excluded.contains(folder))
    }
}

/// Warns that the link at `path` reaches `ancestor`, a folder above it, which a walk leaves out, as it would walk forever.
fn warn_link_loop(path: &Path, ancestor: &Path) {
    tracing::warn!("Skipping symlink loop at `{}`: link cycles back to `{}`.", path.display(), ancestor.display());
}

fn warn_walk_error(path: &Path, error: &std::io::Error) {
    let path = path.display();
    tracing::warn!("Failed to walk `{path}`: IO error for operation on {path}: {error}. Entry will be skipped.");
}

fn bump_spec(slot: &mut Option<usize>, s: usize) {
    *slot = Some(slot.map_or(s, |e| e.max(s)));
}

/// The package name in the standard library's `composer.json`.
pub const STANDARD_LIBRARY_PACKAGE: &str = "heyjordanparker/php-sharp-composer";

/// What each directory already looked up gives the files in it, so each one is worked out once.
#[derive(Debug, Default)]
pub struct Manifests {
    /// The nearest `composer.json` of each directory.
    nearest: HashMap<PathBuf, Option<Arc<Manifest>>>,
    /// What the nearest `composer.json` of each directory says about the namespace of the files in it.
    namespaces: HashMap<PathBuf, Option<FolderNamespace>>,
}

/// What a file's nearest `composer.json` says about it.
#[derive(Debug, Default)]
pub struct Manifest {
    /// The folder that holds it.
    directory: PathBuf,
    /// The package it names.
    name: Option<String>,
    /// Whether it names the standard library's package.
    is_standard_library: bool,
    /// Whether its package is an application: it does not say `"type": "library"`, and it is not the standard library.
    is_application: bool,
    /// Its PSR-4 folders, `autoload`'s and `autoload-dev`'s.
    folders: Vec<Psr4Folder>,
    /// The packages its project installs.
    packages: Vec<InstalledPackage>,
    /// The dev-only packages of its project, as each production file under it takes them, built from its first one.
    dev_packages: OnceLock<Arc<[DevPackage]>>,
}

/// A package a project installs: its name, as `acme/format`, the folder Composer installs it in, from the folder of
/// the project's `composer.json`, under its `config.vendor-dir`, and whether it is dev-only, one a production install
/// leaves out.
#[derive(Debug)]
struct InstalledPackage {
    name: String,
    folder: PathBuf,
    is_dev: bool,
    features: Vec<Box<str>>,
}

impl Manifest {
    /// The folder Composer installs each package of its project in, as `/app/vendor/acme/format`.
    pub fn package_folders(&self) -> impl Iterator<Item = PathBuf> {
        self.packages.iter().map(|package| self.directory.join(&package.folder))
    }

    /// The package it names, as `acme/format`.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Whether its package is an application, whose `composer.json` does not say `"type": "library"`, so
    /// leaving the type out turns none of spec section 5's strict rules off. The standard library is a library
    /// whatever type Composer needs it to give.
    #[must_use]
    pub fn is_application(&self) -> bool {
        self.is_application
    }

    /// The path of the `composer.json` itself.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.directory.join("composer.json")
    }

    /// The folders its PSR-4 map, `autoload`'s and `autoload-dev`'s, gives the dot-separated `namespace`, as Composer
    /// resolves it: each folder mapped for a prefix of the namespace, the folder joined with the namespace's remaining
    /// parts, the longest prefix first.
    #[must_use]
    pub fn namespace_folders(&self, namespace: &str) -> Vec<PathBuf> {
        let parts: Vec<&str> = namespace.split('.').filter(|part| !part.is_empty()).collect();
        let mut folders: Vec<(usize, PathBuf)> = Vec::new();
        for folder in &self.folders {
            let prefix: Vec<&str> = folder.namespace.split('.').filter(|part| !part.is_empty()).collect();
            if parts.starts_with(&prefix) {
                let mut directory = folder.directory.clone();
                directory.extend(&parts[prefix.len()..]);
                folders.push((prefix.len(), directory));
            }
        }
        folders.sort_by_key(|(length, _)| std::cmp::Reverse(*length));

        folders.into_iter().map(|(_, directory)| directory).collect()
    }

    /// The namespace of each PSR-4 folder `autoload` maps, dot-separated, in the order `composer.json` writes them.
    pub fn namespaces(&self) -> impl Iterator<Item = &str> {
        self.folders.iter().filter(|folder| !folder.is_test).map(|folder| folder.namespace.as_str())
    }
}

/// A PSR-4 folder, the namespace it holds, dot-separated, and whether `autoload-dev` maps it.
#[derive(Debug)]
struct Psr4Folder {
    namespace: String,
    directory: PathBuf,
    is_test: bool,
}

/// Marks a `.sharp` file a caller makes itself, as the loader marks each one it reads, so a file converted into PHP#
/// in memory is checked as the same file on disk would be.
pub fn mark_sharp_file(file: &mut File, workspace: &Path) {
    mark_package(file, workspace, &mut Manifests::default());
}

/// Marks a `.sharp` file from its nearest `composer.json`: whether it is a PHP# source of the standard library, which
/// names the standard library's package, vendored or in the package's own repository, whether it is a project's, and
/// what its PSR-4 folders say about its namespace, from the folder that holds it most closely. A file with no
/// `composer.json` above it is a project's, and one installed in `vendor/` never is, since its project is the one that
/// installs it.
pub(crate) fn mark_package(file: &mut File, workspace: &Path, manifests: &mut Manifests) {
    if !is_sharp_name(&file.name) {
        return;
    }

    let path = file.path.clone().unwrap_or_else(|| workspace.join(bytes_to_path(&file.name)));
    let manifest = path.parent().and_then(|directory| nearest_manifest(directory, manifests));
    file.is_application =
        file.file_type != FileType::Vendored && manifest.as_ref().is_none_or(|manifest| manifest.is_application);
    let Some(manifest) = manifest else {
        return;
    };

    file.is_standard_library = manifest.is_standard_library;
    if file.is_standard_library {
        file.id = FileId::new(&File::logical_name(&manifest.directory, &path));
    }
    file.folder_namespace = path.parent().and_then(|directory| {
        if let Some(namespace) = manifests.namespaces.get(directory) {
            return namespace.clone();
        }

        let namespace = folder_namespace(&manifest, directory);
        manifests.namespaces.insert(directory.to_path_buf(), namespace.clone());

        namespace
    });
    if file.file_type == FileType::Vendored || file.folder_namespace == Some(FolderNamespace::Test) {
        return;
    }

    let dev_packages = manifest.dev_packages.get_or_init(|| {
        let depth = path.strip_prefix(&manifest.directory).map_or(0, |relative| relative.components().count());
        let Some(package_root) = bytes_to_path(&file.name).ancestors().nth(depth).map(Path::to_path_buf) else {
            return Arc::default();
        };

        manifest
            .packages
            .iter()
            .filter(|package| package.is_dev)
            .map(|package| DevPackage {
                name: package.name.as_str().into(),
                folder: folder_name(&package_root.join(&package.folder)),
                features: package.features.clone(),
            })
            .collect()
    });
    file.dev_packages = Arc::clone(dev_packages);
}

/// What the PSR-4 folder of `manifest` that holds `directory` most closely says about the namespace of its files.
fn folder_namespace(manifest: &Manifest, directory: &Path) -> Option<FolderNamespace> {
    manifest
        .folders
        .iter()
        .filter_map(|folder| Some((folder, directory.strip_prefix(&folder.directory).ok()?)))
        .min_by_key(|(_, relative)| relative.components().count())
        .map(|(folder, relative)| {
            if folder.is_test {
                return FolderNamespace::Test;
            }

            let parts = std::iter::once(folder.namespace.clone())
                .filter(|namespace| !namespace.is_empty())
                .chain(relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()));

            FolderNamespace::Namespace(parts.collect::<Vec<_>>().join(".").into_boxed_str())
        })
}

/// The name of `folder`, a folder below the workspace, as a file's name starts with it: its parts, each followed by
/// `/`, as `vendor/phpunit/phpunit/`.
fn folder_name(folder: &Path) -> Box<[u8]> {
    let mut name = Vec::new();
    for part in folder.components() {
        if let Component::Normal(part) = part {
            name.extend_from_slice(part.as_encoded_bytes());
            name.push(b'/');
        }
    }

    name.into_boxed_slice()
}

/// The facts of the nearest `composer.json` at or above `directory`, each directory's looked up once in `manifests`.
/// `None` when no folder above it holds one.
pub fn nearest_manifest(directory: &Path, manifests: &mut Manifests) -> Option<Arc<Manifest>> {
    if let Some(manifest) = manifests.nearest.get(directory) {
        return manifest.clone();
    }

    let sharp_toml = crate::project::read_sharp_toml(directory).unwrap_or_else(|error| {
        tracing::warn!(
            "Failed to read `{}`: {error}. Its files are a project's, not the standard library.",
            directory.join(crate::project::FILE).display()
        );

        Some(serde_json::Value::Null)
    });
    if let Some(package) = sharp_toml {
        let manifest = Some(Arc::new(read_manifest(directory, &package)));
        manifests.nearest.insert(directory.to_path_buf(), manifest.clone());

        return manifest;
    }

    let path = directory.join("composer.json");
    let manifest = match std::fs::read(&path) {
        Ok(contents) => match serde_json::from_slice::<serde_json::Value>(&contents) {
            Ok(package) => Some(Arc::new(read_manifest(directory, &package))),
            Err(error) => {
                tracing::warn!(
                    "Failed to parse `{}`: {error}. Its files are a project's, not the standard library.",
                    path.display()
                );

                Some(Arc::new(read_manifest(directory, &serde_json::Value::Null)))
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            directory.parent().and_then(|parent| nearest_manifest(parent, manifests))
        }
        Err(error) => {
            tracing::warn!(
                "Failed to read `{}`: {error}. Its files are a project's, not the standard library.",
                path.display()
            );

            Some(Arc::new(read_manifest(directory, &serde_json::Value::Null)))
        }
    };

    manifests.nearest.insert(directory.to_path_buf(), manifest.clone());

    manifest
}

/// The facts of the `composer.json` in `directory`, as `mago init` reads its PSR-4 folders.
fn read_manifest(directory: &Path, package: &serde_json::Value) -> Manifest {
    let mut folders = Vec::new();
    for (section, is_test) in [("autoload", false), ("autoload-dev", true)] {
        let Some(map) = package.get(section).and_then(|autoload| autoload.get("psr-4")).and_then(|map| map.as_object())
        else {
            continue;
        };

        for (prefix, directories) in map {
            let namespace = prefix.trim_matches('\\').replace('\\', ".");
            let directories = match directories {
                serde_json::Value::String(path) => vec![path.as_str()],
                serde_json::Value::Array(paths) => paths.iter().filter_map(serde_json::Value::as_str).collect(),
                _ => Vec::new(),
            };
            for path in directories {
                folders.push(Psr4Folder { namespace: namespace.clone(), directory: directory.join(path), is_test });
            }
        }
    }

    let name = package.get("name").and_then(serde_json::Value::as_str);
    let is_standard_library = name == Some(STANDARD_LIBRARY_PACKAGE);
    let vendor =
        Path::new(package.pointer("/config/vendor-dir").and_then(serde_json::Value::as_str).unwrap_or("vendor"));

    Manifest {
        directory: directory.to_path_buf(),
        name: name.map(str::to_owned),
        is_standard_library,
        is_application: !is_standard_library
            && package.get("type").and_then(serde_json::Value::as_str) != Some("library"),
        folders,
        packages: match features_of_locked_packages(directory) {
            Some(locked) => {
                locked.into_iter().map(|(name, features)| (name, !features.is_empty(), features)).collect::<Vec<_>>()
            }
            None => installed_packages(directory, package)
                .into_iter()
                .map(|(name, is_dev)| (name, is_dev, Vec::new()))
                .collect(),
        }
        .into_iter()
        .map(|(name, is_dev, features)| InstalledPackage { folder: vendor.join(&name), name, is_dev, features })
        .collect(),
        dev_packages: OnceLock::new(),
    }
}

/// The vendor folder of the project whose `composer.json` is in `directory`: its `config.vendor-dir`, or `vendor`.
#[must_use]
pub fn vendor_folder(directory: &Path) -> PathBuf {
    let package = crate::project::read_sharp_toml(directory).ok().flatten().or_else(|| {
        let manifest = std::fs::read(directory.join("composer.json")).ok();
        manifest.and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    });
    let vendor = package
        .as_ref()
        .and_then(|package| package.pointer("/config/vendor-dir"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("vendor");

    directory.join(vendor)
}

/// The folder of each package in the vendor folder `vendor` that holds no PHP# sources a compile reads.
///
/// Those are the packages `vendor/composer/installed.json` lists that are neither the standard library nor require
/// it, each in the folder its `install-path` gives. None when that file is missing, or lists no `install-path`.
#[must_use]
pub fn plain_php_package_folders(vendor: &Path) -> Vec<PathBuf> {
    let composer = vendor.join("composer");
    let Some(installed) = std::fs::read(composer.join("installed.json"))
        .ok()
        .and_then(|contents| serde_json::from_slice::<serde_json::Value>(&contents).ok())
    else {
        return Vec::new();
    };

    installed
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|package| {
            package.get("name").and_then(serde_json::Value::as_str) != Some(STANDARD_LIBRARY_PACKAGE)
                && package.get("require").and_then(|require| require.get(STANDARD_LIBRARY_PACKAGE)).is_none()
        })
        .filter_map(|package| Some(composer.join(package.get("install-path")?.as_str()?)))
        .collect()
}

/// Each package the `sharp.lock` of the `sharp.toml` project in `directory` locks, with the features that alone list it,
/// which `sharp publish` leaves out. `None` for any other folder.
fn features_of_locked_packages(directory: &Path) -> Option<Vec<(String, Vec<Box<str>>)>> {
    if !directory.join(crate::project::FILE).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(directory.join(crate::project::LOCK)).ok()?;
    let lock = sharp_yaml::read(&text)
        .map_err(|error| error.to_string())
        .and_then(|read| serde_json::to_value(read).map_err(|error| error.to_string()))
        .inspect_err(|error| {
            tracing::warn!("Failed to parse `{}`: {error}.", directory.join(crate::project::LOCK).display())
        })
        .ok()?;

    let packages = lock.get("packages")?.as_array()?;
    Some(
        packages
            .iter()
            .filter_map(|package| {
                let features = package.get("features").and_then(serde_json::Value::as_array).into_iter().flatten();

                Some((
                    package.get("composer")?.as_str()?.to_owned(),
                    features.filter_map(serde_json::Value::as_str).map(Box::from).collect(),
                ))
            })
            .collect(),
    )
}

/// The name of each package the `composer.json` `package` in `directory` installs, and whether it is dev-only: those its
/// `composer.lock` lists under `packages`, and under `packages-dev` the dev-only ones, a package another dev-only
/// package requires among them, or, with no `composer.lock` it can read, those it lists under `require` and
/// `require-dev`, PHP and its extensions left out.
fn installed_packages(directory: &Path, package: &serde_json::Value) -> Vec<(String, bool)> {
    let lock = std::fs::read(directory.join("composer.lock"))
        .ok()
        .and_then(|contents| serde_json::from_slice::<serde_json::Value>(&contents).ok());
    if let Some(lock) = lock {
        return [("packages", false), ("packages-dev", true)]
            .into_iter()
            .flat_map(|(section, is_dev)| {
                lock.get(section)
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(move |locked| Some((locked.get("name")?.as_str()?.to_owned(), is_dev)))
            })
            .collect();
    }

    [("require", false), ("require-dev", true)]
        .into_iter()
        .flat_map(|(section, is_dev)| {
            package
                .get(section)
                .and_then(serde_json::Value::as_object)
                .into_iter()
                .flat_map(serde_json::Map::keys)
                .filter(|name| name.contains('/'))
                .map(move |name| (name.clone(), is_dev))
        })
        .collect()
}

/// Picks the final [`FileType`] for a file that matched configured base paths in one or
/// more tiers.
///
/// Each argument carries the maximum specificity of any matching base path in that tier, or
/// `None` if no base path in that tier matched. Vendored wins over Host at equal-or-more
/// specificity; Host wins only when strictly more specific. Patch beats Vendored
/// unconditionally; Patch beats Host only when strictly more specific. When nothing matches
/// the result is `Host`.
pub(crate) fn resolve_file_type(
    host_spec: Option<usize>,
    vendored_spec: Option<usize>,
    patch_spec: Option<usize>,
) -> FileType {
    let mut decision: Option<(FileType, usize)> = host_spec.map(|s| (FileType::Host, s));

    if let Some(v) = vendored_spec {
        decision = match decision {
            Some((FileType::Host, h)) if v < h => decision,
            _ => Some((FileType::Vendored, v)),
        };
    }

    if let Some(p) = patch_spec {
        decision = match decision {
            Some((FileType::Host | FileType::Patch, e)) if p <= e => decision,
            _ => Some((FileType::Patch, p)),
        };
    }

    decision.map(|(ft, _)| ft).unwrap_or(FileType::Host)
}

/// Calculates how specific a configured base path or glob pattern is for conflict resolution.
///
/// Examples:
///
/// - "src/b.php" matching src/b.php: ~2000 (exact file, 2 components)
/// - "src/" matching src/b.php: ~100 (directory, 1 component)
/// - "src" matching src/b.php: ~100 (directory, 1 component)
pub(crate) fn calculate_pattern_specificity(pattern: &[u8]) -> usize {
    let pattern_path = bytes_to_path(pattern);

    let component_count = pattern_path.components().count();
    let is_glob =
        pattern.contains(&b'*') || pattern.contains(&b'?') || pattern.contains(&b'[') || pattern.contains(&b'{');

    if is_glob {
        let non_wildcard_components = pattern_path
            .components()
            .filter(|c| {
                let s = c.as_os_str().to_string_lossy();
                !s.contains('*') && !s.contains('?') && !s.contains('[') && !s.contains('{')
            })
            .count();
        non_wildcard_components * 10
    } else if pattern_path.is_file()
        || pattern_path.extension().is_some()
        || pattern.rsplit(|&b| b == b'.').next().is_some_and(|ext| ext.eq_ignore_ascii_case(b"php"))
    {
        component_count * 1000
    } else {
        component_count * 100
    }
}

#[cfg(test)]
mod resolution_tests {
    use super::*;

    #[test]
    fn defaults_to_host_when_nothing_matches() {
        assert_eq!(resolve_file_type(None, None, None), FileType::Host);
    }

    #[test]
    fn host_only_match_yields_host() {
        assert_eq!(resolve_file_type(Some(100), None, None), FileType::Host);
    }

    #[test]
    fn vendored_only_match_yields_vendored() {
        assert_eq!(resolve_file_type(None, Some(100), None), FileType::Vendored);
    }

    #[test]
    fn patch_only_match_yields_patch() {
        assert_eq!(resolve_file_type(None, None, Some(100)), FileType::Patch);
    }

    #[test]
    fn vendored_beats_host_at_equal_specificity() {
        assert_eq!(resolve_file_type(Some(100), Some(100), None), FileType::Vendored);
    }

    #[test]
    fn vendored_beats_host_when_more_specific() {
        assert_eq!(resolve_file_type(Some(100), Some(2000), None), FileType::Vendored);
    }

    #[test]
    fn host_beats_vendored_only_when_strictly_more_specific() {
        assert_eq!(resolve_file_type(Some(2000), Some(100), None), FileType::Host);
    }

    #[test]
    fn patch_beats_vendored_unconditionally() {
        assert_eq!(resolve_file_type(None, Some(2000), Some(100)), FileType::Patch);
    }

    #[test]
    fn host_beats_patch_at_equal_specificity() {
        assert_eq!(resolve_file_type(Some(100), None, Some(100)), FileType::Host);
    }

    #[test]
    fn patch_beats_host_when_strictly_more_specific() {
        assert_eq!(resolve_file_type(Some(100), None, Some(2000)), FileType::Patch);
    }

    #[test]
    fn patch_beats_host_that_won_over_vendored() {
        assert_eq!(resolve_file_type(Some(100), Some(2000), Some(50)), FileType::Patch);
    }

    #[test]
    fn exact_file_path_beats_directory_at_same_component_count() {
        assert!(calculate_pattern_specificity(b"src/foo.php") > calculate_pattern_specificity(b"src/foo"));
    }

    #[test]
    fn directory_beats_glob_at_same_non_wildcard_count() {
        assert!(calculate_pattern_specificity(b"src/") > calculate_pattern_specificity(b"src/**/*.php"));
    }

    #[test]
    fn deeper_path_beats_shallower_at_same_kind() {
        assert!(calculate_pattern_specificity(b"src/inner/") > calculate_pattern_specificity(b"src/"));
    }

    #[test]
    fn extensionless_phpish_pattern_treated_as_file() {
        assert_eq!(calculate_pattern_specificity(b"src/foo.PHP"), calculate_pattern_specificity(b"src/foo.php"),);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::DatabaseReader;
    use crate::GlobSettings;
    use std::borrow::Cow;
    use tempfile::TempDir;

    fn create_test_config(temp_dir: &TempDir, paths: Vec<&str>, includes: Vec<&str>) -> DatabaseConfiguration<'static> {
        create_test_config_with_patches(temp_dir, paths, includes, vec![])
    }

    fn create_test_config_with_patches(
        temp_dir: &TempDir,
        paths: Vec<&str>,
        includes: Vec<&str>,
        patches: Vec<&str>,
    ) -> DatabaseConfiguration<'static> {
        // Normalize path separators to platform-specific separators
        let normalize = |s: &str| s.replace('/', std::path::MAIN_SEPARATOR_STR);

        DatabaseConfiguration {
            workspace: Cow::Owned(temp_dir.path().to_path_buf()),
            paths: paths.into_iter().map(|s| Cow::Owned(normalize(s).into_bytes())).collect(),
            includes: includes.into_iter().map(|s| Cow::Owned(normalize(s).into_bytes())).collect(),
            patches: patches.into_iter().map(|s| Cow::Owned(normalize(s).into_bytes())).collect(),
            excludes: vec![],
            extensions: vec![Cow::Borrowed(b"php")],
            glob: GlobSettings::default(),
        }
    }

    /// Returns the file's logical name as a lossy UTF-8 string for assertion matching.
    fn name_str(name: &[u8]) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(name)
    }

    fn create_test_file(temp_dir: &TempDir, relative_path: &str, content: &str) {
        let file_path = temp_dir.path().join(relative_path);
        if let Some(parent) = file_path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(file_path, content).unwrap();
    }

    /// A pattern over the whole project finds what it finds alone, each file once, beside a folder root's walk of a part
    /// of it, a linked file and folder included, and keeps the folders it read for the next listing.
    #[cfg(unix)]
    #[test]
    fn a_pattern_over_the_project_lists_each_file_once_beside_the_folder_roots() {
        let temp_dir = TempDir::new().unwrap();
        for path in ["app/a.php", "app/Deep/b.php", "app/c.txt", "public/index.php", "other/d.php", "e.php"] {
            create_test_file(&temp_dir, path, "<?php");
        }
        create_test_file(&temp_dir, "node_modules/left/f.php", "<?php");
        let workspace = temp_dir.path().canonicalize().unwrap();
        std::os::unix::fs::symlink(workspace.join("other"), workspace.join("app/Linked")).unwrap();
        std::os::unix::fs::symlink(workspace.join("public"), workspace.join("public/again")).unwrap();
        std::os::unix::fs::symlink(workspace.join("gone.php"), workspace.join("public/gone.php")).unwrap();
        let mut config = create_test_config(&temp_dir, vec!["app"], vec!["**/*.php"]);
        config.excludes = vec![Exclusion::Pattern(Cow::Borrowed("**/node_modules/**"))];

        let listing = DatabaseLoader::new(config).list(&ListedFolders::default()).unwrap();
        let mut listed: Vec<(String, FileType)> = listing
            .files()
            .iter()
            .map(|file| (workspace_relative_string(&file.path, &workspace), file.file_type))
            .collect();
        listed.sort();

        let expected = [
            ("app/Deep/b.php", FileType::Host),
            ("app/Linked/d.php", FileType::Host),
            ("app/a.php", FileType::Host),
            ("e.php", FileType::Vendored),
            ("other/d.php", FileType::Vendored),
            ("public/index.php", FileType::Vendored),
        ];
        assert_eq!(listed, expected.map(|(path, file_type)| (path.to_owned(), file_type)));
        assert!(listing.folders().contains_key(workspace.join("public").to_str().unwrap()));
    }

    #[test]
    fn test_exact_file_vs_directory() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/b.php", "<?php");
        create_test_file(&temp_dir, "src/a.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/b.php"], vec!["src/"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let b_file = db.files().find(|f| name_str(&f.name).contains("b.php")).unwrap();
        assert_eq!(b_file.file_type, FileType::Host, "src/b.php should be Host (exact file beats directory)");

        let a_file = db.files().find(|f| name_str(&f.name).contains("a.php")).unwrap();
        assert_eq!(a_file.file_type, FileType::Vendored, "src/a.php should be Vendored");
    }

    #[test]
    fn test_deeper_vs_shallower_directory() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/foo/bar.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/foo/"], vec!["src/"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("bar.php")).unwrap();
        assert_eq!(file.file_type, FileType::Host, "Deeper directory pattern should win");
    }

    #[test]
    fn test_exact_file_vs_glob() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/b.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/b.php"], vec!["src/*.php"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("b.php")).unwrap();
        assert_eq!(file.file_type, FileType::Host, "Exact file should beat glob pattern");
    }

    #[test]
    fn test_equal_specificity_includes_wins() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/a.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/"], vec!["src/"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("a.php")).unwrap();
        assert_eq!(file.file_type, FileType::Vendored, "Equal specificity: includes should win");
    }

    #[test]
    fn test_complex_scenario_from_bug_report() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/a.php", "<?php");
        create_test_file(&temp_dir, "src/b.php", "<?php");
        create_test_file(&temp_dir, "src/c/d.php", "<?php");
        create_test_file(&temp_dir, "src/c/e.php", "<?php");
        create_test_file(&temp_dir, "vendor/lib1.php", "<?php");
        create_test_file(&temp_dir, "vendor/lib2.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/b.php"], vec!["vendor", "src/c", "src/"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let b_file = db
            .files()
            .find(|f| name_str(&f.name).contains("src/b.php") || name_str(&f.name).ends_with("b.php"))
            .unwrap();
        assert_eq!(b_file.file_type, FileType::Host, "src/b.php should be Host in bug scenario");

        let d_file = db.files().find(|f| name_str(&f.name).contains("d.php")).unwrap();
        assert_eq!(d_file.file_type, FileType::Vendored, "src/c/d.php should be Vendored");

        let lib_file = db.files().find(|f| name_str(&f.name).contains("lib1.php")).unwrap();
        assert_eq!(lib_file.file_type, FileType::Vendored, "vendor/lib1.php should be Vendored");
    }

    #[test]
    fn test_files_only_in_paths() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/a.php", "<?php");

        let config = create_test_config(&temp_dir, vec!["src/"], vec![]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("a.php")).unwrap();
        assert_eq!(file.file_type, FileType::Host, "File only in paths should be Host");
    }

    #[test]
    fn test_files_only_in_includes() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "vendor/lib.php", "<?php");

        let config = create_test_config(&temp_dir, vec![], vec!["vendor/"]);
        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("lib.php")).unwrap();
        assert_eq!(file.file_type, FileType::Vendored, "File only in includes should be Vendored");
    }

    #[test]
    fn test_stdin_override_replaces_file_content() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/foo.php", "<?php\n// on disk");

        let config = create_test_config(&temp_dir, vec!["src/"], vec![]);
        let loader = DatabaseLoader::new(config).with_stdin_override("src/foo.php", b"<?php\n// from stdin".to_vec());
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("foo.php")).unwrap();
        assert_eq!(file.contents(), b"<?php\n// from stdin", "stdin override content should be used instead of disk");
    }

    #[test]
    fn test_glob_excludes_match_workspace_relative_paths() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "src/Absences/Foo/Foo.php", "<?php");
        create_test_file(&temp_dir, "src/Absences/Test/Faker/Provider/AbsencesProvider.php", "<?php");
        create_test_file(&temp_dir, "src/Calendar/Test/Helper.php", "<?php");

        let mut config = create_test_config(&temp_dir, vec!["src"], vec![]);
        config.excludes = vec![Exclusion::Pattern(Cow::Borrowed("src/*/Test/**"))];

        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let names: Vec<String> = db.files().map(|f| name_str(&f.name).into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with("src/Absences/Foo/Foo.php")), "non-Test file should be loaded");
        assert!(
            !names.iter().any(|n| n.contains("src/Absences/Test/")),
            "files under src/*/Test/** should be excluded, got {names:?}"
        );
        assert!(
            !names.iter().any(|n| n.contains("src/Calendar/Test/")),
            "files under src/*/Test/** should be excluded, got {names:?}"
        );
    }

    #[test]
    fn test_glob_excludes_match_legacy_absolute_prefix_patterns() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "packages/foo/src/main.php", "<?php");
        create_test_file(&temp_dir, "packages/foo/vendor/lib.php", "<?php");

        let mut config = create_test_config(&temp_dir, vec!["packages"], vec![]);
        config.excludes = vec![Exclusion::Pattern(Cow::Borrowed("*/packages/**/vendor/*"))];

        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let names: Vec<String> = db.files().map(|f| name_str(&f.name).into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with("packages/foo/src/main.php")));
        assert!(
            !names.iter().any(|n| n.contains("/vendor/")),
            "legacy `*/packages/**/vendor/*` style should still exclude vendor files, got {names:?}"
        );
    }

    #[test]
    fn test_glob_dir_prune_skips_relative_directories() {
        let temp_dir = TempDir::new().unwrap();

        create_test_file(&temp_dir, "vendor/slevomat/coding-standard/main.php", "<?php");
        create_test_file(&temp_dir, "vendor/slevomat/coding-standard/tests/Sniffs/Foo.php", "<?php");
        create_test_file(&temp_dir, "vendor/another/lib.php", "<?php");

        let mut config = create_test_config(&temp_dir, vec![], vec!["vendor"]);
        config.excludes = vec![Exclusion::Pattern(Cow::Borrowed("vendor/**/tests/**"))];

        let loader = DatabaseLoader::new(config);
        let db = loader.load().unwrap();

        let names: Vec<String> = db.files().map(|f| name_str(&f.name).into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with("vendor/slevomat/coding-standard/main.php")));
        assert!(names.iter().any(|n| n.ends_with("vendor/another/lib.php")));
        assert!(
            !names.iter().any(|n| n.contains("/tests/")),
            "files under vendor/**/tests/** should be pruned, got {names:?}"
        );
    }

    #[test]
    fn test_stdin_override_adds_file_when_not_on_disk() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/.gitkeep", "");

        let config = create_test_config(&temp_dir, vec!["src/"], vec![]);
        let loader =
            DatabaseLoader::new(config).with_stdin_override("src/unsaved.php", b"<?php\n// unsaved buffer".to_vec());
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("unsaved.php")).unwrap();
        assert_eq!(file.file_type, FileType::Host);
        assert_eq!(file.contents(), b"<?php\n// unsaved buffer");
    }

    #[test]
    fn test_stdin_override_accepts_non_utf8_content() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/.gitkeep", "");

        let config = create_test_config(&temp_dir, vec!["src/"], vec![]);
        // PHP identifiers are binary-safe, so a buffer piped in via `--stdin-input` may not
        // be valid UTF-8. The loaded file must carry those bytes through verbatim.
        let content = b"<?php\n\nfunction f\xC9\xFF(): void {}\n".to_vec();
        assert!(std::str::from_utf8(&content).is_err(), "test buffer must contain non-UTF-8 bytes");

        let loader = DatabaseLoader::new(config).with_stdin_override("src/buffer.php", content.clone());
        let db = loader.load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).contains("buffer.php")).unwrap();
        assert_eq!(file.contents(), content.as_slice());
    }

    #[cfg(unix)]
    #[test]
    fn test_symlinked_file_under_include_is_loaded() {
        let temp_dir = TempDir::new().unwrap();
        let external = TempDir::new().unwrap();

        create_test_file(&external, "Bar.php", "<?php class Bar {}\n");
        std::fs::create_dir_all(temp_dir.path().join("vendor")).unwrap();
        std::os::unix::fs::symlink(external.path().join("Bar.php"), temp_dir.path().join("vendor/Bar.php")).unwrap();

        let config = create_test_config(&temp_dir, vec![], vec!["vendor/"]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let bar = db.files().find(|f| name_str(&f.name).contains("Bar.php"));
        assert!(bar.is_some(), "symlinked Bar.php should be loaded via include = ['vendor/']");
    }

    #[cfg(unix)]
    #[test]
    fn test_symlinked_directory_under_include_is_descended() {
        let temp_dir = TempDir::new().unwrap();
        let external = TempDir::new().unwrap();

        create_test_file(&external, "src/Foo.php", "<?php class Foo {}\n");
        create_test_file(&external, "src/Bar.php", "<?php class Bar {}\n");

        std::fs::create_dir_all(temp_dir.path().join("vendor")).unwrap();
        std::os::unix::fs::symlink(external.path(), temp_dir.path().join("vendor/example-package")).unwrap();

        let config = create_test_config(&temp_dir, vec![], vec!["vendor/"]);
        let db = DatabaseLoader::new(config).load().unwrap();

        assert!(db.files().any(|f| name_str(&f.name).contains("Foo.php")), "Foo.php inside symlinked dir not found");
        assert!(db.files().any(|f| name_str(&f.name).contains("Bar.php")), "Bar.php inside symlinked dir not found");
    }

    #[cfg(unix)]
    #[test]
    fn test_symlink_cycle_is_warned_and_skipped() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/Real.php", "<?php class Real {}\n");
        std::os::unix::fs::symlink(temp_dir.path().join("src"), temp_dir.path().join("src/loop")).unwrap();

        let config = create_test_config(&temp_dir, vec![], vec!["src/"]);
        let db = DatabaseLoader::new(config).load().expect("symlink cycle should not abort the load");

        assert!(
            db.files().any(|f| name_str(&f.name).contains("Real.php")),
            "Real.php still reachable despite the loop"
        );
    }

    #[test]
    fn test_exact_extensionless_file_is_loaded() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "bin/console", "<?php\n// entrypoint");

        // `bin/console` has no extension, so it would be filtered out when discovered by
        // walking a directory. Naming it exactly must bypass the extension requirement.
        let config = create_test_config(&temp_dir, vec!["bin/console"], vec![]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let file = db.files().find(|f| name_str(&f.name).ends_with("bin/console")).unwrap();
        assert_eq!(file.file_type, FileType::Host);
        assert_eq!(file.contents(), b"<?php\n// entrypoint");
    }

    #[test]
    fn test_extensionless_file_in_directory_is_skipped() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "bin/console", "<?php");
        create_test_file(&temp_dir, "bin/run.php", "<?php");

        // Walking the directory must still honor the extension filter: only `run.php` loads.
        let config = create_test_config(&temp_dir, vec!["bin"], vec![]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let names: Vec<String> = db.files().map(|f| name_str(&f.name).into_owned()).collect();
        assert!(names.iter().any(|n| n.ends_with("bin/run.php")), "run.php should be loaded, got {names:?}");
        assert!(!names.iter().any(|n| n.ends_with("bin/console")), "extensionless console should be skipped");
    }

    /// A folder that two tiers' roots both hold, here `vendor/` through the workspace root and through `includes`,
    /// with the package linked in as `composer` installs a path repository, is listed once, so the load reads each of
    /// its files once, and the file still takes the tier the more specific root gives it.
    #[cfg(unix)]
    #[test]
    fn a_file_two_tiers_list_is_read_once() {
        let temp_dir = TempDir::new().unwrap();
        let package = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/App.php", "<?php class App {}\n");
        create_test_file(&package, "src/Library.php", "<?php class Library {}\n");
        std::fs::create_dir_all(temp_dir.path().join("vendor/acme")).unwrap();
        std::os::unix::fs::symlink(package.path(), temp_dir.path().join("vendor/acme/library")).unwrap();

        let loader = DatabaseLoader::new(create_test_config(&temp_dir, vec!["."], vec!["vendor"]));
        let listing = loader.list(&ListedFolders::new()).unwrap();
        let listed = |name: &str| listing.files().iter().filter(|listed| listed.path.ends_with(name)).count();

        assert_eq!(listed("vendor/acme/library/src/Library.php"), 1);
        assert_eq!(listed("src/App.php"), 1);
        let db = loader.load_listed(&listing).unwrap();
        let file_type = |name: &str| db.files().find(|f| name_str(&f.name).ends_with(name)).unwrap().file_type;
        assert_eq!(file_type("vendor/acme/library/src/Library.php"), FileType::Vendored);
        assert_eq!(file_type("src/App.php"), FileType::Host);
    }

    /// A file a walk listed keeps the modification time taken before its read, which a compile stamps it with, and a
    /// file the configuration names exactly, whose name may differ in case from the one on disk, keeps none.
    #[test]
    fn a_listed_file_keeps_its_modification_time_and_an_exactly_named_one_none() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/a.php", "<?php");
        create_test_file(&temp_dir, "bin/console", "<?php");

        let config = create_test_config(&temp_dir, vec!["src", "bin/console"], vec![]);
        let db = DatabaseLoader::new(config).load().unwrap();
        let modified = |name: &str| db.files().find(|f| name_str(&f.name).ends_with(name)).unwrap().modified_ns;
        let on_disk = std::fs::metadata(temp_dir.path().join("src/a.php")).unwrap().modified().unwrap();

        assert_eq!(modified("src/a.php"), Some(nanos_since_epoch(on_disk)));
        assert_eq!(modified("bin/console"), None);
    }

    /// A file a walk listed that is gone by the time it is read, as one deleted during the walk, is left out, while any
    /// other failure to read one is an error.
    #[test]
    fn a_listed_file_that_is_gone_when_read_is_left_out() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/a.php", "<?php");
        let read = |name: &str| read_listed_file(temp_dir.path(), &temp_dir.path().join(name), FileType::Host, 5, None);

        assert!(matches!(read("src/a.php"), Some(Ok(_))));
        assert!(read("src/gone.php").is_none());
        assert!(matches!(read("src"), Some(Err(DatabaseError::IOError { action: IOAction::ReadFile, .. }))));
    }

    /// A file the loader can't read fails the load with its path and what the loader was doing. Root reads a file of
    /// mode 000, so the test has nothing to show there.
    /// A file the listing gives the hash a record holds for it, as `mago compile` gives a file whose status is the one
    /// it recorded, is never read by the load: here one that can no longer be read loads, with that hash, and its
    /// contents are read only once they are asked for. Root reads a file of mode 000, so the test has nothing to show
    /// there.
    #[cfg(unix)]
    #[test]
    #[allow(clippy::big_endian_bytes)]
    fn an_unchanged_file_whose_stat_matches_the_record_is_never_read() {
        use std::os::unix::fs::PermissionsExt;

        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/a.php", "<?php");
        let path = temp_dir.path().canonicalize().unwrap().join("src/a.php");
        let loader = DatabaseLoader::new(create_test_config(&temp_dir, vec!["src"], vec![]));
        let mut listing = loader.list(&ListedFolders::default()).unwrap();
        let recorded = xxhash_rust::xxh3::xxh3_128(b"<?php").to_be_bytes();
        listing.reuse_source_hashes(|_| Some(recorded));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&path).is_ok() {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            return;
        }

        let result = loader.load_listed(&listing);
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

        let database = result.expect("the load reads no file whose hash the record holds");
        let file = database.get(&FileId::new(b"src/a.php")).unwrap();
        assert_eq!(file.source_hash(), recorded);
        assert_eq!(file.contents(), b"<?php");
    }

    /// A walk given the last listing's folders keeps the entries of each folder whose status is the one recorded, so it
    /// reads none of them, and reads each folder whose status changed again, so a file added there is listed. Here the
    /// recorded status of `src/kept` is set to its status after a file was added to it, so the walk keeps its entries
    /// from before the file was added and lists no `hidden.php`. `src/changed` is dated one second after the epoch before
    /// the first walk, so the file added to it afterwards always moves its status, which it would not when the add
    /// landed in the clock's tick of the folder's creation.
    #[test]
    fn a_listing_keeps_the_entries_of_each_unchanged_folder_and_reads_a_changed_one_again() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/kept/a.php", "<?php");
        create_test_file(&temp_dir, "src/changed/b.php", "<?php");
        let changed = temp_dir.path().canonicalize().unwrap().join("src/changed");
        std::fs::File::open(&changed)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1))
            .unwrap();
        let loader = DatabaseLoader::new(create_test_config(&temp_dir, vec!["src"], vec![]));
        let mut last = loader.list(&ListedFolders::default()).unwrap().folders().clone();

        create_test_file(&temp_dir, "src/kept/hidden.php", "<?php");
        let kept = temp_dir.path().canonicalize().unwrap().join("src/kept");
        let status = Status::of(&std::fs::metadata(&kept).unwrap());
        last.get_mut(kept.to_str().unwrap()).expect("the first walk read src/kept").status = status;
        create_test_file(&temp_dir, "src/changed/added.php", "<?php");

        let listing = loader.list(&last).unwrap();
        let workspace = temp_dir.path().canonicalize().unwrap();
        let mut names: Vec<String> = listing
            .files()
            .iter()
            .map(|listed| listed.path.strip_prefix(&workspace).unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();

        assert_eq!(names, ["src/changed/added.php", "src/changed/b.php", "src/kept/a.php"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_the_loader_cannot_read_is_named_in_the_error() {
        use std::os::unix::fs::PermissionsExt;

        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/a.php", "<?php");
        let file = temp_dir.path().canonicalize().unwrap().join("src/a.php");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&file).is_ok() {
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            return;
        }

        let loaded = DatabaseLoader::new(create_test_config(&temp_dir, vec!["src"], vec![])).load();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

        let Err(error) = loaded else { panic!("a file that can't be read should fail the load") };
        assert_eq!(
            error.to_string(),
            format!("can't read the file `{}`: Permission denied (os error 13)", file.display())
        );
    }

    #[test]
    fn test_patch_beats_vendored_at_equal_specificity() {
        // A file covered by both patches and includes at the same directory-level specificity
        // should be classified as Patch, not Vendored.
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "lib/Foo.php", "<?php");

        let config = create_test_config_with_patches(&temp_dir, vec![], vec!["lib/"], vec!["lib/"]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let file = db.files().find(|f| String::from_utf8_lossy(&f.name).contains("Foo.php")).unwrap();
        assert_eq!(file.file_type, FileType::Patch, "patch should beat vendored at equal specificity");
    }

    #[test]
    fn test_host_beats_patch_at_equal_specificity() {
        // When a file is covered by both paths and patches at the same directory-level specificity,
        // the host (paths) classification wins.  Patches only override host when strictly more specific.
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/Foo.php", "<?php");

        let config = create_test_config_with_patches(&temp_dir, vec!["src/"], vec![], vec!["src/"]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let file = db.files().find(|f| String::from_utf8_lossy(&f.name).contains("Foo.php")).unwrap();
        assert_eq!(file.file_type, FileType::Host, "host should beat patch at equal specificity");
    }

    #[test]
    fn test_patch_beats_host_when_strictly_more_specific() {
        // An exact-file patch pattern has higher specificity than a directory paths pattern,
        // so the patch wins and the file is treated as Patch rather than Host.
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "src/Foo.php", "<?php");
        create_test_file(&temp_dir, "src/Bar.php", "<?php");

        // Patch covers only Foo.php exactly; paths covers the whole directory.
        let config = create_test_config_with_patches(&temp_dir, vec!["src/"], vec![], vec!["src/Foo.php"]);
        let db = DatabaseLoader::new(config).load().unwrap();

        let foo = db.files().find(|f| String::from_utf8_lossy(&f.name).contains("Foo.php")).unwrap();
        assert_eq!(foo.file_type, FileType::Patch, "exact-file patch should beat directory-level host pattern");

        let bar = db.files().find(|f| String::from_utf8_lossy(&f.name).contains("Bar.php")).unwrap();
        assert_eq!(bar.file_type, FileType::Host, "file not covered by patch should remain Host");
    }

    #[test]
    fn a_sharp_file_belongs_to_the_standard_library_when_its_nearest_composer_json_names_the_package() {
        let temp_dir = TempDir::new().unwrap();
        let library = "vendor/heyjordanparker/php-sharp-composer";
        create_test_file(&temp_dir, "composer.json", r#"{"name": "acme/app"}"#);
        create_test_file(&temp_dir, "src/App/Page.sharp", "");
        create_test_file(
            &temp_dir,
            &format!("{library}/composer.json"),
            r#"{"name": "heyjordanparker/php-sharp-composer"}"#,
        );
        create_test_file(&temp_dir, &format!("{library}/autoload.php"), "<?php");
        create_test_file(&temp_dir, &format!("{library}/library/Sharp/Text/Text.sharp"), "");
        create_test_file(&temp_dir, &format!("{library}/library/Sharp/Text/Slug.sharp"), "");
        create_test_file(&temp_dir, &format!("{library}/library/Sharp/Text.sharp"), "");
        create_test_file(&temp_dir, &format!("{library}/vendor/acme/tools/composer.json"), r#"{"name": "acme/tools"}"#);
        create_test_file(&temp_dir, &format!("{library}/vendor/acme/tools/Sharp/Tools.sharp"), "");

        let mut config = create_test_config(&temp_dir, vec!["src"], vec!["vendor"]);
        config.extensions = vec![Cow::Borrowed(b"php"), Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();

        let mut in_library: Vec<String> =
            db.files().filter(|file| file.is_standard_library).map(|file| name_str(&file.name).into_owned()).collect();
        in_library.sort();

        assert_eq!(
            in_library,
            [
                format!("{library}/library/Sharp/Text.sharp"),
                format!("{library}/library/Sharp/Text/Slug.sharp"),
                format!("{library}/library/Sharp/Text/Text.sharp"),
            ]
        );
    }

    /// A disk that ignores case folds a project's `Vendor/` folder into Composer's `vendor/`, so the standard library
    /// is reached under two names that resolve to one id. Two copies of the package give the same two names on any disk.
    #[test]
    fn a_file_reached_under_two_names_is_refused() {
        let temp_dir = TempDir::new().unwrap();
        for package in ["vendor/heyjordanparker/php-sharp-composer", "src/heyjordanparker/php-sharp-composer"] {
            create_test_file(
                &temp_dir,
                &format!("{package}/composer.json"),
                r#"{"name": "heyjordanparker/php-sharp-composer"}"#,
            );
            create_test_file(&temp_dir, &format!("{package}/library/Sharp/Text.sharp"), "");
        }

        let mut config = create_test_config(&temp_dir, vec!["src"], vec!["vendor"]);
        config.extensions = vec![Cow::Borrowed(b"php"), Cow::Borrowed(b"sharp")];
        let error = DatabaseLoader::new(config).load().map(|_| ()).expect_err("one file under two names is refused");

        let DatabaseError::FileReachedTwice(first, second) = &error else {
            panic!("expected FileReachedTwice, got {error}");
        };
        assert_eq!(
            [first.as_path(), second.as_path()],
            [
                Path::new("src/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp"),
                Path::new("vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp"),
            ]
        );
        assert_eq!(
            error.to_string(),
            "`src/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp` and \
             `vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp` are two copies of one package. \
             Keep one."
        );
    }

    /// A folder below the workspace that holds its own `.git`, a folder or, in a git worktree, a file, is another
    /// checkout: the loader never lists its files, so the project's own copy of the standard library is the only one.
    /// The project's `vendor/` keeps every package it holds, though.
    #[test]
    fn a_folder_that_holds_its_own_git_is_not_the_projects() {
        let temp_dir = TempDir::new().unwrap();
        for package in
            ["vendor/heyjordanparker/php-sharp-composer", "worktrees/w/vendor/heyjordanparker/php-sharp-composer"]
        {
            create_test_file(
                &temp_dir,
                &format!("{package}/composer.json"),
                r#"{"name": "heyjordanparker/php-sharp-composer"}"#,
            );
            create_test_file(&temp_dir, &format!("{package}/library/Sharp/Text.sharp"), "");
        }
        create_test_file(&temp_dir, "worktrees/w/.git", "gitdir: ../../.git/worktrees/w\n");
        create_test_file(&temp_dir, "worktrees/w/src/Page.sharp", "");
        create_test_file(&temp_dir, "nested/.git/HEAD", "ref: refs/heads/main\n");
        create_test_file(&temp_dir, "nested/src/Page.sharp", "");
        create_test_file(&temp_dir, "vendor/acme/tool/.git/HEAD", "ref: refs/heads/main\n");
        create_test_file(&temp_dir, "vendor/acme/tool/src/Tool.sharp", "");

        let mut config = create_test_config(&temp_dir, vec!["."], vec!["vendor"]);
        config.extensions = vec![Cow::Borrowed(b"php"), Cow::Borrowed(b"sharp")];
        let database = DatabaseLoader::new(config).load().unwrap();
        let mut names: Vec<String> = database.files().map(|file| name_str(&file.name).into_owned()).collect();
        names.sort();

        assert_eq!(
            names,
            ["vendor/acme/tool/src/Tool.sharp", "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp"]
        );
    }

    /// Spec section 5's strict rules run in a project: a `.sharp` file unless its nearest `composer.json` says
    /// `"type": "library"`. So a package that leaves its type out, a folder with no `composer.json` above it and one
    /// whose `composer.json` does not parse are projects, and no line left out turns a rule off. The standard library
    /// is a library whatever its type, `composer-plugin`, and so is a package installed in `vendor/`, whose project is
    /// the one that installs it.
    #[test]
    fn a_sharp_file_belongs_to_a_project_unless_its_nearest_composer_json_says_library() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "app/composer.json", r#"{"name": "acme/app"}"#);
        create_test_file(&temp_dir, "app/src/App/Page.sharp", "");
        create_test_file(&temp_dir, "app/src/App/Page.php", "<?php");
        create_test_file(&temp_dir, "loose/Tool.sharp", "");
        create_test_file(&temp_dir, "broken/composer.json", "{");
        create_test_file(&temp_dir, "broken/Probe.sharp", "");
        create_test_file(&temp_dir, "packages/format/composer.json", r#"{"name": "acme/format", "type": "library"}"#);
        create_test_file(&temp_dir, "packages/format/src/Format.sharp", "");
        create_test_file(
            &temp_dir,
            "vendor/heyjordanparker/php-sharp-composer/composer.json",
            &format!(r#"{{"name": "{STANDARD_LIBRARY_PACKAGE}", "type": "composer-plugin"}}"#),
        );
        create_test_file(&temp_dir, "vendor/heyjordanparker/php-sharp-composer/library/Sharp/Text.sharp", "");
        create_test_file(&temp_dir, "vendor/acme/tools/composer.json", r#"{"name": "acme/tools"}"#);
        create_test_file(&temp_dir, "vendor/acme/tools/src/Tools.sharp", "");
        create_test_file(&temp_dir, "vendor/acme/bare/Bare.sharp", "");

        let mut config = create_test_config(
            &temp_dir,
            vec!["app", "loose", "broken", "packages", "vendor/heyjordanparker"],
            vec!["vendor"],
        );
        config.extensions = vec![Cow::Borrowed(b"php"), Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();

        let mut in_project: Vec<String> =
            db.files().filter(|file| file.is_application).map(|file| name_str(&file.name).into_owned()).collect();
        in_project.sort();

        assert_eq!(in_project, ["app/src/App/Page.sharp", "broken/Probe.sharp", "loose/Tool.sharp"]);
    }

    /// `mago convert` reads a folder's package as the loader reads a file's: from the nearest `composer.json` at or
    /// above it, its name, its kind and the namespaces of `autoload`'s PSR-4 folders, `autoload-dev`'s left out.
    #[test]
    fn the_nearest_composer_json_of_a_folder_gives_its_package() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(
            &temp_dir,
            "composer.json",
            r#"{"type": "project", "autoload": {"psr-4": {"": "lib/", "App\\Shop\\": "src/"}}, "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
        );
        create_test_file(
            &temp_dir,
            "vendor/acme/format/composer.json",
            r#"{"name": "acme/format", "type": "library"}"#,
        );
        let mut manifests = Manifests::default();

        let project = nearest_manifest(&temp_dir.path().join("src/Shop/Orders"), &mut manifests).unwrap();
        let library = nearest_manifest(&temp_dir.path().join("vendor/acme/format/src"), &mut manifests).unwrap();

        assert_eq!((project.name(), project.is_application()), (None, true));
        assert_eq!(project.namespaces().collect::<Vec<_>>(), ["", "App.Shop"]);
        assert_eq!((library.name(), library.is_application()), (Some("acme/format"), false));
    }

    /// Spec section 5: an `autoload` PSR-4 folder maps a `.sharp` file's folder to the namespace it declares, the most
    /// closely holding folder winning, and an `autoload-dev` folder is a test folder.
    #[test]
    fn a_sharp_file_takes_the_namespace_of_its_psr_4_folder() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(
            &temp_dir,
            "composer.json",
            r#"{"autoload": {"psr-4": {"App\\": "app/", "App\\Billing\\": ["billing/"], "": "root/"}}, "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
        );
        for name in [
            "app/Order.sharp",
            "app/Tenant/Store/Order.sharp",
            "billing/Invoice.sharp",
            "root/Plain/Tool.sharp",
            "tests/Tenant/OrderTest.sharp",
            "lib/Other.sharp",
            "app/Order.php",
        ] {
            create_test_file(&temp_dir, name, "");
        }

        let mut config = create_test_config(&temp_dir, vec!["app", "billing", "root", "tests", "lib"], vec![]);
        config.extensions = vec![Cow::Borrowed(b"php"), Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();

        let mut namespaces: Vec<(String, Option<FolderNamespace>)> =
            db.files().map(|file| (name_str(&file.name).into_owned(), file.folder_namespace.clone())).collect();
        namespaces.sort_by(|(left, _), (right, _)| left.cmp(right));
        let namespace = |name: &str| Some(FolderNamespace::Namespace(name.into()));

        assert_eq!(
            namespaces,
            [
                ("app/Order.php".to_owned(), None),
                ("app/Order.sharp".to_owned(), namespace("App")),
                ("app/Tenant/Store/Order.sharp".to_owned(), namespace("App.Tenant.Store")),
                ("billing/Invoice.sharp".to_owned(), namespace("App.Billing")),
                ("lib/Other.sharp".to_owned(), None),
                ("root/Plain/Tool.sharp".to_owned(), namespace("Plain")),
                ("tests/Tenant/OrderTest.sharp".to_owned(), Some(FolderNamespace::Test)),
            ]
        );
    }

    /// Spec section 5: a production `.sharp` file can't use the dev-only packages, those `composer.lock` lists under
    /// `packages-dev`, PHPUnit that Pest requires included, or, with no `composer.lock`, those `composer.json` lists
    /// under `require-dev`, PHP and its extensions left out, each installed in the project's vendor folder. A test file
    /// may use them all.
    #[test]
    fn a_production_sharp_file_takes_the_dev_only_packages_of_its_project() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(
            &temp_dir,
            "locked/composer.json",
            r#"{"require-dev": {"pestphp/pest": "^3.0"}, "autoload-dev": {"psr-4": {"Tests\\": "tests/"}}}"#,
        );
        create_test_file(
            &temp_dir,
            "locked/composer.lock",
            r#"{"packages": [{"name": "acme/report"}], "packages-dev": [{"name": "pestphp/pest"}, {"name": "phpunit/phpunit"}]}"#,
        );
        create_test_file(
            &temp_dir,
            "unlocked/composer.json",
            r#"{"require-dev": {"php": "^8.4", "ext-json": "*", "mockery/mockery": "^1.6"}, "config": {"vendor-dir": "libs"}}"#,
        );
        for name in ["locked/app/Order.sharp", "locked/tests/OrderTest.sharp", "unlocked/src/Invoice.sharp"] {
            create_test_file(&temp_dir, name, "");
        }

        let mut config = create_test_config(&temp_dir, vec!["locked", "unlocked"], vec![]);
        config.extensions = vec![Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();

        let mut packages: Vec<(String, Vec<(String, String)>)> = db
            .files()
            .map(|file| {
                let packages = file
                    .dev_packages
                    .iter()
                    .map(|package| (package.name.to_string(), name_str(&package.folder).into_owned()))
                    .collect();

                (name_str(&file.name).into_owned(), packages)
            })
            .collect();
        packages.sort();
        let package = |name: &str, folder: &str| (name.to_owned(), folder.to_owned());

        assert_eq!(
            packages,
            [
                (
                    "locked/app/Order.sharp".to_owned(),
                    vec![
                        package("pestphp/pest", "locked/vendor/pestphp/pest/"),
                        package("phpunit/phpunit", "locked/vendor/phpunit/phpunit/"),
                    ]
                ),
                ("locked/tests/OrderTest.sharp".to_owned(), vec![]),
                (
                    "unlocked/src/Invoice.sharp".to_owned(),
                    vec![package("mockery/mockery", "unlocked/libs/mockery/mockery/")]
                ),
            ]
        );
    }

    /// The production `.sharp` files of one project take one list of its dev-only packages, which the load builds once.
    #[test]
    fn the_files_of_one_project_share_its_dev_package_list() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "composer.json", r#"{"require-dev": {"mockery/mockery": "^1.6"}}"#);
        create_test_file(&temp_dir, "src/Order.sharp", "");
        create_test_file(&temp_dir, "src/Billing/Invoice.sharp", "");

        let mut config = create_test_config(&temp_dir, vec!["src"], vec![]);
        config.extensions = vec![Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();

        let lists: Vec<Arc<[DevPackage]>> = db.files().map(|file| Arc::clone(&file.dev_packages)).collect();
        assert_eq!(lists.len(), 2);
        assert_eq!(lists[0].len(), 1);
        assert!(Arc::ptr_eq(&lists[0], &lists[1]));
    }

    /// A manifest lists the folder Composer installs each package of its project in, dev-only or not, under the
    /// project's `config.vendor-dir`.
    #[test]
    fn a_manifest_lists_the_install_folder_of_each_package_under_its_vendor_dir() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(&temp_dir, "composer.json", r#"{"config": {"vendor-dir": "libs"}}"#);
        create_test_file(
            &temp_dir,
            "composer.lock",
            r#"{"packages": [{"name": "acme/report"}], "packages-dev": [{"name": "phpunit/phpunit"}]}"#,
        );

        let manifest = nearest_manifest(temp_dir.path(), &mut Manifests::default()).unwrap();

        assert_eq!(
            manifest.package_folders().collect::<Vec<_>>(),
            [temp_dir.path().join("libs/acme/report"), temp_dir.path().join("libs/phpunit/phpunit")]
        );
    }

    /// Two PSR-4 namespaces of one folder give a `.sharp` file in it the first one `composer.json` writes, as Composer's
    /// own map keeps them, and not the first in alphabetical order.
    #[test]
    fn a_folder_two_psr_4_namespaces_share_takes_the_first_composer_json_writes() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(
            &temp_dir,
            "composer.json",
            r#"{"autoload": {"psr-4": {"Zeta\\": "src/", "Alpha\\": "src/"}}}"#,
        );
        create_test_file(&temp_dir, "src/Order.sharp", "");

        let mut config = create_test_config(&temp_dir, vec!["src"], vec![]);
        config.extensions = vec![Cow::Borrowed(b"sharp")];
        let db = DatabaseLoader::new(config).load().unwrap();
        let namespaces: Vec<Option<FolderNamespace>> = db.files().map(|file| file.folder_namespace.clone()).collect();

        assert_eq!(namespaces, [Some(FolderNamespace::Namespace("Zeta".into()))]);
    }

    /// A `.sharp` file made in memory, as `mago convert` makes one before it writes it, is marked as the loader marks
    /// the same file on disk, and a `.php` file is left alone.
    #[test]
    fn a_sharp_file_made_in_memory_is_marked_as_one_on_disk() {
        let temp_dir = TempDir::new().unwrap();
        create_test_file(
            &temp_dir,
            "composer.json",
            r#"{"type": "project", "autoload": {"psr-4": {"App\\": "app/"}}}"#,
        );
        let made = |name: &str| {
            let mut file = File::new(
                Cow::Owned(name.as_bytes().to_vec()),
                FileType::Host,
                Some(temp_dir.path().join(name)),
                Cow::Borrowed(b""),
            );
            mark_sharp_file(&mut file, temp_dir.path());
            file
        };

        let sharp = made("app/Tenant/Order.sharp");
        assert_eq!(sharp.folder_namespace, Some(FolderNamespace::Namespace("App.Tenant".into())));
        assert!(sharp.is_application);
        assert!(!sharp.is_standard_library);
        let php = made("app/Tenant/Order.php");
        assert_eq!(php.folder_namespace, None);
        assert!(!php.is_application);
    }
}
