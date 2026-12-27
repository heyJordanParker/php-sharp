//! The signals a program catches: what `pcntl_signal` installs, and what `pcntl_signal_dispatch` takes.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use crate::process::SIGNALS;

/// What the process does when a signal arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Default,
    Ignore,
    /// Keeps it until [`take`] takes it.
    Catch,
}

/// A signal that arrived, with what the system says of it.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Caught {
    pub signal: i64,
    pub error: i64,
    pub code: i64,
    /// Of `SIGCHLD`, `SIGUSR1`, `SIGUSR2` and the real time signals.
    pub process: i64,
    pub user: i64,
    /// Of `SIGCHLD`.
    pub status: i64,
}

/// As many as PHP keeps: one of each signal.
const KEPT: usize = SIGNALS as usize;

static QUEUE: [[AtomicI64; 6]; KEPT] = [const { [const { AtomicI64::new(0) }; 6] }; KEPT];
static ARRIVED: AtomicUsize = AtomicUsize::new(0);
static TAKEN: AtomicUsize = AtomicUsize::new(0);
/// Whether a signal was caught since the program started, so a take that finds none costs one read.
static CAUGHT: AtomicBool = AtomicBool::new(false);

/// Keeps a signal. It runs as the signal's handler, so it only stores.
extern "C" fn keep(signal: libc::c_int, told: *mut libc::siginfo_t, _: *mut libc::c_void) {
    let arrived = ARRIVED.load(Ordering::Relaxed);
    if arrived.wrapping_sub(TAKEN.load(Ordering::Acquire)) >= KEPT {
        return;
    }
    // SAFETY: the system gives a handler that asks for it what it says of the signal.
    let Some(told) = (unsafe { told.as_ref() }) else {
        return;
    };
    let sent = signal == libc::SIGUSR1 || signal == libc::SIGUSR2 || signal >= 32;
    let child = signal == libc::SIGCHLD;
    let (process, user) = if sent || child {
        // SAFETY: these signals say who sent them.
        let process = unsafe { told.si_pid() };
        // SAFETY: as above.
        let user = unsafe { told.si_uid() };

        (i64::from(process), i64::from(user))
    } else {
        (0, 0)
    };
    let status = if child {
        // SAFETY: a `SIGCHLD` says how its child ended.
        i64::from(unsafe { told.si_status() })
    } else {
        0
    };
    let fields = [i64::from(signal), i64::from(told.si_errno), i64::from(told.si_code), process, user, status];
    if let Some(slot) = QUEUE.get(arrived % KEPT) {
        for (held, field) in slot.iter().zip(fields) {
            held.store(field, Ordering::Relaxed);
        }
    }
    ARRIVED.store(arrived.wrapping_add(1), Ordering::Release);
    CAUGHT.store(true, Ordering::Release);
}

/// The oldest signal caught and not yet taken.
#[must_use]
pub fn take() -> Option<Caught> {
    if !CAUGHT.load(Ordering::Acquire) {
        return None;
    }
    let taken = TAKEN.load(Ordering::Relaxed);
    if taken == ARRIVED.load(Ordering::Acquire) {
        return None;
    }
    let [signal, error, code, process, user, status] =
        QUEUE.get(taken % KEPT)?.each_ref().map(|held| held.load(Ordering::Relaxed));
    TAKEN.store(taken.wrapping_add(1), Ordering::Release);

    Some(Caught { signal, error, code, process, user, status })
}

/// Sets what the process does when `signal` arrives. A system call the signal stops starts again under `restart`.
///
/// # Errors
///
/// Returns why the system refuses the signal.
pub fn handle(signal: i32, action: Action, restart: bool) -> std::io::Result<()> {
    let mut held = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: a zeroed `sigaction` is valid.
    let set = unsafe { held.assume_init_mut() };
    let restarts = if restart { libc::SA_RESTART } else { 0 };
    let (handler, flags) = match action {
        Action::Default => (libc::SIG_DFL, restarts),
        Action::Ignore => (libc::SIG_IGN, restarts),
        Action::Catch => {
            let keep: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) = keep;

            (keep as *const () as libc::sighandler_t, restarts | libc::SA_SIGINFO)
        }
    };
    set.sa_sigaction = handler;
    set.sa_flags = flags;
    // SAFETY: the set is the action's own. No signal stops the handler.
    unsafe { libc::sigfillset(&raw mut set.sa_mask) };
    // SAFETY: the action is whole, and the handler only stores.
    if unsafe { libc::sigaction(signal, set, std::ptr::null_mut()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}

/// PHP's `posix_kill`: sends the signal to the process.
#[must_use]
pub fn kill(process: i32, signal: i32) -> bool {
    // SAFETY: the call takes two numbers.
    unsafe { libc::kill(process, signal) == 0 }
}
