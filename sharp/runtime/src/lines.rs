//! Gathers the lines that a program writes one right after another, and sends many of them on at once.
//!
//! A program that prints a table or a log asks the kernel to take each line, which takes longer than all it does to make
//! the line. So once lines follow each other without a pause, they are kept, and a thread of their own sends on what
//! there is every millisecond. Where the program pauses, its next line is sent on at once again. Nobody waits for a line
//! longer than that, and a program that ends, however it does, sends on all it wrote first.

use std::mem::MaybeUninit;
use std::ptr::null;
use std::ptr::null_mut;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

/// How many lines a program writes before it is asked how fast they come.
const FIRST: u32 = 16;

/// How many have to follow each other fast before they are kept.
const FOLLOWING: u32 = 32;

/// The most nanoseconds that a program does something else between two such lines.
const PAUSE: i64 = 50_000;

/// The nanoseconds between two times that the thread sends on what there is.
const TURN: libc::c_long = 1_000_000;

/// How many turns with no line end the gathering.
const QUIET: u32 = 3;

/// How many bytes are sent on with no wait for the thread.
const MANY: usize = 32 * 1024;

struct Kept {
    bytes: Vec<u8>,
    /// Whether lines are kept now, which the thread sends on.
    gathers: bool,
    /// Whether the thread is there.
    started: bool,
    /// Whether standard output took no more of what the thread sent on.
    closed: bool,
    written: u32,
    following: u32,
    /// When the last line was written, or 0 where nobody asked.
    last: i64,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    bytes: Vec::new(),
    gathers: false,
    started: false,
    closed: false,
    written: 0,
    following: 0,
    last: 0,
});

/// Held while bytes go to standard output, so those of two threads follow each other.
static OUTPUT: Mutex<()> = Mutex::new(());

/// Sends on what `echo` wrote, once a program of PHP runs one.
static ECHOED: Mutex<Option<fn()>> = Mutex::new(None);

/// Tells the thread that lines are kept again.
static GATHERS: Condvar = Condvar::new();

/// Standard output takes no more, as where the program that reads it has ended.
#[derive(Debug)]
pub(crate) struct Closed;

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes a whole line to standard output, at once or together with those that follow it.
pub(crate) fn write(line: &[u8]) -> Result<(), Closed> {
    let mut kept = kept();
    if kept.gathers {
        kept.bytes.extend_from_slice(line);

        return if kept.bytes.len() >= MANY || kept.closed { kept.send() } else { Ok(()) };
    }
    if kept.written < FIRST {
        kept.written += 1;

        return send(line);
    }
    let is_fast = now() - kept.last < PAUSE;
    kept.following = if is_fast { kept.following + 1 } else { 0 };
    send(line)?;
    kept.last = now();
    if kept.following >= FOLLOWING && (kept.started || start()) {
        kept.started = true;
        kept.gathers = true;
        kept.following = 0;
        GATHERS.notify_one();
    }

    Ok(())
}

/// Sends on the lines that are kept, where there are any, so what is written next comes after them.
pub(crate) fn send_kept() -> Result<(), Closed> {
    let mut kept = kept();

    if kept.gathers { kept.send() } else { Ok(()) }
}

/// Sends on all that was written to standard output.
pub(crate) fn send_all() -> Result<(), Closed> {
    kept().send()
}

/// Has `flush` send on what `echo` wrote, where a line comes after it.
pub(crate) fn after_echo(flush: fn()) {
    *ECHOED.lock().unwrap_or_else(PoisonError::into_inner) = Some(flush);
}

/// The nanoseconds since some time that stays the same. The standard library's clock and its sleep bring code along that
/// says why each fails.
fn now() -> i64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the time is this function's own.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) };

    time.tv_sec * 1_000_000_000 + time.tv_nsec
}

fn send(bytes: &[u8]) -> Result<(), Closed> {
    let echoed = *ECHOED.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(flush) = echoed {
        flush();
    }
    let _output = OUTPUT.lock().unwrap_or_else(PoisonError::into_inner);

    put(bytes)
}

/// Has the kernel take all of the bytes.
fn put(bytes: &[u8]) -> Result<(), Closed> {
    let mut left = bytes;
    while !left.is_empty() {
        // SAFETY: the bytes are there to read.
        let taken = unsafe { libc::write(libc::STDOUT_FILENO, left.as_ptr().cast(), left.len()) };
        if let Ok(taken) = usize::try_from(taken) {
            left = &left[taken..];
            continue;
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EINTR) => {}
            // A program that was started with no standard output writes to nobody.
            Some(libc::EBADF) => return Ok(()),
            _ => return Err(Closed),
        }
    }

    Ok(())
}

impl Kept {
    /// Sends on the lines that are kept, after what the thread still sends.
    fn send(&mut self) -> Result<(), Closed> {
        let sent = send(&self.bytes);
        self.bytes.clear();

        if self.closed { Err(Closed) } else { sent }
    }
}

/// Starts the thread, and says whether it runs.
fn start() -> bool {
    /// More than the thread and what the kernel keeps on it take.
    const STACK: usize = 64 * 1024;
    let mut every = MaybeUninit::<libc::sigset_t>::uninit();
    let mut before = MaybeUninit::<libc::sigset_t>::uninit();
    // The thread takes no signal, so each one comes to a thread of the program, as before.
    // SAFETY: this writes the set.
    unsafe { libc::sigfillset(every.as_mut_ptr()) };
    // SAFETY: the one set is written, and this writes the other.
    unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, every.as_ptr(), before.as_mut_ptr()) };
    let started = starts(STACK);
    // SAFETY: the set is what the call above wrote.
    unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, before.as_ptr(), null_mut()) };
    if started {
        // SAFETY: the function stays for as long as the process.
        unsafe { libc::atexit(ends) };
        catch_faults();
    }

    started
}

/// Starts the thread with a stack of so many bytes, and says whether it runs. The standard library's own way takes more
/// code than all of this, and nearly every program writes a line.
fn starts(stack: usize) -> bool {
    let (mut held, mut thread) =
        (MaybeUninit::<libc::pthread_attr_t>::uninit(), MaybeUninit::<libc::pthread_t>::uninit());
    let attributes = held.as_mut_ptr();
    // SAFETY: this writes the attributes.
    if unsafe { libc::pthread_attr_init(attributes) } != 0 {
        return false;
    }
    // SAFETY: the attributes are written.
    unsafe { libc::pthread_attr_setstacksize(attributes, stack) };
    // SAFETY: as above.
    unsafe { libc::pthread_attr_setdetachstate(attributes, libc::PTHREAD_CREATE_DETACHED) };
    // SAFETY: as above, and the function takes nothing.
    let fails = unsafe { libc::pthread_create(thread.as_mut_ptr(), attributes, turns, null_mut()) };
    // SAFETY: the attributes are written, and nothing reads them after this.
    unsafe { libc::pthread_attr_destroy(attributes) };

    fails == 0
}

/// What the thread does: it sends on what there is each turn, and waits while no line is kept.
#[expect(clippy::infinite_loop, reason = "the thread is there for as long as the process")]
extern "C" fn turns(_: *mut libc::c_void) -> *mut libc::c_void {
    let (mut taken, mut quiet) = (Vec::new(), 0);
    loop {
        // SAFETY: the time is there to read, and nobody asks how much of it was left.
        unsafe { libc::nanosleep(&libc::timespec { tv_sec: 0, tv_nsec: TURN }, null_mut()) };
        let mut kept = kept();
        if kept.bytes.is_empty() {
            quiet += 1;
            if quiet >= QUIET {
                kept.gathers = false;
                drop(GATHERS.wait_while(kept, |kept| !kept.gathers).unwrap_or_else(PoisonError::into_inner));
                quiet = 0;
            }
            continue;
        }
        quiet = 0;
        std::mem::swap(&mut kept.bytes, &mut taken);
        // The program goes on while the kernel takes the lines. What it sends on itself waits for this hold.
        let output = OUTPUT.lock().unwrap_or_else(PoisonError::into_inner);
        drop(kept);
        let sent = put(&taken);
        drop(output);
        taken.clear();
        if sent.is_err() {
            self::kept().closed = true;
        }
    }
}

/// Sends on what is kept as the process exits, whichever part of it asked for that. A line that another thread writes
/// meanwhile is sent on at once.
extern "C" fn ends() {
    let mut kept = kept();
    drop(kept.send());
    kept.gathers = false;
}

/// Has a fault that ends the process, such as a stack that is too deep, send on what is kept first.
fn catch_faults() {
    /// More than a processor saves of itself for a handler, and than the handler takes.
    const STACK: usize = 32 * 1024;
    let (access, kind) = (libc::PROT_READ | libc::PROT_WRITE, libc::MAP_PRIVATE | libc::MAP_ANON);
    // SAFETY: the memory is new.
    let stack = unsafe { libc::mmap(null_mut(), STACK, access, kind, -1, 0) };
    if stack == libc::MAP_FAILED {
        return;
    }
    // SAFETY: the memory is the handler's alone for as long as the process runs.
    unsafe { libc::sigaltstack(&libc::stack_t { ss_sp: stack, ss_flags: 0, ss_size: STACK }, null_mut()) };
    for signal in [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT] {
        let mut held = MaybeUninit::<libc::sigaction>::zeroed();
        // SAFETY: a zeroed `sigaction` is valid.
        let action = unsafe { held.assume_init_mut() };
        // SAFETY: this only reads what the signal does now.
        let read = unsafe { libc::sigaction(signal, null(), action) };
        // What the program does for the signal stays.
        if read != 0 || action.sa_sigaction != libc::SIG_DFL {
            continue;
        }
        action.sa_sigaction = faults as extern "C" fn(libc::c_int) as *const () as libc::sighandler_t;
        action.sa_flags = libc::SA_ONSTACK | libc::SA_RESETHAND;
        // SAFETY: the action is whole.
        unsafe { libc::sigaction(signal, action, null_mut()) };
    }
}

/// The signal does what it does by default once this returns and what raised it runs again.
extern "C" fn faults(_: libc::c_int) {
    // What another thread holds now is being sent on.
    if let Ok(kept) = KEPT.try_lock() {
        // SAFETY: the bytes are there to read.
        unsafe { libc::write(libc::STDOUT_FILENO, kept.bytes.as_ptr().cast(), kept.bytes.len()) };
    }
}
