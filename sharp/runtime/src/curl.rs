//! libcurl, which PHP's curl functions answer from. A program that names none of them links none.

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_void;

/// The table curl/curl.c fills.
#[repr(C)]
pub(crate) struct Curl {
    pub global_init: unsafe extern "C" fn(c_long) -> c_int,
    pub init: unsafe extern "C" fn() -> *mut c_void,
    pub cleanup: unsafe extern "C" fn(*mut c_void),
    pub reset: unsafe extern "C" fn(*mut c_void),
    pub duplicate: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub set: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    pub get: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    pub perform: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub error_text: unsafe extern "C" fn(c_int) -> *const c_char,
    pub escape: unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> *mut c_char,
    pub unescape: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_int) -> *mut c_char,
    pub release: unsafe extern "C" fn(*mut c_void),
    pub list_append: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    pub list_free: unsafe extern "C" fn(*mut c_void),
    pub mime_new: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub mime_part: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub mime_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub mime_data: unsafe extern "C" fn(*mut c_void, *const c_char, usize) -> c_int,
    pub mime_free: unsafe extern "C" fn(*mut c_void),
    pub version_info: unsafe extern "C" fn(c_int) -> *const Version,
}

/// The `curl_version_info_data` of curl.h, up to the fields PHP's `curl_version` gives.
#[repr(C)]
#[expect(clippy::struct_field_names, reason = "curl.h names the fields")]
pub(crate) struct Version {
    pub age: c_int,
    pub version: *const c_char,
    pub version_num: std::ffi::c_uint,
    pub host: *const c_char,
    pub features: c_int,
    pub ssl_version: *const c_char,
    pub ssl_version_num: c_long,
    pub libz_version: *const c_char,
    pub protocols: *const *const c_char,
    pub ares: *const c_char,
    pub ares_num: c_int,
    pub libidn: *const c_char,
    pub iconv_ver_num: c_int,
    pub libssh_version: *const c_char,
    pub brotli_ver_num: std::ffi::c_uint,
    pub brotli_version: *const c_char,
}

unsafe extern "C" {
    safe fn sharp_curl() -> *const c_void;
}

/// libcurl, or none where the program links none.
pub(crate) fn linked() -> Option<&'static Curl> {
    // SAFETY: what curl/curl.c returns is a table of this shape that lasts as long as the program.
    let found = unsafe { sharp_curl().cast::<Curl>().as_ref() };
    if let Some(curl) = found {
        static STARTED: std::sync::Once = std::sync::Once::new();
        // SAFETY: it runs once, before any handle is made. 3 is `CURL_GLOBAL_DEFAULT`.
        STARTED.call_once(|| unsafe {
            (curl.global_init)(3);
        });
    }

    found
}
