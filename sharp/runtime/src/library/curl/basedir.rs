//! PHP's `open_basedir`, as ext/curl asks it of the files its options name.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;

use crate::ini;
use crate::names;

fn setting() -> Vec<u8> {
    ini::ini_get(b"open_basedir").unwrap_or_default()
}

pub(super) fn is_set() -> bool {
    !setting().is_empty()
}

/// Whether `open_basedir` allows the path, with PHP's warning where it doesn't.
pub(super) fn allows(function: &str, path: &[u8]) -> bool {
    let allowed = setting();
    let found = resolved(path);
    let held = allowed.is_empty()
        || allowed.split(|&byte| byte == b':').any(|base| !base.is_empty() && found.starts_with(resolved(base)));
    if !held {
        names::warn(&format!(
            "{function}(): open_basedir restriction in effect. File({}) is not within the allowed path(s): ({})",
            String::from_utf8_lossy(path),
            String::from_utf8_lossy(&allowed)
        ));
    }

    held
}

/// The path from the root, with the links of the part that exists followed.
fn resolved(path: &[u8]) -> PathBuf {
    let path = Path::new(OsStr::from_bytes(path));
    let mut found = std::env::current_dir().unwrap_or_default();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                found.pop();
            }
            Component::CurDir => {}
            part => {
                found.push(part);
                if let Ok(followed) = std::fs::canonicalize(&found) {
                    found = followed;
                }
            }
        }
    }

    found
}
