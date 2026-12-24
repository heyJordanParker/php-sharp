//! ext/standard's functions of the file system.

use std::ffi::CStr;
use std::ffi::OsStr;
use std::fs::Metadata;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;

use memchr::memrchr;

use crate::string::basename;

/// PHP's `getcwd`, or `None` where it returns false.
#[must_use]
pub fn getcwd() -> Option<Vec<u8>> {
    let mut folder = MaybeUninit::<[u8; libc::PATH_MAX as usize]>::uninit();
    // SAFETY: the call writes at most the buffer's length.
    let found = unsafe { libc::getcwd(folder.as_mut_ptr().cast(), libc::PATH_MAX as usize) };
    if found.is_null() {
        // A folder's name can be longer than PATH_MAX, which the standard library grows a buffer for.
        return std::env::current_dir().ok().map(|folder| folder.into_os_string().into_vec());
    }

    // SAFETY: the call answered the buffer, which holds the name up to its NUL.
    Some(unsafe { CStr::from_ptr(found) }.to_bytes().to_vec())
}

/// PHP's `is_file` of a local path, which a `file://` may start.
#[must_use]
pub fn is_file(path: &[u8]) -> bool {
    metadata(path).is_some_and(|found| found.is_file())
}

/// PHP's `is_dir` of a local path, which a `file://` may start.
#[must_use]
pub fn is_dir(path: &[u8]) -> bool {
    metadata(path).is_some_and(|found| found.is_dir())
}

fn metadata(path: &[u8]) -> Option<Metadata> {
    let local = match path.split_at_checked(7) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(b"file://") => match rest.split_at_checked(9) {
            Some((host, local)) if host.eq_ignore_ascii_case(b"localhost") && local.starts_with(b"/") => local,
            _ if rest.starts_with(b"/") => rest,
            _ => path,
        },
        _ => path,
    };

    std::fs::metadata(OsStr::from_bytes(local)).ok()
}

/// PHP's `chdir`: whether the folder is now `path`.
#[must_use]
pub fn chdir(path: &[u8]) -> bool {
    std::env::set_current_dir(OsStr::from_bytes(path)).is_ok()
}

/// PHP's `sys_get_temp_dir`, with no `sys_temp_dir` setting: `TMPDIR` without its last slash, or `/tmp`.
#[must_use]
pub fn sys_get_temp_dir() -> Vec<u8> {
    match std::env::var_os("TMPDIR").map(OsStringExt::into_vec) {
        Some(mut folder) if !folder.is_empty() => {
            if folder.len() > 1 && folder.ends_with(b"/") {
                folder.pop();
            }

            folder
        }
        _ => b"/tmp".to_vec(),
    }
}

/// PHP's `pathinfo` with `PATHINFO_EXTENSION`: what follows the last `.` of the path's last part.
#[must_use]
pub fn pathinfo_extension(path: &[u8]) -> &[u8] {
    let name = basename(path, b"");

    memrchr(b'.', name).map_or(&[], |dot| &name[dot + 1..])
}

/// PHP's `pathinfo` with `PATHINFO_FILENAME`: the path's last part up to its last `.`.
#[must_use]
pub fn pathinfo_filename(path: &[u8]) -> &[u8] {
    let name = basename(path, b"");

    memrchr(b'.', name).map_or(name, |dot| &name[..dot])
}
