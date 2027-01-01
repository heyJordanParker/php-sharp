//! The packages a project takes from npm. Bun installs them into `vendor/.npm/`, and its own lock is kept inside
//! `sharp.lock`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

use crate::install::extract;
use crate::login::Logins;
use crate::restore::RestoreError;
use crate::source::SourceError;
use crate::source::download;

/// Where a project's npm packages are installed, from its own folder.
pub const FOLDER: &str = "vendor/.npm";

/// What `sharp` itself packs the app's pages with, and reads the packages' types with.
const TOOLS: [(&str, &str); 2] = [("typescript", "^5.9"), ("vite", "^8")];

/// Bun's own lock file.
const BUN_LOCK: &str = "bun.lock";

/// The archive of one Bun release for this machine, and the SHA-256 of that archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BunRelease {
    pub url: String,
    pub sha256: String,
}

impl BunRelease {
    /// The release of Bun that `sharp` installs npm packages with, or `None` on a machine Bun has no build for.
    #[must_use]
    pub fn pinned() -> Option<Self> {
        let (platform, sha256) = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
            ("darwin-aarch64", "f194c2c97c18cf3b1e55b5be86bcc6f31d8fb614e196da266986df44027e6e67")
        } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
            ("darwin-x64", "02fc11bf84ae4fc0ff8b63e744f4e25599a277109e144f65b0e2f491bc9e29d5")
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64", target_env = "musl")) {
            ("linux-aarch64-musl", "b5f0ded586b0df8b01e6ed6747c7e34fe3deed2f3e2a5600c5c43172b2af2d43")
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "musl")) {
            ("linux-x64-musl", "f8fbc2b0bdb495733e70306a627e4ea86d82ae6d4193b7f0a1c941a7c33f7d71")
        } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            ("linux-aarch64", "24f0230bcb70747cf48920197a22ba4e057d67636381a3a764b6a77f7062f159")
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            ("linux-x64", "a88270d43012c3dd0bf41f1977af753851c383b179c889ae1dba822c43533b8e")
        } else {
            return None;
        };
        let url = format!("https://github.com/oven-sh/bun/releases/download/bun-v1.5.0/bun-{platform}.zip");

        Some(Self { url, sha256: sha256.to_owned() })
    }
}

/// The `package.json` of the newest version of the package `name`, or none where npm has no such package.
///
/// # Errors
///
/// When npm can't be reached.
pub fn latest(name: &str) -> Result<Option<Value>, RestoreError> {
    let url = format!("https://registry.npmjs.org/{}/latest", name.replace('/', "%2F"));

    Ok(read_json(&url)?.filter(|manifest| manifest["version"].is_string()))
}

/// The JSON at `url`, or none where the server has none there.
///
/// # Errors
///
/// When the server can't be reached.
pub fn read_json(url: &str) -> Result<Option<Value>, RestoreError> {
    match download(url, &Logins::none()) {
        Ok(text) => Ok(serde_json::from_slice(&text).ok()),
        Err(SourceError::Status { status: 404, .. }) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// What a project takes from npm, and what installs it.
#[derive(Debug, Clone, Default)]
pub struct Npm {
    /// Each package's name and the range asked for it.
    pub dependencies: BTreeMap<String, String>,
    /// `None` on a machine Bun has no build for.
    pub bun: Option<BunRelease>,
    /// The folder `sharp` keeps Bun and the packages it downloaded in.
    pub cache: PathBuf,
}

/// How Bun treats the lock it is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Install<'update> {
    /// Installs the lock as it is.
    Frozen,
    /// Keeps each version of the lock that still fits.
    Keep,
    /// Moves the packages named to their newest versions that fit.
    Newest(&'update [String]),
}

impl Npm {
    /// Writes `dependencies` and the lock `locked` into the project in `project`, installs them and returns the lock as
    /// Bun leaves it.
    pub(crate) fn install(
        &self,
        project: &Path,
        dependencies: &BTreeMap<String, String>,
        locked: Option<&str>,
        install: Install<'_>,
    ) -> Result<String, RestoreError> {
        let folder = project.join(FOLDER);
        let lock = folder.join(BUN_LOCK);
        let tools: BTreeMap<_, _> = TOOLS.into_iter().filter(|(name, _)| !dependencies.contains_key(*name)).collect();
        let manifest = serde_json::json!({ "private": true, "dependencies": dependencies, "devDependencies": tools });
        written(&folder, fs::create_dir_all(&folder))?;
        let file = folder.join("package.json");
        written(&file, fs::write(&file, format!("{manifest:#}\n")))?;
        match locked {
            Some(text) => written(&lock, fs::write(&lock, text))?,
            None => written(&lock, removed(fs::remove_file(&lock)))?,
        }

        let bun = self.program()?;
        let mut command = Command::new(&bun);
        match install {
            Install::Newest(names) => command.arg("update").args(names),
            Install::Frozen => command.args(["install", "--frozen-lockfile"]),
            Install::Keep => command.arg("install"),
        };
        // A package's install scripts are its author's code, which runs nowhere but in the app.
        command.arg("--ignore-scripts").current_dir(&folder).env("BUN_INSTALL_CACHE_DIR", self.cache.join("npm"));
        let ran = mago_database::process::output(&mut command)
            .map_err(|error| RestoreError::Npm(format!("sharp can't run {}: {error}.", bun.display())))?;
        if !ran.status.success() {
            let said = String::from_utf8_lossy(&ran.stderr).trim().to_owned();

            return Err(RestoreError::Npm(format!("Bun couldn't install the npm packages:\n{said}")));
        }

        // An editor, and each tool that reads the app's own JavaScript and CSS, looks for a package here.
        #[cfg(unix)]
        {
            let link = project.join("node_modules");
            if fs::symlink_metadata(&link).is_err() {
                written(&link, std::os::unix::fs::symlink(Path::new(FOLDER).join("node_modules"), &link))?;
            }
        }

        fs::read_to_string(&lock).map_err(|cause| RestoreError::File { path: lock, cause })
    }

    /// Runs the script `script` with `arguments`, both from the folder the packages of the project in `project` are in.
    ///
    /// # Errors
    ///
    /// When Bun can't run, or the script fails, with what it said.
    pub fn run(&self, project: &Path, script: &str, arguments: &[&str]) -> Result<(), RestoreError> {
        let bun = self.program()?;
        let mut command = Command::new(&bun);
        command.arg(script).args(arguments).current_dir(project.join(FOLDER));
        let ran = mago_database::process::output(&mut command)
            .map_err(|error| RestoreError::Npm(format!("sharp can't run {}: {error}.", bun.display())))?;
        let said = String::from_utf8_lossy(&ran.stderr).trim().to_owned();
        if !ran.status.success() {
            return Err(RestoreError::Npm(said));
        }

        Ok(())
    }

    /// The pinned Bun, downloaded on its first use.
    fn program(&self) -> Result<PathBuf, RestoreError> {
        let release = self
            .bun
            .as_ref()
            .ok_or_else(|| RestoreError::Npm("Bun, which installs npm packages, has no build here.".to_owned()))?;
        let kept = self.cache.join("bun").join(&release.sha256);
        let program = kept.join("bun");
        if program.is_file() {
            return Ok(program);
        }

        let archive = download(&release.url, &Logins::none())?;
        let found: String =
            Sha256::digest(&archive).iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat();
        if found != release.sha256 {
            let url = &release.url;

            return Err(RestoreError::Npm(format!("{url} is not the Bun this sharp was built with.")));
        }

        let above = self.cache.join("bun");
        written(&above, fs::create_dir_all(&above))?;
        let unpacked = tempfile::tempdir_in(&above).map_err(|cause| RestoreError::File { path: above, cause })?;
        extract(&archive, unpacked.path(), &release.url)?;
        // Another restore may have kept it first, which leaves the same files there.
        if let Err(cause) = fs::rename(unpacked.path(), &kept)
            && !program.is_file()
        {
            return Err(RestoreError::File { path: kept, cause });
        }

        Ok(program)
    }
}

fn written(path: &Path, done: io::Result<()>) -> Result<(), RestoreError> {
    done.map_err(|cause| RestoreError::File { path: path.to_path_buf(), cause })
}

/// A file that was not there is removed all the same.
pub(crate) fn removed(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}
