//! The functions a program gives a handle, which libcurl calls while a transfer runs, as ext/curl/interface.c calls
//! them.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::rc::Rc;

use super::Held;
use super::Refused;
use super::Sink;
use super::Transfer;
use super::received;
use super::running;
use crate::library::call;
use crate::library::int;
use crate::mixed::Mixed;
use crate::names;
use crate::value::Text;

const WRITE_FUNCTION: i64 = 20011;
const READ_FUNCTION: i64 = 20012;
const PROGRESS_FUNCTION: i64 = 20056;
const HEADER_FUNCTION: i64 = 20079;
const DEBUG_FUNCTION: i64 = 20094;
const FNMATCH_FUNCTION: i64 = 20200;
const XFERINFO_FUNCTION: i64 = 20219;
const PREREQ_FUNCTION: i64 = 20312;
const SSH_HOSTKEY_FUNCTION: i64 = 20316;

pub(super) const OPTIONS: [i64; 9] = [
    WRITE_FUNCTION,
    READ_FUNCTION,
    PROGRESS_FUNCTION,
    HEADER_FUNCTION,
    DEBUG_FUNCTION,
    FNMATCH_FUNCTION,
    XFERINFO_FUNCTION,
    PREREQ_FUNCTION,
    SSH_HOSTKEY_FUNCTION,
];

// curl/curl.h's numbers of what `curl_easy_setopt` alone is told.
pub(super) const SET_PROGRESS_DATA: c_int = 10057;
pub(super) const SET_FNMATCH_DATA: c_int = 10202;
pub(super) const SET_PREREQ_DATA: c_int = 10313;
pub(super) const SET_SSH_HOSTKEY_DATA: c_int = 10317;
pub(super) const SET_DEBUG: c_int = 20094;
const SET_STDERR: c_int = 10037;

/// The program's functions of a handle, beside those it writes with.
#[derive(Clone, Default)]
pub(super) struct Calls {
    read: Option<Mixed>,
    progress: Option<Mixed>,
    xferinfo: Option<Mixed>,
    debug: Option<Mixed>,
    fnmatch: Option<Mixed>,
    prereq: Option<Mixed>,
    ssh_hostkey: Option<Mixed>,
    /// `CURLOPT_STDERR`'s stream, and its `FILE`, which libcurl writes until the last handle that has it goes.
    stderr: Option<(Mixed, Rc<File>)>,
}

struct File(*mut libc::FILE);

impl Drop for File {
    fn drop(&mut self) {
        // SAFETY: the file is this object's own, and no handle writes it after.
        unsafe { libc::fclose(self.0) };
    }
}

/// The function a callback option names, none for null, or PHP's `TypeError` where it names none.
pub(super) fn checked(value: &Mixed, argument: &str, option: &str) -> Result<Option<Mixed>, Refused> {
    if matches!(value, Mixed::Null) {
        return Ok(None);
    }
    if names::is_callable(value) {
        return Ok(Some(value.clone()));
    }
    let why = match value {
        Mixed::String(name) => {
            format!("function \"{}\" not found or invalid function name", String::from_utf8_lossy(name))
        }
        _ => "no array or string was given".to_owned(),
    };

    Err((b"TypeError", format!("{argument} must be a valid callback for option {option}, {why}")))
}

/// Sets the function one of `OPTIONS` names. `function` is the one of PHP's that was called.
pub(super) fn set(held: &Held, option: i64, value: &Mixed, function: &str) -> Result<(), Refused> {
    let (name, set, callback): (&str, c_int, *const c_void) = match option {
        WRITE_FUNCTION => ("CURLOPT_WRITEFUNCTION", 0, std::ptr::null()),
        HEADER_FUNCTION => ("CURLOPT_HEADERFUNCTION", 0, std::ptr::null()),
        READ_FUNCTION => ("CURLOPT_READFUNCTION", 0, std::ptr::null()),
        PROGRESS_FUNCTION => ("CURLOPT_PROGRESSFUNCTION", 20056, progress as *const c_void),
        XFERINFO_FUNCTION => ("CURLOPT_XFERINFOFUNCTION", 20219, xferinfo as *const c_void),
        DEBUG_FUNCTION => ("CURLOPT_DEBUGFUNCTION", SET_DEBUG, debug as *const c_void),
        FNMATCH_FUNCTION => ("CURLOPT_FNMATCH_FUNCTION", 20200, fnmatch as *const c_void),
        PREREQ_FUNCTION => ("CURLOPT_PREREQFUNCTION", 20312, prereq as *const c_void),
        _ => ("CURLOPT_SSH_HOSTKEYFUNCTION", 20316, ssh_hostkey as *const c_void),
    };
    let place = if function == "curl_setopt" { "Argument #3 ($value)" } else { "Argument #2 ($options)" };
    let checked = checked(value, &format!("{function}(): {place}"), name);
    let callable = checked.as_ref().ok().cloned().flatten();
    {
        let mut settings = held.settings.borrow_mut();
        match option {
            WRITE_FUNCTION => settings.write = callable.map_or(Sink::Printed, Sink::Called),
            HEADER_FUNCTION => settings.header = callable.map_or(Sink::Ignored, Sink::Called),
            READ_FUNCTION => settings.calls.read = callable,
            PROGRESS_FUNCTION => settings.calls.progress = callable,
            XFERINFO_FUNCTION => settings.calls.xferinfo = callable,
            DEBUG_FUNCTION => settings.calls.debug = callable,
            FNMATCH_FUNCTION => settings.calls.fnmatch = callable,
            PREREQ_FUNCTION => settings.calls.prereq = callable,
            _ => settings.calls.ssh_hostkey = callable,
        }
    }
    checked?;
    if set != 0 {
        held.set_pointer(set, callback);
    }

    Ok(())
}

/// PHP's `CURLOPT_STDERR` of a stream it may write, or of null.
pub(super) fn stderr(held: &Held, stream: Option<&Mixed>) -> c_int {
    let descriptor = match stream {
        Some(Mixed::Resource(stream)) => stream.with(|open| open.descriptor()),
        _ => None,
    };
    let file = descriptor.and_then(|descriptor| {
        // SAFETY: the stream holds the descriptor open while it is duplicated.
        let copy = unsafe { libc::dup(descriptor) };
        // SAFETY: the copy is no one else's, and the file closes it.
        let file = unsafe { libc::fdopen(copy, c"w".as_ptr()) };
        if file.is_null() {
            return None;
        }
        // SAFETY: nothing is written yet. With no buffer, what the program writes after comes after.
        unsafe { libc::setvbuf(file, std::ptr::null_mut(), libc::_IONBF, 0) };

        Some(Rc::new(File(file)))
    });
    let file = stream.cloned().zip(file);
    let given = file.as_ref().map_or(std::ptr::null_mut(), |(_, file)| file.0);
    let code = held.set_pointer(SET_STDERR, given.cast());
    held.settings.borrow_mut().calls.stderr = file;

    code
}

/// Takes from the handle each stream the program has closed since it gave it, with PHP's warning where `function` says
/// which call found it, as ext/curl/interface.c's `_php_curl_verify_handlers` does.
pub(super) fn verify(held: &Held, function: Option<&str>) {
    let gone = |stream: &Mixed| matches!(stream, Mixed::Resource(resource) if !resource.is_open());
    let warn = |option: &str, to: &str| {
        if let Some(function) = function {
            names::warn(&format!("{function}(): {option} resource has gone away, resetting to {to}"));
        }
    };
    let (std_err, read, header, write) = {
        let settings = held.settings.borrow();
        (
            settings.calls.stderr.as_ref().is_some_and(|(stream, _)| gone(stream)),
            settings.read.as_ref().is_some_and(gone),
            settings.header_file.as_ref().is_some_and(gone),
            settings.file.as_ref().is_some_and(gone),
        )
    };
    if std_err {
        warn("CURLOPT_STDERR", "stderr");
        stderr(held, None);
    }
    if read {
        warn("CURLOPT_INFILE", "default");
        held.settings.borrow_mut().read = None;
    }
    if header {
        warn("CURLOPT_WRITEHEADER", "default");
        let mut settings = held.settings.borrow_mut();
        settings.header_file = None;
        settings.header = Sink::Ignored;
    }
    if write {
        warn("CURLOPT_FILE", "default");
        let mut settings = held.settings.borrow_mut();
        settings.file = None;
        settings.write = Sink::Printed;
    }
}

/// Calls a function of the program's for a transfer, and gives what it returned, or none where it threw, or one before
/// it did.
pub(super) fn invoke(transfer: &Transfer, callable: &Mixed, arguments: Vec<Mixed>) -> Option<Mixed> {
    if transfer.held.threw.get() {
        return None;
    }
    // A callback may set another in its place, so this call holds it, and what it destructs on its way out still runs
    // inside the callback.
    let callable = callable.clone();
    let was = transfer.held.calling.replace(true);
    let answered = call(&callable, arguments);
    drop(callable);
    transfer.held.calling.set(was);
    match answered {
        Err(_) => transfer.held.threw.set(true),
        Ok(_) => verify(transfer.held, Some(transfer.function)),
    }

    answered.ok()
}

/// What `pick` finds in the transfer's settings, beside the transfer.
///
/// # Safety
///
/// As `running`.
unsafe fn chosen<'call>(context: *mut c_void, pick: fn(&Calls) -> &Option<Mixed>) -> Option<(&'call Transfer, Mixed)> {
    // SAFETY: the caller's contract.
    let transfer = unsafe { running(context) }?;
    let callable = pick(&transfer.held.settings.borrow().calls).clone()?;

    Some((transfer, callable))
}

fn text(bytes: &[u8]) -> Mixed {
    Mixed::String(Text::new(bytes.to_vec()))
}

/// The bytes of a text libcurl ends in zero.
///
/// # Safety
///
/// `given` is null, or such a text.
unsafe fn ended(given: *const c_char) -> Mixed {
    if given.is_null() {
        return text(b"");
    }
    // SAFETY: the caller's contract.
    text(unsafe { CStr::from_ptr(given) }.to_bytes())
}

pub(super) unsafe extern "C" fn read(into: *mut u8, size: usize, count: usize, context: *mut c_void) -> usize {
    // SAFETY: the context is the handle libcurl runs, which outlives the transfer.
    let Some(held) = (unsafe { context.cast::<Held>().as_ref() }) else {
        return 0;
    };
    // SAFETY: the handle holds the transfer that runs now, or null.
    let Some(transfer) = (unsafe { held.running.get().as_ref() }) else {
        return 0;
    };
    let (callable, stream) = {
        let settings = transfer.held.settings.borrow();
        (settings.calls.read.clone(), settings.read.clone())
    };
    let room = size * count;
    let part = match (callable, stream) {
        (Some(callable), stream) => {
            let arguments = vec![transfer.object.clone(), stream.unwrap_or(Mixed::Null), Mixed::Int(room as i64)];
            match invoke(transfer, &callable, arguments) {
                Some(Mixed::String(part)) => part.to_vec(),
                Some(Mixed::Int(length)) => return length as usize,
                _ => return 0,
            }
        }
        (None, Some(Mixed::Resource(stream))) => stream.with(|open| open.fread(room)).unwrap_or_default(),
        _ => return 0,
    };
    let length = part.len().min(room);
    // SAFETY: libcurl gives room for that many bytes.
    unsafe { std::ptr::copy_nonoverlapping(part.as_ptr(), into, length) };

    length
}

/// Keeps the headers a request is sent with, for `CURLINFO_HEADER_OUT`, and calls the program's function.
pub(super) unsafe extern "C" fn debug(
    _: *mut c_void,
    kind: c_int,
    data: *const c_char,
    size: usize,
    context: *mut c_void,
) -> c_int {
    // SAFETY: as in `read`.
    let Some(transfer) = (unsafe { running(context) }) else {
        return 0;
    };
    // SAFETY: libcurl gives that many bytes.
    let data = unsafe { received(data, size) };
    // 2 is `CURLINFO_HEADER_OUT`.
    if kind == 2 {
        *transfer.held.sent.borrow_mut() = Some(data.to_vec());
    }
    let callable = transfer.held.settings.borrow().calls.debug.clone();
    if let Some(callable) = callable {
        invoke(transfer, &callable, vec![transfer.object.clone(), Mixed::Int(kind.into()), text(data)]);
    }

    0
}

/// What a progress callback's answer makes libcurl do: end the transfer for any number but 0.
fn ends(transfer: &Transfer, callable: &Mixed, counts: [i64; 4]) -> c_int {
    let mut arguments = vec![transfer.object.clone()];
    arguments.extend(counts.map(Mixed::Int));

    invoke(transfer, callable, arguments).map_or(0, |answer| c_int::from(int(&answer) != 0))
}

unsafe extern "C" fn progress(context: *mut c_void, total: f64, now: f64, up_total: f64, up_now: f64) -> c_int {
    // SAFETY: as in `read`.
    let Some((transfer, callable)) = (unsafe { chosen(context, |calls| &calls.progress) }) else {
        return 0;
    };

    ends(transfer, &callable, [total as i64, now as i64, up_total as i64, up_now as i64])
}

unsafe extern "C" fn xferinfo(context: *mut c_void, total: i64, now: i64, up_total: i64, up_now: i64) -> c_int {
    // SAFETY: as in `read`.
    let Some((transfer, callable)) = (unsafe { chosen(context, |calls| &calls.xferinfo) }) else {
        return 0;
    };

    ends(transfer, &callable, [total, now, up_total, up_now])
}

unsafe extern "C" fn fnmatch(context: *mut c_void, pattern: *const c_char, string: *const c_char) -> c_int {
    // `CURL_FNMATCHFUNC_FAIL`.
    const FAILED: c_int = 2;
    // SAFETY: as in `read`.
    let Some((transfer, callable)) = (unsafe { chosen(context, |calls| &calls.fnmatch) }) else {
        return FAILED;
    };
    // SAFETY: libcurl gives a text that ends in zero.
    let pattern = unsafe { ended(pattern) };
    // SAFETY: as above.
    let string = unsafe { ended(string) };
    let arguments = vec![transfer.object.clone(), pattern, string];

    invoke(transfer, &callable, arguments).map_or(FAILED, |answer| int(&answer) as c_int)
}

/// The 0 or 1 a callback returned, or none once it has thrown PHP's error for anything else: `class` for another
/// number.
fn yes_or_no(transfer: &Transfer, answer: &Mixed, class: &[u8], other: &[u8], message: &str) -> Option<c_int> {
    if let &Mixed::Int(answer @ (0 | 1)) = answer {
        return Some(answer as c_int);
    }
    let class = if matches!(answer, Mixed::Int(_)) { class } else { other };
    let _ = names::raise(class, message);
    transfer.held.threw.set(true);

    None
}

unsafe extern "C" fn prereq(
    context: *mut c_void,
    ip: *const c_char,
    local_ip: *const c_char,
    port: c_int,
    local_port: c_int,
) -> c_int {
    // SAFETY: as in `read`.
    let Some((transfer, callable)) = (unsafe { chosen(context, |calls| &calls.prereq) }) else {
        return 0;
    };
    // SAFETY: libcurl gives a text that ends in zero.
    let ip = unsafe { ended(ip) };
    // SAFETY: as above.
    let local_ip = unsafe { ended(local_ip) };
    let arguments = vec![transfer.object.clone(), ip, local_ip, Mixed::Int(port.into()), Mixed::Int(local_port.into())];
    let why = "The CURLOPT_PREREQFUNCTION callback must return either CURL_PREREQFUNC_OK or CURL_PREREQFUNC_ABORT";

    invoke(transfer, &callable, arguments)
        .and_then(|answer| yes_or_no(transfer, &answer, b"ValueError", b"TypeError", why))
        .unwrap_or(0)
}

unsafe extern "C" fn ssh_hostkey(context: *mut c_void, kind: c_int, key: *const c_char, length: usize) -> c_int {
    // `CURLKHMATCH_MISMATCH`, which ends the transfer.
    const MISMATCH: c_int = 1;
    // SAFETY: as in `read`.
    let Some((transfer, callable)) = (unsafe { chosen(context, |calls| &calls.ssh_hostkey) }) else {
        return MISMATCH;
    };
    // SAFETY: libcurl gives that many bytes.
    let key = text(unsafe { received(key, length) });
    let arguments = vec![transfer.object.clone(), Mixed::Int(kind.into()), key, Mixed::Int(length as i64)];
    let why = "The CURLOPT_SSH_HOSTKEYFUNCTION callback must return either CURLKHMATCH_OK or CURLKHMATCH_MISMATCH";

    invoke(transfer, &callable, arguments)
        .and_then(|answer| yes_or_no(transfer, &answer, b"Error", b"Error", why))
        .unwrap_or(MISMATCH)
}
