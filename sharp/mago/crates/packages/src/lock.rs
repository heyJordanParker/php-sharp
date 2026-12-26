//! `sharp.lock`: the exact packages a project restores, and the hash of each one's files.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

use crate::solve::Chosen;
use crate::solve::Request;
use crate::solve::solve;
use crate::source::Release;
use crate::version::Version;

/// The one form of `sharp.lock` there is.
const FORM: u32 = 1;

/// The environment a restore with no other named installs.
pub const DEFAULT: &str = "default";

type Links = BTreeMap<String, String>;

/// One package as locked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Package {
    /// The name. The key says which kind of package it is.
    #[serde(rename = "composer")]
    pub name: String,
    /// The version as published.
    pub version: String,
    /// The channel the project pins it to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// The features that ask for it, when `[dependencies]` doesn't, so publishing leaves it out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// Where its files are fetched from.
    pub url: String,
    /// The hash of its files, `h1:` and the digest of every file's own. Empty for a folder of this machine's, whose
    /// files are read as they are.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub h1: String,
    /// The version a branch stands for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Links::is_empty")]
    pub require: Links,
    #[serde(default, skip_serializing_if = "Links::is_empty")]
    pub replace: Links,
    #[serde(default, skip_serializing_if = "Links::is_empty")]
    pub provide: Links,
    #[serde(default, skip_serializing_if = "Links::is_empty")]
    pub conflict: Links,
}

impl Package {
    /// The package of an answer, with the hash of its fetched files. `pinned` is the channel the project names for it.
    #[must_use]
    pub fn new(chosen: &Chosen, pinned: Option<&str>, h1: String) -> Self {
        let release = &chosen.release;
        let links = |kind| release.links(kind).map(|(name, range)| (name.to_owned(), range.to_owned())).collect();
        let alias = release
            .fields
            .get("extra")
            .and_then(|extra| extra.get("branch-alias"))
            .and_then(|aliases| aliases.get(&release.written))
            .and_then(Value::as_str)
            .map(str::to_owned);

        Self {
            name: chosen.name.clone(),
            version: release.written.clone(),
            channel: pinned.map(str::to_owned),
            features: chosen.features.clone(),
            url: release.url().unwrap_or_default().to_owned(),
            h1,
            alias,
            require: links("require"),
            replace: links("replace"),
            provide: links("provide"),
            conflict: links("conflict"),
        }
    }

    /// The release this entry pins, as far as the solver reads one.
    fn release(&self) -> Option<Release> {
        let object = |links: &Links| {
            Value::Object(links.iter().map(|(name, range)| (name.clone(), Value::from(range.as_str()))).collect())
        };
        let mut fields = Map::new();
        fields.insert("require".to_owned(), object(&self.require));
        fields.insert("replace".to_owned(), object(&self.replace));
        fields.insert("provide".to_owned(), object(&self.provide));
        fields.insert("conflict".to_owned(), object(&self.conflict));
        if let Some(alias) = &self.alias {
            let aliases = Map::from_iter([(self.version.clone(), Value::from(alias.as_str()))]);
            let extra = Map::from_iter([("branch-alias".to_owned(), Value::Object(aliases))]);
            fields.insert("extra".to_owned(), Value::Object(extra));
        }

        Some(Release { version: Version::parse(&self.version)?, written: self.version.clone(), released: None, fields })
    }
}

/// What one environment takes from npm: what was asked, and Bun's own lock of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Npm {
    pub dependencies: Links,
    pub bun: String,
}

/// The packages of one environment, each by the key and name its entry has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Environment {
    pub packages: Vec<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub npm: Option<Npm>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lock {
    version: u32,
    pub environments: BTreeMap<String, Environment>,
    pub packages: Vec<Package>,
}

impl Lock {
    /// A lock whose default environment holds every one of `packages`.
    #[must_use]
    pub fn new(mut packages: Vec<Package>) -> Self {
        packages.sort_by(|a, b| a.name.cmp(&b.name));
        let names = packages.iter().map(|package| BTreeMap::from([("composer".to_owned(), package.name.clone())]));
        let environment = Environment { packages: names.collect(), npm: None };
        let environments = BTreeMap::from([(DEFAULT.to_owned(), environment)]);

        Self { version: FORM, environments, packages }
    }

    /// The lock of a workspace, whose environment of each name holds what that project's own lock would. A package
    /// two of them pin alike is written once.
    #[must_use]
    pub fn joined(projects: &BTreeMap<String, Lock>) -> Self {
        let mut packages: Vec<Package> = Vec::new();
        for package in projects.values().flat_map(|lock| &lock.packages) {
            let package = Package { features: Vec::new(), ..package.clone() };
            if !packages.contains(&package) {
                packages.push(package);
            }
        }
        packages.sort_by(|a, b| (&a.name, &a.version, &a.url).cmp(&(&b.name, &b.version, &b.url)));

        let entry = |package: &Package| {
            let mut entry = BTreeMap::from([("composer".to_owned(), package.name.clone())]);
            // A name the lock holds twice is told apart by its version and address.
            if packages.iter().filter(|other| other.name == package.name).count() > 1 {
                entry.insert("version".to_owned(), package.version.clone());
                entry.insert("url".to_owned(), package.url.clone());
            }
            if !package.features.is_empty() {
                entry.insert("features".to_owned(), package.features.join(","));
            }

            entry
        };
        let environments = projects
            .iter()
            .map(|(name, lock)| {
                let packages = lock.packages.iter().map(entry).collect();

                (name.clone(), Environment { packages, npm: lock.npm().cloned() })
            })
            .collect();

        Self { version: FORM, environments, packages }
    }

    /// The lock of the environment `name` alone, as its project's own lock would be, or `None` when this lock has no
    /// such environment.
    #[must_use]
    pub fn environment(&self, name: &str) -> Option<Self> {
        let environment = self.environments.get(name)?;
        let packages = environment.packages.iter().filter_map(|entry| {
            let is = |key: &str, value: &str| entry.get(key).is_none_or(|written| written == value);
            let package = self.packages.iter().find(|package| {
                entry.get("composer") == Some(&package.name)
                    && is("version", &package.version)
                    && is("url", &package.url)
            })?;
            let features = entry.get("features").map(|features| features.split(',').map(str::to_owned).collect());

            Some(Package { features: features.unwrap_or_default(), ..package.clone() })
        });

        Some(Self::new(packages.collect()).with_npm(environment.npm.clone()))
    }

    /// What a project's own lock takes from npm.
    #[must_use]
    pub fn npm(&self) -> Option<&Npm> {
        self.environments.get(DEFAULT).and_then(|environment| environment.npm.as_ref())
    }

    /// This lock of one project, taking `npm` from npm.
    #[must_use]
    pub fn with_npm(mut self, npm: Option<Npm>) -> Self {
        if let Some(environment) = self.environments.get_mut(DEFAULT) {
            environment.npm = npm;
        }

        self
    }

    /// Reads the text of a `sharp.lock`.
    ///
    /// # Errors
    ///
    /// When the text is no lock of the form this `sharp` writes.
    pub fn parse(text: &str) -> Result<Self, String> {
        let lock: Self = serde_norway::from_str(text).map_err(|error| format!("sharp.lock can't be read: {error}."))?;
        if lock.version != FORM {
            let found = lock.version;
            return Err(format!("sharp.lock is version {found}, and this sharp reads version {FORM}. Update sharp."));
        }

        Ok(lock)
    }

    /// The text of the file.
    ///
    /// # Errors
    ///
    /// When the lock can't be written as YAML.
    pub fn text(&self) -> Result<String, String> {
        serde_norway::to_string(self).map_err(|error| format!("sharp.lock can't be written: {error}."))
    }

    /// The version each package is locked at, for a solve to keep.
    #[must_use]
    pub fn versions(&self) -> Vec<(String, Version)> {
        self.packages
            .iter()
            .filter_map(|package| Some((package.name.clone(), Version::parse(&package.version)?)))
            .collect()
    }

    /// Whether the lock still answers `request`: its packages satisfy everything asked, and it holds no other. A
    /// restore of such a lock reads no registry and resolves nothing.
    #[must_use]
    pub fn satisfies(&self, request: &Request) -> bool {
        let pins_hold = request.requires.iter().all(|listed| {
            let locked = self.packages.iter().find(|package| package.name == listed.name);

            locked.is_none_or(|package| package.channel == listed.channel)
        });
        let Some(fixed) = self
            .packages
            .iter()
            .map(|package| Some((package.name.clone(), package.release()?)))
            .collect::<Option<Vec<_>>>()
        else {
            return false;
        };
        // The locked releases are the only ones there are, so no channel is read and no date or advisory applies.
        let now = &request.fixed;
        let locked = fixed.into_iter().filter(|(name, _)| now.iter().all(|(fixed, _)| fixed != name));
        let locked_only = Request { fixed: locked.chain(now.clone()).collect(), ..request.clone() };

        pins_hold
            && solve(&locked_only, &[]).is_ok_and(|chosen| {
                chosen.len() == self.packages.len()
                    && chosen.iter().all(|chosen| {
                        self.packages
                            .iter()
                            .any(|package| package.name == chosen.name && package.features == chosen.features)
                    })
            })
    }
}

/// The `h1:` hash of the files under `folder`: the digest of one line per file, its own digest and its path, in path
/// order. It names what the files hold, not how an archive packed them.
///
/// # Errors
///
/// When a file can't be read, or a path is not UTF-8.
pub fn hash(folder: &Path) -> io::Result<String> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(inside) = folders.pop() {
        for entry in fs::read_dir(inside)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                folders.push(entry.path());
                continue;
            }

            let path = entry.path();
            let name = path.strip_prefix(folder).ok().and_then(Path::to_str).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, format!("{} is not a UTF-8 path", path.display()))
            })?;
            // A link is what it points at, which may be nothing.
            let holds = if entry.file_type()?.is_symlink() {
                fs::read_link(&path)?.into_os_string().into_encoded_bytes()
            } else {
                fs::read(&path)?
            };
            files.push((name.replace(std::path::MAIN_SEPARATOR, "/"), Sha256::digest(holds)));
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut lines = Sha256::new();
    for (name, digest) in files {
        for byte in digest {
            lines.update(format!("{byte:02x}"));
        }
        lines.update(format!("  {name}\n"));
    }

    Ok(format!("h1:{}", STANDARD.encode(lines.finalize())))
}
