//! ext/standard's `proc_open`, for a program given as a list of arguments, with pipes to its input and from its output.

use std::ffi::OsStr;
use std::io::Write;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;

use crate::Warn;
use crate::stream::Stream;

/// A program `proc_open` started.
#[derive(Debug)]
pub struct Child {
    child: std::process::Child,
}

/// What `proc_open` gives: the program, the pipe to its input and the pipe from its output.
#[derive(Debug)]
pub struct Opened {
    pub child: Child,
    pub input: Stream,
    pub output: Stream,
}

/// What PHP's `proc_get_status` answers of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub pid: i64,
    pub running: bool,
    /// -1 while it runs, and for a program a signal ended.
    pub exitcode: i64,
}

/// PHP's `shell_exec`: what the command writes to standard output, or none with a warning.
///
/// `/bin/sh` runs it, and it reads the program's standard input and writes to its standard error.
pub fn shell_exec(command: &[u8], warn: &mut Warn<'_>) -> Option<Vec<u8>> {
    shell("shell_exec", command, warn).map(|ran| ran.output)
}

/// What a command `/bin/sh` ran left: what it wrote to standard output, and its exit code.
#[derive(Debug)]
pub struct Ran {
    pub output: Vec<u8>,
    pub code: i64,
}

/// Runs `command` as `function` does, or answers none once it has warned that the shell didn't start.
pub fn shell(function: &str, command: &[u8], warn: &mut Warn<'_>) -> Option<Ran> {
    // What the command writes to standard error goes after what `echo` wrote. With standard output closed, there is
    // nothing to tell it.
    let _ = std::io::stdout().flush();
    let shell = Command::new("/bin/sh")
        .arg("-c")
        .arg(OsStr::from_bytes(command))
        .stdin(Stdio::inherit())
        .stderr(Stdio::inherit())
        .output();

    let Ok(output) = shell else {
        warn(&format!("{function}(): Unable to execute '{}'", String::from_utf8_lossy(command)));

        return None;
    };

    Some(Ran { code: code(output.status), output: output.stdout })
}

/// PHP's `proc_open` of `command`, its standard error written to `errors`, with `create_process_group` as `group`.
///
/// Returns `None`, with PHP's warning, where the program can't start.
#[must_use]
pub fn proc_open(command: &[&[u8]], errors: &Stream, group: bool, warn: &mut Warn<'_>) -> Option<Opened> {
    // As PHP does, a program that writes to a closed pipe gets an error, and not a signal.
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    let (program, arguments) = command.split_first()?;
    let mut spawned = Command::new(OsStr::from_bytes(program));
    spawned
        .args(arguments.iter().map(|argument| OsStr::from_bytes(argument)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::from(errors.duplicate()?));
    if group {
        spawned.process_group(0);
    }
    let mut child = match spawned.spawn() {
        Ok(child) => child,
        Err(error) => {
            warn(&format!("proc_open(): posix_spawn() failed: {error}"));
            return None;
        }
    };
    let input = Stream::from(OwnedFd::from(child.stdin.take()?));
    let output = Stream::from(OwnedFd::from(child.stdout.take()?));

    Some(Opened { child: Child { child }, input, output })
}

fn code(status: ExitStatus) -> i64 {
    status.code().map_or(-1, i64::from)
}

impl Child {
    /// PHP's `proc_get_status`.
    pub fn proc_get_status(&mut self) -> Status {
        let pid = i64::from(self.child.id());
        match self.child.try_wait() {
            Ok(None) => Status { pid, running: true, exitcode: -1 },
            Ok(Some(status)) => Status { pid, running: false, exitcode: code(status) },
            Err(_) => Status { pid, running: false, exitcode: -1 },
        }
    }

    /// PHP's `proc_terminate`.
    pub fn proc_terminate(&mut self, signal: i64) -> bool {
        // A program already waited for no longer owns its id.
        matches!(self.child.try_wait(), Ok(None)) && crate::process::posix_kill(i64::from(self.child.id()), signal)
    }

    /// PHP's `proc_close`: waits for the program, and answers its exit code.
    pub fn proc_close(mut self) -> i64 {
        self.child.wait().map_or(-1, code)
    }
}
