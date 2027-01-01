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
                libc::_exit(status);
            }
        }
    }

    code
}
