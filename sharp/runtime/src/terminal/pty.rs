//! A terminal the system gives, and the program that runs in it.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::io;
use std::io::Error;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::Command;

use crate::child::Setting;

#[cfg(not(target_vendor = "apple"))]
use libc::ptsname_r;

// The `libc` crate names it for Linux, and not for macOS, which has it too.
#[cfg(target_vendor = "apple")]
unsafe extern "C" {
    fn ptsname_r(terminal: libc::c_int, path: *mut libc::c_char, length: libc::size_t) -> libc::c_int;
}

/// A program and its arguments, and what it is started with. `Setting::group` says nothing here: a program in a
/// terminal leads a session of its own.
#[derive(Debug, Default)]
pub struct Start {
    pub command: Vec<Vec<u8>>,
    pub setting: Setting,
}

/// The columns and rows of a terminal that no window shows yet.
pub const SIZE: (u16, u16) = (80, 24);

/// The longest path the system gives a terminal.
const PATH: usize = 128;

/// An error of the system's with what it was about.
pub(crate) fn named(what: &str, error: Error) -> Error {
    Error::new(error.kind(), format!("{what}: {error}"))
}

/// The answer of a call that gives a negative number when it refuses.
pub(crate) fn checked(answer: libc::c_int) -> io::Result<libc::c_int> {
    if answer < 0 { Err(Error::last_os_error()) } else { Ok(answer) }
}

/// Makes the descriptor one that no program this one starts is given, or one that each is.
pub(crate) fn close_on_exec(descriptor: RawFd, close: bool) -> io::Result<()> {
    let flags = if close { libc::FD_CLOEXEC } else { 0 };
    // SAFETY: the call takes a number and a flag.
    checked(unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags) }).map(|_| ())
}

/// Makes reads and writes of the descriptor answer at once.
pub(crate) fn nonblocking(descriptor: RawFd) -> io::Result<()> {
    // SAFETY: the call takes a number.
    let flags = checked(unsafe { libc::fcntl(descriptor, libc::F_GETFL) })?;
    // SAFETY: as above.
    checked(unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) }).map(|_| ())
}

/// Sets the size of the terminal, which the system tells the program with `SIGWINCH`.
pub(crate) fn resize(terminal: RawFd, columns: u16, rows: u16) -> io::Result<()> {
    let size = libc::winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 };
    // SAFETY: the call reads a `winsize` that lives through it.
    checked(unsafe { libc::ioctl(terminal, libc::TIOCSWINSZ, &raw const size) }).map(|_| ())
}

/// Each descriptor above the three standard ones that a program would be given.
pub(crate) fn inherited() -> io::Result<Vec<RawFd>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir("/dev/fd")? {
        let Some(descriptor) = entry?.file_name().to_str().and_then(|name| name.parse::<RawFd>().ok()) else {
            continue;
        };
        // SAFETY: the call takes a number, and refuses one that is closed.
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFD) };
        if descriptor > 2 && flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
            found.push(descriptor);
        }
    }

    Ok(found)
}

/// Opens a terminal, and gives our end of it with the path of the program's.
fn open() -> io::Result<(OwnedFd, CString)> {
    // SAFETY: the call takes flags.
    let master = checked(unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) })?;
    // SAFETY: the call gave a new descriptor, which nothing else holds.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    // SAFETY: the call takes the terminal's number.
    checked(unsafe { libc::grantpt(master.as_raw_fd()) })?;
    // SAFETY: as above.
    checked(unsafe { libc::unlockpt(master.as_raw_fd()) })?;
    let mut path: [libc::c_char; PATH] = [0; PATH];
    // SAFETY: the call writes at most the length it is given, and ends the path with a NUL.
    let refused = unsafe { ptsname_r(master.as_raw_fd(), path.as_mut_ptr(), path.len()) };
    if refused != 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: the call above ended the path with a NUL.
    let path = unsafe { CStr::from_ptr(path.as_ptr()) }.to_owned();

    Ok((master, path))
}

/// Makes the program, between `fork` and `exec`, the leader of a session whose terminal is its input, with no signal
/// ignored and no other file open.
fn lead(closed: &[RawFd]) -> io::Result<()> {
    // SAFETY: the call takes nothing.
    checked(unsafe { libc::setsid() })?;
    // macOS gives a session its terminal only when asked, and Linux accepts the same question.
    #[cfg(target_vendor = "apple")]
    let take = libc::c_ulong::from(libc::TIOCSCTTY);
    #[cfg(not(target_vendor = "apple"))]
    let take = libc::TIOCSCTTY;
    // SAFETY: the call takes the number of the input, which is the terminal's, and a flag.
    checked(unsafe { libc::ioctl(0, take, 0) })?;
    for signal in 1..32 {
        // `SIGKILL` and `SIGSTOP` refuse, and keep what they do.
        // SAFETY: the default installs no handler.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
    for &descriptor in closed {
        // SAFETY: the call takes a number.
        unsafe { libc::close(descriptor) };
    }

    Ok(())
}

/// Starts the program in a terminal of its own, and gives our end of the terminal with the program's id. The program
/// leads a session, and is given no other file this one has open.
pub(crate) fn start(start: &Start) -> io::Result<(OwnedFd, libc::pid_t)> {
    let Some(program) = start.command.first() else {
        return Err(Error::from(io::ErrorKind::InvalidInput));
    };
    let name = String::from_utf8_lossy(program).into_owned();
    if let Some(folder) = &start.setting.folder
        && !std::path::Path::new(OsStr::from_bytes(folder)).is_dir()
    {
        let folder = String::from_utf8_lossy(folder);

        return Err(Error::new(io::ErrorKind::NotFound, format!("{name}: there is no folder {folder}")));
    }
    let (master, path) = open()?;
    // macOS sizes a terminal only once the program's end of it is open, and the program reads the size as it starts.
    // SAFETY: the path ends in a NUL.
    let held = checked(unsafe { libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) })?;
    // SAFETY: the call gave a new descriptor, which nothing else holds.
    let held = unsafe { OwnedFd::from_raw_fd(held) };
    resize(held.as_raw_fd(), SIZE.0, SIZE.1)?;

    let mut command = Command::new(OsStr::from_bytes(program));
    command.args(start.command.iter().skip(1).map(|argument| OsStr::from_bytes(argument)));
    if let Some(lines) = &start.setting.environment {
        command.env_clear();
        for line in lines {
            if let Some(at) = line.iter().position(|byte| *byte == b'=') {
                let (name, value) = line.split_at(at);
                command.env(OsStr::from_bytes(name), OsStr::from_bytes(value.get(1..).unwrap_or_default()));
            }
        }
    }
    if let Some(folder) = &start.setting.folder {
        command.current_dir(OsStr::from_bytes(folder));
    }
    command.stdin(held.try_clone()?).stdout(held.try_clone()?).stderr(held);
    let closed = inherited()?;
    // SAFETY: the closure makes only calls that may run between `fork` and `exec`, and takes no lock or memory.
    unsafe { command.pre_exec(move || lead(&closed)) };
    // The handle is dropped: the caller waits for the program by its id.
    let child = command.spawn().map_err(|error| named(&name, error))?;
    let pid = libc::pid_t::try_from(child.id()).map_err(Error::other)?;

    Ok((master, pid))
}

/// A file that is readable once the child ends.
#[cfg(target_vendor = "apple")]
pub(crate) fn ending(child: libc::pid_t) -> io::Result<OwnedFd> {
    // SAFETY: the call takes nothing.
    let queue = checked(unsafe { libc::kqueue() })?;
    // SAFETY: the call gave a new descriptor, which nothing else holds.
    let queue = unsafe { OwnedFd::from_raw_fd(queue) };
    close_on_exec(queue.as_raw_fd(), true)?;
    let change = libc::kevent {
        ident: child as libc::uintptr_t,
        filter: libc::EVFILT_PROC,
        flags: libc::EV_ADD,
        fflags: libc::NOTE_EXIT,
        data: 0,
        udata: std::ptr::null_mut(),
    };
    // SAFETY: the call reads one change, and writes no event.
    let added =
        unsafe { libc::kevent(queue.as_raw_fd(), &raw const change, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
    checked(added)?;

    Ok(queue)
}

#[cfg(not(target_vendor = "apple"))]
pub(crate) fn ending(child: libc::pid_t) -> io::Result<OwnedFd> {
    // SAFETY: the call takes a child's id, which it holds until it is waited for, and no flags.
    let descriptor = unsafe { libc::syscall(libc::SYS_pidfd_open, child, 0) };
    let descriptor = checked(descriptor as libc::c_int)?;

    // SAFETY: the call gave a new descriptor, which nothing else holds.
    Ok(unsafe { OwnedFd::from_raw_fd(descriptor) })
}

/// Every process there is.
#[cfg(target_vendor = "apple")]
fn processes() -> Vec<libc::pid_t> {
    // SAFETY: with no room given, the call answers how many processes there are.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let mut found: Vec<libc::pid_t> = vec![0; usize::try_from(count).unwrap_or(0) + 64];
    let room = libc::c_int::try_from(std::mem::size_of_val(found.as_slice())).unwrap_or(libc::c_int::MAX);
    // SAFETY: the call writes at most the bytes it is given.
    let listed = unsafe { libc::proc_listallpids(found.as_mut_ptr().cast(), room) };
    found.truncate(usize::try_from(listed).unwrap_or(0));

    found
}

#[cfg(not(target_vendor = "apple"))]
fn processes() -> Vec<libc::pid_t> {
    let Ok(listed) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };

    listed.flatten().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect()
}

/// Sends `SIGKILL` to every process of the session the program leads.
pub(crate) fn kill_session(leader: libc::pid_t) {
    for process in processes() {
        // SAFETY: the call takes a process's number, and answers none for one that ended.
        if process > 1 && unsafe { libc::getsid(process) } == leader {
            // SAFETY: the call takes two numbers.
            unsafe { libc::kill(process, libc::SIGKILL) };
        }
    }
    // SAFETY: the call takes two numbers. The leader that ended holds its id until it is waited for.
    unsafe { libc::kill(leader, libc::SIGKILL) };
}
