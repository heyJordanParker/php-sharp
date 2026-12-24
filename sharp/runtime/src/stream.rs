//! main/streams' plain files and pipes, as `fopen`, `tmpfile` and `proc_open` give them. PHP's `fclose` drops the
//! stream.

use std::fs::File;
use std::io::Read;
use std::io::Seek;
use std::io::SeekFrom;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;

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
}

/// PHP's `fopen` in mode `r`, or `None` where it returns false.
#[must_use]
pub fn fopen(path: &[u8]) -> Option<Stream> {
    File::open(std::ffi::OsStr::from_bytes(path)).ok().map(Stream::of)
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

impl From<OwnedFd> for Stream {
    fn from(descriptor: OwnedFd) -> Self {
        Stream::of(File::from(descriptor))
    }
}

impl Stream {
    fn of(file: File) -> Self {
        Self { file, buffer: Vec::new(), at: 0, ended: false }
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
        loop {
            match self.file.write(bytes) {
                Ok(written) => return i64::try_from(written).ok(),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return Some(0),
                Err(_) => return None,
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
