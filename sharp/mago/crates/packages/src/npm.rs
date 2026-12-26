//! The packages a project takes from npm. Bun installs them into `vendor/.npm/`, and its own lock is kept inside
//! `sharp.lock`.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;

use sha2::Digest;
use sha2::Sha256;

use crate::install::extract;
use crate::login::Logins;
use crate::restore::RestoreError;
use crate::source::download;

/// Where a project's npm packages are installed, from its own folder.
pub const FOLDER: &str = "vendor/.npm";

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
        let manifest = serde_json::json!({ "private": true, "dependencies": dependencies });
        written(&folder, fs::create_dir_all(&folder))?;
        let file = folder.join("package.json");
        written(&file, fs::write(&file, format!("{manifest:#}\n")))?;
        match locked {
            Some(text) => written(&lock, fs::write(&lock, text))?,
            None => written(&lock, removed(fs::remove_file(&lock)))?,
        }

        let arguments: Vec<&str> = match install {
            Install::Newest(names) => std::iter::once("update").chain(names.iter().map(String::as_str)).collect(),
            Install::Frozen => vec!["install", "--frozen-lockfile"],
            Install::Keep => vec!["install"],
        };
        // A package's install scripts are its author's code, which runs nowhere but in the app.
        let ran = self.run(project, &[arguments.as_slice(), &["--ignore-scripts"]].concat())?;
        if !ran.status.success() {
            let said = String::from_utf8_lossy(&ran.stderr).trim().to_owned();

            return Err(RestoreError::Npm(format!("Bun couldn't install the npm packages:\n{said}")));
        }

        fs::read_to_string(&lock).map_err(|cause| RestoreError::File { path: lock, cause })
    }

    /// The part of Node that keeps the installed package `name` out of a browser, as packing it for one names it.
    pub(crate) fn needs_node(&self, project: &Path, name: &str) -> Result<Option<String>, RestoreError> {
        let folder = project.join(FOLDER);
        let entry = folder.join("entry.js");
        let imported = serde_json::Value::from(name);
        written(&entry, fs::write(&entry, format!("import * as all from {imported};\nconsole.log(all);\n")))?;
        let ran = self.run(project, &["build", "entry.js", "--target=browser", "--outfile=packed.js"])?;
        for file in [entry, folder.join("packed.js")] {
            written(&file, removed(fs::remove_file(&file)))?;
        }

        Ok(node_parts(&String::from_utf8_lossy(&ran.stderr)).into_iter().next())
    }

    /// The packages that draw the components of the installed package `name`: for each peer it needs, Astro's
    /// integration of that name, when it names the same peer.
    ///
    /// # Errors
    ///
    /// When the package's `package.json` can't be read, or Bun can't run.
    pub fn integrations(&self, project: &Path, name: &str) -> Result<Vec<String>, RestoreError> {
        let manifest = manifest(project, name)?;
        let optional = |peer: &str| {
            let said = manifest.get("peerDependenciesMeta").and_then(|meta| meta.get(peer));

            said.and_then(|peer| peer.get("optional")).and_then(serde_json::Value::as_bool) == Some(true)
        };
        let mut integrations = Vec::new();
        for peer in manifest.get("peerDependencies").and_then(serde_json::Value::as_object).into_iter().flatten() {
            let peer = peer.0.as_str();
            // A scoped peer, as `@types/react`, is no framework.
            if peer.starts_with('@') || optional(peer) {
                continue;
            }
            let integration = format!("@astrojs/{peer}");
            let ran = self.run(project, &["info", &integration, "peerDependencies", "--json"])?;
            let peers = serde_json::from_slice::<serde_json::Value>(&ran.stdout).ok();
            if integration != name && ran.status.success() && peers.is_some_and(|peers| peers.get(peer).is_some()) {
                integrations.push(integration);
            }
        }

        Ok(integrations)
    }

    /// Runs Bun in the project's npm folder.
    fn run(&self, project: &Path, arguments: &[&str]) -> Result<Output, RestoreError> {
        let bun = self.program()?;
        let mut command = Command::new(&bun);
        command.args(arguments).current_dir(project.join(FOLDER)).env("BUN_INSTALL_CACHE_DIR", self.cache.join("npm"));

        mago_database::process::output(&mut command)
            .map_err(|error| RestoreError::Npm(format!("sharp can't run {}: {error}.", bun.display())))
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

/// The `package.json` of the npm package `name` that the project in `project` holds.
///
/// # Errors
///
/// When it can't be read or parsed.
pub fn manifest(project: &Path, name: &str) -> Result<serde_json::Value, RestoreError> {
    let file = project.join(FOLDER).join("node_modules").join(name).join("package.json");
    let text = fs::read(&file).map_err(|error| RestoreError::Npm(format!("sharp can't read {name}: {error}.")))?;

    serde_json::from_slice(&text)
        .map_err(|error| RestoreError::Npm(format!("Failed to parse {name}'s package.json: {error}")))
}

/// Each part of Node that Bun says a browser build lacks, in name order.
fn node_parts(said: &str) -> BTreeSet<String> {
    ["Node.js builtin: \"", "polyfill for module \""]
        .iter()
        .flat_map(|before| said.split(before).skip(1))
        .filter_map(|after| after.split('"').next())
        .map(|part| part.trim_start_matches("node:").to_owned())
        .collect()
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
