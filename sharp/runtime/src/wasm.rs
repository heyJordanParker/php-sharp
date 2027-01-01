//! What a program in WebAssembly has in place of an operating system: the functions its host gives, and the few of C's
//! the runtime calls. [`host`] is all a module imports, and a program that needs none of one of them imports it not.

pub(crate) mod drops;
mod generator;
mod module;
pub(crate) mod named;

use std::cell::Cell;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;

/// The functions the JavaScript that starts the module gives it, as sharp/runtime/wasm/sharp.js does.
pub(crate) mod host {
    #[link(wasm_import_module = "sharp")]
    unsafe extern "C" {
        /// Writes the bytes to standard output, or to standard error where `stream` is 2.
        pub(crate) fn write(stream: u32, bytes: *const u8, length: usize);
        /// Ends the program with the exit code.
        pub(crate) safe fn exit(code: i32) -> !;
        /// The milliseconds since 1970.
        pub(crate) safe fn now() -> f64;
        /// The milliseconds of a clock that never goes back.
        pub(crate) safe fn monotonic() -> f64;
        /// Waits so many milliseconds.
        pub(crate) safe fn sleep(milliseconds: f64);
        /// Gives the host the exception that left a method it called: its class, its message, and its file and line. The
        /// host throws it once the call returned.
        pub(crate) fn raise(
            name: *const u8,
            name_length: usize,
            message: *const u8,
            message_length: usize,
            file: *const u8,
            file_length: usize,
            line: f64,
        );
        /// Says that JavaScript's numbers don't hold the `int` the parameter at `place` was given, or the one the method
        /// gives where that is -1. The host throws it once the call returned.
        pub(crate) safe fn refuse(place: i32);
        /// Fills the bytes with random ones of the host's secure source.
        pub(crate) fn random(bytes: *mut u8, length: usize);
        /// Writes what the program was started with to the bytes, each with a NUL after it: its arguments, or where
        /// `environment` is 1 each variable as `NAME=value`. It gives their length, and writes nothing where `length` is
        /// less.
        pub(crate) fn given(environment: u32, bytes: *mut u8, length: usize) -> usize;
        /// Asks the page's script, which keeps its answer and gives the length of it.
        pub(crate) fn ask(request: *const u8, length: usize) -> usize;
        /// Writes the answer the script kept to the bytes.
        pub(crate) fn answer(bytes: *mut u8);
    }

    /// What [`given`] writes, each without its NUL.
    pub(crate) fn given_texts(environment: bool) -> Vec<Vec<u8>> {
        let environment = u32::from(environment);
        // SAFETY: the host writes nothing to no bytes.
        let length = unsafe { given(environment, std::ptr::null_mut(), 0) };
        let mut bytes = vec![0; length];
        // SAFETY: the host writes inside the bytes before the call returns.
        unsafe { given(environment, bytes.as_mut_ptr(), length) };
        bytes.pop();

        if length == 0 { Vec::new() } else { bytes.split(|&byte| byte == 0).map(<[u8]>::to_vec).collect() }
    }
}

/// A part of the runtime that a step every program takes runs only once the part has something to do. A module that
/// never gives it any holds none of its code.
pub(crate) struct Part<Runs: Copy>(Cell<Option<Runs>>);

// SAFETY: a module runs one thread.
unsafe impl<Runs: Copy> Sync for Part<Runs> {}

impl<Runs: Copy> Part<Runs> {
    pub(crate) const fn new() -> Self {
        Self(Cell::new(None))
    }

    pub(crate) fn take_up(&self, runs: Runs) {
        self.0.set(Some(runs));
    }

    pub(crate) fn get(&self) -> Option<Runs> {
        self.0.get()
    }
}

/// Standard output and standard error.
pub(crate) mod standard {
    use std::cell::RefCell;
    use std::io::Result;
    use std::io::Write;

    use super::host;

    /// The bytes of a line that is not whole yet. The host writes lines, and a call of it costs more than the bytes.
    struct Line(RefCell<Vec<u8>>);

    // SAFETY: a module runs one thread.
    unsafe impl Sync for Line {}

    static LINE: Line = Line(RefCell::new(Vec::new()));

    /// The most of a line that waits for its end.
    const MOST: usize = 8 * 1024;

    fn hand(stream: u32, bytes: &[u8]) {
        if !bytes.is_empty() {
            // SAFETY: the host reads the bytes before the call returns.
            unsafe { host::write(stream, bytes.as_ptr(), bytes.len()) };
        }
    }

    pub(crate) struct Output;

    impl Write for Output {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            let mut line = LINE.0.borrow_mut();
            line.extend_from_slice(bytes);
            if line.len() >= MOST || line.ends_with(b"\n") {
                hand(1, &line);
                line.clear();
            }

            Ok(bytes.len())
        }

        fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
            self.write(bytes).map(|_| ())
        }

        fn flush(&mut self) -> Result<()> {
            let mut line = LINE.0.borrow_mut();
            hand(1, &line);
            line.clear();

            Ok(())
        }
    }

    pub(crate) struct Errors;

    impl Write for Errors {
        fn write(&mut self, bytes: &[u8]) -> Result<usize> {
            hand(2, bytes);

            Ok(bytes.len())
        }

        fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
            self.write(bytes).map(|_| ())
        }

        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    pub(crate) fn output() -> Output {
        Output
    }

    pub(crate) fn errors() -> Errors {
        Errors
    }
}

/// The functions of C's library the runtime calls, which Rust's own library gives a module.
pub(crate) mod libc {
    use super::c_char;
    use super::c_int;
    use super::c_void;

    unsafe extern "C" {
        pub(crate) fn memcmp(first: *const c_void, second: *const c_void, length: usize) -> c_int;
        pub(crate) fn free(memory: *mut c_void);
    }

    /// C's `strcoll` in the locale `C`, the one a module has.
    ///
    /// # Safety
    ///
    /// Each text ends in NUL.
    pub(crate) unsafe fn strcoll(first: *const c_char, second: *const c_char) -> c_int {
        // SAFETY: the caller's contract above.
        let [first, second] = [first, second].map(|text| unsafe { std::ffi::CStr::from_ptr(text) });

        first.to_bytes().cmp(second.to_bytes()) as c_int
    }
}

/// The number of the digits wasm/libc.c read for C's `strtod`.
///
/// # Safety
///
/// `text` points at `length` bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_read_number(text: *const u8, length: usize) -> f64 {
    // SAFETY: the caller's contract above.
    let digits = unsafe { std::slice::from_raw_parts(text, length) };

    std::str::from_utf8(digits).ok().and_then(|digits| digits.parse().ok()).unwrap_or(0.0)
}

/// The numbers objects gave back, as handles.c lays them out. A module runs one thread, so they are no thread's own.
#[repr(C)]
struct Handles {
    count: Cell<u32>,
    room: Cell<u32>,
    back: Cell<*mut u32>,
}

// SAFETY: a module runs one thread.
unsafe impl Sync for Handles {}

#[unsafe(export_name = "sharp_handles")]
static HANDLES: Handles = Handles { count: Cell::new(0), room: Cell::new(0), back: Cell::new(std::ptr::null_mut()) };

#[unsafe(no_mangle)]
extern "C" fn sharp_handles_here() -> *const c_void {
    (&raw const HANDLES).cast()
}

/// Makes room for one more number given back.
#[unsafe(no_mangle)]
extern "C" fn sharp_handles_grow() {
    let (held, room) = (HANDLES.room.get() as usize, (HANDLES.room.get() as usize * 2).max(64));
    let mut more = Vec::<u32>::with_capacity(room);
    if held > 0 {
        // SAFETY: the list has `held` numbers.
        more.extend_from_slice(unsafe { std::slice::from_raw_parts(HANDLES.back.get(), held) });
        // SAFETY: the last call of this made them as a `Vec` of that capacity.
        drop(unsafe { Vec::from_raw_parts(HANDLES.back.get(), 0, held) });
    }
    let mut more = std::mem::ManuallyDrop::new(more);
    HANDLES.back.set(more.as_mut_ptr());
    HANDLES.room.set(room as u32);
}

/// # Safety
///
/// `list` is the one [`sharp_handles_here`] gives.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_handles_grow_list(_list: *mut c_void) {
    sharp_handles_grow();
}

/// The parts of the runtime a program can do without, as engine/parts.c gives them.
macro_rules! parts {
    ($($gives:ident $holds:expr;)*) => { $(
        #[unsafe(no_mangle)]
        extern "C" fn $gives() -> *const c_void {
            $holds
        }
    )* };
}

parts! {
    sharp_built_ins (&raw const crate::names::EVERY_BUILT_IN).cast();
    sharp_named_classes crate::names::named_classes_here();
    sharp_encodings std::ptr::null();
    sharp_icu std::ptr::null();
    sharp_secrets crate::secret::every_secret_here();
}

/// Says that an `int` can't cross between the program and its host, which throws it once the call returned.
#[unsafe(no_mangle)]
extern "C" fn sharp_module_refuse(place: i32) {
    host::refuse(place);
}

/// Ends the program where Rust's own library panics, and says why and where. The compiler has each of its panics call it,
/// in place of what formats the message, whose code is larger than most programs.
///
/// # Safety
///
/// `text` points at `length` bytes, or is null. There is no `place` where more memory is asked for than an address
/// reaches.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_panicked(text: *const u8, length: usize, place: Option<&core::panic::Location<'_>>) -> ! {
    let text = if place.is_none() {
        b"more memory is asked for than there is".as_slice()
    } else if text.is_null() {
        b"an index, a number or a borrow is out of its bounds"
    } else {
        // SAFETY: the caller's contract above.
        unsafe { std::slice::from_raw_parts(text, length) }
    };
    let mut said = b"error: the runtime panicked".to_vec();
    if let Some(place) = place {
        for part in [b" at ", place.file().as_bytes(), b":"] {
            said.extend_from_slice(part);
        }
        crate::value::push_int(&mut said, i64::from(place.line()));
    }
    for part in [b": ".as_slice(), text, b"\n"] {
        said.extend_from_slice(part);
    }
    // SAFETY: the host reads the bytes before the call returns.
    unsafe { host::write(2, said.as_ptr(), said.len()) };
    host::exit(101)
}

/// Ends the program where the runtime panics, and says why and where, in place of std, which a module's panic prints
/// nothing by.
#[unsafe(no_mangle)]
extern "C" fn sharp_panicked_saying(panic: &core::panic::PanicInfo<'_>) -> ! {
    let (text, place) = (panic.message().to_string(), panic.location());
    // SAFETY: the text lives until the program ended.
    unsafe { sharp_panicked(text.as_ptr(), text.len(), place) }
}
