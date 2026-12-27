//! ext/standard's functions of the file system.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::fs::DirBuilder;
use std::fs::File;
use std::fs::Metadata;
use std::fs::OpenOptions;
use std::fs::Permissions;
use std::io::ErrorKind;
use std::io::Write;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::PermissionsExt;

use memchr::memchr;
use memchr::memrchr;

use crate::ValueError;
use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::sort::locale;
use crate::string::basename;
use crate::value::Text;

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

/// The names in the folder, in the order PHP's `scandir` gives them, without `.` and `..`, each with whether it is a
/// folder that is not a link, or `None` where the folder can't be read.
#[must_use]
pub fn directory_entries(path: &[u8]) -> Option<Vec<(Vec<u8>, bool)>> {
    let mut entries: Vec<(Vec<u8>, bool)> = std::fs::read_dir(OsStr::from_bytes(path))
        .ok()?
        .map_while(Result::ok)
        .map(|entry| {
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (entry.file_name().into_vec(), folder)
        })
        .collect();
    entries.sort_by(|one, two| locale(&one.0, &two.0));

    Some(entries)
}

fn metadata(path: &[u8]) -> Option<Metadata> {
    std::fs::metadata(local(path)).ok()
}

/// The file system's path that `path` names, which a `file://` may start.
pub(crate) fn local(path: &[u8]) -> &OsStr {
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

/// PHP's `is_executable`.
#[must_use]
pub fn is_executable(path: &[u8]) -> bool {
    access(path, libc::X_OK)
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

/// What a path's file or `data:` address holds.
fn contents(path: &[u8]) -> std::io::Result<Vec<u8>> {
    match crate::stream::data::decoded(path) {
        Some(data) => data.map(|data| data.bytes).map_err(std::io::Error::other),
        None => std::fs::read(local(path)),
    }
}

/// PHP's `file_get_contents`, or `None` once it has warned why it returns false.
///
/// It gives the bytes from `offset`, which counts from the end where it is negative, at most `length` of them. A folder
/// reads as no bytes.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a negative `length`.
pub fn file_get_contents(
    path: &[u8],
    offset: i64,
    length: Option<i64>,
    warn: &mut Warn<'_>,
) -> Result<Option<Vec<u8>>, ValueError> {
    if length.is_some_and(|length| length < 0) {
        return Err(ValueError("file_get_contents(): Argument #5 ($length) must be greater than or equal to 0"));
    }
    let mut bytes = match contents(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == ErrorKind::IsADirectory => {
            warn("file_get_contents(): read of 8192 bytes failed with errno=21 Is a directory");
            Vec::new()
        }
        Err(error) => {
            warn(&told("file_get_contents", local(path), &format!("Failed to open stream: {}", reason(&error))));
            return Ok(None);
        }
    };
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    let from = if offset < 0 { size.saturating_add(offset) } else { offset };
    let Ok(from) = usize::try_from(from) else {
        warn(&format!("file_get_contents(): Failed to seek to position {offset} in the stream"));
        return Ok(None);
    };
    bytes.drain(..from.min(bytes.len()));
    if let Some(length) = length.and_then(|length| usize::try_from(length).ok()) {
        bytes.truncate(length);
    }

    Ok(Some(bytes))
}

/// The bytes of the file `function` opens, or `None` once it has warned that it opened none.
pub(crate) fn read_for(function: &str, path: &[u8], warn: &mut Warn<'_>) -> Option<Vec<u8>> {
    contents(path)
        .map_err(|error| warn(&told(function, local(path), &format!("Failed to open stream: {}", reason(&error)))))
        .ok()
}

/// PHP's `GLOB_ONLYDIR`, which its `glob` doesn't take.
const GLOB_ONLYDIR: i64 = 1 << 30;

/// PHP's `GLOB_AVAILABLE_FLAGS`.
const GLOB_FLAGS: i64 = 1_073_746_108;

/// What main/php_glob.h's `glob` returns when no path matches.
const GLOB_NOMATCH: c_int = -3;

/// main/php_glob.h's `php_glob_t`.
#[repr(C)]
struct Found {
    count: usize,
    matched: usize,
    offset: usize,
    flags: c_int,
    paths: *mut *mut c_char,
    stats: *mut c_void,
    calls: [*const c_void; 6],
}

unsafe extern "C" {
    fn sharp_php_glob(
        pattern: *const c_char,
        flags: c_int,
        failed: Option<extern "C" fn(*const c_char, c_int) -> c_int>,
        found: *mut Found,
    ) -> c_int;
    fn sharp_php_globfree(found: *mut Found);
}

/// PHP's `glob`: the paths it finds for the pattern, or `None` where it returns false.
pub fn glob(pattern: &[u8], flags: i64, warn: &mut Warn<'_>) -> Option<Vec<Vec<u8>>> {
    if flags & GLOB_FLAGS != flags {
        warn("glob(): At least one of the passed flags is invalid or not supported on this platform");
        return None;
    }
    let pattern = CString::new(pattern).ok()?;
    // SAFETY: a `php_glob_t` of zeros is the empty one `glob` fills.
    let mut found: Found = unsafe { std::mem::zeroed() };
    let asked = (flags & !GLOB_ONLYDIR) as c_int;
    // SAFETY: the pattern ends in a NUL, and `found` lives past the call.
    let status = unsafe { sharp_php_glob(pattern.as_ptr(), asked, None, &raw mut found) };
    let paths = (status == 0).then(|| {
        (0..found.count)
            .map(|at| {
                // SAFETY: `gl_pathv` holds `gl_pathc` pointers, and `at` is one of them.
                let entry = unsafe { found.paths.add(at) };
                // SAFETY: the entry is one `glob` filled.
                let path = unsafe { *entry };
                // SAFETY: each path ends in a NUL.
                unsafe { CStr::from_ptr(path) }.to_bytes().to_vec()
            })
            .filter(|path| flags & GLOB_ONLYDIR == 0 || std::fs::metadata(local(path)).is_ok_and(|held| held.is_dir()))
            .collect()
    });
    // SAFETY: `found` is the one `glob` filled, freed once.
    unsafe { sharp_php_globfree(&raw mut found) };

    paths.or_else(|| (status == GLOB_NOMATCH).then(Vec::new))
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

/// PHP's `mkdir` of a local folder, with every folder above it when `recursive`.
pub fn mkdir(path: &[u8], mode: i64, recursive: bool, warn: &mut Warn<'_>) -> bool {
    let path = local(path);
    let mut folder = DirBuilder::new();
    folder.mode(mode as u32).recursive(recursive);
    // A recursive builder takes a folder that exists, which PHP does not.
    let outcome = if recursive && std::fs::symlink_metadata(path).is_ok() {
        Err(std::io::Error::from_raw_os_error(libc::EEXIST))
    } else {
        folder.create(path)
    };

    outcome.map_err(|error| warn(&format!("mkdir(): {}", reason(&error)))).is_ok()
}

/// PHP's `rmdir` of a local folder.
pub fn rmdir(path: &[u8], warn: &mut Warn<'_>) -> bool {
    let path = local(path);

    std::fs::remove_dir(path).map_err(|error| warn(&told("rmdir", path, &reason(&error)))).is_ok()
}

/// PHP's `unlink` of a local file.
pub fn unlink(path: &[u8], warn: &mut Warn<'_>) -> bool {
    let path = local(path);

    std::fs::remove_file(path).map_err(|error| warn(&told("unlink", path, &reason(&error)))).is_ok()
}

fn told(function: &str, path: &OsStr, reason: &str) -> String {
    format!("{function}({}): {reason}", path.display())
}

/// The C library's words for why a call failed, which PHP's warnings end in.
pub(crate) fn reason(error: &std::io::Error) -> String {
    let Some(number) = error.raw_os_error() else {
        return error.to_string();
    };

    // SAFETY: the call takes any number.
    let words = unsafe { libc::strerror(number) };
    // SAFETY: it answers a string that ends in a NUL.
    unsafe { CStr::from_ptr(words) }.to_string_lossy().into_owned()
}

/// PHP's `is_link` of a local path.
#[must_use]
pub fn is_link(path: &[u8]) -> bool {
    std::fs::symlink_metadata(local(path)).is_ok_and(|found| found.is_symlink())
}

/// PHP's `filemtime`: the Unix time the file was last written, or `None` where it returns false.
pub fn filemtime(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("filemtime", path, warn).map(|found| found.mtime())
}

/// PHP's `fileowner`.
pub fn fileowner(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("fileowner", path, warn).map(|found| i64::from(found.uid()))
}

/// PHP's `fileperms`: the file's type and permission bits.
pub fn fileperms(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("fileperms", path, warn).map(|found| i64::from(found.mode()))
}

/// PHP's `filegroup`.
pub fn filegroup(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("filegroup", path, warn).map(|found| i64::from(found.gid()))
}

/// PHP's `stat` of a local path, or `lstat` where `link` is read and not what it points at: the thirteen numbers in
/// PHP's order, with the names it gives them.
pub fn stat_entries(path: &[u8], link: bool, warn: &mut Warn<'_>) -> Option<[(&'static [u8], i64); 13]> {
    let found = if link {
        let found = std::fs::symlink_metadata(local(path)).ok();
        if found.is_none() {
            warn(&format!("lstat(): Lstat failed for {}", String::from_utf8_lossy(path)));
        }
        found
    } else {
        stat("stat", path, warn)
    }?;

    Some(entries_of(&found))
}

/// The numbers `stat` answers, in PHP's order.
pub(crate) fn entries_of(found: &std::fs::Metadata) -> [(&'static [u8], i64); 13] {
    [
        (b"dev", found.dev() as i64),
        (b"ino", found.ino() as i64),
        (b"mode", i64::from(found.mode())),
        (b"nlink", found.nlink() as i64),
        (b"uid", i64::from(found.uid())),
        (b"gid", i64::from(found.gid())),
        (b"rdev", found.rdev() as i64),
        (b"size", found.size() as i64),
        (b"atime", found.atime()),
        (b"mtime", found.mtime()),
        (b"ctime", found.ctime()),
        (b"blksize", found.blksize() as i64),
        (b"blocks", found.blocks() as i64),
    ]
}

/// PHP's `error_log` with no log set: the line goes to standard error. Whether it was written.
#[must_use]
pub fn log_to_standard_error(line: &[u8]) -> bool {
    std::io::Write::write_all(&mut std::io::stderr(), line).is_ok()
}

/// PHP's `error_log` to a file: `message` after what it holds.
pub fn append(path: &[u8], message: &[u8], warn: &mut Warn<'_>) -> bool {
    let path = local(path);
    let written = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, message));

    written
        .map_err(|error| warn(&told("error_log", path, &format!("Failed to open stream: {}", reason(&error)))))
        .is_ok()
}

/// PHP's `linkinfo`: the device of the path's own entry, or -1 once it has warned that there is none.
pub fn linkinfo(path: &[u8], warn: &mut Warn<'_>) -> i64 {
    match std::fs::symlink_metadata(local(path)) {
        Ok(found) => found.dev() as i64,
        Err(error) => {
            warn(&format!("linkinfo(): {}", reason(&error)));
            -1
        }
    }
}

/// PHP's `disk_total_space`, or `disk_free_space` where `free` is asked, of the filesystem `path` is on.
#[allow(clippy::float_arithmetic, reason = "PHP answers a float")]
pub fn disk_space(path: &[u8], free: bool, warn: &mut Warn<'_>) -> Option<f64> {
    let function = if free { "disk_free_space" } else { "disk_total_space" };
    let path = CString::new(local(path).as_bytes()).ok()?;
    // SAFETY: a `statvfs` of zeros is one the call fills.
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends in a NUL, and `found` lives past the call.
    if unsafe { libc::statvfs(path.as_ptr(), &raw mut found) } != 0 {
        warn(&format!("{function}(): {}", reason(&std::io::Error::last_os_error())));
        return None;
    }
    let block = if found.f_frsize == 0 { found.f_bsize } else { found.f_frsize };
    let blocks = if free { found.f_bavail } else { found.f_blocks };

    Some(block as f64 * blocks as f64)
}

/// PHP's `filesize`.
pub fn filesize(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("filesize", path, warn).map(|found| found.size() as i64)
}

/// PHP's `fileinode`.
pub fn fileinode(path: &[u8], warn: &mut Warn<'_>) -> Option<i64> {
    stat("fileinode", path, warn).map(|found| found.ino() as i64)
}

/// PHP's `filetype`: what the path is itself, so a link is `link`.
pub fn filetype(path: &[u8], warn: &mut Warn<'_>) -> Option<&'static str> {
    let Ok(found) = std::fs::symlink_metadata(local(path)) else {
        warn(&format!("filetype(): Lstat failed for {}", String::from_utf8_lossy(path)));
        return None;
    };
    let kind = found.file_type();

    Some(match () {
        () if kind.is_symlink() => "link",
        () if kind.is_dir() => "dir",
        () if kind.is_fifo() => "fifo",
        () if kind.is_char_device() => "char",
        () if kind.is_block_device() => "block",
        () if kind.is_socket() => "socket",
        () => "file",
    })
}

/// PHP's `symlink`.
pub fn symlink(target: &[u8], link: &[u8], warn: &mut Warn<'_>) -> bool {
    let made = std::os::unix::fs::symlink(local(target), local(link));

    made.map_err(|error| warn(&format!("symlink(): {}", reason(&error)))).is_ok()
}

/// PHP's `link`.
pub fn link(target: &[u8], link: &[u8], warn: &mut Warn<'_>) -> bool {
    let made = std::fs::hard_link(local(target), local(link));

    made.map_err(|error| warn(&format!("link(): {}", reason(&error)))).is_ok()
}

/// PHP's `readlink`: what the link holds.
pub fn readlink(path: &[u8], warn: &mut Warn<'_>) -> Option<Vec<u8>> {
    let held = std::fs::read_link(local(path));

    held.map_err(|error| warn(&format!("readlink(): {}", reason(&error))))
        .ok()
        .map(|held| held.into_os_string().into_vec())
}

/// PHP's `rename` of a local file.
pub fn rename(from: &[u8], to: &[u8], warn: &mut Warn<'_>) -> bool {
    let moved = std::fs::rename(local(from), local(to));
    let told = |error| {
        let named = format!("{},{}", String::from_utf8_lossy(from), String::from_utf8_lossy(to));
        warn(&format!("rename({named}): {}", reason(&error)));
    };

    moved.map_err(told).is_ok()
}

/// PHP's `chmod` of a local file.
pub fn chmod(path: &[u8], mode: i64, warn: &mut Warn<'_>) -> bool {
    // The system takes the permission bits of the number and drops the rest.
    let changed = std::fs::set_permissions(local(path), Permissions::from_mode(mode as u32));

    changed.map_err(|error| warn(&format!("chmod(): {}", reason(&error)))).is_ok()
}

/// PHP's `touch`: the file, made where there is none, was written and read at the times given, or now.
pub fn touch(path: &[u8], written: Option<i64>, read: Option<i64>, warn: &mut Warn<'_>) -> bool {
    let target = local(path);
    if std::fs::metadata(target).is_err()
        && let Err(error) = File::create(target)
    {
        let name = String::from_utf8_lossy(path);
        warn(&format!("touch(): Unable to create file {name} because {}", reason(&error)));
        return false;
    }
    let Ok(name) = CString::new(target.as_bytes()) else {
        return false;
    };
    let times = written.map(|written| {
        let read = read.unwrap_or(written);
        [read, written].map(|seconds| libc::timeval { tv_sec: seconds as libc::time_t, tv_usec: 0 })
    });
    let given = times.as_ref().map_or(std::ptr::null(), |times| times.as_ptr());
    // SAFETY: the name is NUL-ended, and `given` is null or the two times the call reads.
    let changed = unsafe { libc::utimes(name.as_ptr(), given) } == 0;
    if !changed {
        warn(&format!("touch(): Utime failed: {}", reason(&std::io::Error::last_os_error())));
    }

    changed
}

fn stat(function: &str, path: &[u8], warn: &mut Warn<'_>) -> Option<Metadata> {
    if path.is_empty() {
        return None;
    }
    let found = metadata(path);
    if found.is_none() {
        warn(&format!("{function}(): stat failed for {}", String::from_utf8_lossy(path)));
    }

    found
}

/// PHP's `FILE_USE_INCLUDE_PATH`, whose default names only the current folder.
pub const FILE_USE_INCLUDE_PATH: i64 = 1;

/// PHP's `FILE_IGNORE_NEW_LINES`.
pub const FILE_IGNORE_NEW_LINES: i64 = 2;

/// PHP's `FILE_SKIP_EMPTY_LINES`.
pub const FILE_SKIP_EMPTY_LINES: i64 = 4;

/// PHP's `FILE_NO_DEFAULT_CONTEXT`.
pub const FILE_NO_DEFAULT_CONTEXT: i64 = 16;

/// PHP's `file`: the lines of a local file, or `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a flag it doesn't take.
pub fn file(path: &[u8], flags: i64, warn: &mut Warn<'_>) -> Result<Option<Array>, ValueError> {
    let taken = FILE_USE_INCLUDE_PATH | FILE_IGNORE_NEW_LINES | FILE_SKIP_EMPTY_LINES | FILE_NO_DEFAULT_CONTEXT;
    if flags & !taken != 0 {
        return Err(ValueError("file(): Argument #2 ($flags) must be a valid flag value"));
    }
    let contents = match contents(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == ErrorKind::IsADirectory => {
            warn("file(): Read of 8192 bytes failed with errno=21 Is a directory");
            Vec::new()
        }
        Err(error) => {
            warn(&told("file", local(path), &format!("Failed to open stream: {}", reason(&error))));
            return Ok(None);
        }
    };

    let ignore = flags & FILE_IGNORE_NEW_LINES != 0;
    let skip = flags & FILE_SKIP_EMPTY_LINES != 0;
    let mut lines = Vec::new();
    let mut rest = contents.as_slice();
    while let Some(end) = memchr(b'\n', rest) {
        let (line, after) = rest.split_at(end + 1);
        rest = after;
        if !ignore {
            lines.push(line);
            continue;
        }
        let line = &line[..end];
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if !(skip && line.is_empty()) {
            lines.push(line);
        }
    }
    if !rest.is_empty() {
        lines.push(rest);
    }

    Ok(Some(Array::from(lines.into_iter().map(|line| Mixed::String(Text::new(line.to_vec()))).collect::<Vec<_>>())))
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
