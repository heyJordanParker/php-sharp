//! Fetches a package's files, keeps them in a cache under the hash `sharp.lock` holds, and refuses any that changed.

use std::fmt;
use std::fs;
use std::io;
use std::io::Cursor;
use std::io::Read;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use mago_database::process::output;
use zip::ZipArchive;

use crate::lock::Package;
use crate::lock::hash;
use crate::login::Logins;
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

/// A package's files as they were first fetched.
#[derive(Debug)]
pub struct Added {
    /// Their folder in the cache.
    pub folder: PathBuf,
    /// Their hash, which a new entry of `sharp.lock` holds.
    pub h1: String,
    /// The address the entry holds. A git repository's ends in the commit the files are of.
    pub url: String,
    /// The version a git branch or tag names, as `dev-main`.
    pub named: Option<String>,
}

/// The folder that keeps the files of each package fetched, `<name>/<hash>`.
pub struct Store {
    folder: PathBuf,
    logins: Logins,
}

impl Store {
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, logins: Logins::none() }
    }

    /// Sends each host the login `logins` holds for it.
    #[must_use]
    pub fn logged_in(mut self, logins: Logins) -> Self {
        self.logins = logins;

        self
    }

    /// Fetches the files at `url`, an archive's address or a git repository's `git+` address, and keeps them.
    ///
    /// # Errors
    ///
    /// When the files can't be fetched or unpacked, or the cache can't be written.
    pub fn add(&self, name: &str, url: &str) -> Result<Added, InstallError> {
        let (unpacked, h1, pinned, named) = self.unpack(name, url)?;

        Ok(Added { folder: self.keep(&unpacked, name, &h1)?, h1, url: pinned, named })
    }

    /// The files of a locked package: the cache's when it has them, which reads no network, and fetched otherwise.
    ///
    /// # Errors
    ///
    /// When the files are not the locked ones, or they can't be had.
    pub fn get(&self, package: &Package) -> Result<PathBuf, InstallError> {
        if !is_package_name(&package.name) {
            return Err(InstallError::Name(package.name.clone()));
        }

        let changed = || InstallError::Changed { name: package.name.clone(), version: package.version.clone() };
        let kept = self.path(&package.name, &package.h1);
        if kept.is_dir() {
            let found = hash(&kept).map_err(|cause| InstallError::Cache { path: kept.clone(), cause })?;

            return if found == package.h1 { Ok(kept) } else { Err(changed()) };
        }

        let (unpacked, h1, ..) = self.unpack(&package.name, &package.url)?;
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

    /// Puts the files at `url` into a folder of this run's own, and hashes them.
    fn unpack(&self, name: &str, url: &str) -> Result<Unpacked, InstallError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);

        if !is_package_name(name) {
            return Err(InstallError::Name(name.to_owned()));
        }

        let part = format!(".part-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let folder = self.folder.join(name).join(part);
        let fetched = match url.strip_prefix("git+") {
            Some(repository) => clone(repository, &folder),
            None => download(url, &self.logins)
                .map_err(InstallError::from)
                .and_then(|archive| extract(&archive, &folder, url))
                .map(|()| (url.to_owned(), None)),
        };
        let unpacked = fetched.and_then(|(pinned, named)| {
            let h1 = hash(&folder).map_err(|cause| InstallError::Cache { path: folder.clone(), cause })?;

            Ok((h1, pinned, named))
        });

        match unpacked {
            Ok((h1, pinned, named)) => Ok((folder, h1, pinned, named)),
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

/// A folder of files just fetched: it, their hash, the address the lock holds and the version the address names.
type Unpacked = (PathBuf, String, String, Option<String>);

/// Puts into `folder` the files of a git repository, written as `<repository>?branch=main&subdirectory=php#<commit>`,
/// every part after the repository being optional. `branch` may be `tag` or `rev`. Gives the address with its commit,
/// and the version the branch or tag names.
fn clone(address: &str, folder: &Path) -> Result<(String, Option<String>), InstallError> {
    let (asked, commit) = address.split_once('#').map_or((address, None), |(asked, commit)| (asked, Some(commit)));
    let (repository, query) = asked.split_once('?').unwrap_or((asked, ""));
    let part = |key: &str| query.split('&').find_map(|part| part.strip_prefix(key)?.strip_prefix('='));
    let url = format!("git+{address}");
    let failed = |cause: String| InstallError::Source(SourceError::Unreachable { url: url.clone(), cause });
    // What git reads as an option is no repository and no name of a commit.
    let reference = commit.or_else(|| part("rev")).or_else(|| part("tag")).or_else(|| part("branch"));
    if repository.starts_with('-') || reference.is_some_and(|reference| reference.starts_with('-')) {
        return Err(failed("it opens with \"-\"".to_owned()));
    }

    let checkout = folder.with_extension("git");
    let git = |arguments: &[&str], inside: Option<&Path>| {
        let mut command = Command::new("git");
        // The files hash the same on every platform, and a repository that wants a login fails rather than waits.
        command.args(["-c", "core.autocrlf=false", "-c", "core.eol=lf"]).env("GIT_TERMINAL_PROMPT", "0");
        if let Some(inside) = inside {
            command.arg("-C").arg(inside);
        }
        let ran = output(command.args(arguments)).map_err(|error| failed(error.to_string()))?;
        if !ran.status.success() {
            let said = String::from_utf8_lossy(&ran.stderr);
            let last = said.trim().lines().last().unwrap_or("git failed").trim_end_matches('.').to_owned();

            return Err(failed(last));
        }

        Ok(String::from_utf8_lossy(&ran.stdout).trim().to_owned())
    };

    let cloned = (|| {
        let to = checkout.to_string_lossy();
        git(&["clone", "--quiet", "--no-checkout", "--", repository, &to], None)?;
        let branch = part("branch").map(|branch| format!("origin/{branch}"));
        let at = commit
            .map(str::to_owned)
            .or_else(|| part("rev").map(str::to_owned))
            .or_else(|| part("tag").map(|tag| format!("refs/tags/{tag}")))
            .or(branch)
            .unwrap_or_else(|| "HEAD".to_owned());
        git(&["checkout", "--quiet", "--detach", &at], Some(&checkout))?;
        let found = git(&["rev-parse", "HEAD"], Some(&checkout))?;
        let named = match (part("tag"), part("branch"), part("rev")) {
            (Some(tag), ..) => Some(tag.to_owned()),
            (None, Some(branch), _) => Some(format!("dev-{branch}")),
            (None, None, Some(_)) => None,
            (None, None, None) => {
                let default = git(&["rev-parse", "--abbrev-ref", "origin/HEAD"], Some(&checkout))?;

                Some(format!("dev-{}", default.trim_start_matches("origin/")))
            }
        };

        let inside = Path::new(part("subdirectory").unwrap_or(""));
        if !inside.components().all(|step| matches!(step, Component::Normal(_))) {
            return Err(failed("its subdirectory is outside it".to_owned()));
        }
        let history = checkout.join(".git");
        fs::remove_dir_all(&history).map_err(|cause| InstallError::Cache { path: history.clone(), cause })?;
        let files = checkout.join(inside);
        // A repository may hold a link where the subdirectory is named, which must not lead out of it.
        let leads = fs::canonicalize(&files).and_then(|files| Ok(files.starts_with(fs::canonicalize(&checkout)?)));
        if !leads.is_ok_and(|inside| inside) {
            return Err(failed("it has no such subdirectory".to_owned()));
        }
        fs::rename(&files, folder).map_err(|cause| InstallError::Cache { path: folder.to_path_buf(), cause })?;

        Ok((format!("git+{asked}#{found}"), named))
    })();
    discard(&checkout);

    cloned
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
