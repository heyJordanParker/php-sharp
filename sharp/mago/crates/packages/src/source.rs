//! Where a package comes from. A registry is read through the protocol Packagist publishes: a `packages.json` that
//! either names one metadata file per package or lists the packages itself.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;

use chrono::DateTime;
use chrono::Utc;
use serde_json::Map;
use serde_json::Value;
use ureq::Agent;
use ureq::config::RedirectAuthHeaders;

use crate::login::Logins;
use crate::login::host;

use crate::version::Set;
use crate::version::Version;
use crate::version::constraint;

/// The registry the channel `packagist` names.
pub const PACKAGIST: &str = "https://repo.packagist.org";

/// The largest answer read from a registry.
const LARGEST: u64 = 256 << 20;

/// Why a source could not be read.
#[derive(Debug)]
pub enum SourceError {
    /// The registry wants a login that was not sent, or does not accept the one that was.
    Refused { host: String, project: String, logged_in: bool },
    /// The file that holds the logins can't be read.
    Login(String),
    /// The registry answered a status that is neither the file nor its absence.
    Status { url: String, status: u16 },
    /// No answer came.
    Unreachable { url: String, cause: String },
    /// The files of a git, folder or archive source are another package than the one asked for.
    Named { name: String, url: String, holds: String },
    /// The files of a git, folder or archive source hold no package.
    Manifest { url: String, cause: String },
    /// The answer is not what a registry serves.
    Malformed { url: String, cause: String },
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused { host, project, logged_in: false } => {
                write!(f, "{host} refused {project}: no login for it. Run: sharp auth login {host}")
            }
            Self::Refused { host, project, logged_in: true } => {
                write!(f, "{host} refused {project}: this login may not read it.")
            }
            Self::Login(message) => f.write_str(message),
            Self::Status { url, status } => write!(f, "{url} answered {status}."),
            Self::Unreachable { url, cause } => write!(f, "can't reach {url}: {cause}."),
            Self::Named { name, url, holds } => {
                write!(f, "sharp.toml names \"{name}\", and {url} holds \"{holds}\". Write \"{holds}\" in sharp.toml.")
            }
            Self::Manifest { url, cause } => write!(f, "{url}'s composer.json can't be read: {cause}."),
            Self::Malformed { url, cause } => write!(f, "{url} is not a package registry's file: {cause}."),
        }
    }
}

impl std::error::Error for SourceError {}

/// One release of a package, as its registry describes it.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    /// The version as published, as `v3.8.1`.
    pub written: String,
    /// When it was published. A registry may give none.
    pub released: Option<DateTime<Utc>>,
    /// Every field the registry gives, which the installed package's record repeats.
    pub fields: Map<String, Value>,
}

impl Release {
    fn new(fields: Map<String, Value>) -> Option<Self> {
        let written = fields.get("version")?.as_str()?.to_owned();
        let normalized = fields.get("version_normalized").and_then(Value::as_str);
        let version = normalized.and_then(Version::parse).or_else(|| Version::parse(&written))?;
        let released = fields
            .get("time")
            .and_then(Value::as_str)
            .and_then(|time| DateTime::parse_from_rfc3339(time).ok())
            .map(|time| time.to_utc());

        Some(Self { version, written, released, fields })
    }

    /// Where its files are fetched from.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.fields.get("dist")?.get("url")?.as_str()
    }

    /// The names and ranges of one of `require`, `replace`, `provide` and `conflict`, as written.
    pub fn links(&self, kind: &str) -> impl Iterator<Item = (&str, &str)> {
        self.fields
            .get(kind)
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, range)| Some((name.as_str(), range.as_str()?)))
    }
}

/// The one release the files of a git, folder or archive source hold.
///
/// It is read from their `composer.json`, and `name` is the key of the entry in `sharp.toml`, which the package takes
/// when the files name none. `named` is the version a git branch or tag gives, which the file's own does
/// not replace, and `url` is what `sharp.lock` keeps.
///
/// # Errors
///
/// When the folder's `composer.json` can't be read, names another package than `name`, or has a version that is none.
pub fn held(folder: &Path, name: &str, url: &str, named: Option<&str>) -> Result<Release, SourceError> {
    let malformed = |cause: String| SourceError::Manifest { url: url.to_owned(), cause };
    let mut fields: Map<String, Value> = match fs::read(folder.join("composer.json")) {
        Ok(text) => serde_json::from_slice(&text).map_err(|error| malformed(error.to_string()))?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
        Err(error) => return Err(malformed(error.to_string())),
    };
    if let Some(holds) = fields.get("name").and_then(Value::as_str).filter(|holds| *holds != name) {
        // A git package's address as `sharp.toml` writes it.
        let written = url.strip_prefix("git+").map_or(url, |url| url.split(['?', '#']).next().unwrap_or(url));

        return Err(SourceError::Named { name: name.to_owned(), url: written.to_owned(), holds: holds.to_owned() });
    }
    fields.insert("name".to_owned(), Value::from(name));
    let written = named.or_else(|| fields.get("version").and_then(Value::as_str)).unwrap_or("dev-main").to_owned();
    fields.insert("version".to_owned(), Value::from(written.as_str()));
    fields.remove("version_normalized");
    fields.insert("dist".to_owned(), serde_json::json!({ "url": url }));

    Release::new(fields).ok_or_else(|| malformed(format!("\"{written}\" is not a version")))
}

/// A known vulnerability, and the versions it affects.
#[derive(Debug, Clone)]
pub struct Advisory {
    pub id: String,
    pub cve: Option<String>,
    pub link: Option<String>,
    pub severity: Option<String>,
    pub affected: Set,
}

/// How a registry hands out its packages.
enum Index {
    /// One file per package, at this address with `%package%` replaced.
    Files(String),
    /// Every package in `packages.json` itself, by name.
    Listed(BTreeMap<String, Vec<Release>>),
}

/// A registry of packages, read over HTTP. What it serves is kept in `cache` and asked for again only when it changed.
pub struct Registry {
    url: String,
    cache: PathBuf,
    logins: Logins,
    agent: Agent,
    index: Index,
    advisories: Option<String>,
}

impl Registry {
    /// Reads the `packages.json` of the registry at `url`, sending each host the login `logins` holds for it.
    ///
    /// # Errors
    ///
    /// When the registry gives no `packages.json`.
    pub fn open(url: &str, cache: PathBuf, logins: &Logins) -> Result<Self, SourceError> {
        let url = url.trim_end_matches('/').to_owned();
        let agent = agent();
        let mut registry =
            Self { url, cache, logins: logins.clone(), agent, index: Index::Files(String::new()), advisories: None };

        let root = format!("{}/packages.json", registry.url);
        let document = registry.json(&root)?.ok_or_else(|| SourceError::Status { url: root.clone(), status: 404 })?;
        registry.advisories = document
            .pointer("/security-advisories/api-url")
            .and_then(Value::as_str)
            .map(|address| registry.address(address));
        registry.index = match document.get("metadata-url").and_then(Value::as_str) {
            Some(address) => Index::Files(registry.address(address)),
            None => match document.get("packages") {
                Some(Value::Object(packages)) => Index::Listed(listed(packages)),
                Some(Value::Array(empty)) if empty.is_empty() => Index::Listed(BTreeMap::new()),
                _ => {
                    return Err(SourceError::Malformed {
                        url: root,
                        cause: "it has no `metadata-url` and no `packages`".to_owned(),
                    });
                }
            },
        };

        Ok(registry)
    }

    /// Where the registry is.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The releases of the package `name`, and its branches too when `branches` asks for them. None when the registry
    /// has no such package.
    ///
    /// # Errors
    ///
    /// When the registry can't be read.
    pub fn releases(&self, name: &str, branches: bool) -> Result<Vec<Release>, SourceError> {
        if !is_package_name(name) {
            return Ok(Vec::new());
        }

        let template = match &self.index {
            Index::Listed(packages) => {
                let releases = packages.get(name).into_iter().flatten();

                return Ok(releases
                    .filter(|release| branches || !matches!(release.version, Version::Branch(_)))
                    .cloned()
                    .collect());
            }
            Index::Files(template) => template,
        };

        let mut releases = Vec::new();
        let files = [Some(name.to_owned()), branches.then(|| format!("{name}~dev"))];
        for file in files.into_iter().flatten() {
            let url = template.replace("%package%", &file);
            if let Some(document) = self.json(&url)? {
                let changes = document.get("packages").and_then(|packages| packages.get(name));
                let minified = document.get("minified").is_some();
                releases.extend(expanded(changes, minified).into_iter().filter_map(Release::new));
            }
        }

        Ok(releases)
    }

    /// The known vulnerabilities of each of `names` that has one. A registry with no list of them gives none.
    ///
    /// # Errors
    ///
    /// When the registry's list can't be read.
    pub fn advisories(&self, names: &[&str]) -> Result<BTreeMap<String, Vec<Advisory>>, SourceError> {
        let Some(url) = &self.advisories else { return Ok(BTreeMap::new()) };
        if names.is_empty() {
            return Ok(BTreeMap::new());
        }

        let form: Vec<(&str, &str)> = names.iter().map(|name| ("packages[]", *name)).collect();
        let login = self.logins.of(url).map_err(SourceError::Login)?;
        let answer = self.answer(url, || {
            let mut request = self.agent.post(url).header("User-Agent", user_agent());
            if let Some(login) = &login {
                request = request.header("Authorization", login.header());
            }

            request.send_form(form.iter().copied())
        })?;
        let body = self.read(url, answer)?;
        let document: Value = parse(url, &body)?;

        let mut advisories = BTreeMap::new();
        for (name, entries) in document.get("advisories").and_then(Value::as_object).into_iter().flatten() {
            let entries: Vec<&Value> = match entries {
                Value::Array(entries) => entries.iter().collect(),
                Value::Object(entries) => entries.values().collect(),
                _ => Vec::new(),
            };
            let entries = entries.iter().filter_map(|entry| {
                Some(Advisory {
                    id: entry.get("advisoryId")?.as_str()?.to_owned(),
                    cve: entry.get("cve").and_then(Value::as_str).map(str::to_owned),
                    link: entry.get("link").and_then(Value::as_str).map(str::to_owned),
                    severity: entry.get("severity").and_then(Value::as_str).map(str::to_owned),
                    affected: constraint(entry.get("affectedVersions")?.as_str()?)?,
                })
            });
            advisories.insert(name.clone(), entries.collect());
        }

        Ok(advisories)
    }

    /// An address `packages.json` writes: whole, from the host's root, or beside `packages.json`.
    fn address(&self, written: &str) -> String {
        if written.contains("://") {
            return written.to_owned();
        }

        let host = self.url.find("://").map_or(0, |scheme| scheme + 3);
        match written.strip_prefix('/') {
            Some(path) => {
                let end = self.url[host..].find('/').map_or(self.url.len(), |slash| host + slash);

                format!("{}/{path}", &self.url[..end])
            }
            None => format!("{}/{written}", self.url),
        }
    }

    /// The JSON at `url`, from the cache when the registry says it did not change. `None` when there is no such file.
    fn json(&self, url: &str) -> Result<Option<Value>, SourceError> {
        let file = self.cache.join(file_name(url));
        let stamp = self.cache.join(format!("{}.modified", file_name(url)));
        let since = fs::read_to_string(&stamp).ok().filter(|_| file.exists());

        let login = self.logins.of(url).map_err(SourceError::Login)?;
        let answer = self.answer(url, || {
            let mut request = self.agent.get(url).header("User-Agent", user_agent());
            if let Some(login) = &login {
                request = request.header("Authorization", login.header());
            }
            if let Some(since) = &since {
                request = request.header("If-Modified-Since", since.trim());
            }

            request.call()
        })?;

        let status = answer.status().as_u16();
        if status == 404 {
            return Ok(None);
        }
        if status == 304
            && let Ok(body) = fs::read(&file)
        {
            return parse(url, &body).map(Some);
        }

        let modified = answer.headers().get("last-modified").and_then(|value| value.to_str().ok()).map(str::to_owned);
        let body = self.read(url, answer)?;
        let document = parse(url, &body)?;

        // A cache that can't be written costs the next run a download, and nothing else.
        if fs::create_dir_all(&self.cache).is_ok()
            && fs::write(&file, &body).is_ok()
            && let Some(modified) = modified
        {
            drop(fs::write(stamp, modified));
        }

        Ok(Some(document))
    }

    /// The body of an answer that holds what was asked for.
    fn read(&self, url: &str, mut answer: ureq::http::Response<ureq::Body>) -> Result<Vec<u8>, SourceError> {
        let status = answer.status().as_u16();
        if matches!(status, 401 | 403) {
            return Err(refused(url, &self.logins)?);
        }
        if status != 200 {
            return Err(SourceError::Status { url: url.to_owned(), status });
        }

        answer
            .body_mut()
            .with_config()
            .limit(LARGEST)
            .read_to_vec()
            .map_err(|error| SourceError::Unreachable { url: url.to_owned(), cause: error.to_string() })
    }

    /// The answer to the request `send` makes. A connection that drops is tried once more, since a server closes the
    /// connections it kept open.
    fn answer(
        &self,
        url: &str,
        send: impl Fn() -> Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    ) -> Result<ureq::http::Response<ureq::Body>, SourceError> {
        send()
            .or_else(|_| send())
            .map_err(|error| SourceError::Unreachable { url: url.to_owned(), cause: error.to_string() })
    }
}

fn parse(url: &str, body: &[u8]) -> Result<Value, SourceError> {
    serde_json::from_slice(body)
        .map_err(|error| SourceError::Malformed { url: url.to_owned(), cause: error.to_string() })
}

/// Who asks: this `sharp` and its release, which `release.yml` builds as `MAGO_RELEASE`.
fn user_agent() -> String {
    format!("sharp/{}", option_env!("MAGO_RELEASE").unwrap_or(env!("CARGO_PKG_VERSION")))
}

/// The bytes at `url`, an archive a registry's release names.
///
/// # Errors
///
/// When the address can't be reached, or gives no file.
pub fn download(url: &str, logins: &Logins) -> Result<Vec<u8>, SourceError> {
    let unreachable = |cause: ureq::Error| SourceError::Unreachable { url: url.to_owned(), cause: cause.to_string() };
    let mut request = agent().get(url).header("User-Agent", user_agent());
    if let Some(login) = logins.of(url).map_err(SourceError::Login)? {
        request = request.header("Authorization", login.header());
    }
    let mut answer = request.call().map_err(unreachable)?;

    let status = answer.status().as_u16();
    if matches!(status, 401 | 403) {
        return Err(refused(url, logins)?);
    }
    if status != 200 {
        return Err(SourceError::Status { url: url.to_owned(), status });
    }

    answer.body_mut().with_config().limit(LARGEST).read_to_vec().map_err(unreachable)
}

/// A client whose redirects carry a login to the same host alone.
fn agent() -> Agent {
    Agent::config_builder()
        .max_idle_connections_per_host(10)
        .http_status_as_error(false)
        .redirect_auth_headers(RedirectAuthHeaders::SameHost)
        .build()
        .into()
}

/// What a 401 or 403 from `url` says.
fn refused(url: &str, logins: &Logins) -> Result<SourceError, SourceError> {
    Ok(SourceError::Refused {
        host: host(url).unwrap_or_else(|| url.to_owned()),
        project: logins.project().to_owned(),
        logged_in: logins.of(url).map_err(SourceError::Login)?.is_some(),
    })
}

/// The releases a package's file lists. A minified list writes, after the first release, only what each changes, and
/// `__unset` for a field it drops.
fn expanded(changes: Option<&Value>, minified: bool) -> Vec<Map<String, Value>> {
    let mut releases = Vec::new();
    let mut fields = Map::new();
    for change in changes.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
        if !minified {
            releases.push(change.clone());
            continue;
        }

        for (key, value) in change {
            if value == "__unset" {
                fields.remove(key);
            } else {
                fields.insert(key.clone(), value.clone());
            }
        }
        releases.push(fields.clone());
    }

    releases
}

/// The packages a `packages.json` lists itself, each a map of its versions.
fn listed(packages: &Map<String, Value>) -> BTreeMap<String, Vec<Release>> {
    packages
        .iter()
        .map(|(name, versions)| {
            let versions: Vec<&Value> = match versions {
                Value::Object(versions) => versions.values().collect(),
                Value::Array(versions) => versions.iter().collect(),
                _ => Vec::new(),
            };
            let releases = versions.iter().filter_map(|fields| Release::new(fields.as_object()?.clone()));

            (name.clone(), releases.collect())
        })
        .collect()
}

/// Whether `name` is `vendor/name` as a registry writes it. A name is part of an address and of a path, so no other
/// text is ever one.
#[must_use]
pub fn is_package_name(name: &str) -> bool {
    let part = |part: &str| {
        part.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
            && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '.' | '-'))
    };

    name.split_once('/').is_some_and(|(vendor, project)| part(vendor) && part(project))
}

/// A file name for what `url` serves.
fn file_name(url: &str) -> String {
    let address = url.split_once("://").map_or(url, |(_, address)| address);

    address.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '~') { c } else { '_' }).collect()
}
