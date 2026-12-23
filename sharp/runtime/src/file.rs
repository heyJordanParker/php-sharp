//! ext/standard's `getcwd` and `is_file`.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;

/// PHP's `getcwd`, or `None` where it returns false.
#[must_use]
pub fn getcwd() -> Option<Vec<u8>> {
    let mut folder = [0u8; libc::PATH_MAX as usize];
    // SAFETY: the call writes at most the buffer's length.
    let found = unsafe { libc::getcwd(folder.as_mut_ptr().cast(), folder.len()) };
    if found.is_null() {
        // A folder's name can be longer than PATH_MAX, which the standard library grows a buffer for.
        return std::env::current_dir().ok().map(|folder| folder.into_os_string().into_vec());
    }

    Some(folder.split(|&byte| byte == 0).next().unwrap_or_default().to_vec())
}

/// PHP's `is_file` of a local path, which a `file://` may start.
#[must_use]
pub fn is_file(path: &[u8]) -> bool {
    let local = match path.split_at_checked(7) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(b"file://") => match rest.split_at_checked(9) {
            Some((host, local)) if host.eq_ignore_ascii_case(b"localhost") && local.starts_with(b"/") => local,
            _ if rest.starts_with(b"/") => rest,
            _ => path,
        },
        _ => path,
    };

    std::fs::metadata(OsStr::from_bytes(local)).is_ok_and(|found| found.is_file())
}
