//! `sharp restore`: brings `sharp.lock` up to what the project asks for, and `vendor/` up to `sharp.lock`.

use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use mago_hash::HashMap;
use rayon::ThreadPool;
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;

use crate::install::InstallError;
use crate::install::Store;
use crate::lock::Lock;
use crate::lock::Package;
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
}

impl fmt::Display for RestoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "this project has no {LOCK}. Run `sharp restore`, and commit it."),
            Self::Behind => write!(
                f,
                "sharp.toml's dependencies changed since {LOCK} was written. Run `sharp restore`, and commit {LOCK}."
            ),
            Self::Lock(message) => f.write_str(message),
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
    pub update: Update,
    /// Whether to leave out the packages only a feature lists, as `sharp publish` does.
    pub production: bool,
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

        let (lock, locked) = match (before, mode) {
            (None, Mode::Locked | Mode::Frozen) => return Err(RestoreError::Missing),
            (Some(lock), Mode::Frozen) => (lock, None),
            (Some(lock), _) if self.update == Update::Nothing && self.answers(&lock) => (lock, None),
            (Some(_), Mode::Locked) => return Err(RestoreError::Behind),
            (before, Mode::Update) => {
                let lock = self.resolve(before.as_ref(), store, &channels()?)?;
                let text = lock.text().map_err(RestoreError::Lock)?;
                fs::write(&path, text).map_err(|cause| RestoreError::File { path, cause })?;
                let count = lock.packages.len();

                (lock, Some(count))
            }
        };
        let installed = self.install(&lock, store)?;

        Ok(Restored { locked, installed })
    }

    /// Whether the lock still answers the project.
    fn answers(&self, lock: &Lock) -> bool {
        let sources_hold = self.sources.iter().all(|source| {
            lock.packages.iter().any(|package| package.name == source.name && source.is_at(&package.url))
        });

        sources_hold && lock.satisfies(&self.request)
    }

    /// Picks the versions, keeping each of `before` that still fits, and fetches the ones it has no hash of.
    fn resolve(&self, before: Option<&Lock>, store: &Store, channels: &[Channel]) -> Result<Lock, RestoreError> {
        let entry = |name: &str| before.and_then(|lock| lock.packages.iter().find(|package| package.name == name));

        let mut request = self.request.clone();
        request.locked = before.map(Lock::versions).unwrap_or_default();
        request.locked.retain(|(name, _)| match &self.update {
            Update::Nothing => true,
            Update::Only(updated) => !updated.contains(name),
            Update::Everything => false,
        });
        let mut hashes = HashMap::default();
        for source in &self.sources {
            let release = if source.folder.is_some() {
                held(&self.folder.join(&source.address), &source.name, &source.address, None)?
            } else {
                // A git entry keeps its commit while its address is the same.
                let locked = entry(&source.name).filter(|package| source.is_at(&package.url));
                let address = locked.map_or(&source.address, |package| &package.url);
                let added = store.add(&source.name, address, None)?;
                hashes.insert(source.name.clone(), added.h1);

                held(&added.folder, &source.name, &added.url, added.named.as_deref())?
            };
            request.fixed.push((source.name.clone(), release));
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
                        None => match entry(&chosen.name)
                            .filter(|package| package.url == url && package.version == chosen.release.written)
                        {
                            Some(package) => package.h1.clone(),
                            None => store.add(&chosen.name, url, None)?.h1,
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
        let packages: Vec<&Package> =
            lock.packages.iter().filter(|package| !self.production || package.features.is_empty()).collect();
        let folders = fetching()?.install(|| {
            packages
                .par_iter()
                .map(|package| {
                    let source = self.sources.iter().find(|source| source.name == package.name);
                    match source.and_then(|source| source.folder) {
                        Some(editable) => Ok((self.folder.join(&package.url), editable)),
                        // With no hash, the entry is a folder's, which `--frozen` installs though the project lists it no more.
                        None if package.h1.is_empty() => Ok((self.folder.join(&package.url), false)),
                        None => Ok((store.get(package, None)?, false)),
                    }
                })
                .collect::<Result<Vec<_>, InstallError>>()
        })?;
        let fetched: Vec<Fetched<'_>> = packages
            .iter()
            .copied()
            .zip(&folders)
            .map(|(package, (files, editable))| Fetched { package, files, editable: *editable })
            .collect();

        write(self.folder, &self.root, &fetched)?;

        Ok(fetched.len())
    }
}
