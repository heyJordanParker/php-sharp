//! How an exception no code catches ends the program.

use std::mem::offset_of;

use crate::layout::Layout;
use crate::layout::Rest;
use crate::mixed::Mixed;
use crate::value;

/// An exception object, as compiled code lays it out.
#[repr(C)]
pub struct Exception {
    count: i64,
    table: *const u8,
    /// PHP's number and flags of the object.
    word: u64,
    kind: i64,
    name: Text,
    message: value::Text,
    file: Text,
    line: i64,
    previous: *const Exception,
}

/// Compiled code writes each part in eight bytes, which the two of it start at a multiple of.
#[repr(C, align(8))]
struct Text {
    bytes: *const u8,
    _bytes: Rest,
    length: usize,
    _length: Rest,
}

pub const EXCEPTION: Layout = Layout {
    name: "exception",
    offsets: &[
        offset_of!(Exception, count),
        offset_of!(Exception, table),
        offset_of!(Exception, word),
        offset_of!(Exception, kind),
        offset_of!(Exception, name),
        offset_of!(Exception, message),
        offset_of!(Exception, file),
        offset_of!(Exception, line),
        offset_of!(Exception, previous),
    ],
    size: Some(size_of::<Exception>()),
};

pub const EXCEPTION_TEXT: Layout = Layout {
    name: "exception's text",
    offsets: &[offset_of!(Text, bytes), offset_of!(Text, length)],
    size: Some(size_of::<Text>()),
};

impl Text {
    const fn of(bytes: *const u8, length: usize) -> Self {
        Self { bytes, _bytes: Rest::ZERO, length, _length: Rest::ZERO }
    }

    /// # Safety
    ///
    /// `bytes` points at `length` bytes that stay unchanged while the result is read.
    unsafe fn read(&self) -> std::borrow::Cow<'_, str> {
        // SAFETY: the caller's contract above.
        String::from_utf8_lossy(unsafe { self.bytes() })
    }

    /// # Safety
    ///
    /// As [`Text::read`] says.
    const unsafe fn bytes(&self) -> &[u8] {
        // SAFETY: the caller's contract above.
        unsafe { std::slice::from_raw_parts(self.bytes, self.length) }
    }
}

/// How many exception types `Sharp` has, whose tags come before those of the program's own classes.
const SHARP_TYPES: i64 = 8;

impl Exception {
    /// What a test that threw it reports, as `sharp test` writes it for PHP: a failed check at the check's line, and
    /// any other exception where it was thrown, with its class.
    ///
    /// # Safety
    ///
    /// The exception's name and file point at their bytes, and its message is a `string`.
    #[must_use]
    pub unsafe fn failure(&self, check_file: &str, check_line: i64) -> String {
        // SAFETY: the caller's contract above.
        let name = unsafe { self.name.read() };
        // SAFETY: the caller's contract above.
        let file = unsafe { self.file.read() };
        let message = String::from_utf8_lossy(&self.message);
        if name.ends_with("ExpectationFailed") {
            let said = message.strip_prefix("Expectation failed: ").unwrap_or(&message);

            return format!("{}:{check_line}: {said}", whole(check_file));
        }
        let namespace = if self.kind < SHARP_TYPES { "Sharp\\" } else { "" };

        format!("{}:{}: {namespace}{name}: {message}", whole(&file), self.line)
    }
}

impl Exception {
    /// The name of its class, its message and the file it was thrown in.
    ///
    /// # Safety
    ///
    /// The exception's name and file point at their bytes, and its message is a `string`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) unsafe fn parts(&self) -> [&[u8]; 3] {
        // SAFETY: the caller's contract above.
        let [name, file] = [&self.name, &self.file].map(|text| unsafe { text.bytes() });

        [name, &self.message, file]
    }

    /// The line it was thrown at.
    #[cfg(target_arch = "wasm32")]
    pub(crate) const fn line(&self) -> i64 {
        self.line
    }

    /// What PHP's method of the name gives for this exception, or none for a method it holds nothing of.
    ///
    /// # Safety
    ///
    /// The exception's file points at its bytes.
    #[must_use]
    pub unsafe fn answered(&self, method: &[u8]) -> Option<Mixed> {
        let text = |bytes: Vec<u8>| Mixed::String(value::Text::new(bytes));

        match method.to_ascii_lowercase().as_slice() {
            b"getmessage" => Some(Mixed::String(self.message.clone())),
            // SAFETY: the caller's contract above.
            b"getfile" => Some(text(unsafe { self.file.read() }.into_owned().into_bytes())),
            b"getline" => Some(Mixed::Int(self.line)),
            b"getcode" => Some(Mixed::Int(0)),
            b"gettraceasstring" => Some(text(b"#0 {main}".to_vec())),
            _ => None,
        }
    }
}

/// The path from the folder the tests run in, which is the project's.
fn whole(file: &str) -> String {
    std::env::current_dir().map_or_else(|_| file.to_owned(), |folder| folder.join(file).display().to_string())
}

/// The name of the exception's class, as PHP# writes it.
///
/// # Safety
///
/// `exception` points at an exception object whose name points at its bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_exception_class(exception: *const Exception) -> value::Text {
    // SAFETY: the caller's contract above.
    let exception = unsafe { &*exception };
    // SAFETY: the caller's contract above.
    let name = unsafe { exception.name.read() };
    let namespace = if exception.kind < SHARP_TYPES { "Sharp." } else { "" };

    value::Text::new(format!("{namespace}{name}").into_bytes())
}

/// The file an exception object was thrown in.
///
/// # Safety
///
/// `exception` points at an exception object whose file points at its bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_exception_file(exception: *const Exception) -> value::Text {
    // SAFETY: the caller's contract above.
    let exception = unsafe { &*exception };
    // SAFETY: the exception's file points at its bytes.
    let file = unsafe { exception.file.read() };

    value::Text::new(file.into_owned().into_bytes())
}

/// The line an exception object was thrown at.
///
/// # Safety
///
/// `exception` points at an exception object.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_exception_line(exception: *const Exception) -> i64 {
    // SAFETY: the caller's contract above.
    unsafe { (*exception).line }
}

/// The class value of an exception object, as a class's table holds it, with `\` between its namespace's parts.
///
/// # Safety
///
/// As [`sharp_exception_class`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_exception_class_value(exception: *const Exception) -> value::Text {
    // SAFETY: the caller's contract above.
    let named = unsafe { sharp_exception_class(exception) };

    value::Text::new(named.iter().map(|&byte| if byte == b'.' { b'\\' } else { byte }).collect())
}

thread_local! {
    /// The exception on its way through a call by name, which returns no place for one.
    static THROWN: std::cell::Cell<*const std::ffi::c_void> = const { std::cell::Cell::new(std::ptr::null()) };
}

/// Sends `exception`, with its holder, to the code that made the call by name, which takes it with `sharp_thrown`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_raise(exception: *const std::ffi::c_void) {
    THROWN.set(exception);
}

/// Sends what an `==` or a `hash()` the runtime called threw to the code that asked for the key, unless one already is
/// on its way there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_key_threw(exception: *const std::ffi::c_void) {
    if THROWN.get().is_null() {
        THROWN.set(exception);
    }
}

/// Whether an exception is on its way to the code that asked for what threw it.
pub(crate) fn pending() -> bool {
    !THROWN.get().is_null()
}

/// The exception the last call by name threw, with its holder, or null. The call's result is null then.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_thrown() -> *const std::ffi::c_void {
    THROWN.replace(std::ptr::null())
}

/// The tag of what ends a request, which no type has and no `catch` and no `finally` sees.
pub const ENDING: i64 = -1;

/// Sends what ends the request out of the code that called `exit`.
pub fn raise_ending() {
    thread_local! {
        /// The one object a thread ends its requests with. Its holders are more than any request takes.
        static OBJECT: *const Exception = Box::into_raw(Box::new(Exception {
            count: i64::MAX / 2,
            table: std::ptr::null(),
            word: 0,
            kind: ENDING,
            name: Text::of(b"Exit".as_ptr(), 4),
            message: value::Text::new(Vec::new()),
            file: Text::of(b"".as_ptr(), 0),
            line: 0,
            previous: std::ptr::null(),
        }));
    }
    OBJECT.with(|object| sharp_raise(object.cast()));
}

/// Whether an exception is on its way out of a call by name.
#[must_use]
pub fn throwing() -> bool {
    !THROWN.get().is_null()
}

/// What is on its way out of a call by name, which is out of the way until [`put_back`].
pub(crate) fn taken_aside() -> *const std::ffi::c_void {
    THROWN.replace(std::ptr::null())
}

/// Sets what [`taken_aside`] gave on its way again.
pub(crate) fn put_back(exception: *const std::ffi::c_void) {
    THROWN.set(exception);
}

/// Ends the program as for an exception no code catches, where one is on its way out of a call by name.
pub(crate) fn end_on_a_throw() {
    if throwing() {
        // SAFETY: what is thrown is an exception object.
        unsafe { sharp_uncaught(sharp_thrown().cast()) };
    }
}

/// Reports `exception` as the one that left `main`, and ends the process.
///
/// # Safety
///
/// `exception` points at an exception object whose name and file point at their bytes, and whose message is a `string`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_uncaught(exception: *const Exception) -> ! {
    crate::handlers::uncaught(&|| {
        let held = crate::names::Words::object(exception.cast());
        // SAFETY: the caller's exception is an object, whose holder it gives up here.
        unsafe { held.take() }
    });
    // What the program's handler threw is the one no code catches then.
    let exception = if throwing() { sharp_thrown().cast() } else { exception };
    // PHP runs no `__destruct` once an exception no code catches ends it.
    crate::destructors::forget();
    // SAFETY: the caller's contract above, and what compiled code raised is an exception object.
    let exception = unsafe { &*exception };
    // A PHP class's exception keeps its file and line in properties.
    // SAFETY: the holder taken here is never let go, as the process ends.
    let held = std::mem::ManuallyDrop::new(unsafe {
        crate::names::Words::object(std::ptr::from_ref(exception).cast()).take()
    });
    // SAFETY: the exception's name points at its bytes.
    let name = unsafe { exception.name.read() };
    if exception.line == 0
        && let Some(fatal) = crate::names::told_of(name.as_ref(), &held)
    {
        crate::console::log(|output| output.write_all(fatal.as_bytes()));
        crate::handlers::sharp_shutdown();
        crate::process::exit(255);
    }
    // SAFETY: the caller's contract above.
    let report = unsafe { report(exception) };
    crate::handlers::sharp_shutdown();
    crate::console::end(&["error: ", &report].concat());
}

/// The class, message and place of `exception`, as the report of one no code catches gives them.
///
/// # Safety
///
/// `exception` holds an exception object.
#[must_use]
pub unsafe fn describe(exception: &value::Reference) -> String {
    // SAFETY: the caller's contract above.
    let exception = unsafe { &*exception.object().cast::<Exception>() };
    // SAFETY: the caller's contract above.
    unsafe { report(exception) }
}

/// # Safety
///
/// `exception`'s name and file point at their bytes, and its message is a `string`.
unsafe fn report(exception: &Exception) -> String {
    // SAFETY: the caller's contract above.
    let name = unsafe { exception.name.read() };
    let message = String::from_utf8_lossy(&exception.message);
    // SAFETY: the caller's contract above.
    let file = unsafe { exception.file.read() };
    let mut line = Vec::new();
    value::push_int(&mut line, exception.line);

    [&*name, ": ", &*message, "\n  at ", &*file, ":", &*String::from_utf8_lossy(&line)].concat()
}

/// Gives an exception with no place of its own the file and line of a call it left.
///
/// # Safety
///
/// `exception` is an exception object, and `file` points at `length` bytes the program always holds.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_thrown_at(exception: *mut Exception, file: *const u8, length: usize, line: i64) {
    // SAFETY: the caller's contract above.
    let exception = unsafe { &mut *exception };
    if exception.line == 0 {
        exception.file = Text::of(file, length);
        exception.line = line;
    }
}

/// Ends the process when it has no memory left, which no code catches.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_out_of_memory() -> ! {
    crate::console::end("error: the program is out of memory");
}
