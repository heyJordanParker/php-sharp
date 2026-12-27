//! libcurl, which PHP's curl functions answer from. A program that names none of them links none.

use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_void;

use crate::library::curl::post;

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
    pub mime_data_from: unsafe extern "C" fn(
        *mut c_void,
        i64,
        post::Read,
        Option<post::Seek>,
        Option<post::Release>,
        *mut c_void,
    ) -> c_int,
    pub mime_filename: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub mime_type: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    pub multi_init: unsafe extern "C" fn() -> *mut c_void,
    pub multi_cleanup: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub multi_add: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    pub multi_remove: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    pub multi_perform: unsafe extern "C" fn(*mut c_void, *mut c_int) -> c_int,
    pub multi_wait: unsafe extern "C" fn(*mut c_void, *mut c_void, u32, c_int, *mut c_int) -> c_int,
    pub multi_info: unsafe extern "C" fn(*mut c_void, *mut c_int) -> *const Message,
    pub multi_set: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    pub multi_error_text: unsafe extern "C" fn(c_int) -> *const c_char,
    pub push_header: unsafe extern "C" fn(*mut c_void, usize) -> *const c_char,
    pub share_init: unsafe extern "C" fn() -> *mut c_void,
    pub share_cleanup: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub share_set: unsafe extern "C" fn(*mut c_void, c_int, ...) -> c_int,
    pub share_error_text: unsafe extern "C" fn(c_int) -> *const c_char,
    pub version: unsafe extern "C" fn() -> *const Info,
    pub upkeep: unsafe extern "C" fn(*mut c_void) -> c_int,
    pub pause: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
}

/// libcurl's `curl_version_info_data`, as far as PHP reads it.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Info {
    pub age: c_int,
    pub version: *const c_char,
    pub version_number: u32,
    pub host: *const c_char,
    pub features: c_int,
    pub ssl_version: *const c_char,
    pub ssl_version_number: c_long,
    pub libz_version: *const c_char,
    pub protocols: *const *const c_char,
    pub ares: *const c_char,
    pub ares_number: c_int,
    pub libidn: *const c_char,
    pub iconv_version_number: c_int,
    pub libssh_version: *const c_char,
    pub brotli_version_number: u32,
    pub brotli_version: *const c_char,
}

/// libcurl's `CURLMsg`.
#[repr(C)]
pub(crate) struct Message {
    pub kind: c_int,
    pub easy: *mut c_void,
    pub data: MessageData,
}

#[repr(C)]
pub(crate) union MessageData {
    pub whatever: *mut c_void,
    pub result: c_int,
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
