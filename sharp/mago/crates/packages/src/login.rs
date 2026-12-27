//! The login of each registry that asks for one. It is kept outside the project, and sent to its own host alone.
//!
//! `SHARP_AUTH_FILE` names a file that holds every login, and nothing else is read or written then. Without it a login is
//! kept in the system's keychain, and on a machine with none in `credentials.json` in sharp's config folder.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::Once;
use std::sync::PoisonError;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use keyring_core::Entry;
use mago_hash::HashMap;
use serde::Deserialize;
use serde::Serialize;
use ureq::http::Uri;

/// The name the keychain keeps sharp's logins under.
const SERVICE: &str = "sharp";

/// One registry's login, as a credentials file writes it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Login {
    #[serde(rename = "BearerToken")]
    Token(String),
    #[serde(rename = "BasicHTTP")]
    Basic { username: String, password: String },
}

impl Login {
    /// The `Authorization` header that sends it.
    pub(crate) fn header(&self) -> String {
        match self {
            Self::Token(token) => format!("Bearer {token}"),
            Self::Basic { username, password } => {
                format!("Basic {}", STANDARD.encode(format!("{username}:{password}")))
            }
        }
    }
}

enum Place {
    Nowhere,
    /// The file `SHARP_AUTH_FILE` names.
    Named(PathBuf),
    /// The keychain, and the file that stands in for it where there is none.
    Machine(PathBuf),
}

struct Inner {
    project: String,
    place: Place,
    found: Mutex<HashMap<String, Option<Login>>>,
}

/// The logins one run reads, for the project it runs on, and the release of `sharp` its requests name.
#[derive(Clone)]
pub struct Logins(Arc<Inner>, Option<&'static str>);

impl Logins {
    fn at(project: &str, place: Place) -> Self {
        Self(Arc::new(Inner { project: project.to_owned(), place, found: Mutex::default() }), None)
    }

    /// No login for any host.
    #[must_use]
    pub fn none() -> Self {
        Self::at("", Place::Nowhere)
    }

    /// The logins `environment` leads to, for the project called `project`.
    #[must_use]
    pub fn new(environment: &BTreeMap<OsString, OsString>, project: &str) -> Self {
        let folder =
            |name: &str| environment.get(OsStr::new(name)).filter(|value| !value.is_empty()).map(PathBuf::from);
        if let Some(file) = folder("SHARP_AUTH_FILE") {
            return Self::at(project, Place::Named(file));
        }
        let config = folder("XDG_CONFIG_HOME")
            .or_else(|| if cfg!(windows) { folder("APPDATA") } else { None })
            .or_else(|| folder("HOME").map(|home| home.join(".config")));

        match config {
            Some(config) => Self::at(project, Place::Machine(config.join("sharp").join("credentials.json"))),
            None => Self::at(project, Place::Nowhere),
        }
    }

    /// Names `release` as the `sharp` that asks.
    #[must_use]
    pub fn sent_as(mut self, release: &'static str) -> Self {
        self.1 = Some(release);

        self
    }

    /// Who a request says it is from.
    pub(crate) fn user_agent(&self) -> String {
        self.1.map_or_else(|| "sharp".to_owned(), |release| format!("sharp/{release}"))
    }

    /// The name of the project they are read for.
    pub(crate) fn project(&self) -> &str {
        &self.0.project
    }

    /// The login that may be sent to `url`: its host's, when the address is https or this machine.
    ///
    /// # Errors
    ///
    /// When the file that holds the logins can't be read.
    pub(crate) fn of(&self, url: &str) -> Result<Option<Login>, String> {
        let Some(address) = url.parse::<Uri>().ok() else { return Ok(None) };
        let secure = address.scheme_str() == Some("https") || address.host().is_some_and(is_loopback);
        let Some(host) = host(url).filter(|_| secure) else { return Ok(None) };

        let mut found = self.0.found.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(login) = found.get(&host) {
            return Ok(login.clone());
        }
        let login = match &self.0.place {
            Place::Nowhere => None,
            Place::Named(file) => read(file)?.remove(&host),
            Place::Machine(file) => match kept(&host) {
                Some(login) => Some(login),
                None => read(file)?.remove(&host),
            },
        };
        found.insert(host, login.clone());

        Ok(login)
    }

    /// Keeps the login of `host`, and gives the file it is in when the keychain does not hold it and no
    /// `SHARP_AUTH_FILE` named it.
    ///
    /// # Errors
    ///
    /// When it can't be written.
    pub fn save(&self, host: &str, login: &Login) -> Result<Option<PathBuf>, String> {
        match &self.0.place {
            Place::Nowhere => Err("sharp has no folder to keep a login in: set SHARP_AUTH_FILE.".to_owned()),
            Place::Named(file) => {
                change(file, |logins| logins.insert(host.to_owned(), login.clone()))?;

                Ok(None)
            }
            Place::Machine(file) => {
                let written =
                    serde_json::to_string(login).map_err(|error| format!("sharp can't write it: {error}."))?;
                if entry(host).and_then(|entry| entry.set_password(&written)).is_ok() {
                    return Ok(None);
                }
                change(file, |logins| logins.insert(host.to_owned(), login.clone()))?;

                Ok(Some(file.clone()))
            }
        }
    }

    /// Forgets the login of `host`, and says whether there was one.
    ///
    /// # Errors
    ///
    /// When the file that holds it can't be written.
    pub fn remove(&self, host: &str) -> Result<bool, String> {
        match &self.0.place {
            Place::Nowhere => Ok(false),
            Place::Named(file) => change(file, |logins| logins.remove(host)).map(|removed| removed.is_some()),
            Place::Machine(file) => {
                let forgotten = entry(host).and_then(|entry| entry.delete_credential()).is_ok();
                let removed = change(file, |logins| logins.remove(host))?.is_some();

                Ok(forgotten || removed)
            }
        }
    }
}

/// The host of an address, or of a host written alone, with its port when it names one: `repo.acme.com`.
#[must_use]
pub fn host(address: &str) -> Option<String> {
    let address: Uri = address.parse().ok()?;
    let host = address.host()?.to_ascii_lowercase();

    Some(match address.port_u16() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    })
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');

    host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback())
}

/// The entry of `host`'s login in the system's keychain. A machine with none sets no store, so it gives an error.
fn entry(host: &str) -> keyring_core::Result<Entry> {
    static STORE: Once = Once::new();
    STORE.call_once(|| {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        #[cfg(all(unix, not(target_os = "macos")))]
        let store = zbus_secret_service_keyring_store::Store::new();
        if let Ok(store) = store {
            keyring_core::set_default_store(store);
        }
    });

    Entry::new(SERVICE, host)
}

fn kept(host: &str) -> Option<Login> {
    let written = entry(host).and_then(|entry| entry.get_password()).ok()?;

    serde_json::from_str(&written).ok()
}

fn read(file: &Path) -> Result<BTreeMap<String, Login>, String> {
    let unreadable = |cause: String| format!("{} can't be read: {cause}.", file.display());
    match fs::read(file) {
        // The parser's own message would repeat what the file holds.
        Ok(text) => serde_json::from_slice(&text)
            .map_err(|error| unreadable(format!("it is no list of logins, at line {}", error.line()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(unreadable(error.to_string())),
    }
}

/// Rewrites the file of logins, which only its owner reads.
fn change<T>(file: &Path, change: impl FnOnce(&mut BTreeMap<String, Login>) -> T) -> Result<T, String> {
    let mut logins = read(file)?;
    let changed = change(&mut logins);
    let unwritable = |cause: io::Error| format!("can't write {}: {cause}.", file.display());
    if let Some(folder) = file.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        fs::create_dir_all(folder).map_err(unwritable)?;
    }
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut opened = options.open(file).map_err(unwritable)?;
    #[cfg(unix)]
    opened.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600)).map_err(unwritable)?;
    let text = serde_json::to_string_pretty(&logins).map_err(|error| unwritable(error.into()))?;
    opened.write_all(text.as_bytes()).map_err(unwritable)?;

    Ok(changed)
}
