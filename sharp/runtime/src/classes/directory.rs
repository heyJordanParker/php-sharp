//! ext/spl's `SplFileInfo`, `DirectoryIterator`, `FilesystemIterator` and `RecursiveDirectoryIterator`. An object
//! holds a file's path, and an iterator over a directory gives the path of the entry it is at.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::ffi::c_void;
use std::fs::Metadata;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::fs::MetadataExt as _;

use super::file_object;
use super::reflection_class::passed;
use super::reflection_class::taken;
use crate::mixed::Mixed;
use crate::names;
use crate::names::BuiltIn;
use crate::names::Call;
use crate::names::Words;
use crate::value::Reference;
use crate::value::Table;
use crate::value::Text;

const CURRENT_AS_SELF: i64 = 16;
const CURRENT_AS_PATHNAME: i64 = 32;
const CURRENT_MODE: i64 = 240;
const KEY_AS_FILENAME: i64 = 256;
const KEY_MODE: i64 = 3840;
const SKIP_DOTS: i64 = 4096;
const FOLLOW_SYMLINKS: i64 = 0x4000;
const UNIX_PATHS: i64 = 0x2000;

/// Where an iterator over a directory is.
struct Walk {
    directory: Vec<u8>,
    /// The path from the outermost directory of a recursive walk down to this one.
    below: Vec<u8>,
    flags: i64,
    /// The directory's entries, in the order the system gives them.
    names: RefCell<Vec<Vec<u8>>>,
    at: Cell<usize>,
}

pub(super) struct Held {
    /// The path of a `SplFileInfo`, which an iterator has none of.
    path: Vec<u8>,
    walk: Option<Walk>,
    /// The open stream of a `SplFileObject`.
    file: Option<file_object::Open>,
}

impl Held {
    pub(super) fn file(path: Vec<u8>, open: file_object::Open) -> Self {
        Self { path: trimmed(path), walk: None, file: Some(open) }
    }

    /// The path and the open stream of a `SplFileObject`.
    pub(super) fn open(&self) -> Option<(&[u8], &file_object::Open)> {
        self.file.as_ref().map(|open| (self.path.as_slice(), open))
    }

    fn temporary(&self) -> bool {
        self.file.as_ref().is_some_and(|open| open.temporary)
    }

    /// The name of the entry an iterator is at, empty past the last one.
    fn entry(walk: &Walk) -> Vec<u8> {
        walk.names.borrow().get(walk.at.get()).cloned().unwrap_or_default()
    }

    fn pathname(&self) -> Vec<u8> {
        match &self.walk {
            Some(walk) => match Self::entry(walk) {
                name if name.is_empty() => Vec::new(),
                name => joined(&walk.directory, &name),
            },
            None => self.path.clone(),
        }
    }

    fn filename(&self) -> Vec<u8> {
        match &self.walk {
            Some(walk) => Self::entry(walk),
            None if self.path == b"/" || self.temporary() => self.path.clone(),
            None => self.path.rsplit(|byte| *byte == b'/').next().unwrap_or_default().to_vec(),
        }
    }

    /// The directory the file is in, as its path writes it.
    fn parent(&self) -> Vec<u8> {
        match &self.walk {
            Some(walk) => walk.directory.clone(),
            None if self.temporary() => Vec::new(),
            None => {
                let slash = self.path.iter().rposition(|byte| *byte == b'/');

                slash.map_or_else(Vec::new, |slash| self.path[..slash].to_vec())
            }
        }
    }

    fn flags(&self) -> i64 {
        self.walk.as_ref().map_or(0, |walk| walk.flags)
    }

    fn is_dot(&self) -> bool {
        matches!(self.filename().as_slice(), b"." | b"..")
    }

    /// Moves past `.` and `..`, where the flags say to.
    fn skip(&self) {
        let Some(walk) = &self.walk else {
            return;
        };
        while walk.flags & SKIP_DOTS != 0 && self.is_dot() {
            walk.at.set(walk.at.get() + 1);
        }
    }
}

fn joined(directory: &[u8], name: &[u8]) -> Vec<u8> {
    let separator: &[u8] = if directory.ends_with(b"/") { b"" } else { b"/" };

    [directory, separator, name].concat()
}

/// The path without the slashes it ends in.
fn trimmed(mut path: Vec<u8>) -> Vec<u8> {
    while path.len() > 1 && path.ends_with(b"/") {
        path.pop();
    }

    path
}

/// The directory's entries, or the system's words for why it opens none.
fn entries(directory: &[u8]) -> Result<Vec<Vec<u8>>, String> {
    let why = || {
        let error = std::io::Error::last_os_error().to_string();

        error.split(" (os error").next().unwrap_or_default().to_owned()
    };
    let path = CString::new(directory).map_err(|_| String::from("No such file or directory"))?;
    // SAFETY: the path ends in a zero byte.
    let opened = unsafe { libc::opendir(path.as_ptr()) };
    if opened.is_null() {
        return Err(why());
    }
    let mut names = Vec::new();
    loop {
        // SAFETY: the directory is open.
        let entry = unsafe { libc::readdir(opened) };
        if entry.is_null() {
            break;
        }
        // SAFETY: an entry lives until the next read.
        let held = unsafe { &raw const (*entry).d_name };
        // SAFETY: an entry's name ends in a zero byte.
        let name = unsafe { CStr::from_ptr(held.cast()) };
        names.push(name.to_bytes().to_vec());
    }
    // SAFETY: the directory is open, and nothing reads it after.
    unsafe { libc::closedir(opened) };

    Ok(names)
}

static INFO: Table = Table::built_in::<Held>();
static DIRECTORY: Table = Table::built_in::<Held>();
static FILESYSTEM: Table = Table::built_in::<Held>();
static RECURSIVE: Table = Table::built_in::<Held>();

pub(crate) static INFO_CLASS: BuiltIn =
    BuiltIn { name: b"SplFileInfo", table: &INFO, make: construct_info, methods: &[], statics: &[] };

pub(crate) static DIRECTORY_CLASS: BuiltIn =
    BuiltIn { name: b"DirectoryIterator", table: &DIRECTORY, make: construct_directory, methods: &[], statics: &[] };

pub(crate) static FILESYSTEM_CLASS: BuiltIn =
    BuiltIn { name: b"FilesystemIterator", table: &FILESYSTEM, make: construct_filesystem, methods: &[], statics: &[] };

pub(crate) static RECURSIVE_CLASS: BuiltIn = BuiltIn {
    name: b"RecursiveDirectoryIterator",
    table: &RECURSIVE,
    make: construct_recursive,
    methods: &[],
    statics: &[],
};

/// The methods every one of these classes has.
pub(crate) const INFO_METHODS: [(&[u8], Call); 25] = [
    (b"getPathname", get_pathname),
    (b"getFilename", get_filename),
    (b"getPath", get_path),
    (b"getExtension", get_extension),
    (b"getBasename", get_basename),
    (b"getRealPath", get_real_path),
    (b"getSize", get_size),
    (b"getMTime", get_modified),
    (b"getCTime", get_changed),
    (b"getATime", get_accessed),
    (b"getPerms", get_permissions),
    (b"getInode", get_inode),
    (b"getOwner", get_owner),
    (b"getGroup", get_group),
    (b"getType", get_type),
    (b"isDir", is_dir),
    (b"isFile", is_file),
    (b"isLink", is_link),
    (b"isReadable", is_readable),
    (b"isWritable", is_writable),
    (b"isExecutable", is_executable),
    (b"openFile", open_file),
    (b"getFileInfo", get_file_info),
    (b"getPathInfo", get_path_info),
    (b"__toString", get_pathname),
];

/// The methods an iterator over a directory has besides, where `__toString` gives the entry's name.
pub(crate) const WALK_METHODS: [(&[u8], Call); 8] = [
    (b"rewind", rewind),
    (b"valid", valid),
    (b"current", current),
    (b"key", key),
    (b"next", next),
    (b"isDot", is_dot),
    (b"seek", seek),
    (b"__toString", get_filename),
];

pub(crate) const FILESYSTEM_METHODS: [(&[u8], Call); 1] = [(b"getFlags", get_flags)];

pub(crate) const RECURSIVE_METHODS: [(&[u8], Call); 4] = [
    (b"hasChildren", has_children),
    (b"getChildren", get_children),
    (b"getSubPath", get_sub_path),
    (b"getSubPathname", get_sub_pathname),
];

fn held_of(object: &Reference) -> Option<&Held> {
    let tables = [&INFO, &DIRECTORY, &FILESYSTEM, &RECURSIVE].into_iter().chain(file_object::TABLES);

    tables.into_iter().find_map(|table| object.held_by::<Held>(table))
}

/// Throws the exception, and gives the null the call then has.
pub(super) fn thrown(class: &[u8], message: &str) -> Mixed {
    assert!(names::raise(class, message), "{message}");

    Mixed::Null
}

pub(super) fn text(bytes: Vec<u8>) -> Mixed {
    Mixed::String(Text::new(bytes))
}

fn info(path: Vec<u8>) -> Mixed {
    Mixed::Object(Reference::built_in(&INFO, Held { path: trimmed(path), walk: None, file: None }))
}

/// Calls `answer` with what the object holds, the object, and the values the call passes.
fn method(arguments: *const Words, count: usize, answer: impl FnOnce(&Held, &Mixed, &[Mixed]) -> Mixed) -> Words {
    // SAFETY: a method's call passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let Some((object @ Mixed::Object(reference), rest)) = values.split_first() else {
        panic!("a method of a file runs on its object");
    };
    let Some(held) = held_of(reference) else {
        panic!("a method of a file runs on its object");
    };

    Words::new(answer(held, object, rest))
}

/// The path a call passes first.
fn path_given(values: &[Mixed]) -> Vec<u8> {
    match values.first() {
        Some(Mixed::String(path)) => path.to_vec(),
        Some(object @ Mixed::Object(_)) => {
            let class = names::class_of(object, b"");
            match names::invoke_method(b"__toString", vec![object.clone()], &class) {
                Mixed::String(path) => path.to_vec(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

unsafe extern "C" fn construct_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });

    Words::new(info(path_given(&values)))
}

/// An iterator over the directory, at its first entry.
fn walking(table: &'static Table, class: &str, directory: Vec<u8>, below: Vec<u8>, flags: i64) -> Mixed {
    if directory.is_empty() {
        let message = format!("{class}::__construct(): Argument #1 ($directory) must not be empty");

        return thrown(b"valueerror", &message);
    }
    let names = match entries(&directory) {
        Ok(names) => names,
        Err(why) => {
            let shown = String::from_utf8_lossy(&directory);
            let message = format!("{class}::__construct({shown}): Failed to open directory: {why}");

            return thrown(b"unexpectedvalueexception", &message);
        }
    };
    let directory = trimmed(directory);
    let walk = Walk { directory, below, flags, names: RefCell::new(names), at: Cell::new(0) };
    let held = Held { path: Vec::new(), walk: Some(walk), file: None };
    held.skip();

    Mixed::Object(Reference::built_in(table, held))
}

/// The object a call makes. Every class but `DirectoryIterator`, whose entry is itself, takes flags.
fn made(table: &'static Table, class: &str, flags: i64, arguments: *const Words, count: usize) -> Words {
    // SAFETY: a call by name passes its arguments so.
    let values = taken(unsafe { passed(arguments, count) });
    let flags = match values.get(1) {
        Some(Mixed::Int(given)) if flags != CURRENT_AS_SELF => *given,
        _ => flags,
    };

    Words::new(walking(table, class, path_given(&values), Vec::new(), flags))
}

unsafe extern "C" fn construct_directory(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&DIRECTORY, "DirectoryIterator", CURRENT_AS_SELF, arguments, count)
}

unsafe extern "C" fn construct_filesystem(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&FILESYSTEM, "FilesystemIterator", SKIP_DOTS, arguments, count)
}

unsafe extern "C" fn construct_recursive(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    made(&RECURSIVE, "RecursiveDirectoryIterator", 0, arguments, count)
}

unsafe extern "C" fn open_file(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, values| file_object::file(held.pathname(), values))
}

unsafe extern "C" fn get_pathname(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| text(held.pathname()))
}

unsafe extern "C" fn get_filename(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| text(held.filename()))
}

unsafe extern "C" fn get_path(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| text(held.parent()))
}

/// The filename without the slashes it is, which is what `basename` reads.
fn base(held: &Held) -> Vec<u8> {
    match held.filename() {
        name if name == b"/" => Vec::new(),
        name => name,
    }
}

unsafe extern "C" fn get_extension(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        let name = base(held);
        let dot = name.iter().rposition(|byte| *byte == b'.');

        text(dot.map_or_else(Vec::new, |dot| name[dot + 1..].to_vec()))
    })
}

unsafe extern "C" fn get_basename(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, values| {
        let name = base(held);
        let suffix = path_given(values);
        let shorter = name.strip_suffix(suffix.as_slice()).filter(|left| !left.is_empty()).map(<[u8]>::to_vec);

        text(shorter.unwrap_or(name))
    })
}

unsafe extern "C" fn get_real_path(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        let pathname = held.pathname();
        let path: &[u8] = if pathname.is_empty() { b"." } else { &pathname };

        std::fs::canonicalize(OsStr::from_bytes(path))
            .map_or(Mixed::Bool(false), |real| text(real.as_os_str().as_bytes().to_vec()))
    })
}

/// What the file's status says, a link followed, or else the exception `method` throws.
fn status(arguments: *const Words, count: usize, name: &str, read: impl FnOnce(&Metadata) -> i64) -> Words {
    method(arguments, count, |held, _, _| {
        let pathname = held.pathname();
        std::fs::metadata(OsStr::from_bytes(&pathname)).map_or_else(
            |_| {
                let shown = String::from_utf8_lossy(&pathname);

                thrown(b"runtimeexception", &format!("SplFileInfo::{name}(): stat failed for {shown}"))
            },
            |found| Mixed::Int(read(&found)),
        )
    })
}

unsafe extern "C" fn get_size(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getSize", |found| found.size() as i64)
}

unsafe extern "C" fn get_modified(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getMTime", Metadata::mtime)
}

unsafe extern "C" fn get_changed(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getCTime", Metadata::ctime)
}

unsafe extern "C" fn get_accessed(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getATime", Metadata::atime)
}

unsafe extern "C" fn get_permissions(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getPerms", |found| i64::from(found.mode()))
}

unsafe extern "C" fn get_inode(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getInode", |found| found.ino() as i64)
}

unsafe extern "C" fn get_owner(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getOwner", |found| i64::from(found.uid()))
}

unsafe extern "C" fn get_group(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    status(arguments, count, "getGroup", |found| i64::from(found.gid()))
}

/// The status of the file itself, where it is a link too.
fn own_status(held: &Held) -> Option<Metadata> {
    std::fs::symlink_metadata(OsStr::from_bytes(&held.pathname())).ok()
}

unsafe extern "C" fn get_type(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        let Some(found) = own_status(held) else {
            let shown = String::from_utf8_lossy(&held.pathname()).into_owned();

            return thrown(b"runtimeexception", &format!("SplFileInfo::getType(): Lstat failed for {shown}"));
        };
        // The bits of a mode that say what a file is, which are the same on every system here.
        let kind: &[u8] = match found.mode() & 0o17_0000 {
            0o12_0000 => b"link",
            0o4_0000 => b"dir",
            0o10_0000 => b"file",
            0o1_0000 => b"fifo",
            0o2_0000 => b"char",
            0o6_0000 => b"block",
            0o14_0000 => b"socket",
            _ => b"unknown",
        };

        text(kind.to_vec())
    })
}

fn directory_at(path: &[u8]) -> bool {
    std::fs::metadata(OsStr::from_bytes(path)).is_ok_and(|found| found.is_dir())
}

unsafe extern "C" fn is_dir(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| Mixed::Bool(directory_at(&held.pathname())))
}

unsafe extern "C" fn is_file(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        let found = std::fs::metadata(OsStr::from_bytes(&held.pathname()));

        Mixed::Bool(found.is_ok_and(|found| found.is_file()))
    })
}

unsafe extern "C" fn is_link(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| Mixed::Bool(own_status(held).is_some_and(|found| found.is_symlink())))
}

/// Whether the system lets the program reach the file so.
fn access(arguments: *const Words, count: usize, mode: i32) -> Words {
    method(arguments, count, |held, _, _| {
        let allowed = CString::new(held.pathname()).is_ok_and(|path| {
            // SAFETY: the path ends in a zero byte.
            unsafe { libc::access(path.as_ptr(), mode) == 0 }
        });

        Mixed::Bool(allowed)
    })
}

unsafe extern "C" fn is_readable(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    access(arguments, count, libc::R_OK)
}

unsafe extern "C" fn is_writable(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    access(arguments, count, libc::W_OK)
}

unsafe extern "C" fn is_executable(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    access(arguments, count, libc::X_OK)
}

unsafe extern "C" fn get_file_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| info(held.pathname()))
}

unsafe extern "C" fn get_path_info(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| info(held.parent()))
}

unsafe extern "C" fn rewind(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        if let Some(walk) = &held.walk {
            if let Ok(names) = entries(&walk.directory) {
                *walk.names.borrow_mut() = names;
            }
            walk.at.set(0);
            held.skip();
        }

        Mixed::Null
    })
}

fn has_entry(held: &Held) -> bool {
    !held.filename().is_empty()
}

unsafe extern "C" fn valid(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| Mixed::Bool(has_entry(held)))
}

fn step(held: &Held) {
    if let Some(walk) = &held.walk {
        walk.at.set(walk.at.get() + 1);
        held.skip();
    }
}

unsafe extern "C" fn next(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        step(held);

        Mixed::Null
    })
}

unsafe extern "C" fn current(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, object, _| match held.flags() & CURRENT_MODE {
        CURRENT_AS_PATHNAME => text(held.pathname()),
        CURRENT_AS_SELF => object.clone(),
        _ => info(held.pathname()),
    })
}

/// A `DirectoryIterator` keys each entry by its place, and the others by its path or name.
unsafe extern "C" fn key(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, object, _| {
        let Mixed::Object(object) = object else {
            return Mixed::Null;
        };
        if object.held_by::<Held>(&DIRECTORY).is_some() {
            return Mixed::Int(held.walk.as_ref().map_or(0, |walk| walk.at.get() as i64));
        }
        if held.flags() & KEY_MODE == KEY_AS_FILENAME { text(held.filename()) } else { text(held.pathname()) }
    })
}

unsafe extern "C" fn is_dot(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| Mixed::Bool(held.is_dot()))
}

unsafe extern "C" fn seek(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, values| {
        let Some(walk) = &held.walk else {
            return Mixed::Null;
        };
        let wanted = match values.first() {
            Some(Mixed::Int(wanted)) => usize::try_from(*wanted).unwrap_or(0),
            _ => 0,
        };
        if walk.at.get() > wanted {
            walk.at.set(0);
            held.skip();
        }
        while walk.at.get() < wanted {
            if !has_entry(held) {
                return thrown(b"outofboundsexception", &format!("Seek position {wanted} is out of range"));
            }
            step(held);
        }

        Mixed::Null
    })
}

unsafe extern "C" fn get_flags(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        Mixed::Int(held.flags() & (CURRENT_MODE | KEY_MODE | SKIP_DOTS | UNIX_PATHS | FOLLOW_SYMLINKS))
    })
}

unsafe extern "C" fn has_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, values| {
        if held.is_dot() || !has_entry(held) {
            return Mixed::Bool(false);
        }
        let links = values.first().is_some_and(Mixed::to_bool) || held.flags() & FOLLOW_SYMLINKS != 0;
        let link = !links && own_status(held).is_some_and(|found| found.is_symlink());

        Mixed::Bool(!link && directory_at(&held.pathname()))
    })
}

/// The path from the outermost directory down to the entry the iterator is at.
fn sub_pathname(held: &Held) -> Vec<u8> {
    let below = held.walk.as_ref().map_or_else(Vec::new, |walk| walk.below.clone());
    if below.is_empty() { held.filename() } else { joined(&below, &held.filename()) }
}

unsafe extern "C" fn get_children(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| {
        let (directory, below) = (held.pathname(), sub_pathname(held));

        walking(&RECURSIVE, "RecursiveDirectoryIterator", directory, below, held.flags())
    })
}

unsafe extern "C" fn get_sub_path(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| text(held.walk.as_ref().map_or_else(Vec::new, |walk| walk.below.clone())))
}

unsafe extern "C" fn get_sub_pathname(_: *const c_void, arguments: *const Words, count: usize) -> Words {
    method(arguments, count, |held, _, _| text(sub_pathname(held)))
}
