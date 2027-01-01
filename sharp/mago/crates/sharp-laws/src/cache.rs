//! Mago's cache folder.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::io;
use std::path::PathBuf;

/// Mago's cache folder in `environment`, the variables of the environment a run reads.
///
/// It is `$XDG_CACHE_HOME/mago`, else `%LOCALAPPDATA%\mago` on Windows, else `Library/Caches/mago` in `$HOME` on macOS
/// and `.cache/mago` in it elsewhere.
///
/// # Errors
///
/// Returns an error when `environment` names neither the cache nor a home folder.
pub fn cache_root(environment: &BTreeMap<OsString, OsString>) -> io::Result<PathBuf> {
    if let Some(cache) = variable(environment, "XDG_CACHE_HOME") {
        return Ok(cache.join("mago"));
    }
    if cfg!(windows)
        && let Some(local) = variable(environment, "LOCALAPPDATA")
    {
        return Ok(local.join("mago"));
    }

    let home = variable(environment, "HOME")
        .ok_or_else(|| io::Error::other("The checker's cache folder needs a home folder"))?;

    Ok(if cfg!(target_os = "macos") { home.join("Library/Caches/mago") } else { home.join(".cache/mago") })
}

/// The folder the variable `name` of `environment` names, unless it is unset or empty.
fn variable(environment: &BTreeMap<OsString, OsString>, name: &str) -> Option<PathBuf> {
    environment.get(OsStr::new(name)).filter(|value| !value.is_empty()).map(PathBuf::from)
}
