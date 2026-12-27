//! The programs a native program runs, the body of `SystemProcess` and `ChildProcess`.
//!
//! Each runs from an argument list, so no shell reads it. One that shares no stream with this program leads a process
//! group of its own. One that does stays in this program's group, so it reads the person's terminal.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::File;
use std::io::ErrorKind;
use std::io::Read;
use std::io::Seek;
use std::io::Write;
use std::mem::ManuallyDrop;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Child;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::Command;
use std::process::ExitStatus;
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

use crate::child::Setting;
use crate::clock::hrtime;
use crate::console;

use crate::mixed::Mixed;
use crate::names::Words;
use crate::resource::Resource;
use crate::terminal::TerminalProcess;
use crate::terminal::pty;
use crate::tty;
use crate::value::List;
use crate::value::Slot;
use crate::value::Text;
use crate::waits::sharp_wait_over;
use crate::waits::want;
use crate::waits::want_write;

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

/// A program a `ChildProcess` holds.
pub(crate) struct Started {
    of: Of,
    /// What was read of its output and not yet given.
    received: Vec<u8>,
    /// Whether its output ended.
    ended: bool,
    code: Option<i64>,
    /// What was written and the program has not taken yet, each write behind the one before.
    queued: Vec<u8>,
    /// How many written bytes the program took.
    taken: i64,
    /// Why it takes no more.
    broken: Option<String>,
    /// Whether the input closes once it took all that waits.
    closing: bool,
}

enum Of {
    Piped(Box<Piped>),
    Terminal(Box<TerminalProcess>),
}

/// A program whose streams this one holds, or shares with it.
struct Piped {
    child: Child,
    input: Option<ChildStdin>,
    /// Its standard output until that ends.
    output: Option<ChildStdout>,
    /// The file its error output goes to, where that is piped, so a program that writes a lot there never waits for a
    /// reader.
    errors: Option<File>,
    /// Whether it leads a process group of its own.
    group: bool,
    /// What is readable once it ended.
    ending: OwnedFd,
}

/// What a wait of a `ChildProcess` waits for, numbered as it is passed.
#[derive(Clone, Copy)]
enum Awaited {
    Line,
    Chunk,
    AllOutput,
    Exit,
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
fn code_of(status: ExitStatus) -> i64 {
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

/// Starts a run of a program to its end, waited for on a thread of its own, and gives its number.
///
/// A negative `milliseconds` sets no limit. With `stream` piped the program reads nothing and what it writes is kept,
/// and otherwise all three of its streams are the one `stream` names.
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
            tty::give_back();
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
        let restore = move || {
            interrupts.into_iter().for_each(|before| {
                restore_interrupts(before);
                tty::take_back();
            });
        };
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
        tty::give_back();
        drop(command(&program, &arguments, &directory, &changes).exec());
        tty::take_back();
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
        // A program that shares a stream has the terminal as it was found, until it ended.
        tty::give_back();
    }
    let spawned = command.stdin(input.stdio()).stdout(output.stdio()).stderr(written).spawn();
    if spawned.is_err() && !group {
        tty::take_back();
    }
    let mut child = spawned?;
    let ending = i32::try_from(child.id()).map_err(std::io::Error::other).and_then(pty::ending)?;
    if let Some(input) = &child.stdin {
        pty::nonblocking(input.as_raw_fd())?;
    }
    let piped = Piped { input: child.stdin.take(), output: child.stdout.take(), child, errors: file, group, ending };

    Ok(Started::of(Of::Piped(Box::new(piped))))
}

/// The environment of a program in a terminal of its own: this program's, with the changes.
fn environment(changes: &List<Text>) -> Vec<Vec<u8>> {
    let mut variables: BTreeMap<Vec<u8>, Vec<u8>> =
        std::env::vars_os().map(|(name, value)| (name.into_vec(), value.into_vec())).collect();
    for change in changes.iter() {
        match change.iter().position(|byte| *byte == b'=') {
            Some(at) => {
                let (name, value) = change.split_at(at);
                variables.insert(name.to_vec(), value.get(1..).unwrap_or_default().to_vec());
            }
            None => {
                variables.remove(&change.to_vec());
            }
        }
    }

    variables.into_iter().map(|(name, value)| [name.as_slice(), b"=", &value].concat()).collect()
}

impl Piped {
    /// Reads one piece of what the program wrote, where one is there, and says whether it did or the output ended.
    fn read(&mut self, received: &mut Vec<u8>) -> bool {
        let Some(output) = &mut self.output else {
            return true;
        };
        if !readable(output.as_raw_fd()) {
            return false;
        }
        let mut piece = [0u8; 0x4000];
        match output.read(&mut piece) {
            Ok(0) => self.output = None,
            Ok(read) => received.extend(piece.iter().take(read)),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => self.output = None,
        }

        true
    }

    fn errors(&mut self) -> Vec<u8> {
        let mut bytes = Vec::new();
        if let Some(errors) = &mut self.errors
            && errors.rewind().is_ok()
        {
            drop(std::io::copy(errors, &mut bytes));
        }

        bytes
    }
}

fn readable(descriptor: RawFd) -> bool {
    let mut ready = libc::pollfd { fd: descriptor, events: libc::POLLIN, revents: 0 };
    // SAFETY: the call reads and writes the one structure it is given.
    unsafe { libc::poll(&raw mut ready, 1, 0) > 0 }
}

impl Started {
    fn of(of: Of) -> Self {
        Self {
            of,
            received: Vec::new(),
            ended: false,
            code: None,
            queued: Vec::new(),
            taken: 0,
            broken: None,
            closing: false,
        }
    }

    /// Takes one piece of the output that is there, without waiting, and says whether it did or the output ended.
    fn fill(&mut self) -> bool {
        if self.ended {
            return true;
        }
        match &mut self.of {
            Of::Piped(piped) => {
                let read = piped.read(&mut self.received);
                self.ended = piped.output.is_none();

                read
            }
            Of::Terminal(terminal) => match terminal.try_read() {
                Ok(Some(Some(output))) => {
                    self.received.extend(output);

                    true
                }
                Ok(None) => false,
                Ok(Some(None)) | Err(_) => {
                    self.ended = true;

                    true
                }
            },
        }
    }

    /// Its exit code, or none while it runs.
    fn status(&mut self) -> Result<Option<i64>, String> {
        if self.code.is_none() {
            let lent = matches!(&self.of, Of::Piped(piped) if !piped.group);
            self.code = match &mut self.of {
                Of::Piped(piped) => match piped.child.try_wait() {
                    Ok(status) => status.map(code_of),
                    Err(_) => Some(-1),
                },
                Of::Terminal(terminal) => terminal
                    .wait(Some(Duration::ZERO))
                    .map_err(|error| error.to_string())?
                    .map(|status| code_of(ExitStatus::from_raw(status))),
            };
            if lent && self.code.is_some() {
                tty::take_back();
            }
        }

        Ok(self.code)
    }

    /// Whether what is waited for is there, and otherwise has the next sleep end once it may be.
    fn ready(&mut self, awaited: Awaited) -> bool {
        // Every wait moves what is still queued, since the call that wrote it may have stopped waiting.
        let taken = self.taken;
        self.push();
        if self.taken != taken {
            // The call that waits for this write may have asked before this moved it, so it asks again at once.
            sharp_wait_over(hrtime());
        }
        let over = match awaited {
            Awaited::Line => {
                let line = |received: &[u8]| received.contains(&b'\n');
                line(&self.received) || (self.fill() && (self.ended || line(&self.received)))
            }
            Awaited::Chunk => !self.received.is_empty() || self.fill(),
            Awaited::AllOutput => {
                self.fill();

                self.ended && !matches!(self.status(), Ok(None))
            }
            // What the program writes is taken meanwhile, so it never waits for a reader.
            Awaited::Exit => {
                if matches!(self.of, Of::Piped(_)) {
                    self.fill();
                }

                !matches!(self.status(), Ok(None))
            }
        };
        if !over {
            let ending = matches!(awaited, Awaited::AllOutput | Awaited::Exit);
            match &self.of {
                Of::Piped(piped) => {
                    let output = piped.output.as_ref().map(AsRawFd::as_raw_fd);
                    let exit =
                        (ending && self.ended || matches!(awaited, Awaited::Exit)).then(|| piped.ending.as_raw_fd());
                    output.into_iter().chain(exit).for_each(want);
                }
                Of::Terminal(terminal) => terminal.waits_on(ending).into_iter().for_each(want),
            }
            self.wants_input();
        }

        over
    }

    fn line(&mut self) -> Option<Vec<u8>> {
        if let Some(end) = self.received.iter().position(|byte| *byte == b'\n') {
            let mut line: Vec<u8> = self.received.drain(..=end).collect();
            line.pop();
            while line.last() == Some(&b'\r') {
                line.pop();
            }

            return Some(line);
        }

        self.chunk()
    }

    fn chunk(&mut self) -> Option<Vec<u8>> {
        (!self.received.is_empty()).then(|| std::mem::take(&mut self.received))
    }

    /// Puts the bytes behind what the program has not taken yet, and gives the count of taken bytes that holds them
    /// all, or -1 where its input takes none.
    fn queue(&mut self, bytes: &[u8]) -> i64 {
        let closed = matches!(&self.of, Of::Piped(piped) if piped.input.is_none() || self.closing);
        if closed {
            self.broken = Some("the input is closed".to_owned());
        }
        if closed || self.broken.is_some() {
            return -1;
        }
        self.queued.extend_from_slice(bytes);

        self.taken.saturating_add_unsigned(self.queued.len() as u64)
    }

    /// Gives the program what it takes of the waiting bytes, without waiting for it.
    fn push(&mut self) {
        while !self.queued.is_empty() && self.broken.is_none() {
            let written = match &mut self.of {
                Of::Piped(piped) => match piped.input.as_mut().map(|input| input.write(&self.queued)) {
                    Some(Ok(written)) => Ok(written),
                    Some(Err(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => Ok(0),
                    _ => Err("the program closed its input".to_owned()),
                },
                Of::Terminal(terminal) => terminal.try_write(&self.queued).map_err(|error| error.to_string()),
            };
            match written {
                Ok(0) => break,
                Ok(written) => {
                    self.queued.drain(..written);
                    self.taken = self.taken.saturating_add_unsigned(written as u64);
                }
                Err(why) => {
                    self.queued.clear();
                    self.broken = Some(why);
                }
            }
        }
        if self.queued.is_empty()
            && self.closing
            && let Of::Piped(piped) = &mut self.of
        {
            piped.input = None;
        }
    }

    /// Has the next sleep end once the program takes more, while bytes wait for it.
    fn wants_input(&self) {
        if self.queued.is_empty() {
            return;
        }
        match &self.of {
            Of::Piped(piped) => piped.input.as_ref().map(AsRawFd::as_raw_fd),
            Of::Terminal(terminal) => terminal.types_on(),
        }
        .into_iter()
        .for_each(want_write);
    }

    /// Whether the program took the first `count` bytes written to it, or takes no more. Its output is read
    /// meanwhile, so one that answers as it reads never stops.
    fn took(&mut self, count: i64) -> bool {
        self.push();
        if count < 0 || self.taken >= count || self.broken.is_some() {
            return true;
        }
        if !self.ended && self.fill() {
            // A call that reads it may have asked before this took the output, so it asks again at once.
            sharp_wait_over(hrtime());
        }
        self.wants_input();
        match &self.of {
            Of::Piped(piped) => piped.output.as_ref().map(AsRawFd::as_raw_fd).into_iter().for_each(want),
            Of::Terminal(terminal) => terminal.waits_on(false).into_iter().for_each(want),
        }

        false
    }

    fn signal(&mut self, signal: i32) -> Result<(), String> {
        match &mut self.of {
            Of::Piped(piped) => {
                if self.code.is_none() {
                    end(&piped.child, false, signal);
                }

                Ok(())
            }
            Of::Terminal(terminal) => terminal.signal(signal).map_err(|error| error.to_string()),
        }
    }

    /// Ends a program a wait ran past its timeout for.
    fn time_out(&mut self) {
        match &mut self.of {
            Of::Piped(piped) => {
                end(&piped.child, piped.group, libc::SIGTERM);
                drop(piped.child.wait());
                self.code = Some(-1);
            }
            Of::Terminal(terminal) => drop(terminal.signal(libc::SIGTERM)),
        }
    }
}

// PHP lets go of a program the same way: its pipes close, and only one that ended is collected.
impl Drop for Started {
    fn drop(&mut self) {
        if let Of::Piped(piped) = &mut self.of {
            piped.input = None;
            piped.output = None;
            drop(piped.child.try_wait());
        }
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

/// The reason a call failed, or none where it worked.
fn reason(done: Option<Result<(), String>>) -> Option<Text> {
    done.and_then(Result::err).map(|why| Text::new(why.into_bytes()))
}

fn held(started: Started) -> Words {
    Words::new(Mixed::Resource(Resource::started(started)))
}

fn why(error: &str) -> Words {
    Words::new(Mixed::String(Text::new(error.as_bytes().to_vec())))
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
    let streams = [1, 3, 9].map(|place| Stream::of(streams.div_euclid(place).rem_euclid(3)));
    let started = (!lacks_folder(&directory))
        .then(|| start(command(&program, &arguments, &directory, &changes), streams).ok())
        .flatten();

    started.map_or_else(|| Words::new(Mixed::Null), held)
}

/// Starts a program in a terminal of its own, kept at `keep_at` where that isn't empty, and gives what holds it, or
/// why it can't start.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_terminal_start(
    program: ManuallyDrop<Text>,
    arguments: ManuallyDrop<List<Text>>,
    keep_at: ManuallyDrop<Text>,
    directory: ManuallyDrop<Text>,
    changes: ManuallyDrop<List<Text>>,
) -> Words {
    console::flush();
    let command = std::iter::once(program.to_vec()).chain(arguments.iter().map(|argument| argument.to_vec())).collect();
    let folder = (!directory.is_empty()).then(|| directory.to_vec());
    let setting = Setting { folder, environment: Some(environment(&changes)), group: false };
    let keep_at = (!keep_at.is_empty()).then(|| Path::new(OsStr::from_bytes(&keep_at)));

    match TerminalProcess::start(&pty::Start { command, setting }, keep_at) {
        Ok(terminal) => held(Started::of(Of::Terminal(Box::new(terminal)))),
        Err(error) => why(&error.to_string()),
    }
}

/// What holds the program kept at `path`, null where nothing is kept there, or why it can't be reached.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_terminal_attach(path: ManuallyDrop<Text>) -> Words {
    match TerminalProcess::attach(Path::new(OsStr::from_bytes(&path))) {
        Ok(Some(terminal)) => held(Started::of(Of::Terminal(Box::new(terminal)))),
        Ok(None) => Words::new(Mixed::Null),
        Err(error) => why(&error.to_string()),
    }
}

/// # Safety
///
/// `child` points at a value that stays unchanged during the call, as for each function below.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_resize(child: *const Slot, columns: i64, rows: i64) -> Option<Text> {
    let size = [columns, rows].map(|side| u16::try_from(side).unwrap_or(u16::MAX));

    // SAFETY: the caller's contract above.
    reason(unsafe {
        of_started(child, |started| match &mut started.of {
            Of::Piped(_) => Ok(()),
            Of::Terminal(terminal) => terminal.resize(size[0], size[1]).map_err(|error| error.to_string()),
        })
    })
}

/// Puts the text behind what was written before, and gives the number [`sharp_child_ready`] waits for.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_queue(child: *const Slot, text: ManuallyDrop<Text>) -> i64 {
    // A program that closed its input refuses the write with a signal, unless it is ignored.
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };

    // SAFETY: the caller's contract above.
    unsafe { of_started(child, |started| started.queue(&text)) }.unwrap_or(-1)
}

/// Why the program never took all of the write that gave `count`, or null once it did.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_written(child: *const Slot, count: i64) -> Option<Text> {
    // SAFETY: the caller's contract above.
    reason(unsafe {
        of_started(child, |started| match &started.broken {
            Some(why) if count < 0 || started.taken < count => Err(why.clone()),
            _ => Ok(()),
        })
    })
}

/// Closes a piped input once the program took all that waits, or types Ctrl+D in a terminal behind it.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_close_input(child: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    reason(unsafe {
        of_started(child, |started| {
            if matches!(started.of, Of::Piped(_)) {
                started.closing = true;
            } else {
                started.queued.push(4);
            }
            started.push();

            Ok(())
        })
    })
}

/// Whether what `awaited` numbers is there. For a write, `number` is what [`sharp_child_queue`] gave, and otherwise the
/// time the wait is over by, of which a negative number sets none.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_ready(child: *const Slot, awaited: i64, number: i64) -> bool {
    let awaited = match awaited {
        0 => Awaited::Line,
        1 => Awaited::Chunk,
        2 => Awaited::AllOutput,
        3 => Awaited::Exit,
        // SAFETY: the caller's contract above.
        _ => return unsafe { of_started(child, |started| started.took(number)) }.unwrap_or(true),
    };
    // SAFETY: the caller's contract above.
    let ready = unsafe { of_started(child, |started| started.ready(awaited)) }.unwrap_or(true);

    ready || (number >= 0 && sharp_wait_over(number))
}

/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_line(child: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    unsafe { of_started(child, Started::line) }.flatten().map(Text::new)
}

/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_chunk(child: *const Slot) -> Option<Text> {
    // SAFETY: the caller's contract above.
    unsafe { of_started(child, Started::chunk) }.flatten().map(Text::new)
}

/// All the program wrote that was not read.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_output(child: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let read = unsafe { of_started(child, |started| started.received.clone()) };

    Text::new(read.unwrap_or_default())
}

/// All the program wrote to its error output, which a terminal has none of.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_read_errors(child: *const Slot) -> Text {
    // SAFETY: the caller's contract above.
    let read = unsafe {
        of_started(child, |started| match &mut started.of {
            Of::Piped(piped) => piped.errors(),
            Of::Terminal(_) => Vec::new(),
        })
    };

    Text::new(read.unwrap_or_default())
}

/// The exit code once [`sharp_child_ready`] said the wait is over, why there is none, or null past the timeout, which
/// ends the program.
///
/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_wait(child: *const Slot) -> Words {
    // SAFETY: the caller's contract above.
    let status = unsafe {
        of_started(child, |started| {
            let status = started.status();
            if matches!(status, Ok(None)) {
                started.time_out();
            }

            status
        })
    };

    match status {
        Some(Ok(Some(code))) => Words::new(Mixed::Int(code)),
        Some(Err(error)) => why(&error),
        _ => Words::new(Mixed::Null),
    }
}

/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_signal(child: *const Slot, signal: i64) -> Option<Text> {
    let signal = libc::c_int::try_from(signal).unwrap_or(0);

    // SAFETY: the caller's contract above.
    reason(unsafe { of_started(child, |started| started.signal(signal)) })
}

/// # Safety
///
/// As [`sharp_child_resize`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sharp_child_kill(child: *const Slot) -> bool {
    // SAFETY: the caller's contract above.
    unsafe {
        of_started(child, |started| match &mut started.of {
            Of::Piped(piped) => started.code.is_some() || piped.child.kill().is_ok(),
            Of::Terminal(terminal) => terminal.kill().is_ok(),
        })
    }
    .unwrap_or(false)
}
