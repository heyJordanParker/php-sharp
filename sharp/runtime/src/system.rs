//! What the functions of files and streams ask of the operating system: Rust's own library, and C's where it has no such
//! function. wasm/system.rs asks a module's host the same.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
pub(crate) use std::fs;
use std::fs::File;
use std::io::Error;
use std::io::Result;
use std::mem::MaybeUninit;
use std::os::fd::AsFd;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
pub(crate) use std::os::unix::ffi::OsStrExt;
pub(crate) use std::os::unix::ffi::OsStringExt;
pub(crate) use std::os::unix::fs as unix;
use std::time::Duration;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

pub(crate) use libc::LOCK_EX;
pub(crate) use libc::LOCK_NB;
pub(crate) use libc::LOCK_SH;
pub(crate) use libc::LOCK_UN;

/// What [`allows`] asks of a path.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Use {
    Exists = libc::F_OK as isize,
    Runs = libc::X_OK as isize,
    Writes = libc::W_OK as isize,
    Reads = libc::R_OK as isize,
}

/// Whether the program may use the path so.
pub(crate) fn allows(path: &OsStr, asked: Use) -> bool {
    let Ok(path) = CString::new(path.as_bytes()) else {
        return false;
    };

    // SAFETY: `path` ends in a NUL, and the call only reads it.
    unsafe { libc::access(path.as_ptr(), asked as libc::c_int) == 0 }
}

/// The folder the program is in.
pub(crate) fn folder() -> Option<Vec<u8>> {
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

/// Has the program be in the folder, and gives whether it is.
pub(crate) fn go_to(folder: &OsStr) -> bool {
    std::env::set_current_dir(folder).is_ok()
}

/// A new file of no bytes, and its path: `start` and six characters that make it one of no other file.
pub(crate) fn new_file(start: Vec<u8>) -> Option<(File, Vec<u8>)> {
    let template = CString::new([start.as_slice(), b"XXXXXX"].concat()).ok()?.into_raw();
    // SAFETY: `template` is a NUL-ended string this call alone holds, and `mkstemp` rewrites only its `X`s.
    let descriptor = unsafe { libc::mkstemp(template) };
    // SAFETY: `template` came from `into_raw`, and its length is the same.
    let path = unsafe { CString::from_raw(template) };
    if descriptor < 0 {
        return None;
    }

    // SAFETY: the call above opened the descriptor, which nothing else holds.
    Some((unsafe { File::from_raw_fd(descriptor) }, path.into_bytes()))
}

/// A file of no name, which is gone once it is closed.
pub(crate) fn unnamed_file() -> Option<File> {
    let (file, path) = new_file([crate::file::sys_get_temp_dir().as_slice(), b"/php"].concat())?;

    fs::remove_file(OsStr::from_bytes(&path)).ok().map(|()| file)
}

/// A number that another program, and this one at another time, gets another of.
pub(crate) fn seed() -> u64 {
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_nanos() as u64);

    clock ^ (u64::from(std::process::id()) << 32)
}

/// Standard input, standard output or standard error, as 0, 1 or 2.
pub(crate) fn standard(stream: u32) -> Result<File> {
    let held = match stream {
        0 => std::io::stdin().as_fd().try_clone_to_owned(),
        1 => std::io::stdout().as_fd().try_clone_to_owned(),
        _ => std::io::stderr().as_fd().try_clone_to_owned(),
    };

    held.map(File::from)
}

/// The failure a file that exists is, for a call that makes one.
pub(crate) fn exists() -> Error {
    Error::from_raw_os_error(libc::EEXIST)
}

/// The system's number of why a call failed.
pub(crate) fn number(error: &Error) -> Option<i32> {
    error.raw_os_error()
}

/// The system's words for why a call failed.
pub(crate) fn reason(error: &Error) -> String {
    let Some(number) = error.raw_os_error() else {
        return error.to_string();
    };

    // SAFETY: the call takes any number.
    let words = unsafe { libc::strerror(number) };
    // SAFETY: it answers a string that ends in a NUL.
    unsafe { CStr::from_ptr(words) }.to_string_lossy().into_owned()
}

/// The bytes of the filesystem the path is on, or those of them that are free.
#[expect(clippy::float_arithmetic, reason = "PHP answers a float")]
pub(crate) fn space(path: &OsStr, free: bool) -> Result<f64> {
    let path = CString::new(path.as_bytes())?;
    // SAFETY: a `statvfs` of zeros is one the call fills.
    let mut found: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: the path ends in a NUL, and `found` lives past the call.
    if unsafe { libc::statvfs(path.as_ptr(), &raw mut found) } != 0 {
        return Err(Error::last_os_error());
    }
    let block = if found.f_frsize == 0 { found.f_bsize } else { found.f_frsize };
    let blocks = if free { found.f_bavail } else { found.f_blocks };

    Ok(block as f64 * blocks as f64)
}

/// Sets the seconds since 1970 the file was last read and written at, or both to now.
pub(crate) fn set_times(path: &OsStr, times: Option<[i64; 2]>) -> Result<()> {
    let path = CString::new(path.as_bytes())?;
    let times = times.map(|times| times.map(|seconds| libc::timeval { tv_sec: seconds as libc::time_t, tv_usec: 0 }));
    let given = times.as_ref().map_or(std::ptr::null(), |times| times.as_ptr());
    // SAFETY: the path is NUL-ended, and `given` is null or the two times the call reads.
    if unsafe { libc::utimes(path.as_ptr(), given) } != 0 {
        return Err(Error::last_os_error());
    }

    Ok(())
}

/// C's `flock` of the file: whether it locked it, and whether another holds the lock.
pub(crate) fn lock(file: &File, operation: i32) -> (bool, bool) {
    // SAFETY: the descriptor is the file's own.
    let locked = unsafe { libc::flock(file.as_raw_fd(), operation) } == 0;
    let held = !locked && Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock;

    (locked, held)
}

/// Whether the file is a terminal.
pub(crate) fn is_terminal(file: &File) -> bool {
    // SAFETY: the descriptor is the file's own.
    unsafe { libc::isatty(file.as_raw_fd()) == 1 }
}

pub(crate) fn flags(file: &File) -> libc::c_int {
    // SAFETY: the descriptor is the file's own.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) }
}

/// Whether a read of the file waits for bytes to come.
pub(crate) fn blocks(file: &File) -> bool {
    flags(file) & libc::O_NONBLOCK == 0
}

/// Has a read of the file wait for bytes to come, or not, and gives whether it does as asked.
pub(crate) fn set_blocking(file: &File, blocking: bool) -> bool {
    let flags = flags(file);
    let flags = if blocking { flags & !libc::O_NONBLOCK } else { flags | libc::O_NONBLOCK };

    // SAFETY: the descriptor is the file's own.
    unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags) == 0 }
}

/// Has each read and write of a socket wait so long at most, and gives whether it does.
pub(crate) fn set_timeout(socket: &File, wait: Duration) -> bool {
    let held = libc::timeval {
        tv_sec: wait.as_secs().try_into().unwrap_or(libc::time_t::MAX),
        tv_usec: wait.subsec_micros() as libc::suseconds_t,
    };
    let length = size_of::<libc::timeval>() as libc::socklen_t;

    [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO].into_iter().all(|option| {
        let value = (&raw const held).cast();
        // SAFETY: the value is a `timeval` of the length given.
        unsafe { libc::setsockopt(socket.as_raw_fd(), libc::SOL_SOCKET, option, value, length) == 0 }
    })
}
