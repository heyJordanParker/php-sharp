//! SQLite, which PHP's PDO and SQLite3 classes answer from. A program that names none of them links none.

use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;

/// The table sqlite/sqlite.c fills.
#[repr(C)]
struct Sqlite {
    libversion: unsafe extern "C" fn() -> *const c_char,
    open: unsafe extern "C" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    errmsg: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    errcode: unsafe extern "C" fn(*mut c_void) -> c_int,
    extended_errcode: unsafe extern "C" fn(*mut c_void) -> c_int,
    busy_timeout: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    changes: unsafe extern "C" fn(*mut c_void) -> c_int,
    last_insert_rowid: unsafe extern "C" fn(*mut c_void) -> i64,
    get_autocommit: unsafe extern "C" fn(*mut c_void) -> c_int,
    prepare: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut *mut c_void, *mut *const c_char) -> c_int,
    step: unsafe extern "C" fn(*mut c_void) -> c_int,
    reset: unsafe extern "C" fn(*mut c_void) -> c_int,
    finalize: unsafe extern "C" fn(*mut c_void) -> c_int,
    clear_bindings: unsafe extern "C" fn(*mut c_void) -> c_int,
    stmt_readonly: unsafe extern "C" fn(*mut c_void) -> c_int,
    bind_int64: unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int,
    bind_double: unsafe extern "C" fn(*mut c_void, c_int, f64) -> c_int,
    bind_text: unsafe extern "C" fn(*mut c_void, c_int, *const c_char, c_int, isize) -> c_int,
    bind_blob: unsafe extern "C" fn(*mut c_void, c_int, *const c_void, c_int, isize) -> c_int,
    bind_null: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    bind_parameter_count: unsafe extern "C" fn(*mut c_void) -> c_int,
    bind_parameter_index: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    column_count: unsafe extern "C" fn(*mut c_void) -> c_int,
    column_name: unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char,
    column_type: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    column_int64: unsafe extern "C" fn(*mut c_void, c_int) -> i64,
    column_double: unsafe extern "C" fn(*mut c_void, c_int) -> f64,
    column_blob: unsafe extern "C" fn(*mut c_void, c_int) -> *const c_void,
    column_bytes: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    column_decltype: unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char,
    column_table_name: unsafe extern "C" fn(*mut c_void, c_int) -> *const c_char,
}

unsafe extern "C" {
    safe fn sharp_sqlite() -> *const c_void;
}

/// SQLite, or none where the program links none.
fn linked() -> Option<&'static Sqlite> {
    // SAFETY: what sqlite/sqlite.c returns is a table of this shape that lasts as long as the program.
    unsafe { sharp_sqlite().cast::<Sqlite>().as_ref() }
}

/// SQLite's `SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE`.
pub(crate) const READ_WRITE_CREATE: c_int = 0x2 | 0x4;

const ROW: c_int = 100;
const DONE: c_int = 101;
/// SQLite's `SQLITE_TRANSIENT`: it copies the bytes as it binds them.
const COPIED: isize = -1;

/// What SQLite says went wrong: its result code, and its message.
#[derive(Debug, Clone)]
pub(crate) struct Failure {
    pub code: i64,
    pub message: Vec<u8>,
}

/// A value SQLite keeps, of one of its five types.
#[derive(Debug)]
pub(crate) enum Value<'held> {
    Null,
    Int(i64),
    Float(f64),
    Text(&'held [u8]),
    Blob(&'held [u8]),
}

/// An open database, which closes once it and its statements are gone.
pub(crate) struct Connection {
    sqlite: &'static Sqlite,
    handle: NonNull<c_void>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the handle is open, and nothing else closes it.
        unsafe { (self.sqlite.close)(self.handle.as_ptr()) };
    }
}

/// The bytes of a C string SQLite gives, which is none where it has none.
///
/// # Safety
///
/// `text` is null or ends in zero.
unsafe fn bytes_of(text: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: the caller's contract above.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

/// SQLite's version, as `3.54.1`.
pub(crate) fn version() -> Option<Vec<u8>> {
    // SAFETY: the version is a constant string of the library.
    linked().and_then(|sqlite| unsafe { bytes_of((sqlite.libversion)()) })
}

impl Connection {
    /// Opens the database at the path, or `:memory:`. None where the program links no SQLite.
    pub fn open(path: &[u8], flags: c_int) -> Option<Result<Rc<Self>, Failure>> {
        let sqlite = linked()?;
        let mut name = path.to_vec();
        name.push(0);
        let mut handle = std::ptr::null_mut();
        // SAFETY: the name ends in zero, and the call writes the handle.
        let code = unsafe { (sqlite.open)(name.as_ptr().cast(), &raw mut handle, flags, std::ptr::null()) };
        let Some(handle) = NonNull::new(handle) else {
            return Some(Err(Failure { code: i64::from(code), message: b"out of memory".to_vec() }));
        };
        let opened = Self { sqlite, handle };

        Some(if code == 0 { Ok(Rc::new(opened)) } else { Err(opened.failure()) })
    }

    /// What the last call that failed says.
    pub fn failure(&self) -> Failure {
        // SAFETY: the handle is open.
        let code = unsafe { (self.sqlite.errcode)(self.handle.as_ptr()) };
        // SAFETY: the handle is open, and its message ends in zero.
        let message = unsafe { bytes_of((self.sqlite.errmsg)(self.handle.as_ptr())) };

        Failure { code: i64::from(code), message: message.unwrap_or_default() }
    }

    pub fn busy_timeout(&self, milliseconds: i64) {
        let milliseconds = c_int::try_from(milliseconds).unwrap_or(c_int::MAX);
        // SAFETY: the handle is open.
        unsafe { (self.sqlite.busy_timeout)(self.handle.as_ptr(), milliseconds) };
    }

    /// The rows the last statement changed.
    pub fn changes(&self) -> i64 {
        // SAFETY: the handle is open.
        i64::from(unsafe { (self.sqlite.changes)(self.handle.as_ptr()) })
    }

    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: the handle is open.
        unsafe { (self.sqlite.last_insert_rowid)(self.handle.as_ptr()) }
    }

    /// Whether a transaction is open.
    pub fn in_transaction(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe { (self.sqlite.get_autocommit)(self.handle.as_ptr()) == 0 }
    }

    /// The first statement of the text, and the bytes of what follows it. No statement where the text holds only
    /// space and comments.
    pub fn prepare(self: &Rc<Self>, text: &[u8]) -> Result<(Option<Statement>, usize), Failure> {
        let length = c_int::try_from(text.len()).map_err(|_| Failure { code: 18, message: b"too big".to_vec() })?;
        let start: *const c_char = text.as_ptr().cast();
        let (mut handle, mut rest) = (std::ptr::null_mut(), start);
        // SAFETY: the call reads `length` bytes of the text, and writes the statement and where it ended.
        let code =
            unsafe { (self.sqlite.prepare)(self.handle.as_ptr(), start, length, &raw mut handle, &raw mut rest) };
        if code != 0 {
            return Err(self.failure());
        }
        let used = rest as usize - start as usize;
        let statement = NonNull::new(handle).map(|handle| Statement { connection: Rc::clone(self), handle });

        Ok((statement, used))
    }

    /// Runs each statement of the text, and keeps no row.
    pub fn execute(self: &Rc<Self>, mut text: &[u8]) -> Result<(), Failure> {
        while !text.is_empty() {
            let (statement, used) = self.prepare(text)?;
            if let Some(statement) = statement {
                while statement.step()? {}
            }
            if used == 0 {
                break;
            }
            text = &text[used..];
        }

        Ok(())
    }
}

/// A prepared statement, which holds its database open.
pub(crate) struct Statement {
    connection: Rc<Connection>,
    handle: NonNull<c_void>,
}

impl Drop for Statement {
    fn drop(&mut self) {
        // SAFETY: the handle is a statement's, and nothing else finalizes it.
        unsafe { (self.connection.sqlite.finalize)(self.handle.as_ptr()) };
    }
}

impl Statement {
    pub fn connection(&self) -> &Rc<Connection> {
        &self.connection
    }

    /// Whether another row came.
    pub fn step(&self) -> Result<bool, Failure> {
        // SAFETY: the handle is a statement's.
        match unsafe { (self.connection.sqlite.step)(self.handle.as_ptr()) } {
            ROW => Ok(true),
            DONE => Ok(false),
            _ => Err(self.connection.failure()),
        }
    }

    pub fn reset(&self) {
        // SAFETY: the handle is a statement's. A failure here is the one its last step gave.
        unsafe { (self.connection.sqlite.reset)(self.handle.as_ptr()) };
    }

    pub fn clear_bindings(&self) {
        // SAFETY: the handle is a statement's.
        unsafe { (self.connection.sqlite.clear_bindings)(self.handle.as_ptr()) };
    }

    pub fn is_readonly(&self) -> bool {
        // SAFETY: the handle is a statement's.
        unsafe { (self.connection.sqlite.stmt_readonly)(self.handle.as_ptr()) != 0 }
    }

    /// The placeholders it takes.
    pub fn parameters(&self) -> usize {
        // SAFETY: the handle is a statement's.
        usize::try_from(unsafe { (self.connection.sqlite.bind_parameter_count)(self.handle.as_ptr()) }).unwrap_or(0)
    }

    /// The place of the placeholder of the name, from 1, or 0 where it has none.
    pub fn parameter(&self, name: &[u8]) -> i64 {
        let mut ended = name.to_vec();
        ended.push(0);
        // SAFETY: the handle is a statement's, and the name ends in zero.
        i64::from(unsafe { (self.connection.sqlite.bind_parameter_index)(self.handle.as_ptr(), ended.as_ptr().cast()) })
    }

    /// Binds the value to the placeholder, from 1.
    pub fn bind(&self, place: i64, value: &Value<'_>) -> Result<(), Failure> {
        let (sqlite, handle) = (self.connection.sqlite, self.handle.as_ptr());
        let place = c_int::try_from(place).unwrap_or(c_int::MAX);
        let length = |bytes: &[u8]| c_int::try_from(bytes.len()).unwrap_or(c_int::MAX);
        // SAFETY: the handle is a statement's, and SQLite copies the bytes as it binds them.
        let code = unsafe {
            match *value {
                Value::Null => (sqlite.bind_null)(handle, place),
                Value::Int(value) => (sqlite.bind_int64)(handle, place, value),
                Value::Float(value) => (sqlite.bind_double)(handle, place, value),
                Value::Text(text) => (sqlite.bind_text)(handle, place, text.as_ptr().cast(), length(text), COPIED),
                Value::Blob(data) => (sqlite.bind_blob)(handle, place, data.as_ptr().cast(), length(data), COPIED),
            }
        };

        if code == 0 { Ok(()) } else { Err(self.connection.failure()) }
    }

    pub fn columns(&self) -> usize {
        // SAFETY: the handle is a statement's.
        usize::try_from(unsafe { (self.connection.sqlite.column_count)(self.handle.as_ptr()) }).unwrap_or(0)
    }

    pub fn name(&self, column: usize) -> Vec<u8> {
        // SAFETY: the handle is a statement's, and the name ends in zero.
        unsafe { bytes_of((self.connection.sqlite.column_name)(self.handle.as_ptr(), column as c_int)) }
            .unwrap_or_default()
    }

    /// The type the column was declared with, of a column of a table.
    pub fn declared(&self, column: usize) -> Option<Vec<u8>> {
        // SAFETY: the handle is a statement's, and the type ends in zero.
        unsafe { bytes_of((self.connection.sqlite.column_decltype)(self.handle.as_ptr(), column as c_int)) }
    }

    /// The table the column is of.
    pub fn table(&self, column: usize) -> Option<Vec<u8>> {
        // SAFETY: the handle is a statement's, and the name ends in zero.
        unsafe { bytes_of((self.connection.sqlite.column_table_name)(self.handle.as_ptr(), column as c_int)) }
    }

    /// The value of the current row's column, which lives until the statement steps.
    pub fn value(&self, column: usize) -> Value<'_> {
        let (sqlite, handle, column) = (self.connection.sqlite, self.handle.as_ptr(), column as c_int);
        // SAFETY: the handle is a statement's on a row, and each pointer holds the bytes its length says.
        unsafe {
            let held = || {
                let start = (sqlite.column_blob)(handle, column).cast::<u8>();
                let length = usize::try_from((sqlite.column_bytes)(handle, column)).unwrap_or(0);
                if start.is_null() { &[][..] } else { std::slice::from_raw_parts(start, length) }
            };
            match (sqlite.column_type)(handle, column) {
                1 => Value::Int((sqlite.column_int64)(handle, column)),
                2 => Value::Float((sqlite.column_double)(handle, column)),
                3 => Value::Text(held()),
                4 => Value::Blob(held()),
                _ => Value::Null,
            }
        }
    }
}
