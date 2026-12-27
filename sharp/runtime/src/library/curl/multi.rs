//! `curl_multi_*`, which runs the transfers of several handles at once, as ext/curl/multi.c answers them.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_long;
use std::ffi::c_void;
use std::time::Duration;

use super::Held;
use super::Refused;
use super::Sink;
use super::TABLE;
use super::Transfer;
use super::callbacks;
use super::held;
use super::library;
use super::made;
use crate::classes::reflection_class::passed;
use crate::classes::reflection_class::taken;
use crate::console;
use crate::curl::Curl;
use crate::library::Function;
use crate::library::Given;
use crate::library::at;
use crate::library::call;
use crate::library::float;
use crate::library::given;
use crate::library::int;
use crate::library::writers::Writer;
use crate::library::written;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const PIPELINING: i64 = 3;
const PUSH_FUNCTION: i64 = 20014;
const SET_PUSH_DATA: c_int = 10015;
/// The options that take a number.
const NUMBERS: [i64; 8] = [3, 6, 7, 8, 13, 16, 30009, 30010];
const UNKNOWN_OPTION: c_int = 6;
const PUSH_OK: c_int = 0;
const PUSH_DENY: c_int = 1;
/// PHP's `INT_MAX / 1000.0`, the longest `curl_multi_select` waits, in seconds.
const MOST_SECONDS: f64 = 2_147_483.647;

struct Multi {
    curl: &'static Curl,
    handle: *mut c_void,
    code: Cell<c_int>,
    /// The `CurlHandle`s added to it, in the order they were.
    added: RefCell<Vec<Mixed>>,
    push: RefCell<Option<Mixed>>,
    /// What the handles a server pushed give their data to, until the call that runs them ends.
    #[expect(clippy::vec_box, reason = "libcurl holds the address of each")]
    pushed: RefCell<Vec<Box<Transfer>>>,
    threw: Cell<bool>,
}

impl Drop for Multi {
    fn drop(&mut self) {
        // SAFETY: the handle is this object's own, and libcurl lets go of the handles still added.
        unsafe { (self.curl.multi_cleanup)(self.handle) };
    }
}

static MULTI_TABLE: Table = Table::built_in::<Multi>();

pub(crate) static MULTI_CLASS: BuiltIn =
    BuiltIn { name: b"CurlMultiHandle", table: &MULTI_TABLE, make: construct, methods: &[], statics: &[] };

unsafe extern "C" fn construct(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    drop(taken(unsafe { passed(arguments, count) }));
    let why = "Cannot directly construct CurlMultiHandle, use curl_multi_init() instead";
    assert!(names::raise(b"error", why), "{why}");

    Words::default()
}

fn multi<'call>(a: &'call [Mixed], function: &str) -> Result<&'call Multi, Refused> {
    let value = a.first().unwrap_or(&Mixed::Null);
    let found = match value {
        Mixed::Object(object) => object.held_by::<Multi>(&MULTI_TABLE),
        _ => None,
    };

    found.ok_or_else(|| {
        let given = names::type_name(value);
        let why = format!("{function}(): Argument #1 ($multi_handle) must be of type CurlMultiHandle, {given} given");

        (b"TypeError".as_slice(), why)
    })
}

/// The handle that is the second argument.
fn easy<'call>(a: &'call [Mixed], function: &str) -> Result<&'call Held, Refused> {
    held(&a[1.min(a.len())..], function)
        .map_err(|(class, why)| (class, why.replace("Argument #1 ($handle)", "Argument #2 ($handle)")))
}

pub(super) fn is(object: &Reference) -> bool {
    object.held_by::<Multi>(&MULTI_TABLE).is_some()
}

fn held_of(object: &Mixed) -> Option<&Held> {
    match object {
        Mixed::Object(object) => object.held_by::<Held>(&TABLE),
        _ => None,
    }
}

fn add(a: &[Mixed]) -> Given {
    let multi = multi(a, "curl_multi_add_handle")?;
    let held = easy(a, "curl_multi_add_handle")?;
    callbacks::verify(held, Some("curl_multi_add_handle"));
    held.clear();
    held.code.set(0);
    // SAFETY: both handles are open, and `added` keeps the object while libcurl has it.
    let code = unsafe { (multi.curl.multi_add)(multi.handle, held.easy) };
    multi.code.set(code);
    if code == 0 {
        multi.added.borrow_mut().push(at(a, 1).clone());
    }

    Ok(Mixed::Int(code.into()))
}

fn remove(a: &[Mixed]) -> Given {
    let multi = multi(a, "curl_multi_remove_handle")?;
    let held = easy(a, "curl_multi_remove_handle")?;
    // SAFETY: both handles are open.
    let code = unsafe { (multi.curl.multi_remove)(multi.handle, held.easy) };
    multi.code.set(code);
    if code == 0 {
        let removed = {
            let mut added = multi.added.borrow_mut();
            let found = added.iter().position(|other| held_of(other).is_some_and(|one| std::ptr::eq(one, held)));
            found.map(|found| added.remove(found))
        };
        // What its destructor runs may use the multi handle again.
        drop(removed);
    }

    Ok(Mixed::Int(code.into()))
}

fn exec(a: &mut [Mixed]) -> Given {
    let multi = multi(a, "curl_multi_exec")?;
    let added = multi.added.borrow().clone();
    for held in added.iter().filter_map(held_of) {
        callbacks::verify(held, Some("curl_multi_exec"));
    }
    let transfers: Vec<_> = added.iter().filter_map(|object| Transfer::connected(object, "curl_multi_exec")).collect();
    for transfer in &transfers {
        transfer.held.threw.set(false);
    }
    multi.threw.set(false);
    console::write(|output| output.flush());
    let mut running = c_int::try_from(int(at(a, 1))).unwrap_or(0);
    // SAFETY: each handle is open, and each context outlives the call.
    let code = unsafe { (multi.curl.multi_perform)(multi.handle, &raw mut running) };
    multi.code.set(code);
    let threw = multi.threw.get() || transfers.iter().any(|transfer| transfer.held.threw.get());
    drop(multi.pushed.take());
    a[1] = Mixed::Int(running.into());
    if threw {
        return Err((b"Error", String::new()));
    }

    Ok(Mixed::Int(code.into()))
}

fn select(a: &[Mixed]) -> Given {
    let multi = multi(a, "curl_multi_select")?;
    let timeout = given(a, 1).map_or(1.0, float);
    if !(0.0..=MOST_SECONDS).contains(&timeout) {
        let why = format!("curl_multi_select(): Argument #2 ($timeout) must be between 0 and {MOST_SECONDS:.6}");

        return Err((b"ValueError", why));
    }
    let mut ready = 0;
    let wait = c_int::try_from(Duration::from_secs_f64(timeout).as_millis()).unwrap_or(c_int::MAX);
    // SAFETY: the handle is open, and it waits on no descriptor of the caller's.
    let code = unsafe { (multi.curl.multi_wait)(multi.handle, std::ptr::null_mut(), 0, wait, &raw mut ready) };
    if code != 0 {
        multi.code.set(code);

        return Ok(Mixed::Int(-1));
    }

    Ok(Mixed::Int(ready.into()))
}

fn getcontent(a: &[Mixed]) -> Given {
    let held = held(a, "curl_multi_getcontent")?;
    if !matches!(held.settings.borrow().write, Sink::Returned) {
        return Ok(Mixed::Null);
    }

    Ok(written(held.returned.borrow().clone()))
}

fn info_read(a: &mut [Mixed]) -> Given {
    let multi = multi(a, "curl_multi_info_read")?;
    let mut queued = 0;
    // SAFETY: the handle is open.
    let message = unsafe { (multi.curl.multi_info)(multi.handle, &raw mut queued) };
    // SAFETY: the message lasts until the handle is next used.
    let Some(message) = (unsafe { message.as_ref() }) else {
        return Ok(Mixed::Bool(false));
    };
    // SAFETY: every message libcurl gives says how a transfer ended.
    let (kind, easy, result) = (message.kind, message.easy, unsafe { message.data.result });
    let mut read = Array::new();
    let mut put = |name: &[u8], value| read.insert(crate::value::Key::Text(Text::new(name.to_vec())), value);
    put(b"msg", Mixed::Int(kind.into()));
    put(b"result", Mixed::Int(result.into()));
    let added = multi.added.borrow();
    if let Some((object, held)) =
        added.iter().filter_map(|object| Some((object, held_of(object)?))).find(|(_, held)| held.easy == easy)
    {
        held.code.set(result);
        put(b"handle", object.clone());
    }
    drop(added);
    if a.len() > 1 {
        a[1] = Mixed::Int(queued.into());
    }

    Ok(Mixed::Array(read))
}

/// A server's push of `easy` beside the transfer of `parent`, which the program's callback takes or refuses.
unsafe extern "C" fn push(
    parent: *mut c_void,
    easy: *mut c_void,
    count: usize,
    headers: *mut c_void,
    context: *mut c_void,
) -> c_int {
    // SAFETY: the multi handle set itself as the context, and it runs this call.
    let multi = unsafe { &*context.cast::<Multi>() };
    let added = multi.added.borrow().clone();
    let Some((parent, held)) =
        added.iter().filter_map(|object| Some((object, held_of(object)?))).find(|(_, held)| held.easy == parent)
    else {
        return PUSH_DENY;
    };
    let Some(callback) = multi.push.borrow().clone() else {
        return PUSH_DENY;
    };
    let settings = held.settings.borrow().clone();
    let object = made(multi.curl, easy, settings);
    let (Some(new), Some(transfer)) = (held_of(&object), Transfer::connected(&object, "curl_multi_exec")) else {
        return PUSH_DENY;
    };
    new.set_pointer(super::SET_ERROR_BUFFER, new.error.as_ptr().cast());
    let mut lines = Array::new();
    for at in 0..count {
        // SAFETY: libcurl gives each of the headers it counts, ending in zero.
        let line = unsafe { (multi.curl.push_header)(headers, at) };
        if !line.is_null() {
            // SAFETY: as above.
            let line = unsafe { CStr::from_ptr(line) };
            lines.push(Mixed::String(Text::new(line.to_bytes().to_vec())));
        }
    }
    let answer = call(&callback, vec![parent.clone(), object.clone(), Mixed::Array(lines)]);
    multi.threw.set(multi.threw.get() || answer.is_err());
    if answer.is_ok_and(|answer| int(&answer) != i64::from(PUSH_DENY)) {
        multi.pushed.borrow_mut().push(transfer);
        multi.added.borrow_mut().push(object);

        return PUSH_OK;
    }
    new.owned.set(false);

    PUSH_DENY
}

fn set(a: &[Mixed]) -> Given {
    let multi = multi(a, "curl_multi_setopt")?;
    let option = int(at(a, 1));
    let value = at(a, 2);
    let code = if NUMBERS.contains(&option) {
        let number = int(value);
        if option == PIPELINING && number & 1 != 0 {
            names::warn("curl_multi_setopt(): CURLPIPE_HTTP1 is no longer supported");
        }
        // SAFETY: the handle is open, and the option takes a number of 64 bits.
        unsafe { (multi.curl.multi_set)(multi.handle, option as c_int, number as c_long) }
    } else if option == PUSH_FUNCTION {
        callbacks::checked(value, "curl_multi_setopt(): Argument #3 ($value)", "CURLMOPT_PUSHFUNCTION")?;
        *multi.push.borrow_mut() = Some(value.clone());
        let context = std::ptr::from_ref(multi).cast::<c_char>();
        // SAFETY: the handle is open, and the option takes a function of this shape.
        unsafe { (multi.curl.multi_set)(multi.handle, option as c_int, push as *const c_void) };
        // SAFETY: the object stays where it is, and libcurl calls only while it lives.
        unsafe { (multi.curl.multi_set)(multi.handle, SET_PUSH_DATA, context) }
    } else {
        multi.code.set(UNKNOWN_OPTION);
        let why = "curl_multi_setopt(): Argument #2 ($option) is not a valid cURL multi option";

        return Err((b"ValueError", why.to_owned()));
    };
    multi.code.set(code);

    Ok(Mixed::Bool(code == 0))
}

fn close(a: &[Mixed]) -> Given {
    let multi = multi(a, "curl_multi_close")?;
    let added = multi.added.take();
    for held in added.iter().filter_map(held_of) {
        callbacks::verify(held, Some("curl_multi_close"));
        // SAFETY: both handles are open.
        unsafe { (multi.curl.multi_remove)(multi.handle, held.easy) };
    }

    Ok(Mixed::Null)
}

pub(in crate::library) const MULTI: &[(&str, Function)] = &[
    ("curl_multi_init()", |_| {
        let curl = library("curl_multi_init")?;
        // SAFETY: libcurl started.
        let handle = unsafe { (curl.multi_init)() };
        if handle.is_null() {
            let why = "curl_multi_init(): Could not initialize a new cURL multi handle";

            return Err((b"Error", why.to_owned()));
        }
        let held = Multi {
            curl,
            handle,
            code: Cell::new(0),
            added: RefCell::new(Vec::new()),
            push: RefCell::new(None),
            pushed: RefCell::new(Vec::new()),
            threw: Cell::new(false),
        };

        Ok(Mixed::Object(Reference::built_in(&MULTI_TABLE, held)))
    }),
    ("curl_multi_add_handle(mixed $multi_handle, mixed $handle)", add),
    ("curl_multi_remove_handle(mixed $multi_handle, mixed $handle)", remove),
    ("curl_multi_select(mixed $multi_handle, float $timeout=)", select),
    ("curl_multi_getcontent(mixed $handle)", getcontent),
    ("curl_multi_errno(mixed $multi_handle)", |a| Ok(Mixed::Int(multi(a, "curl_multi_errno")?.code.get().into()))),
    ("curl_multi_strerror(int $error_code)", |a| {
        let curl = library("curl_multi_strerror")?;
        // SAFETY: libcurl gives a constant string for any code.
        let text = unsafe { (curl.multi_error_text)(int(at(a, 0)) as c_int) };
        // SAFETY: as above.
        let text = (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec());

        Ok(text.map_or(Mixed::Null, written))
    }),
    ("curl_multi_setopt(mixed $multi_handle, int $option, mixed $value)", set),
    ("curl_multi_close(mixed $multi_handle)", close),
    ("curl_multi_get_handles(mixed $multi_handle)", |a| {
        let added = multi(a, "curl_multi_get_handles")?.added.borrow();

        Ok(Mixed::Array(Array::list(added.iter().cloned())))
    }),
];

pub(in crate::library) const MULTI_WRITERS: &[(&str, Writer)] = &[
    ("curl_multi_exec(mixed $multi_handle, mixed &$still_running)", exec),
    ("curl_multi_info_read(mixed $multi_handle, mixed &$queued_messages=)", info_read),
];
