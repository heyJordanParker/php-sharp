//! main/streams' plain files and pipes, as `fopen`, `tmpfile` and `proc_open` give them. PHP's `fclose` drops the
//! stream.

use std::fs::File;
use std::fs::OpenOptions;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStringExt;

use crate::Warn;

/// The bytes PHP reads from a file at a time.
const CHUNK: usize = 8192;

/// An open file or pipe, read through a buffer as PHP's streams are.
#[derive(Debug)]
pub struct Stream {
    file: File,
    buffer: Vec<u8>,
    /// Where the unread bytes of `buffer` start.
    at: usize,
    ended: bool,
    /// Whether it writes where `echo` does, so what `echo` holds goes first.
    echoed: bool,
    /// The names `opendir` read, and the next `readdir` gives, of a directory's stream.
    entries: std::vec::IntoIter<Vec<u8>>,
    listed: Vec<Vec<u8>>,
}

/// PHP's `fopen` of a local file or of one of the `php://` streams of a command line, or `None` where it returns false.
#[must_use]
pub fn fopen(path: &[u8], mode: &[u8], warn: &mut Warn<'_>) -> Option<Stream> {
    let said = |why: &str| format!("fopen({}): Failed to open stream: {why}", String::from_utf8_lossy(path));
    let mut options = OpenOptions::new();
    let both = mode.contains(&b'+');
    match mode.first() {
        Some(b'r') => options.read(true).write(both),
        Some(b'w') => options.write(true).create(true).truncate(true).read(both),
        Some(b'a') => options.append(true).create(true).read(both),
        Some(b'x') => options.write(true).create_new(true).read(both),
        Some(b'c') => options.write(true).create(true).truncate(false).read(both),
        _ => {
            warn(&said(&format!("`{}' is not a valid mode for fopen", String::from_utf8_lossy(mode))));

            return None;
        }
    };
    let standard = |descriptor: std::io::Result<OwnedFd>| descriptor.map(File::from);
    let opened = match path {
        b"php://memory" | b"php://temp" => return tmpfile(),
        b"php://stdin" => standard(std::io::stdin().as_fd().try_clone_to_owned()),
        b"php://stdout" => standard(std::io::stdout().as_fd().try_clone_to_owned()),
        b"php://stderr" => standard(std::io::stderr().as_fd().try_clone_to_owned()),
        _ => options.open(crate::file::local(path)),
    };

    match opened {
        Ok(file) => {
            let echoed = matches!(path, b"php://stdout" | b"php://stderr");

            Some(Stream { echoed, ..Stream::of(file) })
        }
        Err(error) => {
            warn(&said(&crate::file::reason(&error)));

            None
        }
    }
}

/// PHP's `tmpfile`: a new file, open to write and read, which is gone once closed.
#[must_use]
pub fn tmpfile() -> Option<Stream> {
    let mut name = crate::file::sys_get_temp_dir();
    name.extend_from_slice(b"/phpXXXXXX\0");
    // SAFETY: the name ends in NUL, and the call writes only the X's.
    let descriptor = unsafe { libc::mkstemp(name.as_mut_ptr().cast()) };
    if descriptor < 0 {
        return None;
    }
    name.pop();
    let removed = std::fs::remove_file(std::ffi::OsString::from_vec(name));
    // SAFETY: the call above opened the descriptor, which nothing else holds.
    let file = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(descriptor) };

    removed.ok().map(|()| Stream::of(file))
}

/// The names in the directory, `.` and `..` among them, in the order the system gives them.
fn entries(path: &[u8]) -> std::io::Result<Vec<Vec<u8>>> {
    let read = std::fs::read_dir(crate::file::local(path))?;
    let mut names = vec![b".".to_vec(), b"..".to_vec()];
    for entry in read {
        names.push(entry?.file_name().into_vec());
    }

    Ok(names)
}

/// PHP's `opendir`, or `None` where it returns false.
#[must_use]
pub fn opendir(path: &[u8], warn: &mut Warn<'_>) -> Option<Stream> {
    let opened = entries(path).and_then(|listed| Ok((File::open(crate::file::local(path))?, listed)));
    match opened {
        Ok((file, listed)) => Some(Stream { entries: listed.clone().into_iter(), listed, ..Stream::of(file) }),
        Err(error) => {
            let (path, why) = (String::from_utf8_lossy(path), crate::file::reason(&error));
            warn(&format!("opendir({path}): Failed to open directory: {why}"));

            None
        }
    }
}

/// PHP's `scandir`: the names sorted by their bytes, the other way where `order` is 1, and as the system gives them
/// where it is 2. `None` where it returns false.
#[must_use]
pub fn scandir(path: &[u8], order: i64, warn: &mut Warn<'_>) -> Option<Vec<Vec<u8>>> {
    match entries(path) {
        Ok(mut names) => {
            match order {
                0 => names.sort_unstable(),
                1 => names.sort_unstable_by(|one, two| two.cmp(one)),
                _ => {}
            }

            Some(names)
        }
        Err(error) => {
            let (shown, why) = (String::from_utf8_lossy(path), crate::file::reason(&error));
            warn(&format!("scandir({shown}): Failed to open directory: {why}"));
            warn(&format!("scandir(): (errno {}): {why}", error.raw_os_error().unwrap_or(0)));

            None
        }
    }
}

impl From<OwnedFd> for Stream {
    fn from(descriptor: OwnedFd) -> Self {
        Stream::of(File::from(descriptor))
    }
}

impl Stream {
    fn of(file: File) -> Self {
        let (entries, listed) = (Vec::new().into_iter(), Vec::new());

        Self { file, buffer: Vec::new(), at: 0, ended: false, echoed: false, entries, listed }
    }

    /// PHP's `fseek`, where `whence` is C's: whether the stream moved there.
    pub fn fseek(&mut self, offset: i64, whence: i64) -> bool {
        let to = match whence {
            1 => {
                let ahead = i64::try_from(self.buffer.len() - self.at).unwrap_or(0);

                offset.checked_sub(ahead).map(SeekFrom::Current)
            }
            2 => Some(SeekFrom::End(offset)),
            _ => u64::try_from(offset).ok().map(SeekFrom::Start),
        };
        let moved = to.is_some_and(|to| self.file.seek(to).is_ok());
        if moved {
            self.buffer.clear();
            self.at = 0;
            self.ended = false;
        }

        moved
    }

    /// PHP's `ftell`, or `None` where it returns false.
    pub fn ftell(&mut self) -> Option<i64> {
        let ahead = (self.buffer.len() - self.at) as u64;

        self.file.stream_position().ok().and_then(|at| i64::try_from(at.saturating_sub(ahead)).ok())
    }

    /// PHP's `fgetc`, or `None` where it returns false.
    pub fn fgetc(&mut self) -> Option<Vec<u8>> {
        let read = self.fread(1);

        (!read.is_empty()).then_some(read)
    }

    /// PHP's `ftruncate`, which keeps the place the stream is at.
    pub fn ftruncate(&mut self, size: u64) -> bool {
        self.file.set_len(size).is_ok()
    }

    /// PHP's `readdir`, or `None` once every name is given.
    pub fn readdir(&mut self) -> Option<Vec<u8>> {
        self.entries.next()
    }

    /// PHP's `rewinddir`.
    pub fn rewinddir(&mut self) {
        self.entries = self.listed.clone().into_iter();
    }

    /// Reads once into the buffer, and answers how many bytes came.
    fn fill(&mut self) -> usize {
        if self.at == self.buffer.len() {
            self.buffer.clear();
            self.at = 0;
        }
        let from = self.buffer.len();
        self.buffer.resize(from + CHUNK, 0);
        let read = loop {
            match self.file.read(&mut self.buffer[from..]) {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                read => break read,
            }
        };
        let count = *read.as_ref().unwrap_or(&0);
        self.buffer.truncate(from + count);
        // A pipe with nothing yet to give has not ended.
        self.ended = match read {
            Ok(count) => count == 0,
            Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
        };

        count
    }

    fn take(&mut self, length: usize) -> Vec<u8> {
        let end = self.at + length.min(self.buffer.len() - self.at);
        let taken = self.buffer[self.at..end].to_vec();
        self.at = end;

        taken
    }

    /// PHP's `fgets`: the next line with its `\n`, or `None` where it returns false.
    pub fn fgets(&mut self) -> Option<Vec<u8>> {
        let mut searched = 0;
        loop {
            if let Some(found) = memchr::memchr(b'\n', &self.buffer[self.at + searched..]) {
                return Some(self.take(searched + found + 1));
            }
            searched = self.buffer.len() - self.at;
            if self.fill() == 0 {
                return (searched > 0).then(|| self.take(searched));
            }
        }
    }

    /// PHP's `fread`: what is there, `length` bytes at most, `""` when nothing is.
    pub fn fread(&mut self, length: usize) -> Vec<u8> {
        if self.at == self.buffer.len() {
            self.fill();
        }

        self.take(length)
    }

    /// PHP's `stream_get_contents`: the rest of the stream.
    pub fn stream_get_contents(&mut self) -> Vec<u8> {
        let mut rest = self.take(usize::MAX);
        let read = self.file.read_to_end(&mut rest);
        self.ended = read.is_ok();

        rest
    }

    /// PHP's `fwrite`: the bytes written, or `None` where it returns false.
    pub fn fwrite(&mut self, bytes: &[u8]) -> Option<i64> {
        self.write(bytes).ok()
    }

    /// The bytes written, or why the system refused them.
    pub(crate) fn write(&mut self, bytes: &[u8]) -> std::io::Result<i64> {
        if self.echoed {
            // With standard output closed, the write below says what failed.
            let _ = std::io::stdout().flush();
        }
        // What was read ahead is not yet read, so the write goes where the program is.
        let ahead = self.buffer.len() - self.at;
        if ahead > 0 {
            let back = i64::try_from(ahead).unwrap_or(0);
            // A pipe has no place to go back to.
            if self.file.seek(SeekFrom::Current(-back)).is_ok() {
                self.buffer.clear();
                self.at = 0;
            }
        }
        loop {
            match self.file.write(bytes) {
                Ok(written) => return Ok(i64::try_from(written).unwrap_or(i64::MAX)),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Ok(0),
                Err(error) => return Err(error),
            }
        }
    }

    /// PHP's `feof`: whether a read has found the end, and every byte before it was taken.
    #[must_use]
    pub fn feof(&self) -> bool {
        self.ended && self.at == self.buffer.len()
    }

    /// PHP's `rewind`.
    pub fn rewind(&mut self) -> bool {
        self.buffer.clear();
        self.at = 0;
        self.ended = false;

        self.file.seek(SeekFrom::Start(0)).is_ok()
    }

    /// PHP's `fstat`, or `None` where it returns false.
    #[must_use]
    pub fn fstat(&self) -> Option<[(&'static [u8], i64); 13]> {
        self.file.metadata().ok().map(|found| crate::file::entries_of(&found))
    }

    /// PHP's `stream_isatty`.
    #[must_use]
    pub fn isatty(&self) -> bool {
        // SAFETY: the descriptor is the file's own.
        unsafe { libc::isatty(self.file.as_raw_fd()) == 1 }
    }

    /// The next `length` bytes, or fewer where the stream ends first.
    pub fn read_up_to(&mut self, length: usize) -> Vec<u8> {
        let mut read = Vec::new();
        while read.len() < length {
            let more = self.fread(length - read.len());
            if more.is_empty() {
                break;
            }
            read.extend_from_slice(&more);
        }

        read
    }

    /// Writes every byte, and answers how many, or `None` where the system refuses them.
    pub fn write_all(&mut self, bytes: &[u8]) -> Option<i64> {
        let mut written = 0;
        while written < bytes.len() {
            let count = usize::try_from(self.fwrite(&bytes[written..])?).ok()?;
            if count == 0 {
                break;
            }
            written += count;
        }

        i64::try_from(written).ok()
    }

    /// PHP's `flock` of C's `operation`: whether it locked, and whether another holds the lock.
    pub fn flock(&mut self, operation: libc::c_int) -> (bool, bool) {
        // SAFETY: the descriptor is the file's own.
        let locked = unsafe { libc::flock(self.file.as_raw_fd(), operation) } == 0;
        let held = !locked && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock;

        (locked, held)
    }

    /// PHP's `stream_set_blocking`.
    pub fn stream_set_blocking(&mut self, blocking: bool) -> bool {
        let descriptor = self.file.as_raw_fd();
        // SAFETY: the descriptor is the file's own.
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
        let flags = if blocking { flags & !libc::O_NONBLOCK } else { flags | libc::O_NONBLOCK };

        // SAFETY: as above.
        unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags) == 0 }
    }

    /// Another descriptor of the stream's file, for a program to write to.
    pub(crate) fn duplicate(&self) -> Option<File> {
        self.file.try_clone().ok()
    }
}
