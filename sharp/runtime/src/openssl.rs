//! OpenSSL, as curl/openssl.c gives it to the program that names one of PHP's openssl functions.

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_ulong;
use std::ffi::c_void;

/// The table of curl/openssl.c, whose certificate is an `X509 *`.
#[repr(C)]
pub(crate) struct Openssl {
    pub read: unsafe extern "C" fn(*const u8, c_int, c_int) -> *mut c_void,
    pub free_certificate: unsafe extern "C" fn(*mut c_void),
    pub release: unsafe extern "C" fn(*mut c_void),
    pub one_line: unsafe extern "C" fn(*const c_void, c_int) -> *mut c_char,
    pub entry_count: unsafe extern "C" fn(*const c_void, c_int) -> c_int,
    pub entry: unsafe extern "C" fn(*const c_void, c_int, c_int, c_int, *mut *const c_char, *mut *mut u8) -> c_int,
    pub subject_hash: unsafe extern "C" fn(*mut c_void) -> c_ulong,
    pub version: unsafe extern "C" fn(*const c_void) -> c_long,
    pub serial: unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_char,
    pub validity: unsafe extern "C" fn(*const c_void, c_int, *mut *const u8, *mut c_int) -> c_int,
    pub alias: unsafe extern "C" fn(*mut c_void, *mut c_int) -> *const u8,
    pub signature: unsafe extern "C" fn(*const c_void, *mut *const c_char, *mut *const c_char) -> c_int,
    pub purpose_count: unsafe extern "C" fn() -> c_int,
    pub purpose: unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut *const c_char, *mut c_int) -> c_int,
    pub extension_count: unsafe extern "C" fn(*const c_void) -> c_int,
    pub extension: unsafe extern "C" fn(
        *const c_void,
        c_int,
        *mut c_char,
        c_int,
        *mut *const c_char,
        *mut *mut u8,
        *mut c_long,
    ) -> c_int,
}

unsafe extern "C" {
    safe fn sharp_openssl() -> *const c_void;
}

/// OpenSSL, or none where the program links none.
pub(crate) fn linked() -> Option<&'static Openssl> {
    // SAFETY: what curl/openssl.c returns is a table of this shape that lasts as long as the program.
    unsafe { sharp_openssl().cast::<Openssl>().as_ref() }
}
