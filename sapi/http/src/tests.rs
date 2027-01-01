//! `php-http test`, the first process of a `sharp test`: it starts the engine while `sharp` still builds, loads what
//! every test needs, and then only starts the processes that run tests, each a copy of itself, as Android's zygote starts
//! each app. A copy has the engine and that code from its start. The first process runs no test, so each copy starts as
//! clean as a new process does. It also ends every copy when `sharp` ends, however `sharp` ends.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::ffi::c_int;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::ptr::{null, null_mut};

/// What the first process tells of a copy that has just started, where the status of one that ended stands.
const RUNS: i32 = -1;

unsafe extern "C" {
    /// The engine's own part of a fork, in the copy.
    fn http_copied();
}

thread_local! {
    /// The socket to `sharp`, in the first process alone.
    static SHARP: RefCell<Option<OwnedFd>> = const { RefCell::new(None) };
    /// The pipe every copy takes its jobs from.
    static JOBS: Cell<RawFd> = const { Cell::new(-1) };
}

/// Takes the socket `sharp` passes as the standard input, which reads nothing from then on.
pub fn take_socket() -> Result<()> {
    // SAFETY: `fcntl` copies the descriptor to a new one, which nothing else owns.
    let socket = unsafe { owned(libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3)) }?;
    let nothing = std::fs::File::open("/dev/null")?;
    // SAFETY: both descriptors are open.
    checked(unsafe { libc::dup2(nothing.as_raw_fd(), 0) })?;
    SHARP.set(Some(socket));

    Ok(())
}

/// Waits until `sharp` has built the project. `false` when `sharp` ends instead.
pub fn wait_for_build() -> Result<bool> {
    SHARP.with_borrow(|socket| {
        let socket = socket.as_ref().ok_or(ErrorKind::NotConnected)?;
        let mut said = 0_u8;
        // Left to be read by `take_tests`, so a process that starts itself again finds it.
        // SAFETY: the byte is writable for the call.
        until_read(|| unsafe { libc::recv(socket.as_raw_fd(), (&raw mut said).cast(), 1, libc::MSG_PEEK) })
            .map(|read| read > 0)
    })
}

/// Starts this process again from its start, with the same arguments and the word of `sharp` still to be read.
pub fn start_again() -> Error {
    SHARP.with_borrow(|socket| {
        let Some(socket) = socket else {
            return Error::from(ErrorKind::NotConnected);
        };
        // SAFETY: both descriptors are open.
        if let Err(error) = checked(unsafe { libc::dup2(socket.as_raw_fd(), 0) }) {
            return error;
        }
        let program = match std::env::current_exe() {
            Ok(program) => program,
            Err(error) => return error,
        };

        std::os::unix::process::CommandExt::exec(std::process::Command::new(program).args(std::env::args_os().skip(1)))
    })
}

/// Takes what comes with the word that the project is built: the list of its tests, whose text this returns, and the
/// pipe of jobs.
pub fn take_tests() -> Result<Vec<u8>> {
    let take = || {
        let taken = SHARP.with_borrow(|socket| socket.as_ref().map(receive)).transpose()?.flatten();

        taken.ok_or_else(|| Error::from(ErrorKind::UnexpectedEof))
    };
    let mut tests = Vec::new();
    std::fs::File::from(take()?).read_to_end(&mut tests)?;
    JOBS.set(take()?.into_raw_fd());

    Ok(tests)
}

/// The sixteen bytes of the next job, or nothing once `sharp` closed the pipe. A job is whole, since every read of the
/// pipe is of one.
#[unsafe(no_mangle)]
extern "C" fn http_test_job(job: *mut u8) -> bool {
    // SAFETY: http_sapi.c passes sixteen bytes.
    until_read(|| unsafe { libc::read(JOBS.get(), job.cast(), 16) }).is_ok_and(|read| read == 16)
}

/// Starts each copy `sharp` asks for, with the pipe it sends as the copy's output, and tells `sharp` of each that starts
/// and ends. It returns in the copies alone.
#[unsafe(no_mangle)]
extern "C" fn http_copy_process() {
    let Some(socket) = SHARP.take() else {
        return;
    };
    let mut copies = BTreeSet::new();
    let Ok(waiting) = wait_for_children() else {
        // SAFETY: nothing of this process is left to end.
        unsafe { libc::_exit(1) };
    };
    loop {
        reap(&socket, &mut copies);
        let asked = match readable(&socket, &waiting)
            .and_then(|ready| if ready { receive(&socket) } else { Err(ErrorKind::Interrupted.into()) })
        {
            Ok(Some(output)) => output,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            // `sharp` ended, or needs no more copies.
            Ok(None) | Err(_) => {
                for copy in copies {
                    // SAFETY: `killpg` only sends a signal, to a group whose leader is not waited for yet.
                    unsafe { libc::killpg(copy, libc::SIGKILL) };
                }
                // SAFETY: as above.
                unsafe { libc::_exit(0) };
            }
        };
        // SAFETY: this process has one thread, and the copy goes on from here as that thread.
        match unsafe { libc::fork() } {
            0 => {
                drop(socket);
                // SAFETY: each call changes this process alone, and the descriptors are open.
                unsafe {
                    libc::setpgid(0, 0);
                    libc::signal(libc::SIGCHLD, libc::SIG_DFL);
                    libc::sigprocmask(libc::SIG_SETMASK, &raw const waiting, null_mut());
                    libc::dup2(asked.as_raw_fd(), 1);
                    libc::dup2(asked.as_raw_fd(), 2);
                    http_copied();
                }

                return;
            }
            copy if copy > 0 => {
                // The group exists once either process made it, so `sharp` can end it from now on.
                // SAFETY: `setpgid` only changes the copy's group.
                unsafe { libc::setpgid(copy, copy) };
                copies.insert(copy);
                tell(&socket, copy, RUNS);
            }
            _ => tell(&socket, -Error::last_os_error().raw_os_error().unwrap_or(libc::EAGAIN), RUNS),
        }
    }
}

/// Ends the group of each copy that ended, with what it started there, and tells `sharp` how it ended.
fn reap(socket: &OwnedFd, copies: &mut BTreeSet<i32>) {
    loop {
        // SAFETY: `siginfo_t` is plain data, which zeroes make valid.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: `waitid` only fills `info`, and `WNOWAIT` leaves the copy to be waited for, so its id still names it.
        let found =
            unsafe { libc::waitid(libc::P_ALL, 0, &raw mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
        // SAFETY: `waitid` filled `info`, whose process id stays 0 while every copy runs.
        let copy = unsafe { info.si_pid() };
        if found != 0 || copy == 0 {
            return;
        }
        let mut status = 0;
        // SAFETY: the copy ended and is not waited for yet, so its id names its group.
        unsafe {
            libc::killpg(copy, libc::SIGKILL);
            libc::waitpid(copy, &raw mut status, 0);
        }
        if copies.remove(&copy) {
            tell(socket, copy, status);
        }
    }
}

/// Tells `sharp` of a copy, in eight bytes: its id, or the negated error that kept it from starting, and its status.
fn tell(socket: &OwnedFd, copy: i32, status: i32) {
    let mut told = [0; 8];
    told[..4].copy_from_slice(&copy.to_ne_bytes());
    told[4..].copy_from_slice(&status.to_ne_bytes());
    // A `sharp` that ended hears nothing, which the next read of the socket finds.
    // SAFETY: the bytes live through the call.
    unsafe { libc::send(socket.as_raw_fd(), told.as_ptr().cast(), told.len(), NO_SIGNAL) };
}

#[cfg(target_os = "linux")]
const NO_SIGNAL: c_int = libc::MSG_NOSIGNAL;
#[cfg(not(target_os = "linux"))]
const NO_SIGNAL: c_int = 0;

/// Makes the end of a child interrupt `readable` alone, and returns the signals this process held back before.
fn wait_for_children() -> Result<libc::sigset_t> {
    extern "C" fn ended(_: c_int) {}
    // SAFETY: each struct is plain data, which zeroes make valid, and each call only reads and fills them.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        #[allow(clippy::fn_to_numeric_cast_any)]
        let handler = ended as extern "C" fn(c_int) as libc::sighandler_t;
        action.sa_sigaction = handler;
        checked(libc::sigaction(libc::SIGCHLD, &raw const action, null_mut()))?;
        let mut children: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut children);
        libc::sigaddset(&raw mut children, libc::SIGCHLD);
        let mut before: libc::sigset_t = std::mem::zeroed();
        checked(libc::sigprocmask(libc::SIG_BLOCK, &raw const children, &raw mut before))?;

        Ok(before)
    }
}

/// Waits until `socket` holds something to read, or fails with `Interrupted` once a child ended.
fn readable(socket: &OwnedFd, signals: &libc::sigset_t) -> Result<bool> {
    // SAFETY: the set is plain data, and the socket's number is far below its size: this process opened few files.
    unsafe {
        let mut set: libc::fd_set = std::mem::zeroed();
        libc::FD_ZERO(&raw mut set);
        libc::FD_SET(socket.as_raw_fd(), &raw mut set);
        let ready = libc::pselect(socket.as_raw_fd() + 1, &raw mut set, null_mut(), null_mut(), null(), signals);

        checked(ready).map(|ready| ready > 0)
    }
}

/// Takes one word of `sharp` with the descriptor it sent along, or nothing when `sharp` ended.
fn receive(socket: &OwnedFd) -> Result<Option<OwnedFd>> {
    let mut said = 0_u8;
    let mut buffer = [0_u64; 8];
    let mut bytes = libc::iovec { iov_base: (&raw mut said).cast(), iov_len: 1 };
    // SAFETY: the struct is plain data, which zeroes make valid.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &raw mut bytes;
    message.msg_iovlen = 1;
    message.msg_control = buffer.as_mut_ptr().cast();
    message.msg_controllen = std::mem::size_of_val(&buffer) as _;
    // SAFETY: `message` names buffers that live through the call, with their lengths.
    if until_read(|| unsafe { libc::recvmsg(socket.as_raw_fd(), &raw mut message, 0) })? == 0 {
        return Ok(None);
    }
    // SAFETY: the kernel filled `message`, whose first header is null or whole.
    let sent = unsafe {
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        if header.is_null() || (*header).cmsg_type != libc::SCM_RIGHTS {
            return Err(ErrorKind::InvalidData.into());
        }

        owned(libc::CMSG_DATA(header).cast::<RawFd>().read_unaligned())
    }?;
    // SAFETY: the descriptor is open. No program a test starts gets it.
    checked(unsafe { libc::fcntl(sent.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;

    Ok(Some(sent))
}

/// The result of `read`, called again each time a signal cut it short.
fn until_read(mut read: impl FnMut() -> isize) -> Result<usize> {
    loop {
        match usize::try_from(read()) {
            Ok(read) => return Ok(read),
            Err(_) => {
                let error = Error::last_os_error();
                if error.kind() != ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}

fn checked(result: c_int) -> Result<c_int> {
    if result < 0 { Err(Error::last_os_error()) } else { Ok(result) }
}

/// # Safety
///
/// Nothing else owns `descriptor`, when it is one.
unsafe fn owned(descriptor: RawFd) -> Result<OwnedFd> {
    // SAFETY: the caller's.
    checked(descriptor).map(|descriptor| unsafe { OwnedFd::from_raw_fd(descriptor) })
}
