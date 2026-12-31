//! ext/standard's `inet_pton` and `inet_ntop`, on C's.

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::net::Ipv4Addr;

use memchr::memchr;

use crate::ValueError;

unsafe extern "C" {
    #[link_name = "inet_pton"]
    fn c_inet_pton(family: c_int, text: *const c_char, address: *mut c_void) -> c_int;
    #[link_name = "inet_ntop"]
    fn c_inet_ntop(family: c_int, address: *const c_void, text: *mut c_char, size: libc::socklen_t) -> *const c_char;
}

/// PHP's `inet_pton`: the 4 or 16 bytes of an IP address, or `None` where it returns false.
///
/// # Errors
///
/// Returns PHP's `ValueError` for a text holding a NUL byte.
pub fn inet_pton(text: &[u8]) -> Result<Option<Vec<u8>>, ValueError> {
    // An IPv4 address Rust reads, every C library reads as the same bytes, and Rust reads it sooner. An IPv6 one the C
    // library reads sooner.
    let ascii = if text.is_ascii() {
        // SAFETY: ASCII is UTF-8, and an address is ASCII.
        unsafe { std::str::from_utf8_unchecked(text) }
    } else {
        ""
    };
    if let Ok(read) = ascii.parse::<Ipv4Addr>() {
        return Ok(Some(read.octets().to_vec()));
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

/// PHP's `ip2long`: the address of an IPv4 text as an int, or `None` where it returns false.
#[must_use]
pub fn ip2long(address: &[u8]) -> Option<i64> {
    let address = std::str::from_utf8(address).ok()?.parse::<std::net::Ipv4Addr>().ok()?;

    Some(i64::from(u32::from(address)))
}

/// PHP's `inet_ntop`: the text of a 4 or 16 byte address, or `None` where it returns false.
#[must_use]
pub fn inet_ntop(address: &[u8]) -> Option<Vec<u8>> {
    // An IPv4 address is four numbers, which every C library writes alike, so none is asked.
    if let &[first, second, third, fourth] = address {
        return Some(std::net::Ipv4Addr::new(first, second, third, fourth).to_string().into_bytes());
    }
    let family = match address.len() {
        16 => libc::AF_INET6,
        _ => return None,
    };
    let mut text = [0u8; 46];
    // SAFETY: the address has the family's length, and `text` holds the longest text.
    let written = unsafe {
        c_inet_ntop(family, address.as_ptr().cast(), text.as_mut_ptr().cast(), text.len() as libc::socklen_t)
    };
    if written.is_null() {
        return None;
    }

    Some(text.iter().copied().take_while(|&byte| byte != 0).collect())
}
