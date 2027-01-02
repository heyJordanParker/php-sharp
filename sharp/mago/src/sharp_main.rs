//! The `sharp` command: `main` alone, over the library, so cargo compiles the library's code beside its dependencies'
//! and links the binary at the end (#1225).

use std::io::Write;
use std::process::ExitCode;
use std::time::Instant;

use tracing::Level;
use tracing::enabled;
use tracing::trace;

/// Restores the default SIGPIPE behavior so output piped into `head` or `less` exits quietly.
///
/// Rust ignores SIGPIPE by default, turning writes to a closed pipe into EPIPE errors that make
/// `println!` panic. Restoring the default lets standard Unix pipe behavior terminate the process.
#[cfg(unix)]
fn reset_sigpipe() {
    // SAFETY: Resetting SIGPIPE to default (SIG_DFL) is safe.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

/// Windows has no SIGPIPE.
#[cfg(not(unix))]
fn reset_sigpipe() {}

/// Entry point for the Mago CLI application.
///
/// This function initializes the heap profiler (if enabled), runs the main application logic,
/// and handles any errors by logging them and returning an appropriate exit code.
///
/// # Exit Codes
///
/// - `0` ([`ExitCode::SUCCESS`]): Command completed successfully with no issues found
/// - `1` ([`ExitCode::FAILURE`]): Issues were found at or above the minimum fail level
/// - `2` ([`mago::EXIT_CODE_ERROR`]): Tool error occurred (configuration, parsing, I/O, etc.)
///
/// # Error Handling
///
/// All errors are logged using the [`tracing`] framework with full error context before
/// exiting with exit code 2.
pub fn main() -> ExitCode {
    // SAFETY: no other thread exists yet, so nothing reads the environment while it changes. The engine linked into
    // mago runs its hosts in this process, so they see the compile they run inside, as every process mago starts does.
    unsafe { std::env::set_var("SHARP_COMPILING", "1") };
    // Captured before anything else so the elapsed counter spans the whole
    // process lifetime. The logger isn't initialized yet, so the eventual
    // trace event is emitted from inside `run` once tracing is wired up;
    // telemetry in this function only matters when `MAGO_LOG=trace`.
    let main_start = Instant::now();
    reset_sigpipe();
    #[cfg(target_os = "linux")]
    handoff::start();

    #[cfg(feature = "dhat-heap")]
    let _profiler = dhat::Profiler::new_heap();

    let code = mago::run_sharp(main_start).unwrap_or_else(|error| {
        tracing::error!("{}", error);
        tracing::trace!("Exiting with error code due to: {:#?}", error);

        ExitCode::from(mago::EXIT_CODE_ERROR)
    });

    // Note: this trace event may not actually emit because destructors of the
    // tracing subscriber run at process exit. It's still useful when the
    // subscriber is configured to flush eagerly.
    if enabled!(Level::TRACE) {
        trace!("total process time: {:?}", main_start.elapsed());
    }

    end(code)
}

/// Ends the process with `code`, and leaves its memory and its threads to the system. The exit handlers of the engine and
/// of the compiler free what the system takes back anyway, which takes about a tenth of a small build's time.
fn end(code: ExitCode) -> ExitCode {
    #[cfg(unix)]
    {
        let statuses = [(ExitCode::SUCCESS, 0), (ExitCode::FAILURE, 1)];
        let status = statuses.into_iter().find(|(known, _)| *known == code).map(|(_, status)| status);
        let has_work = cfg!(feature = "dhat-heap") || mago_engine::frees_at_exit();
        if let Some(status) = status.filter(|_| !has_work)
            && std::io::stdout().flush().is_ok()
        {
            // SAFETY: the C streams take their last bytes first, and the process ends with nothing of it read again.
            unsafe {
                libc::fflush(std::ptr::null_mut());
                #[cfg(target_os = "linux")]
                handoff::tell(status as u8);
                libc::_exit(status);
            }
        }
    }

    code
}

/// A build or a run of the tests works in a child of the process its caller waits for, as the linkers mold and wild link,
/// and that process ends as soon as the child says how it ended. The caller never waits while the system takes back the
/// memory and the threads of a compiler, which takes longer than an edit's analysis.
#[cfg(target_os = "linux")]
mod handoff {
    use std::ffi::OsString;
    use std::sync::atomic::AtomicI32;
    use std::sync::atomic::Ordering;

    /// The pipe the process that waits reads, or -1 in a process no other waits for.
    static WAITED: AtomicI32 = AtomicI32::new(-1);

    /// The child that does the work, in the process that waits for it.
    static CHILD: AtomicI32 = AtomicI32::new(0);

    /// The options before the command whose value is the argument after them.
    const WITH_VALUE: [&str; 4] = ["--workspace", "--php-version", "--threads", "--colors"];

    /// The command the process was started with: its first argument that is no option.
    fn command() -> Option<OsString> {
        let mut arguments = std::env::args_os().skip(1);
        loop {
            let argument = arguments.next()?;
            if WITH_VALUE.iter().any(|option| argument == *option) {
                arguments.next();
            } else if !argument.as_encoded_bytes().starts_with(b"-") {
                return Some(argument);
            }
        }
    }

    /// Starts the child where the command is one a person waits for after each edit. The caller's process never returns
    /// from it. The process goes on as it is where the system starts no child.
    pub(super) fn start() {
        let is_waited_for = command().is_some_and(|command| command == "build" || command == "test");
        let mut pipe = [0; 2];
        // SAFETY: no other thread exists yet, so the child holds all of the process, and each call takes what the one
        // before it gave.
        unsafe {
            if !is_waited_for || libc::pipe2(pipe.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
                return;
            }
            let [reads, writes] = pipe;
            let caller = libc::getpid();
            match libc::fork() {
                -1 => {
                    libc::close(reads);
                    libc::close(writes);
                }
                0 => {
                    libc::close(reads);
                    // A signal that ends the process the caller knows ends the work too.
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    if libc::getppid() != caller {
                        libc::_exit(1);
                    }
                    WAITED.store(writes, Ordering::Relaxed);
                }
                child => {
                    libc::close(writes);
                    CHILD.store(child, Ordering::Relaxed);
                    pass_signals_on();
                    wait(reads, child)
                }
            }
        }
    }

    /// Has each signal that asks the process to end reach the child, which ends what it started, and then the process
    /// ends as the child does.
    unsafe fn pass_signals_on() {
        // SAFETY: each action is whole, and the handler makes one call, which a handler may make.
        unsafe {
            for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
                let mut action: libc::sigaction = std::mem::zeroed();
                libc::sigaction(signal, std::ptr::null(), &raw mut action);
                if action.sa_sigaction == libc::SIG_IGN {
                    continue;
                }
                let handler: extern "C" fn(i32, *mut libc::siginfo_t, *mut libc::c_void) = pass_on;
                action.sa_sigaction = handler as libc::sighandler_t;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_RESTART;
                libc::sigaction(signal, &raw const action, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn pass_on(signal: i32, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
        // SAFETY: the system gives the handler its information, and the child is this process's own, not waited for yet.
        unsafe {
            // A terminal sends its own to each process of the group, so the child has that one.
            if (*info).si_code <= 0 {
                libc::kill(CHILD.load(Ordering::Relaxed), signal);
            }
        }
    }

    /// Ends the process as the child says it ended, or as it did when it ends without a word.
    unsafe fn wait(reads: i32, child: i32) -> ! {
        let mut status = 0_u8;
        // SAFETY: the pipe and the child are this process's own, and `status` takes the one byte.
        unsafe {
            loop {
                match libc::read(reads, (&raw mut status).cast(), 1) {
                    1 => libc::_exit(status.into()),
                    -1 if *libc::__errno_location() == libc::EINTR => {}
                    _ => break,
                }
            }
            let mut ended = 0;
            while libc::waitpid(child, &raw mut ended, 0) == -1 && *libc::__errno_location() == libc::EINTR {}
            if libc::WIFSIGNALED(ended) {
                // The child left the one core dump there is to read.
                let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
                libc::setrlimit(libc::RLIMIT_CORE, &raw const none);
                libc::signal(libc::WTERMSIG(ended), libc::SIG_DFL);
                libc::raise(libc::WTERMSIG(ended));
            }
            libc::_exit(libc::WEXITSTATUS(ended))
        }
    }

    /// Lets go of the terminal, so a program that reads the output sees its end, and says the process ended with `status`.
    pub(super) fn tell(status: u8) {
        let waited = WAITED.load(Ordering::Relaxed);
        if waited == -1 {
            return;
        }
        // SAFETY: nothing of the process reads or writes after this, and the path ends in a zero.
        unsafe {
            let nowhere = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
            for stream in 0..3 {
                libc::dup2(nowhere, stream);
            }
            libc::write(waited, (&raw const status).cast(), 1);
        }
    }
}
