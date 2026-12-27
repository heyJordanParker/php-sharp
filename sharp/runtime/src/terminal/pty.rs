//! A terminal the system gives, and the program that runs in it.

use std::ffi::CStr;
use std::ffi::CString;
use std::io;
use std::io::Error;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;

use crate::child::Setting;
use crate::child::c_text;
use crate::child::pointers;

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

/// Starts the program in a terminal of its own, and gives our end of the terminal with the program's id. The program
/// leads a session, and is given no other file this one has open.
pub(crate) fn start(start: &Start) -> io::Result<(OwnedFd, libc::pid_t)> {
    let Some(program) = start.command.first() else {
        return Err(Error::from(io::ErrorKind::InvalidInput));
    };
    let name = String::from_utf8_lossy(program).into_owned();
    if let Some(folder) = &start.setting.folder
        && !std::path::Path::new(std::ffi::OsStr::from_bytes(folder)).is_dir()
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

    let arguments: Vec<CString> = start.command.iter().map(|argument| c_text(argument)).collect();
    let arguments = pointers(&arguments);
    let lines: Option<Vec<CString>> =
        start.setting.environment.as_ref().map(|lines| lines.iter().map(|line| c_text(line)).collect());
    let lines = lines.as_deref().map(pointers);
    let folder = start.setting.folder.as_deref().map(c_text);
    let mut actions = std::mem::MaybeUninit::<libc::posix_spawn_file_actions_t>::zeroed();
    let actions = actions.as_mut_ptr();
    let mut attributes = std::mem::MaybeUninit::<libc::posix_spawnattr_t>::zeroed();
    let attributes = attributes.as_mut_ptr();
    #[cfg(not(target_vendor = "apple"))]
    let closed = inherited()?;
    // SAFETY: each is initialised before it is used, and destroyed once below.
    unsafe { libc::posix_spawn_file_actions_init(actions) };
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_init(attributes) };
    // The session is made before the file actions run, so the terminal they open first is its controlling one.
    // SAFETY: the actions are initialised, and keep their own copy of the path.
    unsafe { libc::posix_spawn_file_actions_addopen(actions, 0, path.as_ptr(), libc::O_RDWR, 0) };
    // SAFETY: the actions are initialised.
    unsafe { libc::posix_spawn_file_actions_adddup2(actions, 0, 1) };
    // SAFETY: as above.
    unsafe { libc::posix_spawn_file_actions_adddup2(actions, 0, 2) };
    #[cfg(not(target_vendor = "apple"))]
    for descriptor in closed {
        // SAFETY: the actions are initialised.
        unsafe { libc::posix_spawn_file_actions_addclose(actions, descriptor) };
    }
    if let Some(folder) = &folder {
        // SAFETY: the actions are initialised, and keep their own copy of the path.
        unsafe { crate::child::posix_spawn_file_actions_addchdir_np(actions, folder.as_ptr()) };
    }
    let mut none = std::mem::MaybeUninit::<libc::sigset_t>::zeroed();
    let mut defaults = std::mem::MaybeUninit::<libc::sigset_t>::zeroed();
    // SAFETY: the call writes the whole set.
    unsafe { libc::sigemptyset(none.as_mut_ptr()) };
    // SAFETY: as above.
    unsafe { libc::sigfillset(defaults.as_mut_ptr()) };
    // The program starts with no signal blocked or ignored, whatever this one does with them.
    // SAFETY: the attributes are initialised, and keep their own copy of the set.
    unsafe { libc::posix_spawnattr_setsigmask(attributes, none.as_ptr()) };
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_setsigdefault(attributes, defaults.as_ptr()) };
    #[cfg(target_vendor = "apple")]
    let cloexec = libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
    #[cfg(not(target_vendor = "apple"))]
    let cloexec = 0;
    let flags =
        SETSID | cloexec | libc::POSIX_SPAWN_SETSIGMASK as libc::c_int | libc::POSIX_SPAWN_SETSIGDEF as libc::c_int;
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_setflags(attributes, flags as libc::c_short) };
    let environment = match &lines {
        Some(lines) => lines.as_ptr(),
        // SAFETY: the C library keeps this program's environment, which nothing changes during the call.
        None => unsafe { crate::child::environ },
    };
    let mut pid = 0;
    // SAFETY: each list ends in a null, and every pointer outlives the call.
    let refused = unsafe {
        libc::posix_spawnp(&raw mut pid, c_text(program).as_ptr(), actions, attributes, arguments.as_ptr(), environment)
    };
    // SAFETY: both were initialised above.
    unsafe { libc::posix_spawn_file_actions_destroy(actions) };
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_destroy(attributes) };
    drop(held);
    if refused != 0 {
        return Err(named(&name, Error::from_raw_os_error(refused)));
    }

    Ok((master, pid))
}

/// `POSIX_SPAWN_SETSID`, which the `libc` crate doesn't name on every platform.
#[cfg(target_vendor = "apple")]
const SETSID: libc::c_int = 0x0400;
#[cfg(not(target_vendor = "apple"))]
const SETSID: libc::c_int = 0x80;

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
