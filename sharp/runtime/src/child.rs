//! ext/standard's `proc_open`, and the commands `shell_exec`, `exec`, `system` and `passthru` run.

use std::ffi::CStr;
use std::ffi::CString;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Error;
use std::io::Write;
use std::os::fd::AsFd;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;

use crate::Warn;
use crate::stream::Stream;

unsafe extern "C" {
    /// The `libc` crate names it for Linux, and not for macOS, which has it too.
    pub(crate) fn posix_spawn_file_actions_addchdir_np(
        actions: *mut libc::posix_spawn_file_actions_t,
        path: *const libc::c_char,
    ) -> libc::c_int;
    pub(crate) static environ: *const *mut libc::c_char;
}

/// What `proc_open` runs: a line `/bin/sh` reads, or a program and its arguments.
#[derive(Debug)]
pub enum Program {
    Line(Vec<u8>),
    Listed(Vec<Vec<u8>>),
}

/// What a descriptor of the program is to be.
#[derive(Debug)]
pub enum Descriptor {
    /// A pipe the program reads, where `read` is set, or writes.
    Pipe {
        read: bool,
    },
    File(File),
    Null,
    /// Whatever the descriptor of another number is.
    Redirect(i64),
}

/// A program `proc_open` started.
#[derive(Debug)]
pub struct Process {
    pid: libc::pid_t,
    command: Vec<u8>,
    /// The wait status it ended with, which the system gives once.
    ended: Option<libc::c_int>,
}

/// The program, and this program's end of each pipe under its number.
#[derive(Debug)]
pub struct Opened {
    pub process: Process,
    pub pipes: Vec<(i64, Stream)>,
}

/// What `proc_get_status` answers of a program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub command: Vec<u8>,
    pub pid: i64,
    pub cached: bool,
    pub running: bool,
    pub signaled: bool,
    pub stopped: bool,
    pub exitcode: i64,
    pub termsig: i64,
    pub stopsig: i64,
}

/// What the program is started with, beside its descriptors.
#[derive(Debug, Default)]
pub struct Setting {
    pub folder: Option<Vec<u8>>,
    /// `name=value` lines, or this program's own where none are given.
    pub environment: Option<Vec<Vec<u8>>>,
    /// Whether it leads a process group of its own.
    pub group: bool,
}

/// C reads a text up to its first NUL.
pub(crate) fn c_text(text: &[u8]) -> CString {
    CString::new(text.split(|&byte| byte == 0).next().unwrap_or_default()).unwrap_or_default()
}

/// The pointers C takes a list of texts as, which a null one ends.
pub(crate) fn pointers(texts: &[CString]) -> Vec<*mut libc::c_char> {
    let listed = texts.iter().map(|text| text.as_ptr().cast_mut());

    listed.chain(std::iter::once(std::ptr::null_mut())).collect()
}

/// A copy of the descriptor at `least` or above, which the program's own numbers can't cover, closed in the program.
fn above(descriptor: &impl AsRawFd, least: libc::c_int) -> std::io::Result<OwnedFd> {
    // SAFETY: the call copies a descriptor this program holds.
    let copy = unsafe { libc::fcntl(descriptor.as_raw_fd(), libc::F_DUPFD_CLOEXEC, least) };
    if copy < 0 {
        return Err(Error::last_os_error());
    }

    // SAFETY: the call gave a new descriptor, which nothing else holds.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

/// Why the system refused, as C's `strerror` says it.
fn reason(number: libc::c_int) -> String {
    // SAFETY: the call answers a text of the system's for any number.
    let text = unsafe { libc::strerror(number) };
    // SAFETY: the text ends in a NUL.
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

/// Each descriptor the program is given, under its number.
type Given = Vec<(libc::c_int, OwnedFd)>;

/// The descriptors to give the program, each under its number, and this program's end of each pipe.
fn prepared(descriptors: Vec<(i64, Descriptor)>, warn: &mut Warn<'_>) -> Option<(Given, Vec<(i64, Stream)>)> {
    let highest = descriptors.iter().map(|&(number, _)| number).max().unwrap_or(0);
    let least = libc::c_int::try_from(highest).ok()?.saturating_add(3).max(3);
    let mut given: Vec<(libc::c_int, OwnedFd)> = Vec::new();
    let mut pipes = Vec::new();
    for (number, descriptor) in descriptors {
        let target = libc::c_int::try_from(number).ok()?;
        let end = match descriptor {
            Descriptor::Pipe { read } => std::io::pipe().and_then(|(reader, writer)| {
                let (theirs, ours) = if read {
                    (OwnedFd::from(reader), OwnedFd::from(writer))
                } else {
                    (OwnedFd::from(writer), OwnedFd::from(reader))
                };
                pipes.push((number, Stream::from(ours)));
                above(&theirs, least)
            }),
            Descriptor::File(file) => above(&file, least),
            Descriptor::Null => std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/null")
                .and_then(|null| above(&null, least)),
            Descriptor::Redirect(from) => {
                let held = given.iter().find(|&&(held, _)| i64::from(held) == from);
                match (held, from) {
                    (Some((_, held)), _) => above(held, least),
                    (None, 0) => above(&std::io::stdin().as_fd(), least),
                    (None, 1) => above(&std::io::stdout().as_fd(), least),
                    (None, 2) => above(&std::io::stderr().as_fd(), least),
                    (None, _) => {
                        warn(&format!("proc_open(): Redirection target {from} not found"));
                        return None;
                    }
                }
            }
        };
        match end {
            Ok(end) => given.push((target, end)),
            Err(error) => {
                warn(&format!("proc_open(): Unable to create pipe {}", reason(error.raw_os_error().unwrap_or(0))));
                return None;
            }
        }
    }

    Some((given, pipes))
}

/// PHP's `proc_open`, or `None` once it has warned why the program didn't start.
#[must_use]
pub fn proc_open(
    program: &Program,
    descriptors: Vec<(i64, Descriptor)>,
    setting: &Setting,
    warn: &mut Warn<'_>,
) -> Option<Opened> {
    // As PHP does, a program that writes to a closed pipe gets an error, and not a signal.
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    // What the program writes goes after what `echo` wrote.
    let _ = std::io::stdout().flush();
    let (given, pipes) = prepared(descriptors, warn)?;
    let (file, arguments, command) = match program {
        Program::Line(line) => {
            (c"/bin/sh".to_owned(), vec![c"sh".to_owned(), c"-c".to_owned(), c_text(line)], line.clone())
        }
        Program::Listed(listed) => {
            let arguments: Vec<CString> = listed.iter().map(|argument| c_text(argument)).collect();
            let first = listed.first()?;

            (c_text(first), arguments, first.clone())
        }
    };
    let pid = spawn(program, &file, &pointers(&arguments), &given, setting);
    drop(given);

    match pid {
        Ok(pid) => Some(Opened { process: Process { pid, command, ended: None }, pipes }),
        Err(number) => {
            warn(&format!("proc_open(): posix_spawn() failed: {}", reason(number)));
            None
        }
    }
}

fn spawn(
    program: &Program,
    file: &CStr,
    arguments: &[*mut libc::c_char],
    given: &[(libc::c_int, OwnedFd)],
    setting: &Setting,
) -> Result<libc::pid_t, libc::c_int> {
    let lines: Option<Vec<CString>> =
        setting.environment.as_ref().map(|lines| lines.iter().map(|line| c_text(line)).collect());
    let lines = lines.as_deref().map(pointers);
    let folder = setting.folder.as_deref().map(c_text);
    let mut actions = std::mem::MaybeUninit::<libc::posix_spawn_file_actions_t>::zeroed();
    let actions = actions.as_mut_ptr();
    let mut attributes = std::mem::MaybeUninit::<libc::posix_spawnattr_t>::zeroed();
    let attributes = attributes.as_mut_ptr();
    // SAFETY: each is initialised before it is used, and destroyed once below.
    unsafe { libc::posix_spawn_file_actions_init(actions) };
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_init(attributes) };
    for (target, end) in given {
        // SAFETY: the actions are initialised, and the descriptor is held until the program has started.
        unsafe { libc::posix_spawn_file_actions_adddup2(actions, end.as_raw_fd(), *target) };
    }
    if let Some(folder) = &folder {
        // SAFETY: the actions are initialised, and keep their own copy of the path.
        unsafe { posix_spawn_file_actions_addchdir_np(actions, folder.as_ptr()) };
    }
    if setting.group {
        // SAFETY: the attributes are initialised.
        unsafe { libc::posix_spawnattr_setflags(attributes, libc::POSIX_SPAWN_SETPGROUP as libc::c_short) };
        // SAFETY: as above.
        unsafe { libc::posix_spawnattr_setpgroup(attributes, 0) };
    }
    let environment = match &lines {
        Some(lines) => lines.as_ptr(),
        // SAFETY: the C library keeps this program's environment, which nothing changes during the call.
        None => unsafe { environ },
    };
    let mut pid = 0;
    let start = match program {
        Program::Line(_) => libc::posix_spawn,
        Program::Listed(_) => libc::posix_spawnp,
    };
    // SAFETY: each list ends in a null, and every pointer outlives the call.
    let refused = unsafe { start(&raw mut pid, file.as_ptr(), actions, attributes, arguments.as_ptr(), environment) };
    // SAFETY: both were initialised above.
    unsafe { libc::posix_spawn_file_actions_destroy(actions) };
    // SAFETY: as above.
    unsafe { libc::posix_spawnattr_destroy(attributes) };

    if refused == 0 { Ok(pid) } else { Err(refused) }
}

impl Process {
    /// waitpid_cached: the program's wait status, where it has one to give. The last one is kept.
    fn wait(&mut self, options: libc::c_int) -> Result<Option<libc::c_int>, ()> {
        if let Some(ended) = self.ended {
            return Ok(Some(ended));
        }
        let mut status = 0;
        let found = loop {
            // SAFETY: the call writes the status of this program's child.
            let found = unsafe { libc::waitpid(self.pid, &raw mut status, options) };
            if found >= 0 || Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
                break found;
            }
        };
        if found < 0 {
            return Err(());
        }
        if found != self.pid {
            return Ok(None);
        }
        if ExitStatus::from_raw(status).code().is_some() {
            self.ended = Some(status);
        }

        Ok(Some(status))
    }

    /// PHP's `proc_get_status`.
    pub fn proc_get_status(&mut self) -> Status {
        let waited = self.wait(libc::WNOHANG | libc::WUNTRACED);
        let found = waited.ok().flatten().map(ExitStatus::from_raw);
        let number = |found: Option<i32>| found.map_or(0, i64::from);
        let code = found.and_then(|found| found.code());
        let signal = found.and_then(|found| found.signal());
        let stop = found.and_then(|found| found.stopped_signal());

        Status {
            command: self.command.clone(),
            pid: i64::from(self.pid),
            cached: self.ended.is_some(),
            running: waited.is_ok() && code.is_none() && signal.is_none(),
            signaled: signal.is_some(),
            stopped: stop.is_some(),
            exitcode: code.map_or(-1, i64::from),
            termsig: number(signal),
            stopsig: number(stop),
        }
    }

    /// PHP's `proc_terminate`.
    pub fn proc_terminate(&mut self, signal: i64) -> bool {
        // A program already waited for no longer owns its id.
        self.ended.is_none() && crate::process::posix_kill(i64::from(self.pid), signal)
    }

    /// PHP's `proc_close`, once its pipes are closed: waits for the program, and answers its exit code.
    #[expect(clippy::must_use_candidate, reason = "a program closes a process without asking its code")]
    pub fn proc_close(mut self) -> i64 {
        match self.wait(0) {
            Ok(Some(status)) => i64::from(ExitStatus::from_raw(status).code().unwrap_or(status)),
            _ => -1,
        }
    }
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

    Some(Ran { code: output.status.code().map_or(-1, i64::from), output: output.stdout })
}
