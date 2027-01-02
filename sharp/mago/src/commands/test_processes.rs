//! The processes `sharp test` runs the tests in: a first one, which `php-http test` starts with the engine and what every
//! test needs, and a copy of it for each process that runs tests. An engine takes longer to start than most tests take
//! to run, so the first one starts beside the build, and its copies start with a running engine.

use std::io::PipeReader;
use std::io::PipeWriter;
use std::io::Read;
use std::io::Seek;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::fd::AsRawFd;
use std::os::fd::BorrowedFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::ExitStatus;
use std::time::Duration;

use mago_extension_api::CopiedGroup;
use mago_extension_api::ProcessGroup;

use crate::commands::restore::Install;
use crate::utils::write_by_rename;

/// The script that runs the listed `[Test]` methods, in the project's compiled folder, from where the engine finds the
/// project's extensions. A build keeps it, since a process may be starting on it meanwhile.
pub(crate) const RUNNER: &str = "tests.php";

const RUNNER_TEXT: &str = include_str!("tests.php");

/// The environment variable that asks the runner for each value of a failed check in full.
const TEST_DETAILED: &str = "SHARP_TEST_DETAILED";

/// The status the first process tells of a copy that has just started.
const RUNS: i32 = -1;

/// What the first process tells of a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Told {
    /// The copy asked for the longest ago started, with this id.
    Started(i32),
    /// The system started no process for the copy asked for the longest ago.
    Failed(i32),
    Ended(i32, ExitStatus),
}

/// The process every test process is a copy of. It ends with every copy once it is dropped.
pub(crate) struct FirstProcess {
    socket: Option<UnixStream>,
    /// What it told that holds no whole word yet.
    told: Vec<u8>,
    pub(crate) output: Output,
    group: ProcessGroup,
}

impl FirstProcess {
    /// Starts it for the project at `root`, which was built before. It waits for [`Self::go_on`] before it reads the
    /// build.
    pub(crate) fn start(install: &Install, root: &Path, detailed: bool) -> std::io::Result<Self> {
        let runner = root.join(".sharp").join(RUNNER);
        if !std::fs::read_to_string(&runner).is_ok_and(|current| current == RUNNER_TEXT) {
            // Another run of the project may be reading it.
            write_by_rename(&runner, RUNNER_TEXT.as_bytes())?;
        }
        let (socket, its) = UnixStream::pair()?;
        let (reader, writer) = std::io::pipe()?;
        let mut command = std::process::Command::new(&install.php_http);
        command
            .current_dir(root)
            .arg("test")
            .arg(runner)
            .arg("run")
            .stdin(OwnedFd::from(its))
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if detailed {
            command.env(TEST_DETAILED, "1");
        }
        no_sigpipe(&socket)?;
        let group = ProcessGroup::spawn(&mut command)?;

        Ok(Self { socket: Some(socket), told: Vec::new(), output: Output::of(reader), group })
    }

    /// Lets it read the build, which is written, and hands it the names of the tests to run, each as `Class::method`,
    /// and the pipe each copy takes its jobs from. The names go in a file without a path, in JSON, so no run reads
    /// another's and none is left when `sharp` ends.
    pub(crate) fn go_on(&self, tests: &[&str], jobs: &PipeReader) -> std::io::Result<()> {
        let mut list = file_without_a_path()?;
        list.write_all(serde_json::to_string(tests)?.as_bytes())?;
        list.rewind()?;
        self.send(list.as_fd())?;

        self.send(jobs.as_fd())
    }

    /// Asks it for a copy of itself, in a process group of its own, and returns the group and what the copy prints.
    pub(crate) fn copy(&self) -> std::io::Result<(CopiedGroup, Output)> {
        let (reader, writer): (PipeReader, PipeWriter) = std::io::pipe()?;
        let group = CopiedGroup::expected()?;
        self.send(writer.as_fd())?;

        Ok((group, Output::of(reader)))
    }

    /// Whether it still takes requests.
    pub(crate) fn runs(&self) -> bool {
        self.socket.is_some()
    }

    /// The descriptor that is readable once it told something.
    pub(crate) fn socket(&self) -> Option<RawFd> {
        self.socket.as_ref().map(AsRawFd::as_raw_fd)
    }

    /// Reads what it told, once there is something to read. It no longer [`Self::runs`] once it ended.
    pub(crate) fn hear(&mut self) -> Vec<Told> {
        let mut bytes = [0; 1024];
        let read = self.socket.as_ref().map_or(0, |mut socket| until_read(|| socket.read(&mut bytes)));
        if read == 0 {
            self.socket = None;
        }
        self.told.extend_from_slice(&bytes[..read]);
        let (words, rest) = self.told.as_chunks::<8>();
        let words = words.iter().map(|word| told(*word)).collect();
        self.told = rest.to_vec();

        words
    }

    /// Ends it at once. Its copies go on.
    pub(crate) fn end(&mut self) {
        // A process that already ended is read to its end either way.
        let _ = self.group.end();
    }

    /// Sends one byte with `descriptor`.
    fn send(&self, descriptor: BorrowedFd<'_>) -> std::io::Result<()> {
        let socket = self.socket.as_ref().ok_or(std::io::ErrorKind::NotConnected)?;
        let word = 1_u8;
        let mut buffer = [0_u64; 8];
        let mut bytes = libc::iovec { iov_base: (&raw const word).cast_mut().cast(), iov_len: 1 };
        // SAFETY: the struct is plain data, which zeroes make valid.
        let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
        message.msg_iov = &raw mut bytes;
        message.msg_iovlen = 1;
        message.msg_control = buffer.as_mut_ptr().cast();
        // SAFETY: the buffer has room for one header with one descriptor, and lives through the call.
        let sent = unsafe {
            message.msg_controllen = libc::CMSG_SPACE(size_of::<RawFd>() as u32) as _;
            let header = libc::CMSG_FIRSTHDR(&raw const message);
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            libc::CMSG_DATA(header).cast::<RawFd>().write_unaligned(descriptor.as_raw_fd());

            libc::sendmsg(socket.as_raw_fd(), &raw const message, NO_SIGNAL)
        };
        if sent == 1 { Ok(()) } else { Err(std::io::Error::last_os_error()) }
    }
}

/// What the eight bytes of a word of the first process say: a copy's id, or the negated error that kept it from
/// starting, and its status.
fn told(word: [u8; 8]) -> Told {
    let [a, b, c, d, e, f, g, h] = word;
    let (copy, status) = (i32::from_ne_bytes([a, b, c, d]), i32::from_ne_bytes([e, f, g, h]));
    match status {
        RUNS if copy > 0 => Told::Started(copy),
        RUNS => Told::Failed(-copy),
        status => Told::Ended(copy, ExitStatus::from_raw(status)),
    }
}

/// The pipe a process writes both its outputs to, read line by line.
#[derive(Default)]
pub(crate) struct Output {
    reader: Option<PipeReader>,
    /// What it printed since its last line break.
    line: Vec<u8>,
}

impl Output {
    fn of(reader: PipeReader) -> Self {
        Self { reader: Some(reader), line: Vec::new() }
    }

    /// The descriptor that is readable once there is more, or none once the pipe ended.
    pub(crate) fn pipe(&self) -> Option<RawFd> {
        self.reader.as_ref().map(AsRawFd::as_raw_fd)
    }

    /// Reads once, when there is something to read, and returns each whole line this completes. The last line needs no
    /// break.
    pub(crate) fn lines(&mut self) -> Vec<String> {
        let mut bytes = [0; 65_536];
        let read = self.reader.as_mut().map_or(0, |reader| until_read(|| reader.read(&mut bytes)));
        if read == 0 {
            self.reader = None;
            let last = std::mem::take(&mut self.line);

            return if last.is_empty() { Vec::new() } else { vec![String::from_utf8_lossy(&last).into_owned()] };
        }
        self.line.extend_from_slice(&bytes[..read]);
        let Some(end) = self.line.iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        let rest = self.line.split_off(end + 1);
        self.line.truncate(end);
        let whole = std::mem::replace(&mut self.line, rest);

        whole.split(|byte| *byte == b'\n').map(|line| String::from_utf8_lossy(line).into_owned()).collect()
    }
}

/// How many bytes `read` read, called again each time a signal cut it short. A pipe that can't be read has ended.
fn until_read(mut read: impl FnMut() -> std::io::Result<usize>) -> usize {
    loop {
        match read() {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            read => return read.unwrap_or(0),
        }
    }
}

/// A file no path leads to, which is gone once every process closed it. Linux keeps it in memory, since a file system may
/// make a new file wait for seconds while it writes the files of other programs.
fn file_without_a_path() -> std::io::Result<std::fs::File> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use std::os::fd::FromRawFd;

        // SAFETY: the name ends in a zero, and the descriptor is new and this file's own.
        unsafe {
            match libc::memfd_create(c"sharp-tests".as_ptr(), libc::MFD_CLOEXEC) {
                -1 => Err(std::io::Error::last_os_error()),
                file => Ok(std::fs::File::from_raw_fd(file)),
            }
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    tempfile::tempfile()
}

/// Waits at most `timeout` until one of `descriptors` can be read or ended, and returns whether each can.
pub(crate) fn readable(descriptors: &[RawFd], timeout: Duration) -> Vec<bool> {
    let mut polled: Vec<libc::pollfd> =
        descriptors.iter().map(|fd| libc::pollfd { fd: *fd, events: libc::POLLIN, revents: 0 }).collect();
    // A wait that rounds to less than a millisecond would look again at once.
    let milliseconds = i32::try_from(timeout.as_micros().div_ceil(1_000)).unwrap_or(i32::MAX);
    // SAFETY: `polled` lives through the call, with its length.
    let found = unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as libc::nfds_t, milliseconds) };

    polled.iter().map(|polled| found > 0 && polled.revents != 0).collect()
}

#[cfg(any(target_os = "linux", target_os = "android"))]
const NO_SIGNAL: libc::c_int = libc::MSG_NOSIGNAL;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const NO_SIGNAL: libc::c_int = 0;

/// Makes a write to `socket` fail once the first process ended, rather than end `sharp` with SIGPIPE. Linux takes that
/// with each write.
#[cfg_attr(not(target_vendor = "apple"), allow(clippy::unnecessary_wraps))]
fn no_sigpipe(socket: &UnixStream) -> std::io::Result<()> {
    #[cfg(target_vendor = "apple")]
    {
        let on: libc::c_int = 1;
        // SAFETY: the value lives through the call, with its size.
        let set = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_NOSIGPIPE,
                (&raw const on).cast(),
                size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        if set != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    #[cfg(not(target_vendor = "apple"))]
    let _ = socket;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_says_which_copy_started_failed_or_ended() {
        let word = |copy: i32, status: i32| {
            let mut word = [0; 8];
            word[..4].copy_from_slice(&copy.to_ne_bytes());
            word[4..].copy_from_slice(&status.to_ne_bytes());
            told(word)
        };

        assert_eq!(word(7, RUNS), Told::Started(7));
        assert_eq!(word(-libc::EAGAIN, RUNS), Told::Failed(libc::EAGAIN));
        assert_eq!(word(7, 3 << 8), Told::Ended(7, ExitStatus::from_raw(3 << 8)));
    }

    #[test]
    fn an_output_gives_each_line_once_it_is_whole_and_the_last_one_at_its_end() {
        let (reader, mut writer) = std::io::pipe().expect("a pipe should be made");
        let mut output = Output::of(reader);

        writer.write_all(b"one\ntw").expect("the pipe should take it");
        assert_eq!(output.lines(), ["one"]);
        writer.write_all(b"o\n\nthree").expect("the pipe should take it");
        assert_eq!(output.lines(), ["two", ""]);
        drop(writer);
        assert_eq!(output.lines(), ["three"]);
        assert_eq!(output.pipe(), None);
    }
}
