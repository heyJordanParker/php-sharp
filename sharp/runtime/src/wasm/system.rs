//! What the functions of files and streams ask of a module's host, as system.rs asks the operating system. Its files are
//! those JavaScript was given as `files`, Node's own or any with the same functions. A host that gives none has none, and
//! each call fails with `ENOSYS`.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::fmt;
use std::io::Error;
use std::io::ErrorKind;
use std::io::Result;
use std::time::Duration;

pub(crate) use crate::wasm::fs;
use crate::wasm::fs::File;

/// The functions of files the JavaScript that starts the module gives it, as wasm/files.js does. Each gives what it
/// says, or less than 0 for the number of why it failed, negated.
pub(crate) mod host {
    #[link(wasm_import_module = "sharp")]
    unsafe extern "C" {
        /// Opens the file for the sum of [`READS`] to [`EMPTIES`], and gives its descriptor.
        pub(crate) fn file_open(path: *const u8, length: usize, uses: u32, mode: u32) -> i32;
        /// Reads from the place in the file, or from where a pipe is where it is below 0, and gives how many bytes.
        pub(crate) fn file_read(file: i32, bytes: *mut u8, length: usize, place: f64) -> i32;
        /// Writes at the place in the file, or at the end of one open to append and where a pipe is where it is below 0,
        /// and gives how many bytes.
        pub(crate) fn file_write(file: i32, bytes: *const u8, length: usize, place: f64) -> i32;
        pub(crate) safe fn file_close(file: i32) -> i32;
        /// Gives 1 where the file is a terminal.
        pub(crate) safe fn file_terminal(file: i32) -> i32;
        pub(crate) safe fn file_resize(file: i32, length: f64) -> i32;
        /// Writes the numbers of [`super::fs::Metadata`] about the open file, or about the path where `file` is below
        /// 0: about a link itself where it is -2.
        pub(crate) fn file_status(file: i32, path: *const u8, length: usize, numbers: *mut f64) -> i32;
        /// Finds a text by [`Asked`] of the path, which [`file_take`] then writes, and gives its length.
        pub(crate) fn file_ask(asked: u32, path: *const u8, length: usize) -> i32;
        pub(crate) fn file_take(bytes: *mut u8);
        /// Changes the path by [`Change`]: the other path and the two numbers are what that says.
        pub(crate) fn file_change(
            change: u32,
            path: *const u8,
            length: usize,
            other: *const u8,
            other_length: usize,
            one: f64,
            two: f64,
        ) -> i32;
        /// The bytes of the filesystem the path is on, or those that are free.
        pub(crate) fn file_space(path: *const u8, length: usize, free: u32) -> f64;
    }

    pub(crate) const READS: u32 = 1;
    pub(crate) const WRITES: u32 = 2;
    pub(crate) const APPENDS: u32 = 4;
    pub(crate) const CREATES: u32 = 8;
    /// Refuses a file that exists.
    pub(crate) const NEW: u32 = 16;
    pub(crate) const EMPTIES: u32 = 32;

    #[derive(Debug, Clone, Copy)]
    pub(crate) enum Asked {
        /// The names in the folder, with `/` between them.
        Names = 0,
        /// The path with no link in it.
        Real = 1,
        /// What the link holds.
        Link = 2,
    }

    #[derive(Debug, Clone, Copy)]
    pub(crate) enum Change {
        /// Makes the folder with the mode `one`, and those above it where `two` is 1.
        Folder = 0,
        RemoveFolder = 1,
        RemoveFile = 2,
        /// Moves it to the other path.
        Move = 3,
        /// Has the other path be a link that holds this one.
        Link = 4,
        /// Has the other path be another name of the file.
        Name = 5,
        /// Gives it the mode `one`.
        Mode = 6,
        /// Sets the seconds it was read and written at, `one` and `two`.
        Times = 7,
        /// Does nothing where the program may use it as `one` says, and else fails.
        Use = 8,
    }
}

/// A path's own bytes, which std gives only on Unix.
pub(crate) trait OsStrExt {
    fn from_bytes(bytes: &[u8]) -> &Self;
    fn as_bytes(&self) -> &[u8];
}

impl OsStrExt for OsStr {
    fn from_bytes(bytes: &[u8]) -> &Self {
        // SAFETY: on a machine with no system, an `OsStr` is any bytes.
        unsafe { OsStr::from_encoded_bytes_unchecked(bytes) }
    }

    fn as_bytes(&self) -> &[u8] {
        self.as_encoded_bytes()
    }
}

pub(crate) trait OsStringExt {
    fn from_vec(bytes: Vec<u8>) -> Self;
    fn into_vec(self) -> Vec<u8>;
}

impl OsStringExt for OsString {
    fn from_vec(bytes: Vec<u8>) -> Self {
        // SAFETY: as of an `OsStr`.
        unsafe { OsString::from_encoded_bytes_unchecked(bytes) }
    }

    fn into_vec(self) -> Vec<u8> {
        self.into_encoded_bytes()
    }
}

/// The names std::os::unix::fs has. wasm/fs.rs gives a file's numbers and modes with no trait.
pub(crate) mod unix {
    use std::ffi::OsStr;
    use std::io::Result;

    use super::host::Change;

    pub(crate) trait DirBuilderExt {}
    pub(crate) trait FileTypeExt {}
    pub(crate) trait MetadataExt {}
    pub(crate) trait PermissionsExt {}

    pub(crate) fn symlink(target: &OsStr, link: &OsStr) -> Result<()> {
        super::changed(Change::Link, target, Some(link), [0.0; 2])
    }
}

/// Why a call of the host failed, by Linux's number of it.
#[derive(Debug)]
struct Failure(i32);

impl Failure {
    const fn words(&self) -> &'static str {
        match self.0 {
            1 => "Operation not permitted",
            2 => "No such file or directory",
            9 => "Bad file descriptor",
            11 => "Resource temporarily unavailable",
            13 => "Permission denied",
            17 => "File exists",
            18 => "Invalid cross-device link",
            20 => "Not a directory",
            21 => "Is a directory",
            22 => "Invalid argument",
            24 => "Too many open files",
            28 => "No space left on device",
            30 => "Read-only file system",
            32 => "Broken pipe",
            36 => "File name too long",
            38 => "Function not implemented",
            39 => "Directory not empty",
            40 => "Too many levels of symbolic links",
            84 => "Invalid or incomplete multibyte or wide character",
            _ => "Input/output error",
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} (os error {})", self.words(), self.0)
    }
}

impl std::error::Error for Failure {}

/// The failure of the number, as std reports one of the system's.
pub(crate) fn failure(number: i32) -> Error {
    let kind = match number {
        2 => ErrorKind::NotFound,
        1 | 13 => ErrorKind::PermissionDenied,
        11 => ErrorKind::WouldBlock,
        17 => ErrorKind::AlreadyExists,
        18 => ErrorKind::CrossesDevices,
        21 => ErrorKind::IsADirectory,
        38 => ErrorKind::Unsupported,
        _ => ErrorKind::Other,
    };

    Error::new(kind, Failure(number))
}

/// What the host gave, or why it failed.
pub(crate) fn given(answer: i32) -> Result<usize> {
    usize::try_from(answer).map_err(|_| failure(-answer))
}

/// The system's number of why a call failed.
pub(crate) fn number(error: &Error) -> Option<i32> {
    error.get_ref()?.downcast_ref::<Failure>().map(|failure| failure.0)
}

/// The system's words for why a call failed.
pub(crate) fn reason(error: &Error) -> String {
    match error.get_ref().and_then(|inner| inner.downcast_ref::<Failure>()) {
        Some(failure) => failure.words().to_owned(),
        None => error.to_string(),
    }
}

/// The failure a file that exists is, for a call that makes one.
pub(crate) fn exists() -> Error {
    failure(17)
}

thread_local! {
    /// The folder `chdir` went to, which the host knows nothing of.
    static FOLDER: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// The path as the host finds it: from the folder the program went to.
pub(crate) fn from_here<R>(path: &OsStr, used: impl FnOnce(&[u8]) -> R) -> R {
    let path = path.as_bytes();
    let moved = FOLDER.with_borrow(|folder| match folder {
        Some(folder) if !path.is_empty() && !path.starts_with(b"/") => Some([folder, path].join(&b'/')),
        _ => None,
    });

    used(moved.as_deref().unwrap_or(path))
}

/// Has the host change the path.
pub(crate) fn changed(change: host::Change, path: &OsStr, other: Option<&OsStr>, numbers: [f64; 2]) -> Result<()> {
    let ask = |path: &[u8], other: &[u8]| {
        let ([path, other], [one, two]) = ([path, other], numbers);
        // SAFETY: the host reads both paths before the call returns.
        given(unsafe {
            host::file_change(change as u32, path.as_ptr(), path.len(), other.as_ptr(), other.len(), one, two)
        })
    };
    let other = other.unwrap_or_default();
    // A link holds its text as it is.
    let answer = if matches!(change, host::Change::Link) {
        from_here(other, |other| ask(path.as_bytes(), other))
    } else {
        from_here(path, |path| from_here(other, |other| ask(path, other)))
    };

    answer.map(|_| ())
}

/// What the host finds of the path.
pub(crate) fn asked(asked: host::Asked, path: &OsStr) -> Result<Vec<u8>> {
    // SAFETY: the host reads the path before the call returns.
    let length = from_here(path, |path| unsafe { host::file_ask(asked as u32, path.as_ptr(), path.len()) });
    let mut found = vec![0; given(length)?];
    // SAFETY: the host writes as many bytes as it said.
    unsafe { host::file_take(found.as_mut_ptr()) };

    Ok(found)
}

/// What [`allows`] asks of a path, by C's numbers of them.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Use {
    Exists = 0,
    Runs = 1,
    Writes = 2,
    Reads = 4,
}

/// Whether the program may use the path so.
pub(crate) fn allows(path: &OsStr, asked: Use) -> bool {
    changed(host::Change::Use, path, None, [f64::from(asked as u32), 0.0]).is_ok()
}

/// The folder the program is in.
pub(crate) fn folder() -> Option<Vec<u8>> {
    FOLDER.with_borrow(Clone::clone).or_else(|| asked(host::Asked::Real, OsStr::from_bytes(b".")).ok())
}

/// Has the program be in the folder, and gives whether it is.
pub(crate) fn go_to(folder: &OsStr) -> bool {
    let found = asked(host::Asked::Real, folder).ok();
    let found = found.filter(|found| fs::metadata(OsStr::from_bytes(found)).is_ok_and(|held| held.is_dir()));
    let goes = found.is_some();
    if goes {
        FOLDER.set(found);
    }

    goes
}

/// A new file of no bytes, and its path: `start` and six characters that make it one of no other file.
pub(crate) fn new_file(start: Vec<u8>) -> Option<(File, Vec<u8>)> {
    for _ in 0..100 {
        let mut number = seed();
        let mut path = start.clone();
        for _ in 0..6 {
            path.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(number % 36) as usize]);
            number /= 36;
        }
        match fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(OsStr::from_bytes(&path))
        {
            Ok(file) => return Some((file, path)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
    }

    None
}

/// A file of no name, which is gone once it is closed: the module's own memory holds it.
pub(crate) fn unnamed_file() -> Option<File> {
    Some(File::in_memory())
}

/// A number that another program, and this one at another time, gets another of.
pub(crate) fn seed() -> u64 {
    let mut bytes = [0; 8];
    // SAFETY: the host writes inside the bytes before the call returns.
    unsafe { crate::wasm::host::random(bytes.as_mut_ptr(), bytes.len()) };

    bytes.into_iter().fold(0, |word, byte| (word << 8) | u64::from(byte))
}

/// Standard input, standard output or standard error, as 0, 1 or 2.
pub(crate) fn standard(stream: u32) -> Result<File> {
    Ok(File::standard(stream as i32))
}

/// The bytes of the filesystem the path is on, or those of them that are free.
pub(crate) fn space(path: &OsStr, free: bool) -> Result<f64> {
    // SAFETY: the host reads the path before the call returns.
    let found = from_here(path, |path| unsafe { host::file_space(path.as_ptr(), path.len(), free.into()) });

    if found < 0.0 { Err(failure((found as i32).saturating_neg())) } else { Ok(found) }
}

/// Sets the seconds since 1970 the file was last read and written at, or both to now.
pub(crate) fn set_times(path: &OsStr, times: Option<[i64; 2]>) -> Result<()> {
    let times = times.unwrap_or_else(|| [crate::clock::time(); 2]);

    changed(host::Change::Times, path, None, times.map(|seconds| seconds as f64))
}

pub(crate) const LOCK_SH: i32 = 1;
pub(crate) const LOCK_EX: i32 = 2;
pub(crate) const LOCK_NB: i32 = 4;
pub(crate) const LOCK_UN: i32 = 8;

/// C's `flock` of the file, which no host has, so the file is not locked and no other holds the lock.
pub(crate) fn lock(_file: &File, _operation: i32) -> (bool, bool) {
    (false, false)
}

/// Whether the file is a terminal.
pub(crate) fn is_terminal(file: &File) -> bool {
    file.descriptor().is_some_and(|file| host::file_terminal(file) == 1)
}

/// Whether a read of the file waits for bytes to come, as each one does.
pub(crate) fn blocks(_file: &File) -> bool {
    true
}

/// Has a read of the file wait for bytes to come, and gives whether it does as asked.
pub(crate) fn set_blocking(_file: &File, blocking: bool) -> bool {
    blocking
}

/// Has each read and write of a socket wait so long at most, which no module has.
pub(crate) fn set_timeout(_socket: &File, _wait: Duration) -> bool {
    false
}
