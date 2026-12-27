//! `CURLOPT_POSTFIELDS`, with a `CURLFile`, a `CURLStringFile` or a list among its fields, as ext/curl/interface.c
//! builds its parts.

use std::cell::RefCell;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_void;

use super::Held;
use super::Refused;
use super::SET_COPY_POSTFIELDS;
use super::SET_MIME;
use super::SET_POSTFIELD_SIZE;
use super::basedir;
use crate::library::bytes;
use crate::mixed::Mixed;
use crate::names;
use crate::stream;
use crate::stream::Stream;
use crate::value::Key;

/// Sets what a request sends: the parts of an array's fields, or the value's bytes.
pub(super) fn post(held: &Held, value: &Mixed, function: &str) -> Result<bool, Refused> {
    let fields = match value {
        Mixed::Array(fields) if !fields.is_empty() => fields,
        value => {
            let data = if matches!(value, Mixed::Array(_)) { Vec::new() } else { bytes(value) };
            held.set_long(SET_POSTFIELD_SIZE, data.len() as c_long);
            let code = held.set_pointer(SET_COPY_POSTFIELDS, data.as_ptr().cast());
            held.posted.borrow_mut().take();
            held.code.set(code);

            return Ok(code == 0);
        }
    };
    // SAFETY: the handle is open.
    let mime = unsafe { (held.curl.mime_new)(held.easy) };
    let mut code = 0;
    let mut sources = Vec::new();
    for (key, value) in fields.iter() {
        let name = match key {
            Key::Word(word) => word.to_string().into_bytes(),
            Key::Text(text) => text.to_vec(),
        };
        let added = add(held, mime, &ended(name), &value, function, &mut sources);
        match added {
            Ok(Some(failed)) if failed != 0 => code = failed,
            Ok(Some(_)) => {}
            refused => {
                // SAFETY: the parts are this call's own.
                unsafe { (held.curl.mime_free)(mime) };

                return refused.map(|_| false);
            }
        }
    }
    held.code.set(code);
    if code != 0 {
        // SAFETY: as above.
        unsafe { (held.curl.mime_free)(mime) };

        return Ok(false);
    }
    let code = held.set_pointer(SET_MIME, mime);
    let old = held.mime.replace(mime);
    if !old.is_null() {
        // SAFETY: the handle reads the new parts.
        unsafe { (held.curl.mime_free)(old) };
    }
    // The parts before these are gone, so nothing reads their files.
    *held.sources.borrow_mut() = sources;
    *held.posted.borrow_mut() = Some(value.clone());
    held.code.set(code);

    Ok(code == 0)
}

/// What libcurl reads of a C string, which ends at its first zero byte.
fn ended(mut bytes: Vec<u8>) -> CString {
    bytes.truncate(bytes.iter().position(|&byte| byte == 0).unwrap_or(bytes.len()));

    CString::new(bytes).unwrap_or_default()
}

/// A new part of the name.
fn part(held: &Held, mime: *mut c_void, name: &CString) -> (*mut c_void, c_int) {
    // SAFETY: `mime` is the caller's own.
    let part = unsafe { (held.curl.mime_part)(mime) };
    // SAFETY: the part belongs to `mime`, and libcurl copies the name.
    let code = unsafe { (held.curl.mime_name)(part, name.as_ptr()) };

    (part, code)
}

fn data(held: &Held, part: *mut c_void, data: &[u8]) -> c_int {
    // SAFETY: the part is open, and libcurl copies that many bytes.
    unsafe { (held.curl.mime_data)(part, data.as_ptr().cast(), data.len()) }
}

/// Gives the part the file's name and type that the request says.
fn described(held: &Held, part: *mut c_void, file: &CString, kind: &CString) -> c_int {
    // SAFETY: the part is open, and libcurl copies the name.
    let named = unsafe { (held.curl.mime_filename)(part, file.as_ptr()) };
    // SAFETY: as above.
    let typed = unsafe { (held.curl.mime_type)(part, kind.as_ptr()) };

    if named != 0 { named } else { typed }
}

fn property(value: &Mixed, name: &[u8]) -> Vec<u8> {
    let Mixed::Object(object) = value else {
        return Vec::new();
    };

    names::field(object, name).map_or_else(Vec::new, |held| bytes(&held))
}

/// Adds the field's parts, and answers libcurl's code, or none where `open_basedir` refuses the file.
fn add(
    held: &Held,
    mime: *mut c_void,
    name: &CString,
    value: &Mixed,
    function: &str,
    sources: &mut Vec<Source>,
) -> Result<Option<c_int>, Refused> {
    if names::is_a(value, b"CURLFile") {
        return Ok(file(held, mime, name, value, function, sources));
    }
    if names::is_a(value, b"CURLStringFile") {
        let sent = property(value, b"data");
        let (part, mut code) = part(held, mime, name);
        if code == 0 {
            code = data(held, part, &sent);
        }
        if code == 0 {
            code = described(held, part, &ended(property(value, b"postname")), &ended(property(value, b"mime")));
        }

        return Ok(Some(code));
    }
    let listed = match value {
        Mixed::Array(list) => list.iter().map(|(_, value)| value).collect(),
        value => vec![value.clone()],
    };
    let mut code = 0;
    for value in listed {
        let sent = bytes(&value);
        if crate::throw::throwing() {
            return Err((b"Error", String::new()));
        }
        let (part, named) = part(held, mime, name);
        let added = if named == 0 { data(held, part, &sent) } else { named };
        if added != 0 {
            code = added;
        }
    }

    Ok(Some(code))
}

/// Adds the part of a `CURLFile`, which libcurl reads from its stream as it sends it.
fn file(
    held: &Held,
    mime: *mut c_void,
    name: &CString,
    value: &Mixed,
    function: &str,
    sources: &mut Vec<Source>,
) -> Option<c_int> {
    let path = property(value, b"name");
    if !basedir::allows(function, &path) {
        return None;
    }
    let opened = stream::fopen(&path, b"rb", &mut names::warn);
    let size = opened
        .as_ref()
        .and_then(Stream::fstat)
        .and_then(|stat| stat.iter().find(|(key, _)| *key == b"size").map(|&(_, size)| size))
        .unwrap_or(-1);
    let seeks: Option<Seek> = opened.as_ref().map(|_| seek as Seek);
    let (part, mut code) = part(held, mime, name);
    if code == 0 {
        let source = Box::new(RefCell::new(opened));
        let context = std::ptr::from_ref(&*source).cast_mut().cast();
        sources.push(source);
        // SAFETY: the part is open, and the handle keeps the source for as long as it keeps its parts. libcurl frees
        // nothing: a copy of the handle has a part of this source too, until it builds its own.
        code = unsafe { (held.curl.mime_data_from)(part, size, read, seeks, None, context) };
    }
    if code == 0 {
        let kind = property(value, b"mime");
        let kind = if kind.is_empty() { b"application/octet-stream".to_vec() } else { kind };
        let sent_as = property(value, b"postname");
        let sent_as = if sent_as.is_empty() { path } else { sent_as };
        code = described(held, part, &ended(sent_as), &ended(kind));
    }

    Some(code)
}

/// The stream a file's part reads, which is none where it did not open.
pub(super) type Source = Box<RefCell<Option<Stream>>>;

pub(crate) type Read = unsafe extern "C" fn(*mut c_char, usize, usize, *mut c_void) -> usize;
pub(crate) type Seek = unsafe extern "C" fn(*mut c_void, i64, c_int) -> c_int;
pub(crate) type Release = unsafe extern "C" fn(*mut c_void);

unsafe extern "C" fn read(into: *mut c_char, size: usize, count: usize, source: *mut c_void) -> usize {
    // SAFETY: `file` gave the source, which its handle keeps.
    let source = unsafe { &*source.cast::<RefCell<Option<Stream>>>() };
    let Some(read) = source.borrow_mut().as_mut().map(|stream| stream.fread(size * count)) else {
        // `CURL_READFUNC_ABORT`, as PHP's answers for a file it could not open.
        return 0x1000_0000;
    };
    // SAFETY: libcurl gives room for `size * count` bytes, and `fread` gives no more.
    unsafe { std::ptr::copy_nonoverlapping(read.as_ptr(), into.cast(), read.len()) };

    read.len()
}

unsafe extern "C" fn seek(source: *mut c_void, offset: i64, whence: c_int) -> c_int {
    // SAFETY: as in `read`.
    let source = unsafe { &*source.cast::<RefCell<Option<Stream>>>() };
    let sought = source.borrow_mut().as_mut().is_some_and(|stream| stream.fseek(offset, whence.into()));

    // `CURL_SEEKFUNC_OK` or `CURL_SEEKFUNC_CANTSEEK`.
    if sought { 0 } else { 2 }
}
