//! `CurlShareHandle`, `curl_version` and what else asks libcurl beside a transfer, as ext/curl/share.c and
//! ext/curl/interface.c answer them.

use std::cell::Cell;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;

use super::Refused;
use super::Transfer;
use super::held;
use super::library;
use crate::classes::reflection_class::passed;
use crate::classes::reflection_class::taken;
use crate::curl::Curl;
use crate::curl::Info;
use crate::handlers;
use crate::library::Function;
use crate::library::at;
use crate::library::int;
use crate::library::written;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::number;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const SHARE: c_int = 1;
const UNSHARE: c_int = 2;

struct Share {
    curl: &'static Curl,
    handle: *mut c_void,
    code: Cell<c_int>,
}

impl Drop for Share {
    fn drop(&mut self) {
        // SAFETY: each handle that used it holds it, so none reads it any more.
        unsafe { (self.curl.share_cleanup)(self.handle) };
    }
}

static TABLE: Table = Table::built_in::<Share>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"CurlShareHandle", table: &TABLE, make: construct, methods: &[], statics: &[] };

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Cannot directly construct CurlShareHandle, use curl_share_init() instead";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

fn of(value: &Mixed) -> Option<&Share> {
    match value {
        Mixed::Object(object) => object.held_by::<Share>(&TABLE),
        _ => None,
    }
}

/// A share that stays for as long as its thread, as PHP's stays for its process.
struct Persistent {
    handle: *mut c_void,
    /// The `CURL_LOCK_DATA_` numbers it shares, in order.
    options: Vec<i64>,
}

static PERSISTENT_TABLE: Table = Table::built_in::<Persistent>();

pub(crate) static PERSISTENT_CLASS: BuiltIn = BuiltIn {
    name: b"CurlSharePersistentHandle",
    table: &PERSISTENT_TABLE,
    make: construct_persistent,
    methods: &[],
    statics: &[],
};

unsafe extern "C" fn construct_persistent(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Cannot directly construct CurlSharePersistentHandle, use curl_share_init_persistent() instead";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

fn persistent(value: &Mixed) -> Option<&Persistent> {
    match value {
        Mixed::Object(object) => object.held_by::<Persistent>(&PERSISTENT_TABLE),
        _ => None,
    }
}

/// libcurl's share of the value, or none for any other value.
pub(super) fn shared(value: &Mixed) -> Option<*mut c_void> {
    of(value).map(|share| share.handle).or_else(|| persistent(value).map(|share| share.handle))
}

/// `$handle->options` of a persistent share, or none for any other property or object.
pub(crate) fn property(object: &Reference, name: &[u8]) -> Option<Mixed> {
    let share = object.held_by::<Persistent>(&PERSISTENT_TABLE).filter(|_| name == b"options")?;

    Some(Mixed::Array(Array::list(share.options.iter().map(|&option| Mixed::Int(option)))))
}

/// Refuses a write of a persistent share's property, which is read-only, and gives back the value of any other.
pub(crate) fn set_property(object: &Reference, name: &[u8], value: Mixed) -> Option<Mixed> {
    if property(object, name).is_none() {
        return Some(value);
    }
    let why = "Cannot modify readonly property CurlSharePersistentHandle::$options";
    assert!(names::raise(b"error", why), "{why}");

    None
}

const COOKIE: i64 = 2;
/// `CURL_LOCK_DATA_DNS`, `_SSL_SESSION`, `_CONNECT` and `_PSL`, which PHP shares across requests.
const LASTING: [i64; 4] = [3, 4, 5, 6];

thread_local! {
    /// The share of each set of `LASTING`, by the bits of its members.
    static KEPT: [Cell<*mut c_void>; 16] = const { [const { Cell::new(std::ptr::null_mut()) }; 16] };
}

fn init_persistent(a: &[Mixed]) -> Result<Mixed, Refused> {
    let curl = library("curl_share_init_persistent")?;
    let refused = |why: &str| {
        let why = format!("curl_share_init_persistent(): Argument #1 ($share_options) {why}");

        (b"ValueError".as_slice(), why)
    };
    let Mixed::Array(options) = at(a, 0) else {
        return Ok(Mixed::Null);
    };
    if options.is_empty() {
        return Err(refused("must not be empty"));
    }
    let mut chosen = 0usize;
    for (_, value) in options.iter() {
        let numeric = match &value {
            Mixed::Null | Mixed::Bool(_) | Mixed::Int(_) | Mixed::Float(_) => true,
            Mixed::String(text) => number::is_numeric(text),
            _ => false,
        };
        if !numeric {
            let given = names::type_name(&value);
            let why = format!(
                "curl_share_init_persistent(): Argument #1 ($share_options) must contain only int values, {given} given"
            );

            return Err((b"TypeError", why));
        }
        let option = int(&value);
        if option == COOKIE {
            return Err(refused(
                "must not contain CURL_LOCK_DATA_COOKIE because sharing cookies across PHP requests is unsafe",
            ));
        }
        let Some(member) = LASTING.iter().position(|&known| known == option) else {
            return Err(refused("must contain only CURL_LOCK_DATA_* constants"));
        };
        chosen |= 1 << member;
    }
    let options: Vec<i64> = LASTING
        .iter()
        .enumerate()
        .filter(|(member, _)| chosen & (1 << member) != 0)
        .map(|(_, &option)| option)
        .collect();
    let handle = KEPT.with(|slots| {
        let kept = slots.get(chosen).map_or(std::ptr::null_mut(), Cell::get);
        if !kept.is_null() {
            return Ok(kept);
        }
        // SAFETY: libcurl started.
        let made = unsafe { (curl.share_init)() };
        for &option in &options {
            // SAFETY: the share is open, and the option takes an int.
            let code = unsafe { (curl.share_set)(made, SHARE, option as c_int) };
            if code != 0 {
                // SAFETY: no handle uses it yet.
                unsafe { (curl.share_cleanup)(made) };
                // SAFETY: libcurl gives a constant string for any code.
                let found = unsafe { (curl.share_error_text)(code) };
                let why = format!("Could not construct persistent cURL share handle: {}", shown(found));

                return Err((b"Exception".as_slice(), why));
            }
        }
        if let Some(slot) = slots.get(chosen) {
            slot.set(made);
        }

        Ok(made)
    })?;

    Ok(Mixed::Object(Reference::built_in(&PERSISTENT_TABLE, Persistent { handle, options })))
}

fn share<'call>(a: &'call [Mixed], function: &str) -> Result<&'call Share, Refused> {
    let value = a.first().unwrap_or(&Mixed::Null);

    of(value).ok_or_else(|| {
        let given = names::type_name(value);
        let why = format!("{function}(): Argument #1 ($share_handle) must be of type CurlShareHandle, {given} given");

        (b"TypeError".as_slice(), why)
    })
}

/// The bytes of the text libcurl points at, or none where there is none.
fn bytes_at<'text>(pointer: *const c_char) -> &'text [u8] {
    if pointer.is_null() {
        return &[];
    }
    // SAFETY: a string libcurl gives ends in zero, and lasts as long as the program.
    unsafe { CStr::from_ptr(pointer) }.to_bytes()
}

fn shown(pointer: *const c_char) -> String {
    String::from_utf8_lossy(bytes_at(pointer)).into_owned()
}

/// The text libcurl points at, which PHP lists as empty where there is none.
fn text(pointer: *const c_char) -> Mixed {
    written(bytes_at(pointer).to_vec())
}

/// Each feature PHP lists, by its bit.
const FEATURES: &[(&str, u32)] = &[
    ("AsynchDNS", 7),
    ("CharConv", 12),
    ("Debug", 6),
    ("GSS-Negotiate", 5),
    ("IDN", 10),
    ("IPv6", 0),
    ("krb4", 1),
    ("Largefile", 9),
    ("libz", 3),
    ("NTLM", 4),
    ("NTLMWB", 15),
    ("SPNEGO", 8),
    ("SSL", 2),
    ("SSPI", 11),
    ("TLS-SRP", 14),
    ("HTTP2", 16),
    ("GSSAPI", 17),
    ("KERBEROS5", 18),
    ("UNIX_SOCKETS", 19),
    ("PSL", 20),
    ("HTTPS_PROXY", 21),
    ("MULTI_SSL", 22),
    ("BROTLI", 23),
    ("ALTSVC", 24),
    ("HTTP3", 25),
    ("UNICODE", 27),
    ("ZSTD", 26),
    ("HSTS", 28),
    ("GSASL", 29),
];

fn insert(array: &mut Array, name: &str, value: Mixed) {
    array.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
}

fn version(curl: &Curl) -> Mixed {
    // SAFETY: libcurl started.
    let given = unsafe { (curl.version)() };
    // SAFETY: libcurl gives its own constant data.
    let Some(found) = (unsafe { given.as_ref() }) else {
        return Mixed::Bool(false);
    };
    let Info { age, features, .. } = *found;
    let mut all = Array::new();
    insert(&mut all, "version_number", Mixed::Int(found.version_number.into()));
    insert(&mut all, "age", Mixed::Int(age.into()));
    insert(&mut all, "features", Mixed::Int(features.into()));
    let mut listed = Array::new();
    for &(name, bit) in FEATURES {
        insert(&mut listed, name, Mixed::Bool(features & (1 << bit) != 0));
    }
    insert(&mut all, "feature_list", Mixed::Array(listed));
    insert(&mut all, "ssl_version_number", Mixed::Int(found.ssl_version_number));
    insert(&mut all, "version", text(found.version));
    insert(&mut all, "host", text(found.host));
    insert(&mut all, "ssl_version", text(found.ssl_version));
    insert(&mut all, "libz_version", text(found.libz_version));
    let mut protocols = Array::new();
    let mut at = found.protocols;
    // SAFETY: the list ends in null.
    while let Some(&name) = unsafe { at.as_ref() }
        && !name.is_null()
    {
        protocols.push(text(name));
        // SAFETY: as above.
        at = unsafe { at.add(1) };
    }
    insert(&mut all, "protocols", Mixed::Array(protocols));
    // A `curl_version_info_data` holds what its age says it does.
    if age >= 1 {
        insert(&mut all, "ares", text(found.ares));
        insert(&mut all, "ares_num", Mixed::Int(found.ares_number.into()));
    }
    if age >= 2 {
        insert(&mut all, "libidn", text(found.libidn));
    }
    if age >= 3 {
        insert(&mut all, "iconv_ver_num", Mixed::Int(found.iconv_version_number.into()));
        insert(&mut all, "libssh_version", text(found.libssh_version));
    }
    if age >= 4 {
        insert(&mut all, "brotli_ver_num", Mixed::Int(found.brotli_version_number.into()));
        insert(&mut all, "brotli_version", text(found.brotli_version));
    }

    Mixed::Array(all)
}

pub(crate) const SHARE_ROWS: &[(&str, Function)] = &[
    ("curl_version()", |_| Ok(version(library("curl_version")?))),
    ("curl_upkeep(mixed $handle)", |a| {
        let held = held(a, "curl_upkeep")?;
        // SAFETY: the handle is open.
        let code = unsafe { (held.curl.upkeep)(held.easy) };
        held.code.set(code);

        Ok(Mixed::Bool(code == 0))
    }),
    ("curl_pause(mixed $handle, int $flags)", |a| {
        let held = held(a, "curl_pause")?;
        // libcurl calls the callbacks as it goes on, which outside a transfer have no context yet.
        let _transfer = (!held.calling.get()).then(|| Transfer::connected(at(a, 0), "curl_pause"));
        // SAFETY: the handle is open.
        let code = unsafe { (held.curl.pause)(held.easy, int(at(a, 1)) as c_int) };

        Ok(Mixed::Int(code.into()))
    }),
    ("curl_share_init_persistent(array $share_options)", init_persistent),
    ("curl_share_init()", |_| {
        let curl = library("curl_share_init")?;
        // SAFETY: libcurl started.
        let share = unsafe { (curl.share_init)() };

        Ok(Mixed::Object(Reference::built_in(&TABLE, Share { curl, handle: share, code: Cell::new(0) })))
    }),
    // PHP frees a share once nothing holds it, so this does nothing.
    ("curl_share_close(mixed $share_handle)", |a| {
        share(a, "curl_share_close")?;
        let why = "Function curl_share_close() is deprecated since 8.5, as it has no effect since PHP 8.0";
        names::raise_error(handlers::E_DEPRECATED, why);

        Ok(Mixed::Null)
    }),
    ("curl_share_setopt(mixed $share_handle, int $option, mixed $value)", |a| {
        let share = share(a, "curl_share_setopt")?;
        let option = int(at(a, 1));
        let Some(option) = c_int::try_from(option).ok().filter(|&option| option == SHARE || option == UNSHARE) else {
            // 1 is `CURLSHE_BAD_OPTION`.
            share.code.set(1);
            let why = "curl_share_setopt(): Argument #2 ($option) is not a valid cURL share option";

            return Err((b"ValueError", why.to_owned()));
        };
        // SAFETY: the share is open, and both options take an int.
        let code = unsafe { (share.curl.share_set)(share.handle, option, int(at(a, 2)) as c_int) };
        share.code.set(code);

        Ok(Mixed::Bool(code == 0))
    }),
    ("curl_share_errno(mixed $share_handle)", |a| Ok(Mixed::Int(share(a, "curl_share_errno")?.code.get().into()))),
    ("curl_share_strerror(int $error_code)", |a| {
        let curl = library("curl_share_strerror")?;
        // SAFETY: libcurl gives a constant string for any code.
        let found = unsafe { (curl.share_error_text)(int(at(a, 0)) as c_int) };

        Ok(if found.is_null() { Mixed::Null } else { text(found) })
    }),
];
