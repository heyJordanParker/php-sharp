//! The rows of ext/curl's functions, and the `CurlHandle` they take, as ext/curl/interface.c answers them.

mod basedir;
mod callbacks;
mod multi;
mod options;
mod share;

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_void;

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::given;
use super::int;
use super::written;
use crate::classes::reflection_class::passed;
use crate::classes::reflection_class::taken;
use crate::console;
use crate::curl;
use crate::curl::Curl;
use crate::handlers;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Key;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const URL: i64 = 10002;
const SHARE: i64 = 10100;
const INFILE: i64 = 10009;
const POSTFIELDS: i64 = 10015;
const BINARYTRANSFER: i64 = 19914;
const DNS_USE_GLOBAL_CACHE: i64 = 91;
const FILE: i64 = 10001;
const WRITEHEADER: i64 = 10029;
const STDERR: i64 = 10037;
const PRIVATE: i64 = 10103;
const RETURNTRANSFER: i64 = 19913;
const SAFE_UPLOAD: i64 = -1;
const SSL_VERIFYHOST: i64 = 81;
const POSTREDIR: i64 = 161;
const HEADER_OUT: i64 = 2;
const INFO_PRIVATE: i64 = 1_048_597;
/// The options that take a `curl_blob`.
const BLOBS: [i64; 8] = [40291, 40292, 40293, 40294, 40295, 40297, 40309, 40310];

// curl/curl.h's numbers of what `curl_easy_setopt` alone is told.
const SET_WRITE_DATA: c_int = 10001;
const SET_READ_DATA: c_int = 10009;
const SET_ERROR_BUFFER: c_int = 10010;
const SET_HEADER_DATA: c_int = 10029;
const SET_COPY_POSTFIELDS: c_int = 10165;
const SET_DEBUG_DATA: c_int = 10095;
const SET_MIME: c_int = 10269;
const SET_WRITE: c_int = 20011;
const SET_READ: c_int = 20012;
const SET_HEADER: c_int = 20079;
const SET_VERBOSE: c_int = 41;
const SET_NO_PROGRESS: c_int = 43;
const SET_POSTFIELD_SIZE: c_int = 60;
const SET_DNS_CACHE_TIMEOUT: c_int = 92;
const SET_NO_SIGNAL: c_int = 99;
const SET_PROTOCOLS: c_int = 181;

const PROTOCOLS: i64 = 181;
const REDIR_PROTOCOLS: i64 = 182;
const PROTOCOLS_STR: i64 = 10318;
const REDIR_PROTOCOLS_STR: i64 = 10319;
const FILE_PROTOCOL: i64 = 1024;
/// The options that name a file, which `open_basedir` bounds.
const CHECKED_PATHS: [i64; 10] = [10031, 10082, 10076, 10025, 10118, 10153, 10152, 10169, 10170, 10183];

/// Where what a transfer gives goes.
#[derive(Clone)]
enum Sink {
    Printed,
    Ignored,
    Returned,
    Stream(Mixed),
    Called(Mixed),
}

#[derive(Clone)]
struct Settings {
    write: Sink,
    header: Sink,
    read: Option<Mixed>,
    calls: callbacks::Calls,
    private: Option<Mixed>,
    header_out: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            write: Sink::Printed,
            header: Sink::Ignored,
            read: None,
            calls: callbacks::Calls::default(),
            private: None,
            header_out: false,
        }
    }
}

struct Held {
    curl: &'static Curl,
    easy: *mut c_void,
    /// libcurl writes an error's text here, so it stays where it is.
    error: Box<[Cell<u8>; 256]>,
    code: Cell<c_int>,
    settings: RefCell<Settings>,
    /// The share libcurl uses, which `curl_reset` keeps, and which goes after the handle.
    share: RefCell<Option<Mixed>>,
    /// The lists and the parts libcurl reads until the handle goes.
    lists: RefCell<Vec<(i64, *mut c_void)>>,
    mime: Cell<*mut c_void>,
    returned: RefCell<Vec<u8>>,
    sent: RefCell<Option<Vec<u8>>>,
    /// What a callback threw, which ends the transfer.
    threw: Cell<bool>,
    /// The transfer that runs now, or null. The read callback finds it here, since libcurl keeps the context it was
    /// started with for as long as the transfer lasts, across the calls of `curl_multi_exec`.
    running: Cell<*const Transfer>,
    /// Whether a callback of this handle runs now.
    calling: Cell<bool>,
    /// Whether the handle frees `easy`, which libcurl frees itself where a server's push was refused.
    owned: Cell<bool>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.owned.get() {
            // SAFETY: the handle and what it reads are this object's own, and nothing reads them after.
            unsafe { (self.curl.cleanup)(self.easy) };
        }
        for (_, list) in self.lists.get_mut().drain(..) {
            // SAFETY: as above.
            unsafe { (self.curl.list_free)(list) };
        }
        if !self.mime.get().is_null() {
            // SAFETY: as above.
            unsafe { (self.curl.mime_free)(self.mime.get()) };
        }
    }
}

static TABLE: Table = Table::built_in::<Held>();

pub(crate) static CLASS: BuiltIn =
    BuiltIn { name: b"CurlHandle", table: &TABLE, make: construct, methods: &[], statics: &[] };

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Cannot directly construct CurlHandle, use curl_init() instead";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

impl Held {
    fn set_long(&self, option: c_int, value: c_long) -> c_int {
        // SAFETY: the handle is open, and the option takes a long.
        unsafe { (self.curl.set)(self.easy, option, value) }
    }

    /// Sets an option that takes a pointer, which points at what outlives the transfer or what libcurl copies.
    fn set_pointer(&self, option: c_int, value: *const c_void) -> c_int {
        // SAFETY: the handle is open, and the option takes a pointer of this kind.
        unsafe { (self.curl.set)(self.easy, option, value) }
    }

    /// Has libcurl use the share the value holds, and leaves any other value as PHP does.
    fn use_share(&self, value: Mixed) {
        if let Some(share) = share::shared(&value) {
            self.set_pointer(SHARE as c_int, share);
            *self.share.borrow_mut() = Some(value);
        }
    }

    /// Gives the read callback the handle itself, which stays where it is for as long as libcurl has it.
    fn set_read_context(&self) {
        self.set_pointer(SET_READ_DATA, std::ptr::from_ref(self).cast());
    }

    /// Forgets what the last transfer gave.
    fn clear(&self) {
        self.returned.borrow_mut().clear();
        self.threw.set(false);
        self.error[0].set(0);
    }

    /// Sets what each handle of PHP's starts with.
    fn defaults(&self) {
        self.set_long(SET_NO_PROGRESS, 1);
        self.set_long(SET_VERBOSE, 0);
        self.set_pointer(SET_ERROR_BUFFER, self.error.as_ptr().cast());
        self.set_pointer(SET_WRITE, write as *const c_void);
        self.set_pointer(SET_HEADER, header as *const c_void);
        self.set_pointer(SET_READ, callbacks::read as *const c_void);
        self.set_read_context();
        self.set_long(SET_DNS_CACHE_TIMEOUT, 120);
        self.set_long(SET_NO_SIGNAL, 1);
    }

    fn set_text(&self, option: i64, value: &[u8]) -> Result<c_int, Refused> {
        let text = CString::new(value).map_err(|_| {
            (b"ValueError".as_slice(), "curl_setopt(): cURL option must not contain any null bytes".to_owned())
        })?;

        Ok(self.set_pointer(option as c_int, text.as_ptr().cast()))
    }
}

type Refused = (&'static [u8], String);

fn made(curl: &'static Curl, easy: *mut c_void, settings: Settings) -> Mixed {
    let held = Held {
        curl,
        easy,
        error: Box::new([const { Cell::new(0) }; 256]),
        code: Cell::new(0),
        settings: RefCell::new(settings),
        share: RefCell::new(None),
        lists: RefCell::new(Vec::new()),
        mime: Cell::new(std::ptr::null_mut()),
        returned: RefCell::new(Vec::new()),
        sent: RefCell::new(None),
        threw: Cell::new(false),
        running: Cell::new(std::ptr::null()),
        calling: Cell::new(false),
        owned: Cell::new(true),
    };

    Mixed::Object(Reference::built_in(&TABLE, held))
}

fn library(function: &str) -> Result<&'static Curl, Refused> {
    curl::linked().ok_or_else(|| (b"Error".as_slice(), format!("Call to undefined function {function}()")))
}

fn held<'call>(a: &'call [Mixed], function: &str) -> Result<&'call Held, Refused> {
    let value = a.first().unwrap_or(&Mixed::Null);
    let held = match value {
        Mixed::Object(object) => object.held_by::<Held>(&TABLE),
        _ => None,
    };

    held.ok_or_else(|| {
        let given = names::type_name(value);
        let why = format!("{function}(): Argument #1 ($handle) must be of type CurlHandle, {given} given");

        (b"TypeError".as_slice(), why)
    })
}

/// PHP's `(int)` of a handle, which is its number, or none for any other object.
pub(crate) fn number(object: &Reference) -> Option<i64> {
    let handle = object.held_by::<Held>(&TABLE).is_some() || multi::is(object);

    handle.then(|| object.handle()).flatten().map(i64::from)
}

/// `clone` of a handle, or `None` for any other value.
pub(crate) fn cloned(value: &Mixed) -> Option<Mixed> {
    let Mixed::Object(object) = value else {
        return None;
    };

    object.held_by::<Held>(&TABLE).and_then(copy)
}

fn copy(held: &Held) -> Option<Mixed> {
    // SAFETY: the handle is open.
    let easy = unsafe { (held.curl.duplicate)(held.easy) };
    if easy.is_null() {
        return None;
    }
    let settings = held.settings.borrow().clone();
    let copy = made(held.curl, easy, settings);
    if let Mixed::Object(object) = &copy
        && let Some(copied) = object.held_by::<Held>(&TABLE)
    {
        copied.set_pointer(SET_ERROR_BUFFER, copied.error.as_ptr().cast());
        copied.set_read_context();
        if let Some(shared) = held.share.borrow().clone() {
            copied.use_share(shared);
        }
    }

    Some(copy)
}

/// What a transfer's callbacks are given: the handle, and the object a PHP callback takes.
struct Transfer {
    /// What `object` holds, so it lives as long as this does.
    held: &'static Held,
    object: Mixed,
    /// The function of PHP's that runs the transfer, which a warning of it names.
    function: &'static str,
}

impl Transfer {
    /// Has the callbacks of the handle `object` holds give their data to it, for as long as what it gives back lives.
    fn connected(object: &Mixed, function: &'static str) -> Option<Box<Self>> {
        let Mixed::Object(reference) = object else {
            return None;
        };
        // SAFETY: the object is held beside the borrow, which ends with it.
        let held = unsafe { &*std::ptr::from_ref(reference.held_by::<Held>(&TABLE)?) };
        let transfer = Box::new(Self { held, object: object.clone(), function });
        transfer.connect(std::ptr::from_ref(&*transfer));

        Some(transfer)
    }

    fn connect(&self, transfer: *const Self) {
        self.held.running.set(transfer);
        for option in CONTEXTS {
            self.held.set_pointer(option, transfer.cast());
        }
    }
}

impl Drop for Transfer {
    /// libcurl still calls after a transfer, as it closes a connection, and finds no context then.
    fn drop(&mut self) {
        self.connect(std::ptr::null());
    }
}

/// The options that hold the context a callback is given.
const CONTEXTS: [c_int; 7] = [
    SET_WRITE_DATA,
    SET_HEADER_DATA,
    SET_DEBUG_DATA,
    callbacks::SET_PROGRESS_DATA,
    callbacks::SET_FNMATCH_DATA,
    callbacks::SET_PREREQ_DATA,
    callbacks::SET_SSH_HOSTKEY_DATA,
];

/// Gives `data` to where `sink` says, and answers how much of it was taken.
fn give(transfer: &Transfer, sink: &Sink, data: &[u8]) -> usize {
    match sink {
        // Sent on at once, as PHP's command line does, so what libcurl writes to standard error comes after it.
        Sink::Printed => console::write(|output| output.write_all(data).and_then(|()| output.flush())),
        Sink::Ignored => {}
        Sink::Returned => transfer.held.returned.borrow_mut().extend_from_slice(data),
        Sink::Stream(Mixed::Resource(stream)) => {
            return stream.with(|open| open.fwrite(data)).flatten().map_or(0, |count| count as usize);
        }
        Sink::Stream(_) => return 0,
        Sink::Called(callable) => {
            let arguments = vec![transfer.object.clone(), Mixed::String(Text::new(data.to_vec()))];
            // PHP gives all as taken where the callback threw, and calls no other.
            if let Some(taken) = callbacks::invoke(transfer, callable, arguments) {
                return usize::try_from(int(&taken)).unwrap_or(0);
            }
        }
    }

    data.len()
}

/// The bytes libcurl gives a callback.
///
/// # Safety
///
/// `data` points at `length` bytes, which outlive the use of them.
unsafe fn received<'data>(data: *const c_char, length: usize) -> &'data [u8] {
    if length == 0 {
        return &[];
    }
    // SAFETY: the caller's contract.
    unsafe { std::slice::from_raw_parts(data.cast(), length) }
}

/// The transfer a callback is given, or none once it has ended.
///
/// # Safety
///
/// `context` is null, or the transfer that runs the call.
unsafe fn running<'call>(context: *mut c_void) -> Option<&'call Transfer> {
    // SAFETY: the caller's contract.
    unsafe { context.cast::<Transfer>().as_ref() }
}

unsafe extern "C" fn write(data: *const c_char, size: usize, count: usize, context: *mut c_void) -> usize {
    // SAFETY: the transfer set itself as the context before it started.
    let Some(transfer) = (unsafe { running(context) }) else {
        return size * count;
    };
    let sink = transfer.held.settings.borrow().write.clone();
    // SAFETY: libcurl gives that many bytes.
    give(transfer, &sink, unsafe { received(data, size * count) })
}

unsafe extern "C" fn header(data: *const c_char, size: usize, count: usize, context: *mut c_void) -> usize {
    // SAFETY: as in `write`.
    let Some(transfer) = (unsafe { running(context) }) else {
        return size * count;
    };
    let (mut sink, body) = {
        let settings = transfer.held.settings.borrow();
        (settings.header.clone(), settings.write.clone())
    };
    // Headers printed while the body is returned go with the body.
    if matches!(sink, Sink::Printed) && matches!(body, Sink::Returned) {
        sink = Sink::Returned;
    }
    // SAFETY: libcurl gives that many bytes.
    give(transfer, &sink, unsafe { received(data, size * count) })
}

fn exec(a: &[Mixed]) -> Given {
    let held = held(a, "curl_exec")?;
    callbacks::verify(held, Some("curl_exec"));
    held.clear();
    let _transfer = Transfer::connected(at(a, 0), "curl_exec");
    console::write(|output| output.flush());
    // SAFETY: the handle is open, and each context outlives the transfer.
    let code = unsafe { (held.curl.perform)(held.easy) };
    held.code.set(code);
    if held.threw.get() {
        return Err((b"Error", String::new()));
    }
    // `curl_multi_getcontent` reads it until the next transfer.
    let returned = held.returned.borrow().clone();
    if code != 0 {
        return Ok(Mixed::Bool(false));
    }

    Ok(match held.settings.borrow().write {
        Sink::Returned => written(returned),
        _ => Mixed::Bool(true),
    })
}

/// A stream an option names, or none for null.
fn stream(value: &Mixed) -> Result<Option<Mixed>, Refused> {
    match value {
        Mixed::Null => Ok(None),
        Mixed::Resource(resource) if resource.is_open() => Ok(Some(value.clone())),
        other => {
            let given = names::type_name(other);
            let why = format!("curl_setopt(): supplied argument must be of type resource, {given} given");

            Err((b"TypeError", why))
        }
    }
}

/// A stream an option writes to, or none for null.
fn written_to(value: &Mixed) -> Result<Option<Mixed>, Refused> {
    let stream = stream(value)?;
    if let Some(Mixed::Resource(resource)) = &stream
        && resource.with(|open| open.writes()) != Some(true)
    {
        let why = "curl_setopt(): The provided file handle must be writable";

        return Err((b"ValueError", why.to_owned()));
    }

    Ok(stream)
}

/// Refuses a `file://` transfer that `open_basedir` bounds, with PHP's warning.
fn refused(function: &str, why: &str) -> Result<bool, Refused> {
    names::warn(&format!("{function}(): {why}"));

    Ok(false)
}

/// Sets one option, and answers whether libcurl took it.
fn set(held: &Held, option: i64, value: &Mixed, array: bool) -> Result<bool, Refused> {
    let function = if array { "curl_setopt_array" } else { "curl_setopt" };
    let bounded = basedir::is_set();
    match option {
        PROTOCOLS | REDIR_PROTOCOLS if bounded && int(value) & FILE_PROTOCOL != 0 => {
            return refused(function, "CURLPROTO_FILE cannot be activated when an open_basedir is set");
        }
        PROTOCOLS_STR | REDIR_PROTOCOLS_STR if bounded => {
            let named = bytes(value).to_ascii_lowercase();
            if named.windows(4).any(|word| word == b"file") || named.windows(3).any(|word| word == b"all") {
                return refused(function, "The FILE protocol cannot be activated when an open_basedir is set");
            }
        }
        _ if CHECKED_PATHS.contains(&option) => {
            let path = bytes(value);
            if !path.is_empty() && !basedir::allows(function, &path) {
                return Ok(false);
            }
        }
        _ => {}
    }
    let code = match option {
        RETURNTRANSFER => {
            held.settings.borrow_mut().write = if value.to_bool() { Sink::Returned } else { Sink::Printed };
            0
        }
        PRIVATE => {
            held.settings.borrow_mut().private = Some(value.clone());
            0
        }
        SAFE_UPLOAD => {
            if !value.to_bool() {
                let why = "curl_setopt(): Disabling safe uploads is no longer supported";

                return Err((b"ValueError", why.to_owned()));
            }
            0
        }
        FILE => {
            let stream = written_to(value)?;
            held.settings.borrow_mut().write = stream.map_or(Sink::Printed, Sink::Stream);
            0
        }
        WRITEHEADER => {
            let stream = written_to(value)?;
            held.settings.borrow_mut().header = stream.map_or(Sink::Ignored, Sink::Stream);
            0
        }
        INFILE => {
            let stream = stream(value)?;
            held.settings.borrow_mut().read = stream;
            0
        }
        _ if callbacks::OPTIONS.contains(&option) => {
            callbacks::set(held, option, value, function)?;
            0
        }
        BINARYTRANSFER | DNS_USE_GLOBAL_CACHE => 0,
        SHARE => {
            held.use_share(value.clone());
            0
        }
        HEADER_OUT => {
            held.settings.borrow_mut().header_out = value.to_bool();
            if value.to_bool() {
                held.set_pointer(callbacks::SET_DEBUG, callbacks::debug as *const c_void);
                held.set_long(SET_VERBOSE, 1)
            } else {
                held.set_long(SET_VERBOSE, 0)
            }
        }
        POSTFIELDS => return post(held, value),
        POSTREDIR => held.set_long(option as c_int, (int(value) & 7) as c_long),
        URL => {
            if bounded {
                // libcurl's `CURLPROTO_ALL` without `CURLPROTO_FILE`.
                held.set_long(SET_PROTOCOLS, !(FILE_PROTOCOL as c_long));
            }
            held.set_text(option, &bytes(value))?
        }
        STDERR => {
            let stream = written_to(value)?;
            callbacks::stderr(held, stream.as_ref())
        }
        _ if options::LONGS.contains(&option) => {
            let mut long = int(value);
            if option == SSL_VERIFYHOST && long == 1 {
                names::raise_error(
                    handlers::E_NOTICE,
                    "curl_setopt(): CURLOPT_SSL_VERIFYHOST no longer accepts the value 1, value 2 will be used instead",
                );
                long = 2;
            }
            held.set_long(option as c_int, long as c_long)
        }
        _ if options::OFFSETS.contains(&option) => {
            // SAFETY: the handle is open, and the option takes a `curl_off_t`, of 64 bits.
            unsafe { (held.curl.set)(held.easy, option as c_int, int(value)) }
        }
        _ if options::TEXTS.contains(&option) || options::PATHS.contains(&option) => {
            held.set_text(option, &bytes(value))?
        }
        _ if options::NULLABLE_TEXTS.contains(&option) => match value {
            Mixed::Null => held.set_pointer(option as c_int, std::ptr::null()),
            text => held.set_text(option, &bytes(text))?,
        },
        _ if options::LISTS.contains(&option) => return list(held, option, value),
        _ if BLOBS.contains(&option) => {
            #[repr(C)]
            struct Blob {
                data: *const u8,
                length: usize,
                flags: u32,
            }
            let data = bytes(value);
            // 1 is `CURL_BLOB_COPY`.
            let blob = Blob { data: data.as_ptr(), length: data.len(), flags: 1 };
            held.set_pointer(option as c_int, std::ptr::from_ref(&blob).cast())
        }
        _ => {
            let why = if array {
                "curl_setopt_array(): Argument #2 ($options) must contain only valid cURL options"
            } else {
                "curl_setopt(): Argument #2 ($option) is not a valid cURL option"
            };

            return Err((b"ValueError", why.to_owned()));
        }
    };
    held.code.set(code);

    Ok(code == 0)
}

fn list(held: &Held, option: i64, value: &Mixed) -> Result<bool, Refused> {
    let Mixed::Array(values) = value else {
        let name = options::LIST_NAMES.iter().find(|(known, _)| *known == option).map_or("", |(_, name)| name);
        let why = format!("curl_setopt(): The {name} option must have an array value");

        return Err((b"TypeError", why));
    };
    let mut list = std::ptr::null_mut();
    for (_, value) in values.iter() {
        let mut line = bytes(&value);
        // libcurl reads a line up to its first zero byte.
        line.truncate(line.iter().position(|&byte| byte == 0).unwrap_or(line.len()));
        let line = CString::new(line).unwrap_or_default();
        // SAFETY: the list is this call's own, and libcurl copies the line.
        list = unsafe { (held.curl.list_append)(list, line.as_ptr()) };
    }
    let code = held.set_pointer(option as c_int, list);
    let mut lists = held.lists.borrow_mut();
    if let Some(at) = lists.iter().position(|(known, _)| *known == option) {
        let (_, old) = lists.swap_remove(at);
        // SAFETY: the handle no longer reads the list the new one replaced.
        unsafe { (held.curl.list_free)(old) };
    }
    if !list.is_null() {
        lists.push((option, list));
    }
    held.code.set(code);

    Ok(code == 0)
}

fn post(held: &Held, value: &Mixed) -> Result<bool, Refused> {
    let code = match value {
        Mixed::Array(fields) if !fields.is_empty() => {
            // SAFETY: the handle is open.
            let mime = unsafe { (held.curl.mime_new)(held.easy) };
            for (key, value) in fields.iter() {
                if matches!(value, Mixed::Object(_) | Mixed::Array(_)) {
                    // SAFETY: the parts are this call's own.
                    unsafe { (held.curl.mime_free)(mime) };
                    let why = "curl_setopt() of a file or a nested field of CURLOPT_POSTFIELDS is not answered yet";

                    return Err((b"Error", why.to_owned()));
                }
                let name = match key {
                    Key::Word(word) => word.to_string().into_bytes(),
                    Key::Text(text) => text.to_vec(),
                };
                let name = CString::new(name).unwrap_or_default();
                let data = bytes(&value);
                // SAFETY: `mime` is this call's own.
                let part = unsafe { (held.curl.mime_part)(mime) };
                // SAFETY: the part belongs to `mime`, and libcurl copies the name.
                unsafe { (held.curl.mime_name)(part, name.as_ptr()) };
                // SAFETY: as above, with the data's length.
                unsafe { (held.curl.mime_data)(part, data.as_ptr().cast(), data.len()) };
            }
            let code = held.set_pointer(SET_MIME, mime);
            let old = held.mime.replace(mime);
            if !old.is_null() {
                // SAFETY: the handle reads the new parts.
                unsafe { (held.curl.mime_free)(old) };
            }
            code
        }
        value => {
            let data = if matches!(value, Mixed::Array(_)) { Vec::new() } else { bytes(value) };
            held.set_long(SET_POSTFIELD_SIZE, data.len() as c_long);
            held.set_pointer(SET_COPY_POSTFIELDS, data.as_ptr().cast())
        }
    };
    held.code.set(code);

    Ok(code == 0)
}

/// What `curl_easy_getinfo` gives for one of its numbers, whose upper bits say its type.
fn info(held: &Held, number: i64) -> Option<Mixed> {
    let number = number as c_int;
    match number & 0x00f0_0000 {
        0x0010_0000 => {
            let mut text: *const c_char = std::ptr::null();
            // SAFETY: the number asks for a string, which lasts as long as the handle.
            let code = unsafe { (held.curl.get)(held.easy, number, &raw mut text) };
            // SAFETY: a string libcurl gives ends in zero.
            let text = (code == 0 && !text.is_null()).then(|| unsafe { CStr::from_ptr(text) })?;

            Some(Mixed::String(Text::new(text.to_bytes().to_vec())))
        }
        0x0030_0000 => {
            let mut double = 0.0f64;
            // SAFETY: the number asks for a double.
            let code = unsafe { (held.curl.get)(held.easy, number, &raw mut double) };

            (code == 0).then_some(Mixed::Float(double))
        }
        0x0020_0000 => {
            let mut long: c_long = 0;
            // SAFETY: the number asks for a long.
            let code = unsafe { (held.curl.get)(held.easy, number, &raw mut long) };

            (code == 0).then_some(Mixed::Int(long))
        }
        0x0060_0000 => {
            let mut offset = 0i64;
            // SAFETY: the number asks for a `curl_off_t`, of 64 bits.
            let code = unsafe { (held.curl.get)(held.easy, number, &raw mut offset) };

            (code == 0).then_some(Mixed::Int(offset))
        }
        0x0040_0000 if number != CERTINFO => {
            let mut list: *mut Line = std::ptr::null_mut();
            // SAFETY: the number asks for a list, which the caller frees.
            let code = unsafe { (held.curl.get)(held.easy, number, &raw mut list) };
            let lines = (code == 0).then(|| lines(list))?;
            // SAFETY: the list is this call's own, and nothing reads it after.
            unsafe { (held.curl.list_free)(list.cast()) };

            Some(Mixed::Array(lines))
        }
        _ => None,
    }
}

const CERTINFO: c_int = 0x0040_0022;

/// libcurl's `curl_slist`.
#[repr(C)]
struct Line {
    data: *const c_char,
    next: *const Line,
}

fn lines(mut at: *const Line) -> Array {
    let mut lines = Array::new();
    // SAFETY: a list libcurl gives ends in null, and each line in zero.
    while let Some(line) = unsafe { at.as_ref() } {
        // SAFETY: as above.
        let text = unsafe { CStr::from_ptr(line.data) };
        lines.push(Mixed::String(Text::new(text.to_bytes().to_vec())));
        at = line.next;
    }

    lines
}

fn getinfo(a: &[Mixed]) -> Given {
    let held = held(a, "curl_getinfo")?;
    let sent = || held.sent.borrow().clone().map_or(Mixed::Bool(false), written);
    if let Some(option) = given(a, 1) {
        return Ok(match int(option) {
            HEADER_OUT => sent(),
            INFO_PRIVATE => held.settings.borrow().private.clone().unwrap_or(Mixed::Bool(false)),
            number => info(held, number).unwrap_or(Mixed::Bool(false)),
        });
    }
    let mut all = Array::new();
    for &(name, number) in options::INFOS {
        let value = match number {
            0 => Some(Mixed::Array(Array::new())),
            // libcurl has no content type for a response that named none, which PHP lists as null.
            number => info(held, number).or_else(|| (name == b"content_type").then_some(Mixed::Null)),
        };
        let value = match value {
            Some(value) => value,
            // PHP lists a string libcurl has none of as empty.
            None if number & 0x00f0_0000 == 0x0010_0000 => Mixed::String(Text::new(Vec::new())),
            None => continue,
        };
        all.insert(Key::Text(Text::new(name.to_vec())), value);
    }
    if held.settings.borrow().header_out && held.sent.borrow().is_some() {
        all.insert(Key::Text(Text::new(b"request_header".to_vec())), sent());
    }

    Ok(Mixed::Array(all))
}

fn error_text(curl: &Curl, code: c_int) -> Option<Vec<u8>> {
    // SAFETY: libcurl gives a constant string for any code.
    let text = unsafe { (curl.error_text)(code) };

    // SAFETY: as above.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

fn escaped(a: &[Mixed], function: &str, unescape: bool) -> Given {
    let held = held(a, function)?;
    let text = bytes(at(a, 1));
    let Ok(length) = c_int::try_from(text.len()) else {
        return Ok(Mixed::Bool(false));
    };
    let mut written_length = 0;
    // A length of 0 asks libcurl to count up to a zero byte.
    let start = if length == 0 { c"".as_ptr() } else { text.as_ptr().cast() };
    let given = if unescape {
        // SAFETY: the handle is open, and the text holds its length.
        unsafe { (held.curl.unescape)(held.easy, start, length, &raw mut written_length) }
    } else {
        // SAFETY: as above.
        unsafe { (held.curl.escape)(held.easy, start, length) }
    };
    if given.is_null() {
        return Ok(Mixed::Bool(false));
    }
    let result = if unescape {
        // SAFETY: libcurl wrote that many bytes.
        unsafe { received(given, usize::try_from(written_length).unwrap_or(0)) }.to_vec()
    } else {
        // SAFETY: an escaped text ends in zero.
        unsafe { CStr::from_ptr(given) }.to_bytes().to_vec()
    };
    // SAFETY: libcurl allocated it, and nothing reads it after.
    unsafe { (held.curl.release)(given.cast()) };

    Ok(written(result))
}

pub(super) use multi::MULTI;
pub(crate) use multi::MULTI_CLASS;
pub(super) use multi::MULTI_WRITERS;
pub(crate) use share::CLASS as SHARE_CLASS;
pub(crate) use share::PERSISTENT_CLASS;
pub(super) use share::SHARE_ROWS;
pub(crate) use share::property as share_property;
pub(crate) use share::set_property as set_share_property;

pub(super) const CURL: &[(&str, Function)] = &[
    ("curl_init(?string $url=)", |a| {
        let curl = library("curl_init")?;
        // SAFETY: libcurl started.
        let easy = unsafe { (curl.init)() };
        if easy.is_null() {
            names::warn("curl_init(): Could not initialize a new cURL handle");

            return Ok(Mixed::Bool(false));
        }
        let object = made(curl, easy, Settings::default());
        let arguments = [object.clone()];
        let held = held(&arguments, "curl_init")?;
        held.defaults();
        if let Some(url) = given(a, 0)
            && !set(held, URL, url, false)?
        {
            return Ok(Mixed::Bool(false));
        }

        Ok(object)
    }),
    ("curl_setopt(mixed $handle, int $option, mixed $value)", |a| {
        Ok(Mixed::Bool(set(held(a, "curl_setopt")?, int(at(a, 1)), at(a, 2), false)?))
    }),
    ("curl_setopt_array(mixed $handle, array $options)", |a| {
        let held = held(a, "curl_setopt_array")?;
        let Mixed::Array(options) = at(a, 1) else {
            return Ok(Mixed::Bool(false));
        };
        for (key, value) in options.iter() {
            let Key::Word(option) = key else {
                let why = "curl_setopt_array(): Argument #2 ($options) contains an invalid cURL option";

                return Err((b"ValueError", why.to_owned()));
            };
            if !set(held, option, &value, true)? {
                return Ok(Mixed::Bool(false));
            }
        }

        Ok(Mixed::Bool(true))
    }),
    ("curl_exec(mixed $handle)", exec),
    ("curl_getinfo(mixed $handle, ?int $option=)", getinfo),
    ("curl_errno(mixed $handle)", |a| Ok(Mixed::Int(i64::from(held(a, "curl_errno")?.code.get())))),
    ("curl_error(mixed $handle)", |a| {
        let held = held(a, "curl_error")?;
        if held.code.get() == 0 {
            return Ok(written(Vec::new()));
        }
        let own: Vec<u8> = held.error.iter().map(Cell::get).take_while(|&byte| byte != 0).collect();
        let text = if own.is_empty() { error_text(held.curl, held.code.get()).unwrap_or_default() } else { own };

        Ok(written(text))
    }),
    // PHP frees a handle once nothing holds it, so this does nothing.
    ("curl_close(mixed $handle)", |a| {
        if held(a, "curl_close")?.calling.get() {
            return Err((b"Error", "curl_close(): Attempt to close cURL handle from a callback".to_owned()));
        }
        let why = "Function curl_close() is deprecated since 8.5, as it has no effect since PHP 8.0";
        names::raise_error(handlers::E_DEPRECATED, why);

        Ok(Mixed::Null)
    }),
    ("curl_reset(mixed $handle)", |a| {
        let held = held(a, "curl_reset")?;
        if held.calling.get() {
            return Err((b"Error", "curl_reset(): Attempt to reset cURL handle from a callback".to_owned()));
        }
        // SAFETY: the handle is open.
        unsafe { (held.curl.reset)(held.easy) };
        *held.settings.borrow_mut() = Settings::default();
        held.defaults();

        Ok(Mixed::Null)
    }),
    ("curl_copy_handle(mixed $handle)", |a| Ok(copy(held(a, "curl_copy_handle")?).unwrap_or(Mixed::Bool(false)))),
    ("curl_strerror(int $error_code)", |a| {
        let curl = library("curl_strerror")?;

        Ok(error_text(curl, int(at(a, 0)) as c_int).map_or(Mixed::Null, written))
    }),
    ("curl_escape(mixed $handle, string $string)", |a| escaped(a, "curl_escape", false)),
    ("curl_unescape(mixed $handle, string $string)", |a| escaped(a, "curl_unescape", true)),
];
