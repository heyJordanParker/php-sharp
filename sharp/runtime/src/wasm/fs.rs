//! The files of a module's host, by the names std::fs has, whose own functions a module has none of.

use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::ffi::c_char;
use std::io::Read;
use std::io::Result;
use std::io::Seek;
use std::io::SeekFrom;
use std::io::Write;
use std::rc::Rc;

use crate::heap::sharp_allocate;
use crate::system;
use crate::system::OsStrExt as _;
use crate::system::OsStringExt as _;
use crate::system::host;
use crate::system::host::Asked;
use crate::system::host::Change;
use crate::wasm::standard;

/// An open file. Each of its holders reads and writes from one place.
#[derive(Debug, Clone)]
pub struct File(Rc<Open>);

#[derive(Debug)]
struct Open {
    held: Held,
    /// Where the next read or write goes, in a file that has places.
    at: Cell<u64>,
    appends: bool,
}

#[derive(Debug)]
enum Held {
    /// The host's descriptor of a file, which has places.
    Placed(i32),
    /// The host's descriptor of a pipe or a terminal.
    Flows(i32),
    Memory(RefCell<Vec<u8>>),
}

impl Drop for Open {
    fn drop(&mut self) {
        if let Held::Placed(file) | Held::Flows(file) = self.held
            && file > 2
        {
            host::file_close(file);
        }
    }
}

impl File {
    fn of(held: Held, appends: bool) -> Self {
        Self(Rc::new(Open { held, at: Cell::new(0), appends }))
    }

    /// A file the module's own memory holds.
    pub(crate) fn in_memory() -> Self {
        Self::of(Held::Memory(RefCell::default()), false)
    }

    /// Standard input, standard output or standard error, as 0, 1 or 2.
    pub(crate) fn standard(stream: i32) -> Self {
        Self::of(Held::Flows(stream), false)
    }

    pub fn open(path: impl AsRef<OsStr>) -> Result<Self> {
        OpenOptions::new().read(true).open(path)
    }

    pub fn create(path: impl AsRef<OsStr>) -> Result<Self> {
        OpenOptions::new().write(true).create(true).truncate(true).open(path)
    }

    pub(crate) fn descriptor(&self) -> Option<i32> {
        match self.0.held {
            Held::Placed(file) | Held::Flows(file) => Some(file),
            Held::Memory(_) => None,
        }
    }

    pub fn metadata(&self) -> Result<Metadata> {
        match &self.0.held {
            Held::Placed(file) | Held::Flows(file) => Metadata::of(*file, b""),
            Held::Memory(bytes) => {
                let mut numbers = [0.0; 13];
                numbers[2] = f64::from(FILE | 0o600);
                numbers[3] = 1.0;
                numbers[7] = bytes.borrow().len() as f64;

                Ok(Metadata(numbers))
            }
        }
    }

    pub fn set_len(&self, length: u64) -> Result<()> {
        match &self.0.held {
            Held::Placed(file) | Held::Flows(file) => {
                system::given(host::file_resize(*file, length as f64)).map(|_| ())
            }
            Held::Memory(bytes) => {
                let length = usize::try_from(length).map_err(|_| system::failure(28))?;
                bytes.borrow_mut().resize(length, 0);

                Ok(())
            }
        }
    }

    /// Fails, as no host can lock a file.
    pub fn lock(&self) -> Result<()> {
        Err(system::failure(38))
    }

    fn write_some(&self, bytes: &[u8]) -> Result<usize> {
        let Open { held, at, appends } = &*self.0;
        let (file, place) = match held {
            // What the program wrote before goes first, and the host is told of each stream by its number.
            Held::Flows(1) => {
                let mut output = standard::output();
                output.write_all(bytes)?;
                output.flush()?;

                return Ok(bytes.len());
            }
            Held::Flows(2) => {
                standard::errors().write_all(bytes)?;

                return Ok(bytes.len());
            }
            Held::Memory(held) => {
                let mut held = held.borrow_mut();
                let start = usize::try_from(at.get()).map_err(|_| system::failure(28))?;
                let end = start.checked_add(bytes.len()).ok_or_else(|| system::failure(28))?;
                if held.len() < end {
                    held.resize(end, 0);
                }
                held[start..end].copy_from_slice(bytes);
                at.set(end as u64);

                return Ok(bytes.len());
            }
            Held::Placed(file) if !appends => (*file, at.get() as f64),
            Held::Placed(file) | Held::Flows(file) => (*file, -1.0),
        };
        // SAFETY: the host reads the bytes before the call returns.
        let written = system::given(unsafe { host::file_write(file, bytes.as_ptr(), bytes.len(), place) })?;
        if *appends {
            at.set(self.metadata()?.len());
        } else {
            at.set(at.get() + written as u64);
        }

        Ok(written)
    }
}

impl Read for File {
    fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        let Open { held, at, .. } = &*self.0;
        let (file, place) = match held {
            Held::Placed(file) => (*file, at.get() as f64),
            Held::Flows(file) => (*file, -1.0),
            Held::Memory(held) => {
                let held = held.borrow();
                let rest = usize::try_from(at.get()).ok().and_then(|at| held.get(at..)).unwrap_or_default();
                let count = rest.len().min(bytes.len());
                bytes[..count].copy_from_slice(&rest[..count]);
                at.set(at.get() + count as u64);

                return Ok(count);
            }
        };
        // SAFETY: the host writes inside the bytes before the call returns.
        let read = system::given(unsafe { host::file_read(file, bytes.as_mut_ptr(), bytes.len(), place) })?;
        at.set(at.get() + read as u64);

        Ok(read)
    }
}

impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> Result<usize> {
        self.write_some(bytes)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

impl Seek for File {
    fn seek(&mut self, to: SeekFrom) -> Result<u64> {
        if matches!(self.0.held, Held::Flows(_)) {
            return Err(system::failure(22));
        }
        let place = match to {
            SeekFrom::Start(place) => Some(place),
            SeekFrom::Current(by) => self.0.at.get().checked_add_signed(by),
            SeekFrom::End(by) => self.metadata()?.len().checked_add_signed(by),
        };
        let place = place.ok_or_else(|| system::failure(22))?;
        self.0.at.set(place);

        Ok(place)
    }
}

/// How a file is opened: the sum of [`host`]'s uses, and the mode of one it makes.
#[derive(Debug, Clone, Copy)]
pub struct OpenOptions {
    uses: u32,
    mode: u32,
}

impl OpenOptions {
    pub const fn new() -> Self {
        Self { uses: 0, mode: 0o666 }
    }

    const fn with(&mut self, used: u32, whether: bool) -> &mut Self {
        if whether {
            self.uses |= used;
        } else {
            self.uses &= !used;
        }

        self
    }

    pub const fn read(&mut self, whether: bool) -> &mut Self {
        self.with(host::READS, whether)
    }

    pub const fn write(&mut self, whether: bool) -> &mut Self {
        self.with(host::WRITES, whether)
    }

    pub const fn append(&mut self, whether: bool) -> &mut Self {
        self.with(host::APPENDS, whether)
    }

    pub const fn create(&mut self, whether: bool) -> &mut Self {
        self.with(host::CREATES, whether)
    }

    pub const fn create_new(&mut self, whether: bool) -> &mut Self {
        self.with(host::CREATES | host::NEW, whether)
    }

    pub const fn truncate(&mut self, whether: bool) -> &mut Self {
        self.with(host::EMPTIES, whether)
    }

    pub const fn mode(&mut self, mode: u32) -> &mut Self {
        self.mode = mode;

        self
    }

    pub fn open(&self, path: impl AsRef<OsStr>) -> Result<File> {
        let appends = self.uses & host::APPENDS != 0;
        // SAFETY: the host reads the path before the call returns.
        let opened = system::from_here(path.as_ref(), |path| unsafe {
            host::file_open(path.as_ptr(), path.len(), self.uses, self.mode)
        });
        let file = system::given(opened)? as i32;
        // The file closes where its numbers can't be read.
        let opened = File::of(Held::Flows(file), appends);
        let has_places = opened.metadata()?.file_type().has_places();
        if !has_places {
            return Ok(opened);
        }
        std::mem::forget(opened);

        Ok(File::of(Held::Placed(file), appends))
    }
}

/// The bits of a mode that say what a file is, and each that it can be.
const KIND: u32 = 0o170_000;
const FILE: u32 = 0o100_000;
const FOLDER: u32 = 0o040_000;
const LINK: u32 = 0o120_000;

#[derive(Debug, Clone, Copy)]
pub struct FileType(u32);

impl FileType {
    const fn has_places(self) -> bool {
        matches!(self.0, FILE | FOLDER | 0o060_000)
    }

    pub const fn is_dir(self) -> bool {
        self.0 == FOLDER
    }

    pub const fn is_symlink(self) -> bool {
        self.0 == LINK
    }

    pub const fn is_fifo(self) -> bool {
        self.0 == 0o010_000
    }

    pub const fn is_char_device(self) -> bool {
        self.0 == 0o020_000
    }

    pub const fn is_block_device(self) -> bool {
        self.0 == 0o060_000
    }

    pub const fn is_socket(self) -> bool {
        self.0 == 0o140_000
    }
}

/// What the host tells of a file: the numbers of C's `stat` in the order of PHP's.
#[derive(Debug, Clone)]
pub struct Metadata([f64; 13]);

macro_rules! numbers {
    ($($name:ident $at:literal $kind:ty;)*) => {
        impl Metadata {
            $(
                pub const fn $name(&self) -> $kind {
                    self.0[$at] as $kind
                }
            )*
        }
    };
}

numbers! {
    dev 0 u64;
    ino 1 u64;
    mode 2 u32;
    nlink 3 u64;
    uid 4 u32;
    gid 5 u32;
    rdev 6 u64;
    size 7 u64;
    len 7 u64;
    atime 8 i64;
    mtime 9 i64;
    ctime 10 i64;
    blksize 11 u64;
    blocks 12 u64;
}

impl Metadata {
    /// Of the open file, or of the path where `file` is below 0: of a link itself where it is -2.
    fn of(file: i32, path: &[u8]) -> Result<Self> {
        let mut numbers = [0.0; 13];
        // SAFETY: the host reads the path and writes the thirteen numbers before the call returns.
        system::given(unsafe { host::file_status(file, path.as_ptr(), path.len(), numbers.as_mut_ptr()) })?;

        Ok(Self(numbers))
    }

    pub const fn file_type(&self) -> FileType {
        FileType(self.mode() & KIND)
    }

    pub const fn is_file(&self) -> bool {
        self.file_type().0 == FILE
    }

    pub const fn is_dir(&self) -> bool {
        self.file_type().is_dir()
    }

    pub const fn is_symlink(&self) -> bool {
        self.file_type().is_symlink()
    }
}

pub fn metadata(path: impl AsRef<OsStr>) -> Result<Metadata> {
    system::from_here(path.as_ref(), |path| Metadata::of(-1, path))
}

pub fn symlink_metadata(path: impl AsRef<OsStr>) -> Result<Metadata> {
    system::from_here(path.as_ref(), |path| Metadata::of(-2, path))
}

/// A name in a folder.
#[derive(Debug)]
pub struct DirEntry {
    folder: OsString,
    name: Vec<u8>,
}

impl DirEntry {
    pub fn file_name(&self) -> OsString {
        OsString::from_vec(self.name.clone())
    }

    pub fn file_type(&self) -> Result<FileType> {
        let path = [self.folder.as_bytes(), &self.name].join(&b'/');

        symlink_metadata(OsStr::from_bytes(&path)).map(|found| found.file_type())
    }
}

pub fn read_dir(path: impl AsRef<OsStr>) -> Result<impl Iterator<Item = Result<DirEntry>>> {
    let folder = path.as_ref().to_owned();
    let names = system::asked(Asked::Names, &folder)?;
    let mut at = 0;

    Ok(std::iter::from_fn(move || {
        let rest = names.get(at..).filter(|rest| !rest.is_empty())?;
        let name = &rest[..memchr::memchr(b'/', rest).unwrap_or(rest.len())];
        at += name.len() + 1;

        Some(Ok(DirEntry { folder: folder.clone(), name: name.to_vec() }))
    }))
}

pub fn read(path: impl AsRef<OsStr>) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    // One byte more than the file has, so the read that finds its end needs no more room.
    let length = usize::try_from(file.metadata()?.len()).unwrap_or_default();
    let mut bytes = Vec::with_capacity(length + 1);
    file.read_to_end(&mut bytes)?;

    Ok(bytes)
}

pub fn canonicalize(path: impl AsRef<OsStr>) -> Result<std::path::PathBuf> {
    system::asked(Asked::Real, path.as_ref()).map(|found| OsString::from_vec(found).into())
}

pub fn read_link(path: impl AsRef<OsStr>) -> Result<std::path::PathBuf> {
    system::asked(Asked::Link, path.as_ref()).map(|found| OsString::from_vec(found).into())
}

pub fn remove_file(path: impl AsRef<OsStr>) -> Result<()> {
    system::changed(Change::RemoveFile, path.as_ref(), None, [0.0; 2])
}

pub fn remove_dir(path: impl AsRef<OsStr>) -> Result<()> {
    system::changed(Change::RemoveFolder, path.as_ref(), None, [0.0; 2])
}

pub fn rename(from: impl AsRef<OsStr>, to: impl AsRef<OsStr>) -> Result<()> {
    system::changed(Change::Move, from.as_ref(), Some(to.as_ref()), [0.0; 2])
}

pub fn hard_link(file: impl AsRef<OsStr>, name: impl AsRef<OsStr>) -> Result<()> {
    system::changed(Change::Name, file.as_ref(), Some(name.as_ref()), [0.0; 2])
}

pub fn copy(from: impl AsRef<OsStr>, to: impl AsRef<OsStr>) -> Result<u64> {
    let mut from = File::open(from)?;
    let mode = from.metadata()?.mode() & 0o7777;
    let mut target = File::create(&to)?;
    let copied = std::io::copy(&mut from, &mut target)?;
    set_permissions(to, Permissions::from_mode(mode))?;

    Ok(copied)
}

pub fn create_dir_all(path: impl AsRef<OsStr>) -> Result<()> {
    DirBuilder::new().recursive(true).create(path)
}

#[derive(Debug, Clone, Copy)]
pub struct Permissions(u32);

impl Permissions {
    pub const fn from_mode(mode: u32) -> Self {
        Self(mode)
    }
}

pub fn set_permissions(path: impl AsRef<OsStr>, permissions: Permissions) -> Result<()> {
    system::changed(Change::Mode, path.as_ref(), None, [f64::from(permissions.0 & 0o7777), 0.0])
}

#[derive(Debug, Clone, Copy)]
pub struct DirBuilder {
    mode: u32,
    recursive: bool,
}

impl DirBuilder {
    pub const fn new() -> Self {
        Self { mode: 0o777, recursive: false }
    }

    pub const fn mode(&mut self, mode: u32) -> &mut Self {
        self.mode = mode;

        self
    }

    pub const fn recursive(&mut self, recursive: bool) -> &mut Self {
        self.recursive = recursive;

        self
    }

    pub fn create(&self, path: impl AsRef<OsStr>) -> Result<()> {
        let numbers = [f64::from(self.mode), f64::from(u32::from(self.recursive))];

        system::changed(Change::Folder, path.as_ref(), None, numbers)
    }
}

/// The path C gives as a text that ends in a NUL.
///
/// # Safety
///
/// The text ends in a NUL, and lives while the result is read.
unsafe fn path_of<'path>(path: *const c_char) -> &'path OsStr {
    // SAFETY: the caller's contract above.
    OsStr::from_bytes(unsafe { CStr::from_ptr(path) }.to_bytes())
}

/// The names in the folder, each with a NUL after it, for wasm/glob.c, which gives the memory back with its size. Null
/// where it cannot be read.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_folder_names(path: *const c_char, size: *mut usize) -> *mut u8 {
    // SAFETY: C's path ends in a NUL.
    let Ok(names) = system::asked(Asked::Names, unsafe { path_of(path) }) else {
        return std::ptr::null_mut();
    };
    // C's `readdir` tells the folder itself and the one above too.
    let mut told = b"./../".to_vec();
    told.extend_from_slice(&names);
    if !names.is_empty() {
        told.push(b'/');
    }
    // SAFETY: C has a place for the size.
    unsafe { size.write(told.len()) };
    for byte in &mut told {
        if *byte == b'/' {
            *byte = 0;
        }
    }
    let to = sharp_allocate(told.len());
    // SAFETY: the memory has room for each of them.
    unsafe { to.copy_from_nonoverlapping(told.as_ptr(), told.len()) };

    to
}

/// C's `st_mode` of what is at the path, a link itself where `link` says so, or -1 where nothing is.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_path_mode(path: *const c_char, link: bool) -> i32 {
    // SAFETY: C's path ends in a NUL.
    let path = unsafe { path_of(path) };
    let found = if link { symlink_metadata(path) } else { metadata(path) };

    found.map_or(-1, |found| found.mode().cast_signed())
}

/// What the environment variable holds, as C's `getenv` gives it until it is called again.
#[unsafe(no_mangle)]
unsafe extern "C" fn sharp_c_variable(name: *const c_char) -> *const c_char {
    thread_local! {
        static HELD: RefCell<CString> = RefCell::default();
    }
    // SAFETY: C's name ends in a NUL.
    let name = unsafe { CStr::from_ptr(name) };
    let Some(value) = crate::process::getenv(name.to_bytes()).and_then(|value| CString::new(value).ok()) else {
        return std::ptr::null();
    };
    HELD.set(value);

    HELD.with_borrow(|held| held.as_ptr())
}
