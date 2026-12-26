//! What PHP's functions ask of the running process: its environment, its id and its signals.

use memchr::memchr;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::time::Duration;

use crate::ValueError;

/// PHP's `getenv` of one name, or `None` where it returns false.
#[must_use]
pub fn getenv(name: &[u8]) -> Option<Vec<u8>> {
    if name.is_empty() || name.contains(&b'=') || name.contains(&0) {
        return None;
    }

    std::env::var_os(OsStr::from_bytes(name)).map(OsStringExt::into_vec)
}

/// PHP's `putenv`: `NAME=value` sets a variable, and `NAME` alone removes it.
///
/// # Errors
///
/// Returns PHP's `ValueError` for an assignment with no name.
pub fn putenv(assignment: &[u8]) -> Result<bool, ValueError> {
    if assignment.first().is_none_or(|&byte| byte == b'=') {
        return Err(ValueError("putenv(): Argument #1 ($assignment) must have a valid syntax"));
    }
    let mut parts = assignment.splitn(2, |&byte| byte == b'=');
    let (Ok(name), value) = (CString::new(parts.next().unwrap_or_default()), parts.next()) else {
        return Ok(false);
    };
    let changed = match value.map(CString::new) {
        // SAFETY: both strings end in NUL, and as in PHP a program changes its environment on one thread.
        Some(Ok(value)) => unsafe { libc::setenv(name.as_ptr(), value.as_ptr(), 1) },
        Some(Err(_)) => return Ok(false),
        // SAFETY: as above.
        None => unsafe { libc::unsetenv(name.as_ptr()) },
    };

    Ok(changed == 0)
}

/// PHP's `escapeshellarg` of an argument with no NUL: the argument in single quotes, which a shell reads as it is.
///
/// A byte that is no part of a UTF-8 character is left out, as PHP leaves it out under its command line's locale.
#[must_use]
pub fn escapeshellarg(argument: &[u8]) -> Vec<u8> {
    let mut quoted = vec![b'\''];
    for chunk in argument.utf8_chunks() {
        for byte in chunk.valid().bytes() {
            if byte == b'\'' {
                quoted.extend_from_slice(b"'\\''");
            } else {
                quoted.push(byte);
            }
        }
    }
    quoted.push(b'\'');

    quoted
}

/// PHP's `escapeshellcmd` of a command with no NUL: a backslash before each byte a shell reads as its own, and before
/// a quote that no other closes.
///
/// A byte that is no part of a UTF-8 character is left out, as [`escapeshellarg`] leaves it out.
#[must_use]
pub fn escapeshellcmd(command: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(command.len());
    // Where the quote that is open closes.
    let mut closes = None;
    let mut at = 0;
    for chunk in command.utf8_chunks() {
        for byte in chunk.valid().bytes() {
            if matches!(byte, b'"' | b'\'') {
                if closes == Some(at) {
                    closes = None;
                } else {
                    let found = closes.is_none().then(|| memchr(byte, &command[at + 1..])).flatten();
                    match found {
                        Some(found) => closes = Some(at + 1 + found),
                        None => escaped.push(b'\\'),
                    }
                }
            } else if b"#&;`|*?~<>^()[]{}$\\\n".contains(&byte) {
                escaped.push(b'\\');
            }
            escaped.push(byte);
            at += 1;
        }
        at += chunk.invalid().len();
    }

    escaped
}

/// PHP's `getmypid`.
#[must_use]
pub fn getmypid() -> i64 {
    i64::from(std::process::id())
}

/// PHP's `gethostname`, or `None` where it returns false.
#[must_use]
pub fn gethostname() -> Option<Vec<u8>> {
    let mut name = [0u8; 256];
    // SAFETY: the call writes at most the buffer's length.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return None;
    }

    name.split(|&byte| byte == 0).next().map(<[u8]>::to_vec)
}

/// PHP's `posix_isatty` of a file descriptor.
#[must_use]
pub fn posix_isatty(descriptor: i64) -> bool {
    // SAFETY: the call reads only the number.
    i32::try_from(descriptor).is_ok_and(|descriptor| unsafe { libc::isatty(descriptor) } == 1)
}

/// PHP's `posix_kill`: whether the signal was sent.
#[must_use]
pub fn posix_kill(process: i64, signal: i64) -> bool {
    let (Ok(process), Ok(signal)) = (i32::try_from(process), i32::try_from(signal)) else {
        return false;
    };

    // SAFETY: the call reads only the two numbers.
    unsafe { libc::kill(process, signal) == 0 }
}

/// PHP's `usleep`.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a time below 0.
pub fn usleep(microseconds: i64) -> Result<(), ValueError> {
    let microseconds = u64::try_from(microseconds)
        .map_err(|_| ValueError("usleep(): Argument #1 ($microseconds) must be between 0 and 4294967295"))?;
    std::thread::sleep(Duration::from_micros(microseconds));

    Ok(())
}

/// PHP's `setlocale`: the C library's, for the first of `locales` it takes, or what the category is set to for `0`.
#[must_use]
pub fn setlocale(category: i64, locales: &[Vec<u8>]) -> Option<Vec<u8>> {
    let category = libc::c_int::try_from(category).ok()?;

    locales.iter().find_map(|locale| {
        let locale = std::ffi::CString::new(locale.as_slice()).ok()?;
        let asked = if locale.as_bytes() == b"0" { std::ptr::null() } else { locale.as_ptr() };
        // SAFETY: the locale is null or NUL-ended.
        let set = unsafe { libc::setlocale(category, asked) };

        // SAFETY: what the call gives is null or a NUL-ended string it owns, which is copied before the next call.
        (!set.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(set) }.to_bytes().to_vec())
    })
}

/// PHP's `posix_getuid`.
#[must_use]
pub fn getuid() -> i64 {
    // SAFETY: the call reads the process's own id and can't fail.
    i64::from(unsafe { libc::getuid() })
}

/// PHP's `posix_geteuid`.
#[must_use]
pub fn geteuid() -> i64 {
    // SAFETY: the call reads the process's own id and can't fail.
    i64::from(unsafe { libc::geteuid() })
}

/// PHP's `posix_getgid`.
#[must_use]
pub fn getgid() -> i64 {
    // SAFETY: the call reads the process's own id and can't fail.
    i64::from(unsafe { libc::getgid() })
}

/// PHP's `posix_getegid`.
#[must_use]
pub fn getegid() -> i64 {
    // SAFETY: the call reads the process's own id and can't fail.
    i64::from(unsafe { libc::getegid() })
}

/// PHP's `umask`: sets the mask where one is given, and answers the one before.
#[must_use]
pub fn umask(mask: Option<i64>) -> i64 {
    // SAFETY: the call swaps the process's mask and can't fail.
    let old = unsafe { libc::umask(mask.map_or(0o77, |mask| mask as libc::mode_t)) };
    if mask.is_none() {
        // SAFETY: as above.
        unsafe { libc::umask(old) };
    }

    i64::from(old)
}

/// PHP's `php_uname` of one of its modes.
#[must_use]
pub fn php_uname(mode: u8) -> Vec<u8> {
    let mut names = std::mem::MaybeUninit::<libc::utsname>::zeroed();
    // SAFETY: the call fills the struct it is given.
    unsafe { libc::uname(names.as_mut_ptr()) };
    // SAFETY: a zeroed `utsname` is valid, and `uname` only writes text into it.
    let names = unsafe { names.assume_init() };
    let text = |field: &[libc::c_char]| -> Vec<u8> {
        // SAFETY: `uname` ends each field with a NUL.
        unsafe { CStr::from_ptr(field.as_ptr()) }.to_bytes().to_vec()
    };
    match mode {
        b's' => text(&names.sysname),
        b'n' => text(&names.nodename),
        b'r' => text(&names.release),
        b'v' => text(&names.version),
        b'm' => text(&names.machine),
        _ => {
            [&names.sysname[..], &names.nodename, &names.release, &names.version, &names.machine].map(text).join(&b' ')
        }
    }
}
