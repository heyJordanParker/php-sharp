//! ext/standard's functions of the file system.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::fs::File;
use std::fs::Metadata;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::io::Write;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;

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
    std::fs::metadata(local(path)).ok()
}

/// The file system's path that `path` names, which a `file://` may start.
fn local(path: &[u8]) -> &OsStr {
    let local = match path.split_at_checked(7) {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case(b"file://") => match rest.split_at_checked(9) {
            Some((host, local)) if host.eq_ignore_ascii_case(b"localhost") && local.starts_with(b"/") => local,
            _ if rest.starts_with(b"/") => rest,
            _ => path,
        },
        _ => path,
    };

    OsStr::from_bytes(local)
}

/// PHP's `file_exists` of a local path.
#[must_use]
pub fn file_exists(path: &[u8]) -> bool {
    access(path, libc::F_OK)
}

/// PHP's `is_readable` of a local path.
#[must_use]
pub fn is_readable(path: &[u8]) -> bool {
    access(path, libc::R_OK)
}

/// PHP's `is_writable` of a local path.
#[must_use]
pub fn is_writable(path: &[u8]) -> bool {
    access(path, libc::W_OK)
}

fn access(path: &[u8], mode: libc::c_int) -> bool {
    let Ok(path) = CString::new(local(path).as_bytes()) else {
        return false;
    };

    // SAFETY: `path` ends in a NUL, and the call only reads it.
    unsafe { libc::access(path.as_ptr(), mode) == 0 }
}

/// PHP's `realpath`, or `None` where it returns false. An empty path is the current folder.
#[must_use]
pub fn realpath(path: &[u8]) -> Option<Vec<u8>> {
    let path = if path.is_empty() { b"." } else { path };

    std::fs::canonicalize(OsStr::from_bytes(path)).ok().map(|found| found.into_os_string().into_vec())
}

/// PHP's `file_get_contents` of a local file, or `None` where it returns false. A folder reads as no bytes.
#[must_use]
pub fn file_get_contents(path: &[u8]) -> Option<Vec<u8>> {
    match std::fs::read(local(path)) {
        Ok(contents) => Some(contents),
        Err(error) if error.kind() == ErrorKind::IsADirectory => Some(Vec::new()),
        Err(_) => None,
    }
}

/// PHP's `FILE_APPEND`.
pub const FILE_APPEND: i64 = 8;

/// PHP's `LOCK_EX`.
pub const LOCK_EX: i64 = 2;

/// PHP's `file_put_contents` of a local file: how many bytes it wrote, or `None` where it returns false. `flags` are
/// `FILE_APPEND` and `LOCK_EX`.
#[must_use]
pub fn file_put_contents(path: &[u8], data: &[u8], flags: i64) -> Option<i64> {
    let append = flags & FILE_APPEND != 0;
    let locked = flags & LOCK_EX != 0;
    // A locked file is emptied only once the lock is held.
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .append(append)
        .truncate(!append && !locked)
        .open(local(path))
        .ok()?;
    if locked {
        file.lock().ok()?;
        if !append {
            file.set_len(0).ok()?;
        }
    }
    file.write_all(data).ok()?;

    i64::try_from(data.len()).ok()
}

/// PHP's `copy` of a local file: whether `to` now holds the bytes of `from`. A folder, and a file onto itself, are
/// not copied.
#[must_use]
pub fn copy(from: &[u8], to: &[u8]) -> bool {
    let Ok(mut source) = File::open(local(from)) else {
        return false;
    };
    let Ok(held) = source.metadata() else {
        return false;
    };
    let same = metadata(to).is_some_and(|found| found.ino() == held.ino() && found.dev() == held.dev());
    if held.is_dir() || same {
        return false;
    }

    File::create(local(to)).is_ok_and(|mut target| std::io::copy(&mut source, &mut target).is_ok())
}

/// PHP's `tempnam`: the path of a new empty file in `folder`, or in the temporary folder where `folder` takes none. Its
/// name starts with the last part of `prefix`.
#[must_use]
pub fn tempnam(folder: &[u8], prefix: &[u8]) -> Option<Vec<u8>> {
    let name = basename(prefix, b"");
    let name = &name[..name.len().min(63)];
    let made = if folder.is_empty() { None } else { new_file(folder, name) };

    made.or_else(|| new_file(&sys_get_temp_dir(), name))
}

fn new_file(folder: &[u8], prefix: &[u8]) -> Option<Vec<u8>> {
    let mut path = realpath(folder)?;
    if !path.ends_with(b"/") {
        path.push(b'/');
    }
    path.extend_from_slice(prefix);
    path.extend_from_slice(b"XXXXXX");
    let template = CString::new(path).ok()?.into_raw();
    // SAFETY: `template` is a NUL-ended string this call alone holds, and `mkstemp` rewrites only its `X`s.
    let file = unsafe { libc::mkstemp(template) };
    // SAFETY: `template` came from `into_raw`, and its length is the same.
    let path = unsafe { CString::from_raw(template) };
    if file < 0 {
        return None;
    }
    // SAFETY: `file` is the descriptor the call opened, which nothing else holds.
    unsafe { libc::close(file) };

    Some(path.into_bytes())
}

/// PHP's `clearstatcache`: sharp-runtime keeps no file's status, so there is none to forget.
pub const fn clearstatcache() {}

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
