//! main/streams' plain files and pipes, as `fopen`, `tmpfile` and `proc_open` give them. PHP's `fclose` drops the
//! stream.

pub(crate) mod data;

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
use std::os::unix::fs::FileTypeExt;
use std::time::Duration;

use crate::Warn;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::resource::Resource;
use crate::value::Key;
use crate::value::Text;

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
    /// Whether the last read of a socket waited as long as it may.
    timed_out: bool,
    /// The context it was opened with, where one was given.
    pub(crate) context: Option<Resource>,
    /// The bytes one read asks for.
    chunk: usize,
    /// Whether it writes where `echo` does, so what `echo` holds goes first.
    echoed: bool,
    /// The names `opendir` read, and the next `readdir` gives, of a directory's stream.
    entries: std::vec::IntoIter<Vec<u8>>,
    listed: Vec<Vec<u8>>,
    opened: Opened,
}

/// How a stream was opened, which `stream_get_meta_data` tells.
#[derive(Debug)]
struct Opened {
    /// The wrapper's name, of a stream a path opened.
    wrapper: Option<&'static str>,
    kind: &'static str,
    mode: Vec<u8>,
    uri: Option<Vec<u8>>,
    /// What a `data:` address says of itself.
    told: Vec<(Vec<u8>, Mixed)>,
}

/// PHP's `fopen` of a local file or of one of the `php://` streams of a command line, or `None` where it returns false.
#[must_use]
pub fn fopen(path: &[u8], mode: &[u8], warn: &mut Warn<'_>) -> Option<Stream> {
    // PHP's `php://` wrapper takes any mode for a stream it holds in memory.
    if let Some(kind) = held_in_memory(path) {
        return held(path, kind, mode);
    }
    let said = |why: &str| format!("fopen({}): Failed to open stream: {why}", String::from_utf8_lossy(path));
    if let Some(data) = data::decoded(path) {
        return match data {
            Ok(data) => held_data(path, mode, data),
            Err(why) => {
                warn(&said(why));

                None
            }
        };
    }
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
        b"php://stdin" => standard(std::io::stdin().as_fd().try_clone_to_owned()),
        b"php://stdout" => standard(std::io::stdout().as_fd().try_clone_to_owned()),
        b"php://stderr" => standard(std::io::stderr().as_fd().try_clone_to_owned()),
        _ => options.open(crate::file::local(path)),
    };

    match opened {
        Ok(file) => {
            let echoed = matches!(path, b"php://stdout" | b"php://stderr");

            let wrapper = if path.starts_with(b"php://") { "PHP" } else { "plainfile" };
            let (kind, uri) = ("STDIO", Some(path.to_vec()));
            let opened = Opened { wrapper: Some(wrapper), kind, mode: mode.to_vec(), uri, told: Vec::new() };

            Some(Stream { echoed, opened, ..Stream::of(file) })
        }
        Err(error) => {
            warn(&said(&crate::file::reason(&error)));

            None
        }
    }
}

/// The kind of stream `php://memory` or `php://temp` names. PHP reads whatever follows `temp`, as it does
/// `/maxmemory:1024`.
fn held_in_memory(path: &[u8]) -> Option<&'static str> {
    let (scheme, name) = path.split_at_checked(6)?;
    if !scheme.eq_ignore_ascii_case(b"php://") {
        return None;
    }
    if name.eq_ignore_ascii_case(b"memory") {
        return Some("MEMORY");
    }

    name.get(..4).is_some_and(|name| name.eq_ignore_ascii_case(b"temp")).then_some("TEMP")
}

/// `php://memory` or `php://temp`, which a file that is gone once closed holds.
fn held(path: &[u8], kind: &'static str, mode: &[u8]) -> Option<Stream> {
    let mode: &[u8] = if mode.contains(&b'a') {
        b"a+b"
    } else if mode.contains(&b'w') || mode.contains(&b'+') {
        b"w+b"
    } else {
        b"rb"
    };
    let uri = Some(path.to_vec());
    let opened = Opened { wrapper: Some("PHP"), kind, mode: mode.to_vec(), uri, told: Vec::new() };

    tmpfile().map(|stream| Stream { opened, ..stream })
}

/// A `data:` address's bytes, held as `php://temp` holds what it is given, in the mode it was asked for.
fn held_data(path: &[u8], mode: &[u8], data: data::Data) -> Option<Stream> {
    let mut stream = tmpfile()?;
    stream.file.write_all(&data.bytes).and_then(|()| stream.file.rewind()).ok()?;
    let uri = Some(path.to_vec());
    stream.opened = Opened { wrapper: Some("RFC2397"), kind: "RFC2397", mode: mode.to_vec(), uri, told: data.told };

    Some(stream)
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
    let opened = Opened {
        wrapper: Some("plainfile"),
        kind: "STDIO",
        mode: b"r+b".to_vec(),
        uri: Some(name.clone()),
        told: Vec::new(),
    };
    let removed = std::fs::remove_file(std::ffi::OsString::from_vec(name));
    // SAFETY: the call above opened the descriptor, which nothing else holds.
    let file = unsafe { <File as std::os::fd::FromRawFd>::from_raw_fd(descriptor) };

    removed.ok().map(|()| Stream { opened, ..Stream::of(file) })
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

/// C's `select` over the descriptors to read, to write and of exceptions, which leaves in each those that are
/// ready. It waits for as long as it takes where no time is given.
///
/// # Errors
///
/// Fails where the system refuses, or a descriptor is past what `select` holds.
pub fn select(sets: &mut [Vec<std::os::fd::RawFd>; 3], wait: Option<(i64, i64)>) -> std::io::Result<i64> {
    let highest = sets.iter().flatten().copied().max().unwrap_or(0);
    if usize::try_from(highest).map_or(true, |highest| highest >= libc::FD_SETSIZE) {
        return Err(std::io::Error::from_raw_os_error(libc::EINVAL));
    }
    let mut held = sets.each_ref().map(|listed| {
        // SAFETY: a set of zeros is an empty one.
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        for &descriptor in listed {
            // SAFETY: the descriptor is below what the set holds.
            unsafe { libc::FD_SET(descriptor, &raw mut set) };
        }
        set
    });
    let mut time = wait.map(|(seconds, microseconds)| libc::timeval {
        tv_sec: seconds.saturating_add(microseconds.div_euclid(1_000_000)) as libc::time_t,
        tv_usec: microseconds.rem_euclid(1_000_000) as libc::suseconds_t,
    });
    let time = time.as_mut().map_or(std::ptr::null_mut(), std::ptr::from_mut);
    let [read, write, except] = &mut held;
    // SAFETY: each set and the time live through the call.
    let ready = unsafe { libc::select(highest + 1, read, write, except, time) };
    if ready < 0 {
        return Err(std::io::Error::last_os_error());
    }
    for (listed, set) in sets.iter_mut().zip(&held) {
        // SAFETY: the descriptor is below what the set holds.
        listed.retain(|&descriptor| unsafe { libc::FD_ISSET(descriptor, set) });
    }

    Ok(i64::from(ready))
}

/// PHP's `opendir`, or `None` where it returns false.
#[must_use]
pub fn opendir(path: &[u8], warn: &mut Warn<'_>) -> Option<Stream> {
    let opened = entries(path).and_then(|listed| Ok((File::open(crate::file::local(path))?, listed)));
    match opened {
        Ok((file, listed)) => {
            let opened =
                Opened { wrapper: Some("plainfile"), kind: "dir", mode: b"r".to_vec(), uri: None, told: Vec::new() };

            Some(Stream { entries: listed.clone().into_iter(), listed, opened, ..Stream::of(file) })
        }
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
        let mut stream = Stream::of(File::from(descriptor));
        if stream.flags() & libc::O_ACCMODE == libc::O_WRONLY {
            stream.opened.mode = b"w".to_vec();
        }

        stream
    }
}

impl Stream {
    fn of(file: File) -> Self {
        let (entries, listed) = (Vec::new().into_iter(), Vec::new());

        let opened = Opened { wrapper: None, kind: "STDIO", mode: b"r".to_vec(), uri: None, told: Vec::new() };

        Self {
            file,
            buffer: Vec::new(),
            at: 0,
            ended: false,
            timed_out: false,
            context: None,
            chunk: CHUNK,
            echoed: false,
            entries,
            listed,
            opened,
        }
    }

    /// A stream of a connected or listening socket, of the type PHP names it by.
    pub(crate) fn socket(socket: OwnedFd, kind: &'static str) -> Self {
        let mut stream = Stream::of(File::from(socket));
        stream.opened.kind = kind;
        stream.opened.mode = b"r+".to_vec();

        stream
    }

    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    pub(crate) fn kind(&self) -> &'static str {
        self.opened.kind
    }

    /// PHP's `stream_set_timeout`: whether the stream is a socket, whose reads and writes now wait `wait` at most.
    pub fn stream_set_timeout(&mut self, wait: Duration) -> bool {
        if !self.file.metadata().is_ok_and(|held| held.file_type().is_socket()) {
            return false;
        }
        let held = libc::timeval {
            tv_sec: wait.as_secs().try_into().unwrap_or(libc::time_t::MAX),
            tv_usec: wait.subsec_micros() as libc::suseconds_t,
        };
        let length = size_of::<libc::timeval>() as libc::socklen_t;

        [libc::SO_RCVTIMEO, libc::SO_SNDTIMEO].into_iter().all(|option| {
            let value = (&raw const held).cast();
            // SAFETY: the value is a `timeval` of the length given.
            unsafe { libc::setsockopt(self.file.as_raw_fd(), libc::SOL_SOCKET, option, value, length) == 0 }
        })
    }

    /// Whether the last read waited as long as it may and read nothing.
    #[must_use]
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    /// Sends the bytes over a socket, as urgent ones where asked, and answers how many went.
    #[must_use]
    pub fn send(&self, data: &[u8], urgent: bool) -> Option<usize> {
        let flags = if urgent { libc::MSG_OOB } else { 0 };
        // SAFETY: the call reads the bytes of the length given.
        let sent = unsafe { libc::send(self.file.as_raw_fd(), data.as_ptr().cast(), data.len(), flags) };

        usize::try_from(sent).ok()
    }

    /// Ends one or both directions of a socket.
    #[must_use]
    pub fn shutdown(&self, how: libc::c_int) -> bool {
        // SAFETY: the descriptor is the file's own.
        unsafe { libc::shutdown(self.file.as_raw_fd(), how) == 0 }
    }

    fn flags(&self) -> libc::c_int {
        // SAFETY: the descriptor is the file's own.
        unsafe { libc::fcntl(self.file.as_raw_fd(), libc::F_GETFL) }
    }

    /// PHP's `stream_get_meta_data`.
    #[must_use]
    pub fn stream_get_meta_data(&self) -> Array {
        let mut told = Array::new();
        let text = |text: &[u8]| Mixed::text(text);
        for (name, value) in &self.opened.told {
            told.insert(Key::Text(Text::new(name.clone())), value.clone());
        }
        let mut tell = |name: &str, value: Mixed| told.insert(Key::Text(Text::new(name.as_bytes().to_vec())), value);
        // PHP's temporary stream says these of itself, and nothing else does.
        if !matches!(self.opened.kind, "TEMP" | "RFC2397") {
            tell("timed_out", Mixed::Bool(self.timed_out));
            tell("blocked", Mixed::Bool(self.flags() & libc::O_NONBLOCK == 0));
            tell("eof", Mixed::Bool(self.feof()));
        }
        if let Some(wrapper) = self.opened.wrapper {
            tell("wrapper_type", text(wrapper.as_bytes()));
        }
        tell("stream_type", text(self.opened.kind.as_bytes()));
        tell("mode", text(&self.opened.mode));
        tell("unread_bytes", Mixed::Int((self.buffer.len() - self.at) as i64));
        let seekable = self.file.metadata().is_ok_and(|found| {
            let kind = found.file_type();

            !(kind.is_fifo() || kind.is_socket() || kind.is_char_device())
        });
        tell("seekable", Mixed::Bool(seekable));
        if let Some(uri) = &self.opened.uri {
            tell("uri", text(uri));
        }

        told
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
        self.buffer.resize(from + self.chunk, 0);
        let read = loop {
            match self.file.read(&mut self.buffer[from..]) {
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                read => break read,
            }
        };
        let count = *read.as_ref().unwrap_or(&0);
        self.timed_out = self.opened.kind.ends_with("socket/ssl") || self.opened.kind == "unix_socket";
        self.timed_out &= read.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::WouldBlock);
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

    /// PHP's `fgets` of a length: the next line, `most` bytes of it at most.
    pub fn line(&mut self, most: usize) -> Option<Vec<u8>> {
        let mut searched = 0;
        loop {
            let held = &self.buffer[self.at + searched..];
            if let Some(found) = memchr::memchr(b'\n', held) {
                return Some(self.take(most.min(searched + found + 1)));
            }
            searched = self.buffer.len() - self.at;
            if searched >= most || self.fill() == 0 {
                return (searched > 0).then(|| self.take(most.min(searched)));
            }
        }
    }

    /// PHP's `stream_set_chunk_size`: sets the bytes one read asks for, and answers the ones it asked for before.
    pub fn stream_set_chunk_size(&mut self, size: usize) -> usize {
        // A read's room is taken before it reads, so a huge size is cut to what one read gives.
        std::mem::replace(&mut self.chunk, size.min(1 << 24))
    }

    /// PHP's `stream_get_line`: what comes before the next `ending`, which is taken too, or `most` bytes where none
    /// stands in them. Nothing at the end of the stream.
    pub fn stream_get_line(&mut self, most: usize, ending: &[u8]) -> Option<Vec<u8>> {
        loop {
            let held = &self.buffer[self.at..];
            let searched = &held[..most.min(held.len())];
            if !ending.is_empty()
                && let Some(found) = memchr::memmem::find(searched, ending)
            {
                let line = self.take(found);
                self.at += ending.len();

                return Some(line);
            }
            if held.len() >= most || self.fill() == 0 {
                let rest = self.take(most);

                return (!rest.is_empty()).then_some(rest);
            }
        }
    }

    /// PHP's `fread`: what is there, `length` bytes at most, `""` when nothing is.
    pub fn fread(&mut self, length: usize) -> Vec<u8> {
        if self.at == self.buffer.len() {
            self.fill();
        }
        let mut read = self.take(length);
        // PHP reads on in a file until it has the length asked, and gives what a pipe has.
        if read.len() < length && self.file.metadata().is_ok_and(|held| held.is_file()) {
            while read.len() < length && self.fill() > 0 {
                read.extend(self.take(length - read.len()));
            }
        }

        read
    }

    /// PHP's `stream_get_contents`: the rest of the stream.
    pub fn stream_get_contents(&mut self) -> Vec<u8> {
        let mut rest = self.take(usize::MAX);
        let read = self.file.read_to_end(&mut rest);
        self.ended = read.is_ok();

        rest
    }

    /// Whether the mode it was opened with writes.
    pub(crate) fn writes(&self) -> bool {
        !self.opened.mode.starts_with(b"r") || self.opened.mode.contains(&b'+')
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
        let flags = self.flags();
        let flags = if blocking { flags & !libc::O_NONBLOCK } else { flags | libc::O_NONBLOCK };

        // SAFETY: the descriptor is the file's own.
        unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags) == 0 }
    }

    /// The descriptor `stream_select` watches.
    pub(crate) fn descriptor(&self) -> std::os::fd::RawFd {
        self.file.as_raw_fd()
    }

    /// Whether bytes it has read wait to be taken.
    pub(crate) fn buffered(&self) -> bool {
        self.at < self.buffer.len()
    }

    /// Another descriptor of the stream's file, for a program to write to.
    pub(crate) fn duplicate(&self) -> Option<File> {
        self.file.try_clone().ok()
    }
}
