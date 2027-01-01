//! The functions of `libclang` the importer calls, loaded with `dlopen` from the library a project restored, so `sharp`
//! links no Clang of its own.

// Each call into `libclang` is one `unsafe` block, with the calls that only read a live handle beside it.
#![allow(clippy::multiple_unsafe_ops_per_block)]

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::c_char;
use std::ffi::c_int;
use std::ffi::c_longlong;
use std::ffi::c_uint;
use std::ffi::c_void;
use std::path::Path;

/// A cursor, as `libclang` passes it by value.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Cursor {
    kind: c_int,
    xdata: c_int,
    data: [*const c_void; 3],
}

/// A type, as `libclang` passes it by value.
#[derive(Clone, Copy)]
#[repr(C)]
pub(crate) struct Type {
    pub(crate) kind: c_int,
    data: [*mut c_void; 2],
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Text {
    data: *const c_void,
    flags: c_uint,
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Location {
    data: [*const c_void; 2],
    integer: c_uint,
}

/// What a visitor answers: the cursor's children are visited next, or its siblings.
pub(crate) const CONTINUE: c_int = 1;

pub(crate) const STRUCT: c_int = 2;
pub(crate) const UNION: c_int = 3;
pub(crate) const ENUM: c_int = 5;
pub(crate) const FIELD: c_int = 6;
pub(crate) const ENUM_CONSTANT: c_int = 7;
pub(crate) const FUNCTION: c_int = 8;
pub(crate) const TYPEDEF: c_int = 20;

pub(crate) const VOID: c_int = 2;
pub(crate) const BOOL: c_int = 3;
pub(crate) const CHAR_UNSIGNED: c_int = 4;
pub(crate) const UCHAR: c_int = 5;
pub(crate) const USHORT: c_int = 8;
pub(crate) const UINT: c_int = 9;
pub(crate) const ULONG: c_int = 10;
pub(crate) const ULONGLONG: c_int = 11;
pub(crate) const CHAR_SIGNED: c_int = 13;
pub(crate) const SCHAR: c_int = 14;
pub(crate) const SHORT: c_int = 16;
pub(crate) const INT: c_int = 17;
pub(crate) const LONG: c_int = 18;
pub(crate) const LONGLONG: c_int = 19;
pub(crate) const FLOAT: c_int = 21;
pub(crate) const DOUBLE: c_int = 22;
pub(crate) const POINTER: c_int = 101;
pub(crate) const RECORD: c_int = 105;
pub(crate) const ENUMERATION: c_int = 106;
pub(crate) const CONSTANT_ARRAY: c_int = 112;

type Visitor = unsafe extern "C" fn(Cursor, Cursor, *mut c_void) -> c_int;

/// The loaded functions.
pub(crate) struct Clang {
    create_index: unsafe extern "C" fn(c_int, c_int) -> *mut c_void,
    dispose_index: unsafe extern "C" fn(*mut c_void),
    parse: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *const *const c_char,
        c_int,
        *mut c_void,
        c_uint,
        c_uint,
    ) -> *mut c_void,
    dispose_unit: unsafe extern "C" fn(*mut c_void),
    unit_cursor: unsafe extern "C" fn(*mut c_void) -> Cursor,
    visit_children: unsafe extern "C" fn(Cursor, Visitor, *mut c_void) -> c_uint,
    cursor_kind: unsafe extern "C" fn(Cursor) -> c_int,
    cursor_spelling: unsafe extern "C" fn(Cursor) -> Text,
    cursor_type: unsafe extern "C" fn(Cursor) -> Type,
    cursor_location: unsafe extern "C" fn(Cursor) -> Location,
    is_definition: unsafe extern "C" fn(Cursor) -> c_uint,
    result_type: unsafe extern "C" fn(Type) -> Type,
    is_variadic: unsafe extern "C" fn(Type) -> c_uint,
    cursor_argument_count: unsafe extern "C" fn(Cursor) -> c_int,
    cursor_argument: unsafe extern "C" fn(Cursor, c_uint) -> Cursor,
    canonical: unsafe extern "C" fn(Type) -> Type,
    pointee: unsafe extern "C" fn(Type) -> Type,
    type_spelling: unsafe extern "C" fn(Type) -> Text,
    declaration: unsafe extern "C" fn(Type) -> Cursor,
    element_type: unsafe extern "C" fn(Type) -> Type,
    array_size: unsafe extern "C" fn(Type) -> c_longlong,
    enum_value: unsafe extern "C" fn(Cursor) -> c_longlong,
    enum_unsigned_value: unsafe extern "C" fn(Cursor) -> u64,
    enum_integer_type: unsafe extern "C" fn(Cursor) -> Type,
    size_of: unsafe extern "C" fn(Type) -> c_longlong,
    file_location: unsafe extern "C" fn(Location, *mut *mut c_void, *mut c_uint, *mut c_uint, *mut c_uint),
    file_name: unsafe extern "C" fn(*mut c_void) -> Text,
    text_chars: unsafe extern "C" fn(Text) -> *const c_char,
    dispose_text: unsafe extern "C" fn(Text),
    is_const: unsafe extern "C" fn(Type) -> c_uint,
    diagnostic_count: unsafe extern "C" fn(*mut c_void) -> c_uint,
    diagnostic: unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_void,
    diagnostic_severity: unsafe extern "C" fn(*mut c_void) -> c_int,
    format_diagnostic: unsafe extern "C" fn(*mut c_void, c_uint) -> Text,
    default_diagnostic_options: unsafe extern "C" fn() -> c_uint,
    dispose_diagnostic: unsafe extern "C" fn(*mut c_void),
}

/// The address of `name` in `library`, or the error that names it.
fn symbol(library: *mut c_void, name: &str) -> Result<*mut c_void, String> {
    let c_name = CString::new(name).map_err(|error| error.to_string())?;
    // SAFETY: `library` is a handle `dlopen` returned, and `c_name` is a C string.
    let address = unsafe { libc::dlsym(library, c_name.as_ptr()) };
    if address.is_null() { Err(format!("libclang has no {name}")) } else { Ok(address) }
}

/// The function at `address` as the function pointer type `F`.
///
/// # Safety
///
/// `address` is a function whose C signature `F` declares.
unsafe fn function<F>(address: *mut c_void) -> F
where
    F: Copy,
{
    const { assert!(size_of::<F>() == size_of::<*mut c_void>(), "a function pointer is the size of an address") };
    // SAFETY: `F` is a function pointer of the address's own signature, as the caller states, and is the size of the
    // address, so its bits are the address.
    unsafe { std::mem::transmute_copy::<*mut c_void, F>(&address) }
}

impl Clang {
    /// Opens the `libclang` at `path` and finds each function the importer calls.
    ///
    /// # Errors
    ///
    /// When the library can't be opened, or lacks a function.
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        let text = path.to_str().ok_or_else(|| format!("{} is no text", path.display()))?;
        let c_path = CString::new(text).map_err(|error| error.to_string())?;
        // SAFETY: `c_path` is a C string, and the library stays open for the life of the process.
        let library = unsafe { libc::dlopen(c_path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if library.is_null() {
            return Err(format!("libclang could not be loaded from {}", path.display()));
        }
        macro_rules! find {
            ($name:literal) => {
                // SAFETY: the symbol is the library's function of the field's C signature, as `clang-c/Index.h`
                // declares it.
                unsafe { function(symbol(library, $name)?) }
            };
        }

        Ok(Self {
            create_index: find!("clang_createIndex"),
            dispose_index: find!("clang_disposeIndex"),
            parse: find!("clang_parseTranslationUnit"),
            dispose_unit: find!("clang_disposeTranslationUnit"),
            unit_cursor: find!("clang_getTranslationUnitCursor"),
            visit_children: find!("clang_visitChildren"),
            cursor_kind: find!("clang_getCursorKind"),
            cursor_spelling: find!("clang_getCursorSpelling"),
            cursor_type: find!("clang_getCursorType"),
            cursor_location: find!("clang_getCursorLocation"),
            is_definition: find!("clang_isCursorDefinition"),
            result_type: find!("clang_getResultType"),
            is_variadic: find!("clang_isFunctionTypeVariadic"),
            cursor_argument_count: find!("clang_Cursor_getNumArguments"),
            cursor_argument: find!("clang_Cursor_getArgument"),
            canonical: find!("clang_getCanonicalType"),
            pointee: find!("clang_getPointeeType"),
            type_spelling: find!("clang_getTypeSpelling"),
            declaration: find!("clang_getTypeDeclaration"),
            element_type: find!("clang_getArrayElementType"),
            array_size: find!("clang_getArraySize"),
            enum_value: find!("clang_getEnumConstantDeclValue"),
            enum_unsigned_value: find!("clang_getEnumConstantDeclUnsignedValue"),
            enum_integer_type: find!("clang_getEnumDeclIntegerType"),
            size_of: find!("clang_Type_getSizeOf"),
            file_location: find!("clang_getFileLocation"),
            file_name: find!("clang_getFileName"),
            text_chars: find!("clang_getCString"),
            dispose_text: find!("clang_disposeString"),
            is_const: find!("clang_isConstQualifiedType"),
            diagnostic_count: find!("clang_getNumDiagnostics"),
            diagnostic: find!("clang_getDiagnostic"),
            diagnostic_severity: find!("clang_getDiagnosticSeverity"),
            format_diagnostic: find!("clang_formatDiagnostic"),
            default_diagnostic_options: find!("clang_defaultDiagnosticDisplayOptions"),
            dispose_diagnostic: find!("clang_disposeDiagnostic"),
        })
    }

    fn string(&self, text: Text) -> String {
        // SAFETY: `text` came from a `libclang` call that returns a string, and is disposed once, here.
        unsafe {
            let chars = (self.text_chars)(text);
            let owned =
                if chars.is_null() { String::new() } else { CStr::from_ptr(chars).to_string_lossy().into_owned() };
            (self.dispose_text)(text);
            owned
        }
    }

    /// The header `header` parsed as C or C++ with `arguments`, and what it declares `visit` reads.
    ///
    /// # Errors
    ///
    /// When Clang can't parse it, or reports an error in it.
    pub(crate) fn parse<T>(
        &self,
        source: &Path,
        arguments: &[String],
        visit: impl FnOnce(&Unit<'_>) -> T,
    ) -> Result<T, String> {
        let source_text = source.to_str().ok_or_else(|| format!("{} is no text", source.display()))?;
        let c_source = CString::new(source_text).map_err(|error| error.to_string())?;
        let c_arguments = arguments
            .iter()
            .map(|argument| CString::new(argument.as_str()).map_err(|error| error.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        let pointers: Vec<*const c_char> = c_arguments.iter().map(|argument| argument.as_ptr()).collect();
        // SAFETY: the strings outlive the call, and the index and the unit are disposed once, below.
        unsafe {
            let index = (self.create_index)(0, 0);
            let unit = (self.parse)(
                index,
                c_source.as_ptr(),
                pointers.as_ptr(),
                c_int::try_from(pointers.len()).map_err(|error| error.to_string())?,
                std::ptr::null_mut(),
                0,
                0,
            );
            if unit.is_null() {
                (self.dispose_index)(index);
                return Err(format!("Clang could not parse {source_text}"));
            }
            let options = (self.default_diagnostic_options)();
            let mut errors = Vec::new();
            for number in 0..(self.diagnostic_count)(unit) {
                let diagnostic = (self.diagnostic)(unit, number);
                if (self.diagnostic_severity)(diagnostic) >= 3 {
                    errors.push(self.string((self.format_diagnostic)(diagnostic, options)));
                }
                (self.dispose_diagnostic)(diagnostic);
            }
            let result =
                if errors.is_empty() { Ok(visit(&Unit { clang: self, unit })) } else { Err(errors.join("\n")) };
            (self.dispose_unit)(unit);
            (self.dispose_index)(index);

            result
        }
    }
}

/// A parsed header.
pub(crate) struct Unit<'clang> {
    clang: &'clang Clang,
    unit: *mut c_void,
}

/// What each declaration of a unit is given, and how the walk goes on.
type Walk<'walk> = dyn FnMut(&Clang, Cursor) -> c_int + 'walk;

struct Visiting<'walk, 'clang> {
    clang: &'clang Clang,
    walk: &'walk mut Walk<'walk>,
}

unsafe extern "C" fn visitor(cursor: Cursor, _parent: Cursor, data: *mut c_void) -> c_int {
    // SAFETY: `data` is the `Visiting` that `children` passes and keeps alive for the whole call.
    let visiting = unsafe { &mut *data.cast::<Visiting<'_, '_>>() };

    (visiting.walk)(visiting.clang, cursor)
}

impl Unit<'_> {
    /// Calls `walk` on each declaration of the file, in order.
    pub(crate) fn declarations(&self, mut walk: impl FnMut(&Clang, Cursor) -> c_int) {
        // SAFETY: the unit is live for this call, and `visiting` outlives it.
        unsafe {
            let root = (self.clang.unit_cursor)(self.unit);
            let mut visiting = Visiting { clang: self.clang, walk: &mut walk };
            (self.clang.visit_children)(root, visitor, std::ptr::addr_of_mut!(visiting).cast());
        }
    }
}

impl Clang {
    pub(crate) fn kind(&self, cursor: Cursor) -> c_int {
        // SAFETY: a plain query of a live cursor.
        unsafe { (self.cursor_kind)(cursor) }
    }

    pub(crate) fn name(&self, cursor: Cursor) -> String {
        // SAFETY: a plain query of a live cursor.
        self.string(unsafe { (self.cursor_spelling)(cursor) })
    }

    pub(crate) fn type_of(&self, cursor: Cursor) -> Type {
        // SAFETY: a plain query of a live cursor.
        unsafe { (self.cursor_type)(cursor) }
    }

    pub(crate) fn is_definition(&self, cursor: Cursor) -> bool {
        // SAFETY: a plain query of a live cursor.
        unsafe { (self.is_definition)(cursor) != 0 }
    }

    pub(crate) fn result(&self, function: Type) -> Type {
        // SAFETY: a plain query of a type.
        unsafe { (self.result_type)(function) }
    }

    pub(crate) fn parameters(&self, function: Cursor) -> Vec<Cursor> {
        // SAFETY: a plain query of a live cursor.
        unsafe {
            let count = (self.cursor_argument_count)(function).max(0);
            (0..count.cast_unsigned()).map(|number| (self.cursor_argument)(function, number)).collect()
        }
    }

    pub(crate) fn variadic(&self, function: Type) -> bool {
        // SAFETY: a plain query of a type.
        unsafe { (self.is_variadic)(function) != 0 }
    }

    pub(crate) fn canonical(&self, kind: Type) -> Type {
        // SAFETY: a plain query of a type.
        unsafe { (self.canonical)(kind) }
    }

    pub(crate) fn pointee(&self, pointer: Type) -> Type {
        // SAFETY: a plain query of a type.
        unsafe { (self.pointee)(pointer) }
    }

    pub(crate) fn spelling(&self, kind: Type) -> String {
        // SAFETY: a plain query of a type.
        self.string(unsafe { (self.type_spelling)(kind) })
    }

    pub(crate) fn declaration_of(&self, kind: Type) -> Cursor {
        // SAFETY: a plain query of a type.
        unsafe { (self.declaration)(kind) }
    }

    pub(crate) fn element(&self, array: Type) -> Type {
        // SAFETY: a plain query of a type.
        unsafe { (self.element_type)(array) }
    }

    pub(crate) fn length(&self, array: Type) -> i64 {
        // SAFETY: a plain query of a type.
        unsafe { (self.array_size)(array) }
    }

    pub(crate) fn enum_value(&self, constant: Cursor, unsigned: bool) -> i128 {
        // SAFETY: a plain query of a live cursor.
        unsafe {
            if unsigned {
                i128::from((self.enum_unsigned_value)(constant))
            } else {
                i128::from((self.enum_value)(constant))
            }
        }
    }

    pub(crate) fn enum_type(&self, declaration: Cursor) -> Type {
        // SAFETY: a plain query of a live cursor.
        unsafe { (self.enum_integer_type)(declaration) }
    }

    pub(crate) fn size(&self, kind: Type) -> i64 {
        // SAFETY: a plain query of a type.
        unsafe { (self.size_of)(kind) }
    }

    pub(crate) fn constant(&self, kind: Type) -> bool {
        // SAFETY: a plain query of a type.
        unsafe { (self.is_const)(kind) != 0 }
    }

    /// The file a cursor is declared in, or an empty text when it has none.
    pub(crate) fn file(&self, cursor: Cursor) -> String {
        // SAFETY: a plain query of a live cursor.
        unsafe {
            let location = (self.cursor_location)(cursor);
            let mut file: *mut c_void = std::ptr::null_mut();
            let (mut line, mut column, mut offset) = (0, 0, 0);
            (self.file_location)(location, &raw mut file, &raw mut line, &raw mut column, &raw mut offset);
            if file.is_null() { String::new() } else { self.string((self.file_name)(file)) }
        }
    }
}

impl Clang {
    /// Calls `walk` on each child of `cursor`.
    pub(crate) fn fields(&self, cursor: Cursor, walk: &mut dyn FnMut(&Clang, Cursor) -> c_int) {
        // SAFETY: the cursor is live for this call, and `visiting` outlives it.
        unsafe {
            let mut visiting = Visiting { clang: self, walk };
            (self.visit_children)(cursor, visitor, std::ptr::addr_of_mut!(visiting).cast());
        }
    }
}
