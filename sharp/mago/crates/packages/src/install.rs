//! Fetches a package's files, keeps them in a cache under the hash `sharp.lock` holds, and refuses any that changed.

use std::fmt;
use std::fs;
use std::io;
use std::io::Cursor;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use zip::ZipArchive;

use crate::lock::Package;
use crate::lock::hash;
use crate::source::SourceError;
use crate::source::download;
use crate::source::is_package_name;

/// Why a package's files could not be had.
#[derive(Debug)]
pub enum InstallError {
    /// The files are not the ones `sharp.lock` names.
    Changed {
        name: String,
        version: String,
    },
    /// The entry's name is no package name, so it names no folder of the cache.
    Name(String),
    /// The download is no archive of a package.
    Archive {
        url: String,
        cause: String,
    },
    Cache {
        path: PathBuf,
        cause: io::Error,
    },
    Source(SourceError),
}

impl fmt::Display for InstallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed { name, version } => {
                write!(f, "{name} {version} does not match sharp.lock. Its files changed since they were locked.")
            }
            Self::Name(name) => write!(f, "sharp.lock names \"{name}\", which is not a package name."),
            Self::Archive { url, cause } => write!(f, "{url} is not a package's archive: {cause}."),
            Self::Cache { path, cause } => write!(f, "can't write {}: {cause}.", path.display()),
            Self::Source(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for InstallError {}

impl From<SourceError> for InstallError {
    fn from(error: SourceError) -> Self {
        Self::Source(error)
    }
}

/// The folder that keeps the files of each package fetched, `<name>/<hash>`.
pub struct Store {
    folder: PathBuf,
}

impl Store {
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Fetches the archive at `url` and keeps its files, giving their folder and their hash, which a new entry of
    /// `sharp.lock` holds. `token` is the login of the registry the address comes from.
    ///
    /// # Errors
    ///
    /// When the archive can't be fetched or unpacked, or the cache can't be written.
    pub fn add(&self, name: &str, url: &str, token: Option<&str>) -> Result<(PathBuf, String), InstallError> {
        let (unpacked, h1) = self.unpack(name, url, token)?;

        Ok((self.keep(&unpacked, name, &h1)?, h1))
    }

    /// The files of a locked package: the cache's when it has them, which reads no network, and fetched otherwise.
    ///
    /// # Errors
    ///
    /// When the files are not the locked ones, or they can't be had.
    pub fn get(&self, package: &Package, token: Option<&str>) -> Result<PathBuf, InstallError> {
        if !is_package_name(&package.name) {
            return Err(InstallError::Name(package.name.clone()));
        }

        let changed = || InstallError::Changed { name: package.name.clone(), version: package.version.clone() };
        let kept = self.path(&package.name, &package.h1);
        if kept.is_dir() {
            let found = hash(&kept).map_err(|cause| InstallError::Cache { path: kept.clone(), cause })?;

            return if found == package.h1 { Ok(kept) } else { Err(changed()) };
        }

        let (unpacked, h1) = self.unpack(&package.name, &package.url, token)?;
        if h1 != package.h1 {
            discard(&unpacked);

            return Err(changed());
        }

        self.keep(&unpacked, &package.name, &h1)
    }

    fn path(&self, name: &str, h1: &str) -> PathBuf {
        // The digest is base64, whose `/` would name a folder.
        self.folder.join(name).join(h1.replace(':', "-").replace('/', "_"))
    }

    /// Unpacks the archive at `url` into a folder of this run's own, and hashes it.
    fn unpack(&self, name: &str, url: &str, token: Option<&str>) -> Result<(PathBuf, String), InstallError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let archive = download(url, token)?;
        let part = format!(".part-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = self.folder.join(name).join(part);
        let unpacked = extract(&archive, &folder, url)
            .and_then(|()| hash(&folder).map_err(|cause| InstallError::Cache { path: folder.clone(), cause }));

        match unpacked {
            Ok(h1) => Ok((folder, h1)),
            Err(error) => {
                discard(&folder);

                Err(error)
            }
        }
    }

    /// Moves an unpacked folder to where its hash names it. Another run may have put the same files there first.
    fn keep(&self, unpacked: &Path, name: &str, h1: &str) -> Result<PathBuf, InstallError> {
        let kept = self.path(name, h1);
        if let Err(cause) = fs::rename(unpacked, &kept) {
            discard(unpacked);
            if !kept.is_dir() {
                return Err(InstallError::Cache { path: kept, cause });
            }
        }

        Ok(kept)
    }
}

/// Removes a folder this run unpacked and does not keep. One that stays costs disk and nothing else.
fn discard(folder: &Path) {
    drop(fs::remove_dir_all(folder));
}

/// Writes the files of the zip `archive` into `folder`. An archive whose files all sit in one folder, as a forge's
/// does, is unpacked without it.
fn extract(archive: &[u8], folder: &Path, url: &str) -> Result<(), InstallError> {
    let refused = |cause: String| InstallError::Archive { url: url.to_owned(), cause };
    let written = |path: &Path| {
        let path = path.to_path_buf();

        move |cause| InstallError::Cache { path, cause }
    };
    let mut zip = ZipArchive::new(Cursor::new(archive)).map_err(|error| refused(error.to_string()))?;

    let mut entries = Vec::new();
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|error| refused(error.to_string()))?;
        let path = entry
            .enclosed_name()
            .ok_or_else(|| refused(format!("\"{}\" is outside the package", entry.name().unwrap_or_default())))?;
        entries.push((index, path, entry.is_dir()));
    }
    let top = entries.first().and_then(|(_, path, _)| path.components().next()).map(|first| PathBuf::from(&first));
    let wrapped = top
        .filter(|top| entries.iter().all(|(_, path, is_folder)| path.starts_with(top) && (*is_folder || path != top)));

    fs::create_dir_all(folder).map_err(written(folder))?;
    let mut links = Vec::new();
    for (index, path, is_folder) in entries {
        let path = wrapped.as_ref().and_then(|top| path.strip_prefix(top).ok()).unwrap_or(&path);
        let target = folder.join(path);
        if is_folder {
            fs::create_dir_all(&target).map_err(written(&target))?;
            continue;
        }

        let mut entry = zip.by_index(index).map_err(|error| refused(error.to_string()))?;
        let mode = entry.unix_mode().unwrap_or(0);
        let mut holds = Vec::new();
        entry.read_to_end(&mut holds).map_err(|error| refused(error.to_string()))?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(written(parent))?;
        }
        // Links are made after every file, so no file is ever written through one.
        if mode & 0o170_000 == 0o120_000 {
            links.push((target, holds));
            continue;
        }

        fs::write(&target, holds).map_err(written(&target))?;
        #[cfg(unix)]
        if mode & 0o111 != 0 {
            use std::os::unix::fs::PermissionsExt;

            fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).map_err(written(&target))?;
        }
    }

    link(folder, links, url)
}

/// Makes each link of an archive, and refuses one that leads out of the package.
#[cfg(unix)]
fn link(folder: &Path, links: Vec<(PathBuf, Vec<u8>)>, url: &str) -> Result<(), InstallError> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let written = |path: &Path| {
        let path = path.to_path_buf();

        move |cause| InstallError::Cache { path, cause }
    };
    for (path, to) in &links {
        std::os::unix::fs::symlink(OsStr::from_bytes(to), path).map_err(written(path))?;
    }

    let root = fs::canonicalize(folder).map_err(written(folder))?;
    for (path, _) in &links {
        // A link to nothing has no place to check, so it is refused too.
        if !fs::canonicalize(path).is_ok_and(|leads| leads.starts_with(&root)) {
            return Err(InstallError::Archive {
                url: url.to_owned(),
                cause: "it links outside the package".to_owned(),
            });
        }
    }

    Ok(())
}

/// Where a link can't be made, its file holds the path it names, which hashes as the link does.
#[cfg(not(unix))]
fn link(_: &Path, links: Vec<(PathBuf, Vec<u8>)>, _: &str) -> Result<(), InstallError> {
    for (path, to) in links {
        fs::write(&path, to).map_err(|cause| InstallError::Cache { path: path.clone(), cause })?;
    }

    Ok(())
}
