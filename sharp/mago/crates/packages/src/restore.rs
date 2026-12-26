//! `sharp restore`: brings `sharp.lock` up to what the project asks for, and `vendor/` up to `sharp.lock`.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use mago_database::project::PLATFORMS;
use mago_database::project::closeness;
use mago_hash::HashMap;
use rayon::ThreadPool;
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;

use crate::install::InstallError;
use crate::install::Store;
use crate::lock;
use crate::lock::Lock;
use crate::lock::Package;
use crate::npm;
use crate::npm::Npm;
use crate::solve::Channel;
use crate::solve::Chosen;
use crate::solve::READS;
use crate::solve::Request;
use crate::solve::SolveError;
use crate::solve::solve;
use crate::source::SourceError;
use crate::source::held;
use crate::vendor::Fetched;
use crate::vendor::Root;
use crate::vendor::write;
use crate::version::Version;

/// The file beside `sharp.toml` that holds what is installed.
pub const LOCK: &str = "sharp.lock";

/// How far a restore may change `sharp.lock`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    /// Writes it when the project asks for something else.
    #[default]
    Update,
    /// Stops when it is missing or behind.
    Locked,
    /// Installs it as it is, and stops when it is missing.
    Frozen,
}

/// A package the project takes from git, a folder or an archive, listed in the request too.
#[derive(Debug, Clone)]
pub struct Source {
    pub name: String,
    /// A `git+` address, an archive's address, or a folder as the project writes it.
    pub address: String,
    /// For a folder, whether `vendor/` links to it. `None` for git and an archive.
    pub folder: Option<bool>,
    /// What its `[target.<platform>]` table names. `None` for a table every platform takes.
    pub platform: Option<String>,
}

impl Source {
    /// Whether a locked entry's address is one of this source.
    fn is_at(&self, url: &str) -> bool {
        match url.split_once('#') {
            Some((asked, _)) if self.address.starts_with("git+") => asked == self.address,
            _ => url == self.address,
        }
    }
}

/// What a restore did.
#[derive(Debug, PartialEq, Eq)]
pub struct Restored {
    /// How many packages a `sharp.lock` written by this restore holds.
    pub locked: Option<usize>,
    pub installed: usize,
}

#[derive(Debug)]
pub enum RestoreError {
    Missing,
    Behind,
    Lock(String),
    File { path: PathBuf, cause: io::Error },
    Solve(SolveError),
    Threads(String),
    Install(InstallError),
    Npm(String),
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "this project has no {LOCK}. Run `sharp restore`, and commit it."),
            Self::Behind => write!(
                f,
                "sharp.toml's dependencies changed since {LOCK} was written. Run `sharp restore`, and commit {LOCK}."
            ),
            Self::Lock(message) | Self::Npm(message) => f.write_str(message),
            Self::File { path, cause } => write!(f, "can't write {}: {cause}.", path.display()),
            Self::Solve(error) => error.fmt(f),
            Self::Threads(cause) => write!(f, "sharp can't start its download threads: {cause}."),
            Self::Install(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RestoreError {}

impl From<SolveError> for RestoreError {
    fn from(error: SolveError) -> Self {
        Self::Solve(error)
    }
}

impl From<InstallError> for RestoreError {
    fn from(error: InstallError) -> Self {
        Self::Install(error)
    }
}

impl From<SourceError> for RestoreError {
    fn from(error: SourceError) -> Self {
        Self::Solve(SolveError::Source(error))
    }
}

/// The threads that fetch files, as many as the requests a registry takes at once.
fn fetching() -> Result<ThreadPool, RestoreError> {
    ThreadPoolBuilder::new().num_threads(READS).build().map_err(|error| RestoreError::Threads(error.to_string()))
}

/// Which locked versions a restore lets go of.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Update {
    /// None: each stays while it fits.
    #[default]
    Nothing,
    /// Those of the packages named.
    Only(Vec<String>),
    Everything,
}

/// One project being restored.
pub struct Project<'project> {
    /// The folder of its `sharp.toml`.
    pub folder: &'project Path,
    pub root: Root<'project>,
    /// What it asks for. Its `fixed` and `locked` are filled here.
    pub request: Request,
    pub sources: Vec<Source>,
    /// The names of the sources that are projects of its workspace, which `vendor/` holds as copies.
    pub neighbors: Vec<String>,
    pub update: Update,
    /// Whether to leave out the packages only a feature lists, as `sharp publish` does.
    pub production: bool,
    /// The platform whose packages `vendor/` takes, as `linux-64`.
    pub platform: &'project str,
    /// What it takes from npm.
    pub npm: Npm,
}

impl Project<'_> {
    /// Restores the project. `channels` opens its registries, which only a restore that resolves reads.
    ///
    /// # Errors
    ///
    /// When `sharp.lock` may not change and must, nothing fits, or the files can't be had or written.
    pub fn restore(
        &self,
        mode: Mode,
        store: &Store,
        channels: impl FnOnce() -> Result<Vec<Channel>, SourceError>,
    ) -> Result<Restored, RestoreError> {
        let path = self.folder.join(LOCK);
        let before = match fs::read_to_string(&path) {
            Ok(text) => Some(Lock::parse(&text).map_err(RestoreError::Lock)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(RestoreError::File { path, cause: error }),
        };

        let (lock, changed) = match self.kept(mode, before.as_ref())? {
            Some(lock) => (lock, false),
            None => (self.resolve(before.as_ref(), &[], store, &channels()?)?, true),
        };
        let npm = self.restore_npm(mode, before.as_ref().and_then(Lock::npm))?;
        let changed = changed || mode == Mode::Update && before.as_ref().and_then(Lock::npm) != npm.as_ref();
        let taken = npm.as_ref().map_or(0, |npm| npm.dependencies.len());
        let lock = lock.with_npm(npm);
        let locked = if changed {
            let text = lock.text().map_err(RestoreError::Lock)?;
            fs::write(&path, text).map_err(|cause| RestoreError::File { path, cause })?;

            Some(lock.packages.len() + taken)
        } else {
            None
        };
        let installed = self.install(&lock, store)? + taken;

        Ok(Restored { locked, installed })
    }

    /// The project as `platform` sees it: what its tables of the platform list, over what every platform takes.
    fn on(&self, platform: &str) -> Self {
        let listed = self.request.requires.iter().map(|listed| (&listed.name, listed.platform.as_deref()));
        let sourced = self.sources.iter().map(|source| (&source.name, source.platform.as_deref()));
        let named: Vec<_> = listed.chain(sourced).collect();
        let kept = self.sources.iter().filter(|source| {
            closeness(source.platform.as_deref(), platform).is_some_and(|own| {
                !named.iter().any(|(name, table)| {
                    **name == source.name && closeness(*table, platform).is_some_and(|other| other > own)
                })
            })
        });

        Self {
            folder: self.folder,
            root: self.root,
            request: self.request.on(platform),
            sources: kept.cloned().collect(),
            neighbors: self.neighbors.clone(),
            update: self.update.clone(),
            production: self.production,
            platform: self.platform,
            npm: self.npm.clone(),
        }
    }

    /// Whether a table of the project names a platform.
    fn has_platform_tables(&self) -> bool {
        self.request.requires.iter().any(|listed| listed.platform.is_some())
            || self.sources.iter().any(|source| source.platform.is_some())
    }

    /// Installs what the project takes from npm, and returns what `sharp.lock` holds of it from now on. `before` is
    /// what it held.
    fn restore_npm(&self, mode: Mode, before: Option<&lock::Npm>) -> Result<Option<lock::Npm>, RestoreError> {
        // A published app holds no package of npm but what its pages were built with.
        if self.production {
            return Ok(before.cloned());
        }

        let listed = &self.npm.dependencies;
        let newest: Vec<String> = match &self.update {
            Update::Only(names) => names.iter().filter(|name| listed.contains_key(*name)).cloned().collect(),
            Update::Nothing | Update::Everything => Vec::new(),
        };
        let answers = before.is_some_and(|before| before.dependencies == *listed)
            && newest.is_empty()
            && self.update != Update::Everything;
        let (dependencies, locked, install) = match (mode, before) {
            (Mode::Frozen, Some(before)) => (&before.dependencies, Some(&before.bun), npm::Install::Frozen),
            (_, Some(before)) if answers => (listed, Some(&before.bun), npm::Install::Frozen),
            (Mode::Locked | Mode::Frozen, _) if listed.is_empty() && before.is_none() => return Ok(None),
            (Mode::Locked | Mode::Frozen, _) => return Err(RestoreError::Behind),
            (Mode::Update, _) if listed.is_empty() => {
                let folder = self.folder.join(npm::FOLDER);
                npm::removed(fs::remove_dir_all(&folder))
                    .map_err(|cause| RestoreError::File { path: folder, cause })?;

                return Ok(None);
            }
            (Mode::Update, before) => {
                let kept = before.filter(|_| self.update != Update::Everything).map(|before| &before.bun);
                let install = if newest.is_empty() { npm::Install::Keep } else { npm::Install::Newest(&newest) };

                (listed, kept, install)
            }
        };
        let bun = self.npm.install(self.folder, dependencies, locked.map(String::as_str), install)?;

        Ok(Some(lock::Npm { dependencies: dependencies.clone(), bun }))
    }

    /// The lock `before` when this restore installs it as it is, or `None` when it must resolve.
    fn kept(&self, mode: Mode, before: Option<&Lock>) -> Result<Option<Lock>, RestoreError> {
        match (before, mode) {
            (None, Mode::Locked | Mode::Frozen) => Err(RestoreError::Missing),
            (Some(lock), Mode::Frozen) => Ok(Some(lock.clone())),
            (Some(lock), _)
                if self.update == Update::Nothing
                    && PLATFORMS.iter().all(|platform| self.on(platform).answers(&lock.on(platform))) =>
            {
                Ok(Some(lock.clone()))
            }
            (_, Mode::Locked) => Err(RestoreError::Behind),
            (_, Mode::Update) => Ok(None),
        }
    }

    /// Whether the lock still answers the project.
    fn answers(&self, lock: &Lock) -> bool {
        let sources_hold = self.sources.iter().all(|source| {
            lock.packages.iter().any(|package| package.name == source.name && source.is_at(&package.url))
        });

        // A neighbor is read as it is now, so a change to what it asks for is a lock that no longer answers.
        let mut request = self.request.clone();
        for source in self.sources.iter().filter(|source| self.neighbors.contains(&source.name)) {
            let Ok(release) = held(&self.folder.join(&source.address), &source.name, &source.address, None) else {
                return false;
            };
            request.fixed.push((source.name.clone(), release));
        }

        // A lock `sharp init` wrote holds each version and no address, so a restore resolves it, keeping those versions.
        let fetched = lock.packages.iter().all(|package| !package.url.is_empty());

        sources_hold && fetched && lock.satisfies(&request)
    }

    /// The request with each source's one release, and the hash of each source the cache now holds.
    fn asked(&self, before: Option<&Lock>, store: &Store) -> Result<(Request, HashMap<String, String>), RestoreError> {
        let entry = |name: &str| before.and_then(|lock| lock.packages.iter().find(|package| package.name == name));

        let mut request = self.request.clone();
        request.locked = before.map(Lock::versions).unwrap_or_default();
        request.locked.retain(|(name, _)| match &self.update {
            Update::Nothing => true,
            Update::Only(updated) => !updated.contains(name),
            Update::Everything => false,
        });
        // `sharp init` writes a lock of versions and no addresses: the ones the project installs today.
        request.held = request
            .locked
            .iter()
            .filter(|(name, _)| entry(name).is_some_and(|package| package.url.is_empty()))
            .cloned()
            .collect();
        let mut hashes = HashMap::default();
        for source in &self.sources {
            let release = if source.folder.is_some() {
                held(&self.folder.join(&source.address), &source.name, &source.address, None)?
            } else {
                // A git entry keeps its commit while its address is the same.
                let locked = entry(&source.name).filter(|package| source.is_at(&package.url));
                let address = locked.map_or(&source.address, |package| &package.url);
                let added = store.add(&source.name, address)?;
                hashes.insert(source.name.clone(), added.h1);

                held(&added.folder, &source.name, &added.url, added.named.as_deref())?
            };
            request.fixed.push((source.name.clone(), release));
        }

        Ok((request, hashes))
    }

    /// Locks what each platform takes. A platform that the lock of one before it answers takes that one, so a project
    /// whose platforms ask alike is resolved once.
    fn resolve(
        &self,
        before: Option<&Lock>,
        preferred: &[(String, Version)],
        store: &Store,
        channels: &[Channel],
    ) -> Result<Lock, RestoreError> {
        let mut preferred = preferred.to_vec();
        let mut known = before.map(|lock| lock.packages.clone()).unwrap_or_default();
        let mut locks: Vec<Lock> = Vec::new();
        for platform in PLATFORMS {
            let view = self.on(platform);
            let lock = match locks.iter().find(|lock| view.answers(lock)) {
                Some(lock) => lock.clone(),
                None => {
                    let before = before.map(|lock| lock.on(platform));
                    view.resolved(before.as_ref(), &known, &preferred, store, channels)?
                }
            };
            known.extend(lock.packages.iter().cloned());
            preferred.extend(lock.versions());
            locks.push(lock);
        }
        let locks: [Lock; PLATFORMS.len()] = std::array::from_fn(|at| locks[at].clone());

        Ok(Lock::split(locks))
    }

    /// Picks the versions, keeping each of `before` that still fits, then each of `preferred`, and fetches the ones
    /// none of `known` has the hash of.
    fn resolved(
        &self,
        before: Option<&Lock>,
        known: &[Package],
        preferred: &[(String, Version)],
        store: &Store,
        channels: &[Channel],
    ) -> Result<Lock, RestoreError> {
        let (mut request, hashes) = self.asked(before, store)?;
        for (name, version) in preferred {
            if !request.locked.iter().any(|(locked, _)| locked == name) {
                request.locked.push((name.clone(), version.clone()));
            }
        }

        let chosen = solve(&request, channels)?;
        let packages = fetching()?.install(|| {
            chosen
                .par_iter()
                .map(|chosen: &Chosen| {
                    let url = chosen.release.url().unwrap_or_default();
                    let h1 = match hashes.get(&chosen.name) {
                        Some(h1) => h1.clone(),
                        // A folder's files are read as they are.
                        None if self.sources.iter().any(|source| source.name == chosen.name) => String::new(),
                        None => match known.iter().find(|package| {
                            package.name == chosen.name
                                && package.url == url
                                && package.version == chosen.release.written
                        }) {
                            Some(package) => package.h1.clone(),
                            None => store.add(&chosen.name, url)?.h1,
                        },
                    };
                    let pinned = self.request.requires.iter().find(|listed| listed.name == chosen.name);

                    Ok(Package::new(chosen, pinned.and_then(|listed| listed.channel.as_deref()), h1))
                })
                .collect::<Result<Vec<_>, InstallError>>()
        })?;

        Ok(Lock::new(packages))
    }

    fn install(&self, lock: &Lock, store: &Store) -> Result<usize, RestoreError> {
        let view = self.on(self.platform);
        let lock = lock.on(self.platform);
        let packages: Vec<&Package> =
            lock.packages.iter().filter(|package| !self.production || package.features.is_empty()).collect();
        let folders = fetching()?.install(|| {
            packages
                .par_iter()
                .map(|package| {
                    let source = view.sources.iter().find(|source| source.name == package.name);
                    let editable = source.and_then(|source| source.folder);
                    // With no hash, the entry is a folder's, which `--frozen` installs though the project lists it no more.
                    if editable.is_some() || package.h1.is_empty() {
                        let folder = self.folder.join(&package.url);
                        // A folder inside the project is used where it is, so an edit there runs at once. A workspace
                        // neighbor is copied.
                        let linked = !self.neighbors.contains(&package.name)
                            && (editable == Some(true) || within(self.folder, &folder));

                        Ok((folder, linked))
                    } else {
                        Ok((store.get(package)?, false))
                    }
                })
                .collect::<Result<Vec<_>, InstallError>>()
        })?;
        let fetched: Vec<Fetched<'_>> = packages
            .iter()
            .copied()
            .zip(&folders)
            .map(|(package, (files, editable))| {
                let mirrored = self.neighbors.contains(&package.name);

                Fetched { package, files, editable: *editable, mirrored }
            })
            .collect();

        write(self.folder, &self.root, &fetched, self.production)?;

        Ok(fetched.len())
    }
}

/// A project of a workspace being restored.
pub struct Member<'project> {
    /// Its folder from the root's, which names its environment in the lock.
    pub path: String,
    pub project: Project<'project>,
    /// Whether its `vendor/` is written by this restore.
    pub installs: bool,
}

/// What a restore of a workspace did.
#[derive(Debug, PartialEq, Eq)]
pub struct WorkspaceRestored {
    /// How many packages a `sharp.lock` written by this restore holds.
    pub locked: Option<usize>,
    /// How many projects the lock covers.
    pub projects: usize,
    /// How many packages each project's `vendor/` holds, by its path.
    pub installed: Vec<(String, usize)>,
    /// The projects whose own `sharp.lock` joined the root's.
    pub joined: Vec<String>,
    /// Each version a project had and lost: its path, the package, the old version and the new.
    pub moved: Vec<(String, String, String, String)>,
    /// Each package held at two versions or more, with the first project that has each.
    pub differ: Vec<(String, Vec<(String, String)>)>,
}

/// Restores every project of the workspace whose root is `root` into its one lock.
///
/// Each keeps the versions it had that still fit, and a package new to it takes the version another project has. An
/// update of everything looks for one version of each package for all of them first.
///
/// # Errors
///
/// As [`Project::restore`].
pub fn restore_workspace(
    root: &Path,
    members: &[Member<'_>],
    mode: Mode,
    store: &Store,
    channels: impl FnOnce() -> Result<Vec<Channel>, SourceError>,
) -> Result<WorkspaceRestored, RestoreError> {
    let read = |path: PathBuf| match fs::read_to_string(&path) {
        Ok(text) => Ok(Some(Lock::parse(&text).map_err(RestoreError::Lock)?)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(RestoreError::File { path, cause: error }),
    };
    let path = root.join(LOCK);
    let whole = read(path.clone())?;

    // A project's own lock wins over its part of the root's, so what an app runs doesn't move when it joins.
    let mut joined = Vec::new();
    let mut before = Vec::new();
    for member in members {
        let own = read(member.project.folder.join(LOCK))?;
        if own.is_some() && mode == Mode::Update {
            joined.push(member.path.clone());
        }
        before.push(own.or_else(|| whole.as_ref().and_then(|whole| whole.environment(&member.path))));
    }

    // Under `--locked` and `--frozen` a restore reads the projects it installs alone.
    let mut locks: Vec<Option<Lock>> = Vec::new();
    for (member, before) in members.iter().zip(&before) {
        let reads = mode == Mode::Update || member.installs;
        locks.push(if reads { member.project.kept(mode, before.as_ref())? } else { before.clone() });
    }

    if locks.iter().any(Option::is_none) {
        let channels = channels()?;
        let opened = OnceCell::new();
        let channels = opened.get_or_init(|| channels);
        let mut preferred: Vec<(String, Version)> = locks.iter().flatten().flat_map(Lock::versions).collect::<Vec<_>>();
        if members.iter().all(|member| member.project.update == Update::Everything)
            && let Some(together) = together(members, store, channels)?
        {
            preferred = together;
        }
        for ((member, before), lock) in members.iter().zip(&before).zip(&mut locks) {
            if lock.is_none() {
                let resolved = member.project.resolve(before.as_ref(), &preferred, store, channels)?;
                preferred.extend(resolved.versions());
                *lock = Some(resolved);
            }
        }
    }

    let mut locks: Vec<Lock> = locks.into_iter().flatten().collect();
    for ((member, before), lock) in members.iter().zip(&before).zip(&mut locks) {
        if mode == Mode::Update || member.installs {
            let npm = member.project.restore_npm(mode, before.as_ref().and_then(Lock::npm))?;
            *lock = lock.clone().with_npm(npm);
        }
    }
    let by_path: BTreeMap<String, Lock> =
        members.iter().map(|member| member.path.clone()).zip(locks.iter().cloned()).collect();
    let new = Lock::joined(&by_path);
    let locked = if mode == Mode::Update && (whole.as_ref() != Some(&new) || !joined.is_empty()) {
        let text = new.text().map_err(RestoreError::Lock)?;
        fs::write(&path, text).map_err(|cause| RestoreError::File { path, cause })?;

        Some(new.packages.len())
    } else {
        None
    };
    for member in members.iter().filter(|member| joined.contains(&member.path)) {
        let own = member.project.folder.join(LOCK);
        fs::remove_file(&own).map_err(|cause| RestoreError::File { path: own, cause })?;
    }

    let mut installed = Vec::new();
    for (member, lock) in members.iter().zip(&locks).filter(|(member, _)| member.installs) {
        let taken = lock.npm().map_or(0, |npm| npm.dependencies.len());
        installed.push((member.path.clone(), member.project.install(lock, store)? + taken));
    }

    let projects = members.len();
    let (moved, differ) = (moved(members, &before, &locks), differ(&by_path));

    Ok(WorkspaceRestored { locked, projects, installed, joined, moved, differ })
}

/// One version of each package for every project, or `None` when no one version fits them all.
fn together(
    members: &[Member<'_>],
    store: &Store,
    channels: &[Channel],
) -> Result<Option<Vec<(String, Version)>>, RestoreError> {
    let platforms = if members.iter().any(|member| member.project.has_platform_tables()) {
        &PLATFORMS[..]
    } else {
        &PLATFORMS[..1]
    };
    let mut preferred = Vec::new();
    for platform in platforms {
        let Some(chosen) = together_on(members, platform, store, channels)? else {
            return Ok(None);
        };
        preferred.extend(chosen);
    }

    Ok(Some(preferred))
}

/// As [`together`], for what `platform` takes.
fn together_on(
    members: &[Member<'_>],
    platform: &str,
    store: &Store,
    channels: &[Channel],
) -> Result<Option<Vec<(String, Version)>>, RestoreError> {
    let mut all: Option<Request> = None;
    for member in members {
        let (request, _) = member.project.on(platform).asked(None, store)?;
        match &mut all {
            None => all = Some(request),
            Some(all) => {
                all.requires.extend(request.requires);
                for fixed in request.fixed {
                    if !all.fixed.iter().any(|(name, _)| *name == fixed.0) {
                        all.fixed.push(fixed);
                    }
                }
            }
        }
    }
    let Some(all) = all else {
        return Ok(None);
    };

    match solve(&all, channels) {
        Ok(chosen) => Ok(Some(chosen.into_iter().map(|one| (one.name, one.release.version)).collect())),
        Err(SolveError::NoFit { .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn moved(members: &[Member<'_>], before: &[Option<Lock>], after: &[Lock]) -> Vec<(String, String, String, String)> {
    let mut moved = Vec::new();
    for ((member, before), after) in members.iter().zip(before).zip(after) {
        if member.project.update != Update::Nothing {
            continue;
        }
        for old in before.iter().flat_map(|lock| &lock.packages) {
            let mut new = after.packages.iter().filter(|package| package.name == old.name).peekable();
            let Some(first) = new.peek().copied() else { continue };
            if new.all(|new| new.version != old.version) {
                let change = (member.path.clone(), old.name.clone(), old.version.clone(), first.version.clone());
                if !moved.contains(&change) {
                    moved.push(change);
                }
            }
        }
    }

    moved
}

fn differ(locks: &BTreeMap<String, Lock>) -> Vec<(String, Vec<(String, String)>)> {
    let mut versions: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    for (path, lock) in locks {
        for package in &lock.packages {
            let held = versions.entry(&package.name).or_default();
            if !held.iter().any(|(version, _)| *version == package.version) {
                held.push((package.version.clone(), path.clone()));
            }
        }
    }

    versions.into_iter().filter(|(_, held)| held.len() > 1).map(|(name, held)| (name.to_owned(), held)).collect()
}

/// Whether `folder` is below `project`, once each link and `..` of both is followed.
fn within(project: &Path, folder: &Path) -> bool {
    match (project.canonicalize(), folder.canonicalize()) {
        (Ok(project), Ok(folder)) => folder != project && folder.starts_with(project),
        _ => false,
    }
}
