//! The programs a native program runs, the body of `Sharp.System.SystemProcess` and `Sharp.System.ChildProcess`: each
//! runs from an argument list, so no shell reads it. One that shares no stream with this program leads a process group
//! of its own. One that does stays in this program's group, so it reads the person's terminal.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::Read;
use std::io::Seek;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::process::Child;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicI64;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use crate::clock::hrtime;
use crate::console;
use crate::mixed::Mixed;
use crate::names::Words;
use crate::resource::Resource;
use crate::value::List;
use crate::value::Slot;
use crate::value::Text;
use crate::waits::sharp_wait_over;

/// What a wait past its timeout gives in place of an exit code.
const TIMED_OUT: i64 = i64::MIN;

/// How often a paused call looks whether what it waits for has happened.
const TURN: i64 = 1_000_000;

/// How a run of `Process.run` ended.
enum Ended {
    Exited { code: i64, output: Vec<u8>, errors: Vec<u8> },
    TimedOut,
    NotStarted,
    NoFolder,
}

/// Where one of a program's streams goes, numbered as `Stdio` is passed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stream {
    Piped,
    Inherit,
    Discard,
}

impl Stream {
    fn of(number: i64) -> Self {
        match number {
            1 => Self::Inherit,
            2 => Self::Discard,
            _ => Self::Piped,
        }
    }

    fn stdio(self) -> Stdio {
        match self {
            Self::Piped => Stdio::piped(),
            Self::Inherit => Stdio::inherit(),
            Self::Discard => Stdio::null(),
        }
    }
}

enum Run {
    Running(JoinHandle<Ended>),
    Over(Ended),
}

/// A program `Process.start` started.
pub(crate) struct Started {
    child: Child,
    input: Option<ChildStdin>,
    /// Its standard output until that ends.
    output: Option<ChildStdout>,
    /// What was read of its standard output and not yet given.
    received: Vec<u8>,
    /// The file its error output goes to, where that is piped, so a program that writes a lot there never waits for a
    /// reader.
    errors: Option<File>,
    /// Whether it leads a process group of its own.
    group: bool,
    code: Option<i64>,
}

static NUMBERS: AtomicI64 = AtomicI64::new(1);
static RUNS: Mutex<BTreeMap<i64, Run>> = Mutex::new(BTreeMap::new());
/// A bit for each signal that arrived since a wait for it began.
static ARRIVED: AtomicU64 = AtomicU64::new(0);

fn locked<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The command for the program, in `directory` where one is given. Each change is `name=value`, which sets a variable,
/// or a name, which removes it.
fn command(program: &[u8], arguments: &List<Text>, directory: &[u8], changes: &List<Text>) -> Command {
    let mut command = Command::new(OsStr::from_bytes(program));
    command.args(arguments.iter().map(|argument| OsStr::from_bytes(argument)));
    if !directory.is_empty() {
        command.current_dir(OsStr::from_bytes(directory));
    }
    for change in changes.iter() {
        match change.iter().position(|byte| *byte == b'=') {
            Some(at) => {
                let (name, value) = change.split_at(at);
                command.env(OsStr::from_bytes(name), OsStr::from_bytes(value.get(1..).unwrap_or_default()));
            }
            None => {
                command.env_remove(OsStr::from_bytes(change));
            }
        }
    }

    command
}

fn lacks_folder(directory: &[u8]) -> bool {
    !directory.is_empty() && !std::path::Path::new(OsStr::from_bytes(directory)).is_dir()
}

/// The exit code of a program, -1 for one a signal ended.
fn code_of(status: std::process::ExitStatus) -> i64 {
    status.code().map_or(-1, i64::from)
}

/// Signals the whole process group `child` leads, so no program it started is left, or `child` alone where it leads
/// none.
fn end(child: &Child, group: bool, signal: i32) {
    if let Ok(id) = i32::try_from(child.id()) {
        // SAFETY: the call only sends a signal to the program, or to the group it leads.
        unsafe { libc::kill(if group { -id } else { id }, signal) };
    }
}

/// Ignores Ctrl+C and Ctrl+\\ while a program uses the person's terminal, as `sh` does, and gives what to restore.
fn ignore_interrupts() -> [libc::sighandler_t; 2] {
    // SAFETY: ignoring a signal installs no handler.
    [libc::SIGINT, libc::SIGQUIT].map(|signal| unsafe { libc::signal(signal, libc::SIG_IGN) })
}

fn restore_interrupts(before: [libc::sighandler_t; 2]) {
    for (signal, handler) in [libc::SIGINT, libc::SIGQUIT].into_iter().zip(before) {
        // SAFETY: the handler is the one `signal` gave.
        unsafe { libc::signal(signal, handler) };
    }
}

fn reader(pipe: Option<impl Read + Send + 'static>) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            // What was read before an error is what the program wrote.
            drop(pipe.read_to_end(&mut bytes));
        }

        bytes
    })
}

fn run_to_end(mut child: Child, group: bool, timeout: Option<Duration>) -> Ended {
    let output = reader(child.stdout.take());
    let errors = reader(child.stderr.take());
    let deadline = timeout.and_then(|limit| Instant::now().checked_add(limit));
    let code = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break Some(code_of(status));
        }
        if deadline.is_some_and(|end| Instant::now() > end) {
            end(&child, group, libc::SIGTERM);
            drop(child.wait());
            break None;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let output = output.join().unwrap_or_default();
    let errors = errors.join().unwrap_or_default();

    code.map_or(Ended::TimedOut, |code| Ended::Exited { code, output, errors })
}

/// The process's id.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_id() -> i64 {
    i64::from(std::process::id())
}

/// Ends the program with `code`.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_exit(code: i64) -> bool {
    console::flush();
    #[expect(clippy::exit, reason = "`Process.exit` ends the program")]
    std::process::exit(i32::try_from(code).unwrap_or(1));
}

/// Starts a run of a program to its end, waited for on a thread of its own, and gives its number. A negative
/// `milliseconds` sets no limit. With `stream` piped the program reads nothing and what it writes is kept, and
/// otherwise all three of its streams are the one `stream` names.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run(
    program: ManuallyDrop<Text>,
    arguments: ManuallyDrop<List<Text>>,
    milliseconds: i64,
    stream: i64,
    directory: ManuallyDrop<Text>,
    changes: ManuallyDrop<List<Text>>,
) -> i64 {
    let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
    let stream = Stream::of(stream);
    let timeout = u64::try_from(milliseconds).ok().map(Duration::from_millis);
    let run = if lacks_folder(&directory) {
        Run::Over(Ended::NoFolder)
    } else {
        let mut command = command(&program, &arguments, &directory, &changes);
        let input = if stream == Stream::Piped { Stream::Discard } else { stream };
        command.stdin(input.stdio()).stdout(stream.stdio()).stderr(stream.stdio());
        let interrupts = (stream == Stream::Inherit).then(|| {
            console::flush();
            let before = ignore_interrupts();
            // The program answers them itself, unlike this one.
            // SAFETY: `signal` may run between `fork` and `exec`.
            unsafe {
                command.pre_exec(move || {
                    restore_interrupts(before);

                    Ok(())
                })
            };

            before
        });
        let group = interrupts.is_none();
        if group {
            command.process_group(0);
        }
        let restore = move || interrupts.into_iter().for_each(restore_interrupts);
        match command.spawn() {
            Ok(child) => Run::Running(std::thread::spawn(move || {
                let ended = run_to_end(child, group, timeout);
                restore();

                ended
            })),
            Err(_) => {
                restore();

                Run::Over(Ended::NotStarted)
            }
        }
    };
    locked(&RUNS).insert(number, run);

    number
}

/// Turns this program into another, and returns only where that can't start.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_exec(
    program: ManuallyDrop<Text>,
    arguments: ManuallyDrop<List<Text>>,
    directory: ManuallyDrop<Text>,
    changes: ManuallyDrop<List<Text>>,
) -> bool {
    console::flush();
    if !lacks_folder(&directory) {
        drop(command(&program, &arguments, &directory, &changes).exec());
    }

    false
}

/// Whether the run ended, and otherwise has the next sleep end soon, to ask again.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_over(run: i64) -> bool {
    let mut runs = locked(&RUNS);
    match runs.remove(&run) {
        Some(Run::Running(thread)) if !thread.is_finished() => {
            runs.insert(run, Run::Running(thread));
            sharp_wait_over(hrtime().saturating_add(TURN));

            false
        }
        Some(Run::Running(thread)) => {
            runs.insert(run, Run::Over(thread.join().unwrap_or(Ended::NotStarted)));

            true
        }
        Some(over) => {
            runs.insert(run, over);

            true
        }
        None => true,
    }
}

fn of_run<T>(run: i64, read: impl FnOnce(&Ended) -> T) -> T {
    match locked(&RUNS).get(&run) {
        Some(Run::Over(ended)) => read(ended),
        _ => read(&Ended::NotStarted),
    }
}

/// 0 for a run that exited, 1 for one past its timeout, 2 for a program that can't start, 3 for a folder that isn't
/// there.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_status(run: i64) -> i64 {
    of_run(run, |ended| match ended {
        Ended::Exited { .. } => 0,
        Ended::TimedOut => 1,
        Ended::NotStarted => 2,
        Ended::NoFolder => 3,
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_code(run: i64) -> i64 {
    of_run(run, |ended| if let Ended::Exited { code, .. } = ended { *code } else { -1 })
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_output(run: i64) -> Text {
    of_run(run, |ended| Text::new(if let Ended::Exited { output, .. } = ended { output.clone() } else { Vec::new() }))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_errors(run: i64) -> Text {
    of_run(run, |ended| Text::new(if let Ended::Exited { errors, .. } = ended { errors.clone() } else { Vec::new() }))
}

#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_run_forget(run: i64) -> bool {
    locked(&RUNS).remove(&run).is_some()
}

extern "C" fn arrived(signal: libc::c_int) {
    ARRIVED.fetch_or(1 << (signal & 63), Ordering::SeqCst);
}

/// Catches the signal from now on, and forgets one that arrived before.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_signal_catch(signal: i64) -> bool {
    let Ok(number) = libc::c_int::try_from(signal) else {
        return false;
    };
    ARRIVED.fetch_and(!(1 << (number & 63)), Ordering::SeqCst);
    let mut held = std::mem::MaybeUninit::<libc::sigaction>::zeroed();
    // SAFETY: a zeroed `sigaction` is valid.
    let action = unsafe { held.assume_init_mut() };
    action.sa_sigaction = arrived as *const () as libc::sighandler_t;
    action.sa_flags = libc::SA_RESTART;
    // SAFETY: the action is whole, and the handler only sets a bit.
    unsafe { libc::sigaction(number, action, std::ptr::null_mut()) == 0 }
}

/// Whether the signal arrived, and otherwise has the next sleep end soon, to ask again.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_process_signal_arrived(signal: i64) -> bool {
    let over = ARRIVED.load(Ordering::SeqCst) & (1 << (signal & 63)) != 0;
    if !over {
        sharp_wait_over(hrtime().saturating_add(TURN.saturating_mul(10)));
    }

    over
}

/// A file with no name, which only this process and the programs it gives it to reach.
fn unnamed_file() -> std::io::Result<File> {
    let number = NUMBERS.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("sharp-errors-{}-{number}", std::process::id()));
    let file = File::options().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
    std::fs::remove_file(&path)?;

    Ok(file)
}

fn start(mut command: Command, streams: [Stream; 3]) -> std::io::Result<Started> {
    let [input, output, errors] = streams;
    let file = (errors == Stream::Piped).then(unnamed_file).transpose()?;
    let written = match &file {
        Some(file) => Stdio::from(file.try_clone()?),
        None => errors.stdio(),
    };
    let group = !streams.contains(&Stream::Inherit);
    if group {
        command.process_group(0);
    } else {
        console::flush();
    }
    let mut child = command.stdin(input.stdio()).stdout(output.stdio()).stderr(written).spawn()?;

    Ok(Started {
        input: child.stdin.take(),
        output: child.stdout.take(),
        child,
        received: Vec::new(),
        errors: file,
        group,
        code: None,
    })
}

impl Started {
    /// Reads what the program wrote, waiting for some, and notes the end of its output.
    fn read(&mut self) {
        let Some(output) = &mut self.output else {
            return;
        };
        let mut piece = [0u8; 0x4000];
        match output.read(&mut piece) {
            Ok(0) => self.output = None,
            Ok(read) => self.received.extend(piece.iter().take(read)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => self.output = None,
        }
    }

    fn read_rest(&mut self) {
        while self.output.is_some() {
            self.read();
        }
    }

    fn read_line(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(end) = self.received.iter().position(|byte| *byte == b'\n') {
                let mut line: Vec<u8> = self.received.drain(..=end).collect();
                line.pop();
                while line.last() == Some(&b'\r') {
                    line.pop();
                }

                return Some(line);
            }
            if self.output.is_none() {
                return (!self.received.is_empty()).then(|| std::mem::take(&mut self.received));
            }
            self.read();
        }
    }

    /// The program's exit code once it ends, or none past `timeout`, which ends its process group. Its output is read
    /// meanwhile, so it never waits for a reader.
    fn wait(&mut self, timeout: Option<Duration>) -> Option<i64> {
        if let Some(code) = self.code {
            return Some(code);
        }
        self.input = None;
        let deadline = timeout.and_then(|limit| Instant::now().checked_add(limit));
        let status = loop {
            match self.child.try_wait() {
                Ok(Some(status)) => break Some(code_of(status)),
                Ok(None) => {}
                Err(_) => break Some(-1),
            }
            if deadline.is_some_and(|end| Instant::now() > end) {
                end(&self.child, self.group, libc::SIGTERM);
                break None;
            }
            match &self.output {
                Some(output) => {
                    let mut ready = libc::pollfd { fd: output.as_raw_fd(), events: libc::POLLIN, revents: 0 };
                    // SAFETY: the call reads and writes the one structure it is given.
                    if unsafe { libc::poll(&raw mut ready, 1, 1) } > 0 {
                        self.read();
                    }
                }
                None => std::thread::sleep(Duration::from_millis(1)),
            }
        };
        self.read_rest();
        if status.is_none() {
            drop(self.child.wait());
        }
        self.code = Some(status.unwrap_or(-1));

        status
    }

    fn errors(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        if let Some(errors) = &mut self.errors
            && errors.rewind().is_ok()
        {
            drop(errors.read_to_end(&mut bytes));
        }

        bytes
    }
}

// PHP lets go of a program the same way: its pipes close, and only one that ended is collected.
impl Drop for Started {
    fn drop(&mut self) {
        self.input = None;
        self.output = None;
        drop(self.child.try_wait());
    }
}

/// # Safety
///
/// `child` points at a value that stays unchanged during the call.
unsafe fn of_started<T>(child: *const Slot, ask: impl FnOnce(&mut Started) -> T) -> Option<T> {
    // SAFETY: the caller's contract above.
    match Mixed::of_slot(unsafe { &*child }) {
        Mixed::Resource(resource) => resource.with_started(ask),
        _ => None,
    }
}

/// Starts a program and gives what holds it, or null for one that can't start. `streams` is its input's [`Stream`],
/// plus 3 of its output's and 9 of its error output's.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_child_start(
    program: ManuallyDrop<Text>,
    arguments: ManuallyDrop<List<Text>>,
    streams: i64,
    directory: ManuallyDrop<Text>,
    changes: ManuallyDrop<List<Text>>,
) -> Words {
    let streams = [streams, streams / 3, streams / 9].map(|number| Stream::of(number % 3));
    let started = (!lacks_folder(&directory))
        .then(|| start(command(&program, &arguments, &directory, &changes), streams).ok())
        .flatten();

    Words::new(started.map_or(Mixed::Null, |started| Mixed::Resource(Resource::started(started))))
}

/// 0 once the text is written, 1 for an input that was closed, 2 for a program that closed it.
///
/// # Safety
///
/// `child` points at a value that stays unchanged during the call, as for each function below.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_write(child: *const Slot, text: ManuallyDrop<Text>) -> i64 {
    // A program that closed its input refuses the write with a signal, unless it is ignored.
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };

    // SAFETY: the caller's contract above.
    unsafe {
        of_started(child, |started| match &mut started.input {
            None => 1,
            Some(input) => input.write_all(&text).map_or(2, |()| 0),
        })
    }
    .unwrap_or(1)
}

/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_close_input(child: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { of_started(child, |started| started.input = None) }.is_some()
}

/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_line(child: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    unsafe { of_started(child, Started::read_line) }.flatten().map(Text::new)
}

/// All the program wrote that was not read, once it ends.
///
/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_output(child: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let read = unsafe {
        of_started(child, |started| {
            started.input = None;
            started.read_rest();
            started.wait(None);

            started.received.clone()
        })
    };

    Text::new(read.unwrap_or_default())
}

/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_errors(child: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let read = unsafe {
        of_started(child, |started| {
            started.wait(None);

            started.errors()
        })
    };

    Text::new(read.unwrap_or_default())
}

/// The exit code, or [`TIMED_OUT`] past `milliseconds`, of which a negative number sets no limit.
///
/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_wait(child: *const Slot, milliseconds: i64) -> i64 {
    let timeout = u64::try_from(milliseconds).ok().map(Duration::from_millis);

    // SAFETY: the caller's contract above.
    unsafe { of_started(child, |started| started.wait(timeout)) }.flatten().unwrap_or(TIMED_OUT)
}

/// # Safety
///
/// As [`sharp_child_write`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_kill(child: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    unsafe { of_started(child, |started| started.code.is_some() || started.child.kill().is_ok()) }.unwrap_or(false)
}
