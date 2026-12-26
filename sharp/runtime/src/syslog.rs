//! ext/standard's `openlog`, `syslog` and `closelog`, on the C library's log, with PHP's `syslog.filter`.

use std::ffi::CString;
use std::sync::Mutex;
use std::sync::PoisonError;

use crate::ini;

/// The name the C library reads at each message while the log is open, so it is kept until the next one.
static OPENED: Mutex<Option<CString>> = Mutex::new(None);

/// PHP's `openlog`.
pub fn openlog(ident: &[u8], option: i64, facility: i64) {
    let ident = ended(ident);
    let mut opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: the name is kept in `OPENED` for as long as the log is open.
    unsafe { libc::openlog(ident.as_ptr(), option as i32, facility as i32) };
    *opened = Some(ident);
}

/// PHP's `closelog`.
pub fn closelog() {
    let mut opened = OPENED.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: the C library's function takes nothing.
    unsafe { libc::closelog() };
    *opened = None;
}

/// PHP's `syslog`: a message a line, with the bytes the filter does not pass written as their numbers.
pub fn syslog(priority: i64, message: &[u8]) {
    if OPENED.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
        let ident = ini::ini_get(b"syslog.ident").unwrap_or_default();
        openlog(&ident, 0, i64::from(libc::LOG_USER));
    }
    let filter = ini::ini_get(b"syslog.filter").unwrap_or_default();
    if filter == b"raw" {
        return send(priority, message);
    }
    let mut line = Vec::with_capacity(message.len());
    for &byte in message {
        match byte {
            0x20..=0x7e => line.push(byte),
            0x80.. if filter != b"ascii" => line.push(byte),
            b'\n' => {
                send(priority, &line);
                line.clear();
            }
            ..0x20 if filter == b"all" => line.push(byte),
            _ => line.extend_from_slice(format!("\\x{byte:02x}").as_bytes()),
        }
    }
    send(priority, &line);
}

fn send(priority: i64, line: &[u8]) {
    let line = ended(line);
    // SAFETY: the format reads the one text given, which ends in a NUL.
    unsafe { libc::syslog(priority as i32, c"%s".as_ptr(), line.as_ptr()) };
}

/// The text up to its first NUL, as C reads it.
fn ended(text: &[u8]) -> CString {
    let end = memchr::memchr(0, text).unwrap_or(text.len());

    CString::new(&text[..end]).unwrap_or_default()
}
