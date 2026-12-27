//! Replacing a running app's file with no request dropped, as HAProxy's master-worker mode does. The first process holds
//! the listening socket and serves nothing. A worker, its child, serves. When the file is replaced, the first process
//! starts itself again from the new file under the same process ID, so a container whose first process is the app keeps
//! running. It starts a worker of the new file on the same socket, and once that one listens, it sends each older worker
//! SIGUSR1, which finishes the requests it has and ends.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError};

use crate::{App, BUILD_READ, Inherited, SUCCESSOR, Serving, Settings, listener, retire_process, run_on};

/// The listening socket's file descriptor, which every process of the app but the first one started inherits.
const LISTENER: &str = "SHARP_LISTENER";
/// The file descriptor a worker writes a byte to once it listens. Only a worker has it.
const READY: &str = "SHARP_READY";
/// The process IDs of the workers the first process started before it started itself again, with a comma between two.
const OLDER: &str = "SHARP_OLDER";
/// The app's file, which the first process reads before anything can replace it.
const FILE: &str = "SHARP_FILE";
/// The process ID of the worker a server that moved to a new process watches.
const SUCCESSOR_ID: &str = "SHARP_SUCCESSOR";

/// Serves `app` as [`crate::run`] does, from a worker process whose file can be replaced while it serves. `serving`'s
/// builds are none, since a new build is a new file.
pub fn run_replaceable(app: &'static dyn App, settings: Settings, serving: Serving) -> ExitCode {
    let inherited = inherited();
    if inherited.ready.is_some() {
        if let Err(error) = crate::stop_on_signal() {
            eprintln!("sharp: the stop signals: {error}");
            return ExitCode::FAILURE;
        }
        return run_on(app, settings, serving, inherited);
    }
    let address = serving.listen.or_else(|| settings.listen.clone()).unwrap_or_else(|| crate::DEFAULT_LISTEN.to_owned());
    let listener = match inherited.listener.map_or_else(|| bind(&address), Ok) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("sharp: {address}: {error}");
            return ExitCode::FAILURE;
        }
    };
    match supervise(&listener, None) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("sharp: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What this process got from the one that started it: nothing, for the first.
pub(crate) fn inherited() -> Inherited {
    let number = |name| std::env::var(name).ok().and_then(|number| number.parse::<RawFd>().ok());
    // SAFETY: the process that started this one passes its listening socket's descriptor, which this one owns a copy of.
    let listener = number(LISTENER).map(|number| unsafe { TcpListener::from_raw_fd(number) });
    // SAFETY: it passes the descriptor of its pipe's end too, which nothing else here owns.
    let ready = number(READY).map(|number| unsafe { OwnedFd::from_raw_fd(number) });
    let announce = ready.is_none() || std::env::var_os(OLDER).is_none();
    Inherited { listener, ready, announce }
}

/// Moves the server to a new process of itself on `listener`. A worker asks its first process for one. A server with no
/// first process starts one, and once it listens, retires: it then becomes the first process, with [`become_supervisor`].
pub(crate) async fn move_to_successor(listener: &TcpListener, supervised: bool) -> bool {
    if supervised {
        // SAFETY: getppid names the first process, which takes SIGUSR2.
        unsafe { libc::kill(libc::getppid(), libc::SIGUSR2) };
        return true;
    }
    let started = start_successor(listener).await;
    if let Err(error) = &started {
        eprintln!("php-http: a new server process didn't start, so this one serves on: {error}");
    }
    started.is_ok()
}

async fn start_successor(listener: &TcpListener) -> std::io::Result<()> {
    let this = Worker { id: libc::pid_t::try_from(std::process::id()).map_err(std::io::Error::other)?, ready: None };
    inherit(listener.as_raw_fd())?;
    let worker = start_worker(&std::env::current_exe()?, listener, &[this])?;
    SUCCESSOR.store(worker.id, Ordering::SeqCst);
    let Some(mut ready) = worker.ready else { return Ok(()) };
    ready.set_nonblocking(false)?;
    let listens = tokio::task::spawn_blocking(move || ready.read_exact(&mut [0]));
    if let Err(error) = listens.await.map_err(std::io::Error::other)? {
        SUCCESSOR.store(0, Ordering::SeqCst);
        // SAFETY: the worker closed its pipe's end as it ended, and nothing else waits for it.
        unsafe { libc::waitpid(worker.id, std::ptr::null_mut(), 0) };
        return Err(error);
    }
    retire_process();
    Ok(())
}

/// Starts this program again as the first process of the worker `successor`, in this process's place, so its ID and its
/// children stay. Returns only the error of a start that failed.
pub(crate) fn become_supervisor(listener: &TcpListener, successor: libc::pid_t) -> std::io::Error {
    match std::env::current_exe().and_then(|file| inherit(listener.as_raw_fd()).map(|()| file)) {
        Ok(file) => started(&file)
            .env(LISTENER, listener.as_raw_fd().to_string())
            .env(SUCCESSOR_ID, successor.to_string())
            .env_remove(READY)
            .env_remove(OLDER)
            .exec(),
        Err(error) => error,
    }
}

/// The exit code of a server that moved to a new process of itself, once that process ends, or None for a server that
/// did not. It watches the process, passes it each stop signal, and starts its successor when it asks.
#[must_use]
pub fn supervise_successor() -> Option<ExitCode> {
    let successor = std::env::var(SUCCESSOR_ID).ok()?.parse::<libc::pid_t>().ok()?;
    let listener = inherited().listener?;
    Some(supervise(&listener, Some(successor)).unwrap_or_else(|error| {
        eprintln!("php-http: {error}");
        ExitCode::FAILURE
    }))
}

fn bind(address: &str) -> std::io::Result<TcpListener> {
    let address: SocketAddr = address.parse().map_err(|_| std::io::Error::other("not an address to listen on"))?;
    listener(address)
}

/// What names one content of the file at `path`: none while no file is there.
fn identity(path: &Path) -> Option<(u64, u64, i64, i64, u64)> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.dev(), file.ino(), file.mtime(), file.mtime_nsec(), file.size()))
}

/// Keeps `descriptor` open in a process this one starts.
fn inherit(descriptor: RawFd) -> std::io::Result<()> {
    // SAFETY: the descriptor is open, and F_SETFD clears its close-on-exec flag alone.
    if unsafe { libc::fcntl(descriptor, libc::F_SETFD, 0) } == -1 {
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

fn start_worker(file: &Path, listener: &TcpListener, older: &[Worker]) -> std::io::Result<Worker> {
    let (ready, write) = UnixStream::pair()?;
    ready.set_nonblocking(true)?;
    inherit(write.as_raw_fd())?;
    let mut command = started(file);
    command.env(LISTENER, listener.as_raw_fd().to_string()).env(READY, write.as_raw_fd().to_string());
    // A worker serves: only the first process, which this one may have become, watches a successor.
    command.env_remove(SUCCESSOR_ID);
    if older.is_empty() {
        command.env_remove(OLDER);
    } else {
        command.env(OLDER, ids(older));
    }
    #[cfg(target_os = "linux")]
    // SAFETY: prctl is safe to call between fork and exec.
    unsafe {
        command.pre_exec(|| match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
            0 => Ok(()),
            _ => Err(std::io::Error::last_os_error()),
        });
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

/// The first process: starts a worker on `listener`, then watches the file and its workers until it is stopped or the
/// newest worker ends.
fn supervise(listener: &TcpListener, successor: Option<libc::pid_t>) -> std::io::Result<ExitCode> {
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
    inherit(listener.as_raw_fd())?;
    let mut newest = match successor {
        Some(id) => Worker { id, ready: None },
        None => start_worker(&file, listener, &older)?,
    };
    let mut stopping = false;
    loop {
        // A worker that isn't listening yet is read often, so an older one hands over at once.
        let wait = if newest.ready.is_some() { BUILD_READ / 100 } else { BUILD_READ };
        match signals.recv_timeout(wait) {
            Ok(libc::SIGTERM | libc::SIGINT) => {
                stopping = true;
                std::iter::once(&newest).chain(&older).for_each(|worker| signal(worker, libc::SIGTERM));
            }
            // The newest worker asks for a successor, which one that is starting already is.
            Ok(libc::SIGUSR2) if !stopping && newest.ready.is_none() => {
                older.push(Worker { id: newest.id, ready: None });
                match start_worker(&file, listener, &older) {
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
        // A server that moved to a new process takes each new build there, not from its own file.
        let found = if successor.is_some() { None } else { identity(&file) };
        if !stopping && found.is_some() && found != running {
            running = found;
            older.push(newest);
            // A worker that hasn't listened yet has handed nothing over, so the new first process ends it as it does
            // the others, once its own worker listens.
            let error = started(&file)
                .env(LISTENER, listener.as_raw_fd().to_string())
                .env(OLDER, ids(&older))
                .env_remove(READY)
                .exec();
            eprintln!("sharp: {}: {error}, so the app before it serves on", file.display());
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
