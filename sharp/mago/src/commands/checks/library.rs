//! Loads a compiled checks library into this process and runs it.

use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::path::Path;

unsafe extern "C" {
    fn dlopen(path: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

/// `RTLD_NOW`, which macOS and Linux both give as 2: every name the library needs is found as it loads.
const NOW: c_int = 2;

/// The kind of a [`Value`] that is nothing.
pub(super) const NOTHING: u64 = 0;
/// The kind of a [`Value`] that is a bool, in its word.
pub(super) const BOOLEAN: u64 = 1;
/// The kind of a [`Value`] that is an int, in its word.
pub(super) const INTEGER: u64 = 2;
/// The kind of a [`Value`] that is a string, in its bytes.
pub(super) const STRING: u64 = 3;

/// A value that crosses between the program and this process, as sharp/runtime's `host::Value` lays it out.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Value {
    pub(super) kind: u64,
    pub(super) word: i64,
    pub(super) bytes: *const u8,
    pub(super) length: usize,
}

/// A function of this process the library's program calls by name, which reads its arguments and writes its result.
pub(super) type Host = unsafe extern "C" fn(*const c_void, *const Value, usize, *mut Value);

type Declare = unsafe extern "C" fn(*const u8, usize, Host, *const c_void);
type Main = unsafe extern "C" fn(c_int, *const *const c_char) -> c_int;

/// A library loaded into this process, whose program has run nowhere yet.
pub(super) struct Loaded {
    declare: Declare,
    main: Main,
}

impl Loaded {
    /// Loads the library at `path`.
    ///
    /// # Errors
    ///
    /// Returns what the system says when it can't load it, or when the library lacks a function a checks library holds.
    pub(super) fn open(path: &Path) -> Result<Self, String> {
        let text =
            CString::new(path.to_string_lossy().as_bytes()).map_err(|_| "The library's path holds a zero byte.")?;
        // SAFETY: `text` ends in zero, and the file is a library `sharp` linked.
        let handle = unsafe { dlopen(text.as_ptr(), NOW) };
        if handle.is_null() {
            // SAFETY: `dlerror` gives a message that ends in zero after a failed `dlopen`.
            let message = unsafe { std::ffi::CStr::from_ptr(dlerror()) };

            return Err(format!("{} can't be loaded: {}.", path.display(), message.to_string_lossy()));
        }
        let find = |name: &std::ffi::CStr| {
            // SAFETY: `handle` is a loaded library, and `name` ends in zero.
            let found = unsafe { dlsym(handle, name.as_ptr()) };

            (!found.is_null())
                .then_some(found)
                .ok_or_else(|| format!("{} holds no `{}`.", path.display(), name.to_string_lossy()))
        };
        // SAFETY: the library exports these two with these signatures, as `mago_native::link::link_library` says.
        let (declare, main) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Declare>(find(c"sharp_declare_host")?),
                std::mem::transmute::<*mut c_void, Main>(find(c"main")?),
            )
        };

        Ok(Self { declare, main })
    }

    /// Gives the program the function `host` under `name`.
    pub(super) fn declare(&self, name: &str, host: Host, context: *const c_void) {
        // SAFETY: `name` is that many bytes, and the library keeps no pointer to it.
        unsafe { (self.declare)(name.as_ptr(), name.len(), host, context) };
    }

    /// Runs the program, and gives its exit code.
    pub(super) fn run(&self) -> i32 {
        let name = c"checks";
        let arguments = [name.as_ptr(), std::ptr::null()];

        // SAFETY: `main` takes the arguments of a C `main`, which `arguments` are.
        unsafe { (self.main)(1, arguments.as_ptr()) }
    }
}
