//! ext/standard's `inet_pton`, on C's.

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::net::IpAddr;

use memchr::memchr;

use crate::ValueError;

unsafe extern "C" {
    #[link_name = "inet_pton"]
    fn c_inet_pton(family: c_int, text: *const c_char, address: *mut c_void) -> c_int;
}

/// PHP's `inet_pton`: the 4 or 16 bytes of an IP address, or `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a text holding a NUL byte.
pub fn inet_pton(text: &[u8]) -> Result<Option<Vec<u8>>, ValueError> {
    // An address Rust reads, every C library reads as the same bytes, and Rust reads it sooner.
    let ascii = if text.is_ascii() {
        // SAFETY: ASCII is UTF-8, and an address is ASCII.
        unsafe { std::str::from_utf8_unchecked(text) }
    } else {
        ""
    };
    if let Ok(read) = ascii.parse::<IpAddr>() {
        return Ok(Some(match read {
            IpAddr::V4(read) => read.octets().to_vec(),
            IpAddr::V6(read) => read.octets().to_vec(),
        }));
    }
    if memchr(0, text).is_some() {
        return Err(ValueError("inet_pton(): Argument #1 ($ip) must not contain any null bytes"));
    }
    let (family, size) = if text.contains(&b':') {
        (libc::AF_INET6, 16)
    } else if text.contains(&b'.') {
        (libc::AF_INET, 4)
    } else {
        return Ok(None);
    };
    // An address is shorter than this, and a longer text, which C may still read, is copied to the heap.
    let mut short = [0u8; 64];
    let long;
    let address = if let Some(end) = short.get_mut(..=text.len()) {
        end[..text.len()].copy_from_slice(text);
        short.as_ptr()
    } else {
        long = [text, b"\0"].concat();
        long.as_ptr()
    };
    let mut bytes = [0u8; 16];
    // SAFETY: `address` ends in NUL, and `bytes` holds the longest address.
    let read = unsafe { c_inet_pton(family, address.cast(), bytes.as_mut_ptr().cast()) };

    Ok((read > 0).then(|| bytes[..size].to_vec()))
}
