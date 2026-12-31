//! A program in a terminal of its own: held by this program, or by a keeper at a path, which it outlives.

#![expect(clippy::little_endian_bytes, reason = "an app and its keeper write each number in one order")]

pub mod keeper;
pub mod modes;
pub(crate) mod pty;
mod wire;

use std::collections::VecDeque;
use std::io;
use std::io::Error;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;

pub use pty::SIZE;
pub use pty::Start;

use crate::child::Descriptor;
use crate::child::Program;
use crate::child::Setting;
use crate::terminal::modes::Modes;

/// A program that runs in a terminal of its own.
#[derive(Debug)]
pub struct TerminalProcess {
    id: libc::pid_t,
    held: Held,
}

#[derive(Debug)]
enum Held {
    Here(Here),
    Kept(Kept),
}

/// A terminal this program holds itself.
#[derive(Debug)]
struct Here {
    terminal: OwnedFd,
    ending: OwnedFd,
    modes: Modes,
    unread: Vec<u8>,
    open: bool,
    status: Option<libc::c_int>,
}

/// A terminal a keeper holds.
#[derive(Debug)]
struct Kept {
    keeper: UnixStream,
    inbox: wire::Inbox,
    /// A copy of the terminal, which a new keeper is started with when the old one is killed.
    terminal: Option<OwnedFd>,
    path: PathBuf,
    modes: Modes,
    /// Each piece of output the keeper sent, with the offset it ends at.
    unread: VecDeque<(u64, Vec<u8>)>,
    /// What the keeper said the program ended with.
    ended: Option<Option<libc::c_int>>,
    replaced: bool,
}

fn told(what: &str) -> Error {
    Error::other(what.to_owned())
}

fn replaced() -> Error {
    told("a newer attach took the program over")
}

/// Waits until one of the descriptors is ready, or the deadline, and answers each one's events.
fn wait_for(descriptors: &[(i32, libc::c_short)], deadline: Option<Instant>) -> io::Result<Vec<libc::c_short>> {
    let mut waited: Vec<libc::pollfd> =
        descriptors.iter().map(|&(fd, events)| libc::pollfd { fd, events, revents: 0 }).collect();
    loop {
        let left = deadline.map_or(-1, |deadline| {
            let left = deadline.saturating_duration_since(Instant::now());

            libc::c_int::try_from(left.as_nanos().div_ceil(1_000_000)).unwrap_or(libc::c_int::MAX)
        });
        // SAFETY: the call reads and writes the list it is given the length of.
        let ready = unsafe { libc::poll(waited.as_mut_ptr(), waited.len() as libc::nfds_t, left) };
        if ready >= 0 {
            return Ok(waited.iter().map(|waited| waited.revents).collect());
        }
        let error = Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

impl Here {
    /// Takes one read of the output that is there, and answers the program what it asked.
    fn read(&mut self) -> io::Result<()> {
        let mut bytes = [0u8; keeper::CHUNK];
        // SAFETY: the call writes at most the length it is given.
        let read = unsafe { libc::read(self.terminal.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
        let Some(read) = usize::try_from(read).ok().filter(|&read| read > 0) else {
            let error = Error::last_os_error();
            // The end of a terminal's output is 0 bytes on macOS and `EIO` on Linux.
            if read != 0 && matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) {
                return Ok(());
            }
            self.open = false;

            return Ok(());
        };
        let sorted = self.modes.take(bytes.get(..read).unwrap_or_default());
        self.unread.extend(sorted.output);

        self.write(&sorted.answers)
    }

    /// Types the bytes, taking the output meanwhile, since a program that waits to write reads nothing.
    fn write(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            // SAFETY: the call reads the bytes it is given the length of.
            let written = unsafe { libc::write(self.terminal.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
            if let Ok(written) = usize::try_from(written) {
                bytes = bytes.get(written..).unwrap_or_default();
                continue;
            }
            let error = Error::last_os_error();
            match error.kind() {
                io::ErrorKind::Interrupted => {}
                io::ErrorKind::WouldBlock => {
                    let ready = wait_for(&[(self.terminal.as_raw_fd(), libc::POLLIN | libc::POLLOUT)], None)?;
                    if ready.first().is_some_and(|ready| ready & libc::POLLIN != 0) {
                        self.read()?;
                    }
                }
                _ => return Err(error),
            }
        }

        Ok(())
    }

    fn wait(&mut self, program: libc::pid_t, deadline: Option<Instant>) -> io::Result<Option<libc::c_int>> {
        while self.status.is_none() {
            let terminal = if self.open { self.terminal.as_raw_fd() } else { -1 };
            let ready = wait_for(&[(self.ending.as_raw_fd(), libc::POLLIN), (terminal, libc::POLLIN)], deadline)?;
            let [ended, output] = ready.as_slice() else {
                return Err(Error::from(io::ErrorKind::InvalidData));
            };
            if *output != 0 {
                self.read()?;
            }
            if *ended != 0 {
                let mut status = 0;
                // SAFETY: the call writes the status of this process's child.
                if unsafe { libc::waitpid(program, &raw mut status, libc::WNOHANG) } == program {
                    self.status = Some(status);
                }
            } else if *output == 0 || deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                return Ok(None);
            }
        }

        Ok(self.status)
    }
}

/// Spawns this executable as a keeper, asks it with one frame, and gives the socket it answers on.
fn spawn_keeper(kind: u8, payload: &[u8], terminal: Option<&OwnedFd>) -> io::Result<UnixStream> {
    if !keeper::keeps() {
        return Err(io::Error::other(
            "this program does not call sharp_keeper as it starts, so it can keep no terminal",
        ));
    }
    let (ours, theirs) = UnixStream::pair()?;
    let executable = std::env::current_exe()?.into_os_string().into_encoded_bytes();
    let mut descriptors = vec![
        (0, Descriptor::Null),
        (1, Descriptor::Null),
        (2, Descriptor::Null),
        (i64::from(keeper::APP), Descriptor::File(std::fs::File::from(OwnedFd::from(theirs)))),
    ];
    if let Some(terminal) = terminal {
        let copy = std::fs::File::from(terminal.try_clone()?);
        descriptors.push((i64::from(keeper::TERMINAL), Descriptor::File(copy)));
    }
    let mut environment = environment();
    environment.push(format!("{}={}", keeper::ASKED, keeper::SPAWNED).into_bytes());
    let setting = Setting { folder: None, environment: Some(environment), group: false };
    let mut refused = String::new();
    let spawned = crate::child::proc_open(&Program::Listed(vec![executable]), descriptors, &setting, &mut |why| {
        why.clone_into(&mut refused);
    });
    let Some(spawned) = spawned else {
        return Err(told(&refused));
    };
    // It ends at once, and leaves the keeper behind.
    spawned.process.proc_close();
    wire::send_frame(ours.as_raw_fd(), kind, &[payload], None)?;

    Ok(ours)
}

/// This program's environment, as `name=value` lines.
fn environment() -> Vec<Vec<u8>> {
    std::env::vars_os().map(|(name, value)| [name.as_bytes(), b"=", value.as_bytes()].concat()).collect()
}

/// A program this one starts holds a copy of the socket until it runs, which keeps it open past a drop, so the keeper
/// is told that this app left.
impl Drop for Kept {
    fn drop(&mut self) {
        let _ = self.keeper.shutdown(std::net::Shutdown::Both);
    }
}

impl Kept {
    fn new(keeper: UnixStream, path: PathBuf) -> Self {
        Self {
            keeper,
            inbox: wire::Inbox::default(),
            terminal: None,
            path,
            modes: Modes::default(),
            unread: VecDeque::new(),
            ended: None,
            replaced: false,
        }
    }

    /// Reads until the keeper says which program it holds, or gives none where it closes first.
    fn ready(&mut self) -> io::Result<Option<libc::pid_t>> {
        loop {
            while let Some((kind, payload)) = self.inbox.next() {
                match kind {
                    wire::READY => {
                        self.terminal = self.inbox.files.pop();

                        return Ok(Some(wire::Reader(&payload).number()? as libc::pid_t));
                    }
                    wire::FAILED => return Err(told(&String::from_utf8_lossy(&payload))),
                    _ => {}
                }
            }
            match self.inbox.fill(self.keeper.as_raw_fd()) {
                Ok(0) => return Ok(None),
                // A keeper that ends with our greeting unread resets the connection, on Linux.
                Err(error) if error.kind() == io::ErrorKind::ConnectionReset => return Ok(None),
                read => drop(read?),
            }
        }
    }

    /// Takes each frame that arrived whole.
    fn take(&mut self) -> io::Result<()> {
        while let Some((kind, payload)) = self.inbox.next() {
            match kind {
                wire::OUTPUT => {
                    let to = wire::Reader(&payload).number()?;
                    let output = payload.get(8..).unwrap_or_default().to_vec();
                    self.modes.take(&output);
                    self.unread.push_back((to, output));
                }
                wire::READY => self.terminal = self.inbox.files.pop(),
                wire::EXIT => self.ended = Some(payload.as_slice().try_into().ok().map(libc::c_int::from_le_bytes)),
                wire::REPLACED => self.replaced = true,
                _ => {}
            }
        }

        Ok(())
    }

    /// Waits for more from the keeper, starting a new one where it was killed. Answers false at the deadline.
    fn pump(&mut self, program: libc::pid_t, deadline: Option<Instant>) -> io::Result<bool> {
        let ready = wait_for(&[(self.keeper.as_raw_fd(), libc::POLLIN)], deadline)?;
        if ready.iter().all(|&ready| ready == 0) {
            return Ok(false);
        }
        let read = self.inbox.fill(self.keeper.as_raw_fd());
        let gone = match read {
            Ok(count) => count == 0,
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => true,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => false,
            Err(error) => return Err(error),
        };
        self.take()?;
        if gone && !self.replaced && self.ended.is_none() {
            self.adopt(program)?;
        }

        Ok(true)
    }

    /// Starts a new keeper with the copy of the terminal.
    fn adopt(&mut self, program: libc::pid_t) -> io::Result<()> {
        let Some(terminal) = self.terminal.take() else {
            return Err(told("the keeper is gone, and took the program with it"));
        };
        let mut payload = Vec::new();
        wire::text_of(&mut payload, self.path.as_os_str().as_bytes());
        payload.extend_from_slice(&(program as u64).to_le_bytes());
        wire::text_of(&mut payload, &self.modes.replay());
        self.keeper = spawn_keeper(wire::ADOPT, &payload, Some(&terminal))?;
        self.inbox = wire::Inbox::default();
        // The new keeper counts its output from nothing.
        for (to, _) in &mut self.unread {
            *to = 0;
        }
        if self.ready()?.is_none() {
            return Err(told("the keeper is gone, and no new one started"));
        }

        Ok(())
    }

    fn say(&mut self, program: libc::pid_t, kind: u8, payload: &[u8]) -> io::Result<()> {
        self.take()?;
        if self.replaced {
            return Err(replaced());
        }
        if wire::send_frame(self.keeper.as_raw_fd(), kind, &[payload], None).is_ok() {
            return Ok(());
        }
        // The keeper closed: what it still sent says why.
        let before = self.keeper.as_raw_fd();
        while !self.replaced && self.ended.is_none() && self.keeper.as_raw_fd() == before {
            if !self.pump(program, None)? {
                break;
            }
        }
        if self.replaced {
            return Err(replaced());
        }
        if self.ended.is_some() {
            return Err(told("the program ended"));
        }

        wire::send_frame(self.keeper.as_raw_fd(), kind, &[payload], None)
    }

    /// Tells the keeper that the exit status arrived, so it ends.
    fn finish(&self) {
        let _ = wire::send_frame(self.keeper.as_raw_fd(), wire::READ, &[&u64::MAX.to_le_bytes()], None);
    }
}

impl TerminalProcess {
    /// Starts the program in a terminal of its own. With a path to keep it at, a keeper holds it, and another program
    /// [`attaches`](Self::attach) to it there.
    ///
    /// # Errors
    ///
    /// Returns why the program didn't start, naming the program, the folder or the path.
    pub fn start(start: &Start, keep_at: Option<&Path>) -> io::Result<Self> {
        let Some(path) = keep_at else {
            let (terminal, id) = pty::start(start)?;
            pty::nonblocking(terminal.as_raw_fd())?;
            let held = Here {
                terminal,
                ending: pty::ending(id)?,
                modes: Modes::default(),
                unread: Vec::new(),
                open: true,
                status: None,
            };

            return Ok(Self { id, held: Held::Here(held) });
        };
        let path = std::path::absolute(path)?;
        let mut payload = Vec::new();
        wire::text_of(&mut payload, path.as_os_str().as_bytes());
        wire::list(&mut payload, &start.command);
        wire::text_of(&mut payload, start.setting.folder.as_deref().unwrap_or_default());
        wire::list(&mut payload, &start.setting.environment.clone().unwrap_or_else(environment));
        let mut kept = Kept::new(spawn_keeper(wire::START, &payload, None)?, path);
        let Some(id) = kept.ready()? else {
            return Err(told("the keeper ended before the program started"));
        };

        Ok(Self { id, held: Held::Kept(kept) })
    }

    /// Takes over the program kept at the path, or gives none where nothing is kept there.
    ///
    /// # Errors
    ///
    /// Returns why the path can't be reached.
    pub fn attach(path: &Path) -> io::Result<Option<Self>> {
        let path = std::path::absolute(path)?;
        let keeper = match UnixStream::connect(&path) {
            Ok(keeper) => keeper,
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) => {
                return Ok(None);
            }
            Err(error) => return Err(pty::named(&path.display().to_string(), error)),
        };
        // A keeper that ended meanwhile refuses the write with a signal, unless it is ignored.
        // SAFETY: ignoring a signal installs no handler.
        unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
        let executable = std::env::current_exe()?;
        let greeted = wire::send_frame(keeper.as_raw_fd(), wire::HELLO, &[executable.as_os_str().as_bytes()], None);
        let mut kept = Kept::new(keeper, path);
        if greeted.is_err() {
            return Ok(None);
        }

        Ok(kept.ready()?.map(|id| Self { id, held: Held::Kept(kept) }))
    }

    /// The program's process id.
    #[must_use]
    pub fn id(&self) -> i32 {
        self.id
    }

    /// The next piece of the program's output, waiting for one, or none once it ended.
    ///
    /// # Errors
    ///
    /// Returns why the terminal can't be read.
    pub fn read(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(read) = self.try_read()? {
                return Ok(read);
            }
            let waited: Vec<_> = self.waits_on(false).into_iter().map(|fd| (fd, libc::POLLIN)).collect();
            wait_for(&waited, None)?;
        }
    }

    /// What [`read`](Self::read) gives, without waiting, or none where nothing is there yet.
    ///
    /// # Errors
    ///
    /// Returns why the terminal can't be read.
    pub fn try_read(&mut self) -> io::Result<Option<Option<Vec<u8>>>> {
        match &mut self.held {
            Held::Here(here) => {
                if here.unread.is_empty() && here.open {
                    let ready = wait_for(&[(here.terminal.as_raw_fd(), libc::POLLIN)], Some(Instant::now()))?;
                    if ready.iter().any(|&ready| ready != 0) {
                        here.read()?;
                    }
                }
                if !here.unread.is_empty() {
                    return Ok(Some(Some(std::mem::take(&mut here.unread))));
                }

                Ok((!here.open).then_some(None))
            }
            Held::Kept(kept) => loop {
                kept.take()?;
                if let Some((to, output)) = kept.unread.pop_front() {
                    // One that is gone, or replaced, counts nothing.
                    if !kept.replaced && kept.ended.is_none() {
                        let _ = wire::send_frame(kept.keeper.as_raw_fd(), wire::READ, &[&to.to_le_bytes()], None);
                    }

                    return Ok(Some(Some(output)));
                }
                if kept.ended.is_some() {
                    kept.finish();

                    return Ok(Some(None));
                }
                if kept.replaced {
                    return Ok(Some(None));
                }
                if !kept.pump(self.id, Some(Instant::now()))? {
                    return Ok(None);
                }
            },
        }
    }

    /// The descriptors that are readable once there may be more output, or, with `ending`, once the program may have
    /// ended.
    #[must_use]
    pub fn waits_on(&self, ending: bool) -> Vec<RawFd> {
        match &self.held {
            Held::Here(here) => {
                let output = here.open.then(|| here.terminal.as_raw_fd());

                output.into_iter().chain(ending.then(|| here.ending.as_raw_fd())).collect()
            }
            Held::Kept(kept) => vec![kept.keeper.as_raw_fd()],
        }
    }

    /// Types the bytes into the program's terminal.
    ///
    /// # Errors
    ///
    /// Returns an error once the program ended, or another attach took it over.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match &mut self.held {
            Held::Here(here) => here.write(bytes),
            Held::Kept(kept) => kept.say(self.id, wire::INPUT, bytes),
        }
    }

    /// Types what the terminal takes of the bytes without waiting, and answers how many it took. A keeper takes all.
    ///
    /// # Errors
    ///
    /// As [`write`](Self::write).
    pub fn try_write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let Held::Here(here) = &mut self.held else {
            return self.write(bytes).map(|()| bytes.len());
        };
        // SAFETY: the call reads the bytes it is given the length of.
        let written = unsafe { libc::write(here.terminal.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
        if let Ok(written) = usize::try_from(written) {
            return Ok(written);
        }
        let error = Error::last_os_error();
        match error.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => Ok(0),
            _ => Err(error),
        }
    }

    /// The descriptor that is writable once the terminal takes more.
    #[must_use]
    pub fn types_on(&self) -> Option<RawFd> {
        match &self.held {
            Held::Here(here) => Some(here.terminal.as_raw_fd()),
            Held::Kept(_) => None,
        }
    }

    /// Sets the size of the terminal.
    ///
    /// # Errors
    ///
    /// Returns why the size can't be set.
    pub fn resize(&mut self, columns: u16, rows: u16) -> io::Result<()> {
        match &mut self.held {
            Held::Here(here) => pty::resize(here.terminal.as_raw_fd(), columns, rows),
            Held::Kept(kept) => {
                let size = [columns.to_le_bytes(), rows.to_le_bytes()].concat();

                kept.say(self.id, wire::RESIZE, &size)
            }
        }
    }

    /// Sends the signal to the program that was started.
    ///
    /// # Errors
    ///
    /// Returns why the signal can't be sent.
    pub fn signal(&mut self, signal: i32) -> io::Result<()> {
        match &mut self.held {
            Held::Here(here) => {
                if here.status.is_none() {
                    // SAFETY: the call takes two numbers, and the program holds its id until it is waited for.
                    pty::checked(unsafe { libc::kill(self.id, signal) })?;
                }

                Ok(())
            }
            Held::Kept(kept) => kept.say(self.id, wire::SIGNAL, &signal.to_le_bytes()),
        }
    }

    /// Kills every process of the terminal's session.
    ///
    /// # Errors
    ///
    /// Returns why a keeper can't be told.
    pub fn kill(&mut self) -> io::Result<()> {
        match &mut self.held {
            Held::Here(here) => {
                if here.status.is_none() {
                    pty::kill_session(self.id);
                }

                Ok(())
            }
            Held::Kept(kept) => kept.say(self.id, wire::KILL, &[]),
        }
    }

    /// The wait status the program ended with, or none where it still runs after `timeout`. Its input stays open.
    ///
    /// # Errors
    ///
    /// Returns an error where another attach took the program over, or a killed keeper took the status with it.
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Option<i32>> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        match &mut self.held {
            Held::Here(here) => here.wait(self.id, deadline),
            Held::Kept(kept) => loop {
                kept.take()?;
                if kept.replaced {
                    return Err(replaced());
                }
                if let Some(ended) = kept.ended {
                    kept.finish();

                    return ended
                        .map(Some)
                        .ok_or_else(|| told("the keeper was killed, so the program's exit code is lost"));
                }
                if !kept.pump(self.id, deadline)? {
                    return Ok(None);
                }
            },
        }
    }
}
