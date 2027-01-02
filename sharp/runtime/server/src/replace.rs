//! Replacing a running app's file with no request dropped, as HAProxy's master-worker mode does. The first process holds
//! the listening socket and serves nothing. A worker, its child, serves. When the file is replaced, the first process
//! starts itself again from the new file under the same process ID, so a container whose first process is the app keeps
//! running. It starts a worker of the new file on the same socket, and once that one listens, it sends each older worker
//! SIGUSR1, which finishes the requests it has and ends. A worker asks the first process for another worker with
//! SIGUSR2, once its app's cache is full. It holds one end of a pipe whose other end the first process alone holds, as
//! HAProxy's master pipe, so it stops once the first process is gone.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc::{Receiver, RecvTimeoutError};

use crate::{App, BUILD_READ, Inherited, Serving, Settings, listener};

/// The listening socket's file descriptor, which every process of the app but the first one started inherits.
const LISTENER: &str = "SHARP_LISTENER";
/// The file descriptor a worker writes a byte to once it listens. Only a worker has it.
const READY: &str = "SHARP_READY";
/// The process IDs of the workers the first process started before it started itself again, with a comma between two.
const OLDER: &str = "SHARP_OLDER";
/// The app's file, which the first process reads before anything can replace it.
const FILE: &str = "SHARP_FILE";
/// The file descriptor of the pipe that ends once the first process does.
const ALIVE: &str = "SHARP_ALIVE";
/// The file descriptor of that pipe's other end, which only the first process has, across a start of itself.
const HELD: &str = "SHARP_HELD";

/// Serves `app` as [`crate::run`] does, from a worker process whose file can be replaced while it serves. `serving`'s
/// builds are none, since a new build is a new file.
pub fn run_replaceable(app: &'static dyn App, settings: Settings, serving: Serving) -> ExitCode {
    let address = serving.listen.clone().unwrap_or_else(|| settings.listen.clone());
    match first_process(&address) {
        Some(Ok(code)) => code,
        Some(Err(error)) => {
            eprintln!("sharp: {error}");
            ExitCode::FAILURE
        }
        None => match crate::stop_on_signal() {
            Ok(()) => crate::run(app, settings, serving),
            Err(error) => {
                eprintln!("sharp: the stop signals: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

/// Runs the server's first process, which listens on `address`, starts each worker and serves nothing, and returns the
/// exit code it ends with. Returns None in a worker, which serves with [`crate::stop_on_signal`] and [`crate::run`]. The
/// caller runs it before any other thread starts.
#[must_use]
pub fn first_process(address: &str) -> Option<std::io::Result<ExitCode>> {
    if std::env::var_os(READY).is_some() {
        return None;
    }
    Some(inherited().listener.map_or_else(|| bind(address), Ok).and_then(|listener| supervise(&listener)))
}

/// The descriptor the process that started this one passes as `name`, which no process this one starts inherits.
fn passed(name: &str) -> Option<OwnedFd> {
    let number = std::env::var(name).ok()?.parse::<RawFd>().ok()?;
    close_on_exec(number).ok()?;
    // SAFETY: the process that started this one passes the descriptor, which this one owns a copy of.
    Some(unsafe { OwnedFd::from_raw_fd(number) })
}

/// What this process got from the one that started it: nothing, for the first. Each descriptor is read once.
pub(crate) fn inherited() -> Inherited {
    let listener = passed(LISTENER).map(TcpListener::from);
    let ready = passed(READY);
    let announce = ready.is_none() || std::env::var_os(OLDER).is_none();
    Inherited { listener, ready, announce }
}

/// Stops this worker as SIGTERM does once its first process is gone. The caller has blocked [`signals`].
pub(crate) fn stop_with_first_process() -> std::io::Result<()> {
    let Some(alive) = passed(ALIVE) else { return Ok(()) };
    std::thread::Builder::new().name("sharp-first".to_owned()).spawn(move || {
        // Nothing is written to the pipe, so the read ends once the first process does.
        let _ = std::io::copy(&mut File::from(alive), &mut std::io::sink());
        // SAFETY: kill takes this process's ID and a signal its signal thread waits for.
        unsafe { libc::kill(libc::getpid(), libc::SIGTERM) };
    })?;
    Ok(())
}

/// Asks the first process for a new worker.
pub(crate) fn ask_for_worker() {
    // SAFETY: getppid names the first process, which takes SIGUSR2.
    unsafe { libc::kill(libc::getppid(), libc::SIGUSR2) };
}

fn bind(address: &str) -> std::io::Result<TcpListener> {
    let Ok(parsed) = address.parse::<SocketAddr>() else {
        let message = format!("{address} is no address to listen on, such as 127.0.0.1:8080");
        return Err(std::io::Error::new(ErrorKind::InvalidInput, message));
    };
    listener(parsed).map_err(|error| std::io::Error::other(format!("{address}: {error}")))
}

/// What names one content of the file at `path`: none while no file is there.
fn identity(path: &Path) -> Option<(u64, u64, i64, i64, u64)> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.dev(), file.ino(), file.mtime(), file.mtime_nsec(), file.size()))
}

/// Keeps `descriptor` open in a process this one starts.
fn inherit(descriptor: RawFd) -> std::io::Result<()> {
    set_descriptor_flags(descriptor, 0)
}

/// Closes `descriptor` in every process this one starts.
fn close_on_exec(descriptor: RawFd) -> std::io::Result<()> {
    set_descriptor_flags(descriptor, libc::FD_CLOEXEC)
}

fn set_descriptor_flags(descriptor: RawFd, flags: libc::c_int) -> std::io::Result<()> {
    // SAFETY: F_SETFD sets the descriptor's close-on-exec flag alone, and fails on one that isn't open.
    if unsafe { libc::fcntl(descriptor, libc::F_SETFD, flags) } == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// The signals the first process and its workers take on a thread of their own.
pub(crate) fn signals() -> libc::sigset_t {
    // SAFETY: sigemptyset initializes the set before sigaddset reads it.
    unsafe {
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&raw mut signals);
        libc::sigaddset(&raw mut signals, libc::SIGTERM);
        libc::sigaddset(&raw mut signals, libc::SIGINT);
        libc::sigaddset(&raw mut signals, libc::SIGUSR1);
        libc::sigaddset(&raw mut signals, libc::SIGUSR2);
        signals
    }
}

/// A command that starts `file` with this process's arguments and every one of [`signals`] blocked, so none reaches it
/// before it waits for them.
fn started(file: &Path) -> Command {
    let mut command = Command::new(file);
    command.args(std::env::args_os().skip(1)).env(FILE, file);
    // SAFETY: pthread_sigmask is safe to call between fork and exec.
    unsafe {
        command.pre_exec(|| {
            let signals = signals();
            match libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, std::ptr::null_mut()) {
                0 => Ok(()),
                error => Err(std::io::Error::from_raw_os_error(error)),
            }
        });
    }
    command
}

/// A worker the first process started.
struct Worker {
    id: libc::pid_t,
    /// The end of the pipe it writes to once it listens, until it did.
    ready: Option<UnixStream>,
}

fn start_worker(file: &Path, listener: &TcpListener, alive: &OwnedFd, older: &[Worker]) -> std::io::Result<Worker> {
    let (ready, write) = UnixStream::pair()?;
    ready.set_nonblocking(true)?;
    inherit(write.as_raw_fd())?;
    let mut command = started(file);
    command.env(LISTENER, listener.as_raw_fd().to_string()).env(READY, write.as_raw_fd().to_string());
    command.env(ALIVE, alive.as_raw_fd().to_string()).env_remove(HELD);
    if older.is_empty() {
        command.env_remove(OLDER);
    } else {
        command.env(OLDER, ids(older));
    }
    let id = libc::pid_t::try_from(command.spawn()?.id()).map_err(std::io::Error::other)?;
    Ok(Worker { id, ready: Some(ready) })
}

fn ids(workers: &[Worker]) -> String {
    workers.iter().map(|worker| worker.id.to_string()).collect::<Vec<_>>().join(",")
}

fn signal(worker: &Worker, signal: libc::c_int) {
    // SAFETY: the worker is a child this process hasn't waited for, so its ID names it still.
    unsafe { libc::kill(worker.id, signal) };
}

/// A thread that sends each signal of [`signals`] as it arrives.
fn waited() -> std::io::Result<Receiver<libc::c_int>> {
    let signals = signals();
    // SAFETY: the set is initialized.
    let blocked = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, std::ptr::null_mut()) };
    if blocked != 0 {
        return Err(std::io::Error::from_raw_os_error(blocked));
    }
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new().name("sharp-signal".to_owned()).spawn(move || {
        let mut arrived = 0;
        loop {
            // SAFETY: every thread blocks the set's signals, which sigwait takes off the pending set.
            if unsafe { libc::sigwait(&raw const signals, &raw mut arrived) } == 0 && sender.send(arrived).is_err() {
                return;
            }
        }
    })?;
    Ok(receiver)
}

/// The pipe whose read end each worker holds, and whose write end this first process alone holds.
fn alive_pipe() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let (alive, held) = match (passed(ALIVE), passed(HELD)) {
        (Some(alive), Some(held)) => (alive, held),
        _ => {
            let (alive, held) = UnixStream::pair()?;
            (alive.into(), held.into())
        }
    };
    inherit(alive.as_raw_fd())?;
    Ok((alive, held))
}

/// The first process: starts a worker on `listener`, then watches the file and its workers until it is stopped or the
/// newest worker ends.
fn supervise(listener: &TcpListener) -> std::io::Result<ExitCode> {
    let signals = waited()?;
    let file = match std::env::var_os(FILE) {
        Some(file) => PathBuf::from(file),
        None => std::env::current_exe()?,
    };
    let mut running = identity(&file);
    // Workers of an earlier content of the file, which this process started before it started itself again.
    let mut older: Vec<Worker> = std::env::var(OLDER)
        .unwrap_or_default()
        .split(',')
        .filter_map(|id| Some(Worker { id: id.parse().ok()?, ready: None }))
        .collect();
    let (alive, held) = alive_pipe()?;
    inherit(listener.as_raw_fd())?;
    let mut newest = start_worker(&file, listener, &alive, &older)?;
    let mut stopping = false;
    loop {
        // A worker that isn't listening yet is read often, so an older one hands over at once.
        let wait = if newest.ready.is_some() { BUILD_READ / 100 } else { BUILD_READ };
        let arrived = signals.recv_timeout(wait);
        // A worker writes its ready byte before it asks for a successor, so the byte is read before the ask.
        if let Some(ready) = &mut newest.ready {
            let mut byte = [0];
            match ready.read(&mut byte) {
                Ok(1) => {
                    newest.ready = None;
                    older.iter().for_each(|worker| signal(worker, libc::SIGUSR1));
                }
                Ok(_) => newest.ready = None,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {}
                Err(error) => return Err(error),
            }
        }
        match arrived {
            Ok(libc::SIGTERM | libc::SIGINT) => {
                stopping = true;
                std::iter::once(&newest).chain(&older).for_each(|worker| signal(worker, libc::SIGTERM));
            }
            // The newest worker asks for a successor, which one that is starting already is.
            Ok(libc::SIGUSR2) if !stopping && newest.ready.is_none() => {
                older.push(Worker { id: newest.id, ready: None });
                match start_worker(&file, listener, &alive, &older) {
                    Ok(worker) => newest = worker,
                    Err(error) => {
                        older.pop();
                        eprintln!("sharp: a new server process didn't start, so this one serves on: {error}");
                    }
                }
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(std::io::Error::other("the signal thread ended")),
        }
        loop {
            let mut status = 0;
            // SAFETY: waitpid writes the status of a child that ended, and waits for none.
            let ended = unsafe { libc::waitpid(-1, &raw mut status, libc::WNOHANG) };
            if ended <= 0 {
                break;
            }
            let code = if libc::WIFEXITED(status) { libc::WEXITSTATUS(status) } else { 1 };
            let code = u8::try_from(code).unwrap_or(1);
            older.retain(|worker| worker.id != ended);
            if ended != newest.id {
                continue;
            }
            match older.pop() {
                // A new file whose app fails to start leaves the one before it serving.
                Some(before) if !stopping => {
                    eprintln!("sharp: the new {} didn't start, so the one before it serves on", file.display());
                    newest = before;
                }
                Some(before) => newest = before,
                None => return Ok(ExitCode::from(code)),
            }
        }
        let found = identity(&file);
        if !stopping && found.is_some() && found != running {
            running = found;
            older.push(newest);
            inherit(held.as_raw_fd())?;
            // A worker that hasn't listened yet has handed nothing over, so the new first process ends it as it does
            // the others, once its own worker listens.
            let error = started(&file)
                .env(LISTENER, listener.as_raw_fd().to_string())
                .env(ALIVE, alive.as_raw_fd().to_string())
                .env(HELD, held.as_raw_fd().to_string())
                .env(OLDER, ids(&older))
                .env_remove(READY)
                .exec();
            eprintln!("sharp: {}: {error}, so the app before it serves on", file.display());
            close_on_exec(held.as_raw_fd())?;
            let Some(kept) = older.pop() else { return Err(error) };
            newest = kept;
        }
    }
}

/// Tells the first process that this worker listens.
pub(crate) fn tell_ready(ready: OwnedFd) {
    // A first process that is gone needs no answer.
    let _ = UnixStream::from(ready).write_all(&[1]);
}
