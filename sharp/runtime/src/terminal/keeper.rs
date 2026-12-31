//! The keeper: the app's own executable, run once more, that holds a program in a terminal and listens at a path, so
//! the program outlives the app. It does what `dtach` does.

use std::collections::VecDeque;
use std::fs::File;
use std::io;
use std::io::Error;
use std::io::Read;
use std::io::Seek;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::os::fd::FromRawFd;
use std::os::fd::OwnedFd;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixListener;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use super::modes::Modes;
use super::pty;
use super::pty::Start;
use super::wire;
use crate::child::Setting;

/// The variable an app spawns a keeper with: [`SPAWNED`], or [`RESUMED`] before the file a keeper left its state in.
pub(crate) const ASKED: &str = "SHARP_KEEPER";
pub(crate) const SPAWNED: &str = "new";
const RESUMED: &str = "resume:";

/// The descriptor a spawned keeper talks to its app on, and the one it is given a terminal on.
pub(crate) const APP: RawFd = 3;
pub(crate) const TERMINAL: RawFd = 4;

/// The newest output a keeper holds that nobody read.
pub const KEPT: usize = 1 << 20;

/// The output taken in one read, and sent in one frame.
pub(crate) const CHUNK: usize = 0x4000;

/// How many milliseconds without output say that all of an ended program's arrived.
const LAST_OUTPUT: libc::c_int = 100;

/// An app on the other end of a socket.
struct App {
    socket: UnixStream,
    inbox: wire::Inbox,
    waiting: Vec<u8>,
    /// Whether the terminal goes along with the next bytes, as it does with `READY`.
    terminal: bool,
    told_end: bool,
}

impl App {
    fn new(socket: UnixStream) -> io::Result<Self> {
        socket.set_nonblocking(true)?;

        Ok(Self { socket, inbox: wire::Inbox::default(), waiting: Vec::new(), terminal: false, told_end: false })
    }

    /// Reads what the socket has, and answers whether the other end is still there.
    fn read(&mut self) -> bool {
        match self.inbox.fill(self.socket.as_raw_fd()) {
            Ok(count) => count > 0,
            Err(error) => waits(&error),
        }
    }

    /// Sends what the socket takes of what waits, and answers whether the other end is still there.
    fn write(&mut self, terminal: &OwnedFd) -> bool {
        if self.waiting.is_empty() {
            return true;
        }
        match wire::send(self.socket.as_raw_fd(), &self.waiting, self.terminal.then_some(terminal)) {
            Ok(count) => {
                self.waiting.drain(..count);
                self.terminal = false;

                true
            }
            Err(error) => waits(&error),
        }
    }
}

fn waits(error: &Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
}

struct Keeper {
    path: PathBuf,
    listener: UnixListener,
    terminal: OwnedFd,
    program: libc::pid_t,
    /// Readable once the program ended. A keeper that adopted the program is not its parent, and has none.
    ending: Option<OwnedFd>,
    /// The device and the file of the executable this keeper runs.
    build: (u64, u64),
    modes: Modes,
    /// The output from `first` on that no app said it read.
    output: VecDeque<u8>,
    first: u64,
    /// How far the attached app was sent.
    sent: u64,
    attached: Option<App>,
    /// Apps that connected and said nothing yet.
    arriving: Vec<App>,
    /// Apps another one took over from, which still get what was on its way to them.
    leaving: Vec<App>,
    input: Vec<u8>,
    /// Whether the terminal may still give output.
    open: bool,
    /// The wait status the program ended with, or none where it was told to a keeper that is gone.
    ended: Option<Option<libc::c_int>>,
}

fn build_of(path: &std::path::Path) -> io::Result<(u64, u64)> {
    let file = std::fs::metadata(path)?;

    Ok((file.dev(), file.ino()))
}

/// Whether this program becomes a keeper where it is spawned as one. One that doesn't would run its own `main` in place
/// of the keeper, and each copy of it would spawn more, so it spawns none.
static KEEPS: AtomicBool = AtomicBool::new(false);

pub(crate) fn keeps() -> bool {
    KEEPS.load(Ordering::Relaxed)
}

/// Turns this process into a keeper where an app spawned it as one, and never returns then. The `main` of an app that
/// starts terminals calls it before any other code.
#[unsafe(no_mangle)]
pub extern "C" fn sharp_keeper() {
    KEEPS.store(true, Ordering::Relaxed);
    let Some(asked) = std::env::var_os(ASKED) else {
        return;
    };
    let Ok(asked) = asked.into_string() else {
        return;
    };
    // SAFETY: nothing else runs yet.
    unsafe { std::env::remove_var(ASKED) };
    // SAFETY: ignoring a signal installs no handler.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_IGN) };
    // SAFETY: as above.
    unsafe { libc::signal(libc::SIGHUP, libc::SIG_IGN) };
    let kept = if let Some(state) = asked.strip_prefix(RESUMED) {
        state.parse().map_err(|_| Error::from(io::ErrorKind::InvalidData)).and_then(Keeper::resume)
    } else {
        begin()
    };
    if let Ok(mut keeper) = kept {
        keeper.serve();
    }
    // SAFETY: the call ends the process, and the app's code never runs in it.
    unsafe { libc::_exit(0) }
}

/// Reads what the app asks for, and starts or adopts its program.
fn begin() -> io::Result<Keeper> {
    // SAFETY: the app spawned this process with its socket on this number.
    let app = unsafe { UnixStream::from_raw_fd(APP) };
    // The app waits for the process it spawned, which this ends, so none is left for it to wait for.
    // SAFETY: nothing else runs, so the copy has all it needs.
    match unsafe { libc::fork() } {
        -1 => return Err(Error::last_os_error()),
        0 => {}
        // SAFETY: the call ends the process.
        _ => unsafe { libc::_exit(0) },
    }
    // SAFETY: the call takes nothing.
    pty::checked(unsafe { libc::setsid() })?;
    // What the app left open for the programs it starts is none of the keeper's.
    for descriptor in pty::inherited()?.into_iter().filter(|&descriptor| descriptor > TERMINAL) {
        // SAFETY: nothing of this process holds it: the app's code never runs here.
        unsafe { libc::close(descriptor) };
    }
    let kept = prepare(&app);
    if let Err(error) = &kept {
        let _ = wire::send_frame(app.as_raw_fd(), wire::FAILED, &[error.to_string().as_bytes()], None);
    }
    let mut keeper = kept?;
    let mut first = App::new(app)?;
    wire::frame(&mut first.waiting, wire::READY, &[&(keeper.program as u64).to_le_bytes()]);
    first.terminal = true;
    keeper.attached = Some(first);
    // It holds no folder of the app's.
    let _ = std::env::set_current_dir("/");

    Ok(keeper)
}

fn prepare(app: &UnixStream) -> io::Result<Keeper> {
    let mut inbox = wire::Inbox::default();
    let (kind, payload) = loop {
        if let Some(frame) = inbox.next() {
            break frame;
        }
        if inbox.fill(app.as_raw_fd())? == 0 {
            return Err(Error::from(io::ErrorKind::UnexpectedEof));
        }
    };
    let mut reader = wire::Reader(&payload);
    let path = PathBuf::from(std::ffi::OsString::from_vec(reader.text()?));
    let build = build_of(&std::env::current_exe()?)?;
    let listener = listen(&path)?;
    let mut modes = Modes::default();
    let (terminal, program, ending) = if kind == wire::ADOPT {
        let program = reader.number()? as libc::pid_t;
        modes.take(&reader.text()?);
        // SAFETY: the app spawned this process with the terminal on this number.
        let terminal = unsafe { OwnedFd::from_raw_fd(TERMINAL) };
        pty::close_on_exec(TERMINAL, true)?;

        (terminal, program, None)
    } else {
        let command = reader.list()?;
        let folder = reader.text()?;
        let environment = reader.list()?;
        let setting =
            Setting { folder: (!folder.is_empty()).then_some(folder), environment: Some(environment), group: false };
        pty::close_on_exec(APP, true)?;
        let (terminal, program) = pty::start(&Start { command, setting }).inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;

        (terminal, program, Some(pty::ending(program)?))
    };
    pty::close_on_exec(APP, true)?;
    pty::nonblocking(terminal.as_raw_fd())?;

    Ok(Keeper {
        path,
        listener,
        terminal,
        program,
        ending,
        build,
        modes,
        output: VecDeque::new(),
        first: 0,
        sent: 0,
        attached: None,
        arriving: Vec::new(),
        leaving: Vec::new(),
        input: Vec::new(),
        open: true,
        ended: None,
    })
}

/// Listens at the path, which only its user reaches.
fn listen(path: &std::path::Path) -> io::Result<UnixListener> {
    let shown = path.display().to_string();
    if UnixStream::connect(path).is_ok() {
        return Err(Error::new(io::ErrorKind::AddrInUse, format!("{shown}: another program is kept there")));
    }
    // A keeper that was killed leaves its socket behind.
    if std::fs::symlink_metadata(path).is_ok_and(|file| std::os::unix::fs::FileTypeExt::is_socket(&file.file_type())) {
        std::fs::remove_file(path).map_err(|error| pty::named(&shown, error))?;
    }
    // SAFETY: the call takes a mode, and nothing else runs.
    let mask = unsafe { libc::umask(0o177) };
    let listener = UnixListener::bind(path);
    // SAFETY: as above.
    unsafe { libc::umask(mask) };
    let listener = listener.map_err(|error| pty::named(&shown, error))?;
    listener.set_nonblocking(true)?;

    Ok(listener)
}

fn watched(descriptor: RawFd, read: bool, write: bool) -> libc::pollfd {
    let mut events = 0;
    if read {
        events |= libc::POLLIN;
    }
    if write {
        events |= libc::POLLOUT;
    }

    libc::pollfd { fd: descriptor, events, revents: 0 }
}

impl Keeper {
    fn end(&self) -> u64 {
        self.first + self.output.len() as u64
    }

    /// Holds the program until an app has its exit status.
    fn serve(&mut self) {
        loop {
            self.queue();
            let terminal = if self.open { self.terminal.as_raw_fd() } else { -1 };
            let mut waited = vec![
                watched(self.listener.as_raw_fd(), true, false),
                watched(terminal, true, !self.input.is_empty()),
                watched(self.ending.as_ref().map_or(-1, AsRawFd::as_raw_fd), true, false),
                watched(
                    self.attached.as_ref().map_or(-1, |app| app.socket.as_raw_fd()),
                    true,
                    self.attached.as_ref().is_some_and(|app| !app.waiting.is_empty()),
                ),
            ];
            waited.extend(self.arriving.iter().map(|app| watched(app.socket.as_raw_fd(), true, false)));
            waited.extend(self.leaving.iter().map(|app| watched(app.socket.as_raw_fd(), false, true)));
            // Another program may hold the terminal of one that ended open.
            let last = self.open && self.ended.is_some();
            let timeout = if last { LAST_OUTPUT } else { -1 };
            // SAFETY: the call reads and writes the list it is given the length of.
            let ready = unsafe { libc::poll(waited.as_mut_ptr(), waited.len() as libc::nfds_t, timeout) };
            if ready < 0 {
                continue;
            }
            if ready == 0 && last {
                self.open = false;
                continue;
            }
            let events: Vec<libc::c_short> = waited.iter().map(|waited| waited.revents).collect();
            let [listener, terminal, ending, attached, rest @ ..] = events.as_slice() else {
                return;
            };
            let (arriving, leaving) = rest.split_at(self.arriving.len().min(rest.len()));

            if *terminal & libc::POLLOUT != 0 {
                self.type_in();
            }
            if *terminal & (libc::POLLIN | libc::POLLHUP | libc::POLLERR) != 0 {
                self.read_output();
            }
            if *ending != 0 {
                self.reap();
            }
            if *attached != 0 && self.answer() {
                return;
            }
            let mut left = leaving.iter();
            self.leaving.retain_mut(|app| {
                left.next().is_none_or(|&events| events == 0 || app.write(&self.terminal) && !app.waiting.is_empty())
            });
            let spoke: Vec<usize> =
                arriving.iter().enumerate().filter(|&(_, &events)| events != 0).map(|(at, _)| at).collect();
            for at in spoke.into_iter().rev() {
                if self.greet(at) {
                    return;
                }
            }
            if *listener != 0
                && let Ok((socket, _)) = self.listener.accept()
                && let Ok(app) = App::new(socket)
            {
                self.arriving.push(app);
            }
        }
    }

    /// Puts the next piece of output, or the exit status behind the last, on its way to the attached app.
    fn queue(&mut self) {
        let end = self.end();
        let Some(app) = self.attached.as_mut().filter(|app| app.waiting.is_empty()) else {
            return;
        };
        if self.sent < end {
            let from = (self.sent - self.first) as usize;
            let chunk: Vec<u8> = self.output.iter().skip(from).take(CHUNK).copied().collect();
            self.sent += chunk.len() as u64;
            wire::frame(&mut app.waiting, wire::OUTPUT, &[&self.sent.to_le_bytes(), &chunk]);
        } else if let Some(ended) = self.ended.filter(|_| !self.open && !app.told_end) {
            app.told_end = true;
            let status = ended.map(libc::c_int::to_le_bytes);
            wire::frame(&mut app.waiting, wire::EXIT, &[status.as_ref().map_or(&[][..], |status| status)]);
        }
    }

    fn type_in(&mut self) {
        // SAFETY: the call reads the bytes it is given the length of.
        let written = unsafe { libc::write(self.terminal.as_raw_fd(), self.input.as_ptr().cast(), self.input.len()) };
        if let Ok(written) = usize::try_from(written) {
            self.input.drain(..written);
        } else if !waits(&Error::last_os_error()) {
            self.input.clear();
        }
    }

    /// Takes one read of the program's output.
    fn read_output(&mut self) {
        let mut bytes = [0u8; CHUNK];
        // SAFETY: the call writes at most the length it is given.
        let read = unsafe { libc::read(self.terminal.as_raw_fd(), bytes.as_mut_ptr().cast(), bytes.len()) };
        let Some(read) = usize::try_from(read).ok().filter(|&read| read > 0) else {
            // The end of a terminal's output is 0 bytes on macOS and `EIO` on Linux.
            if read == 0 || !waits(&Error::last_os_error()) {
                self.open = false;
                if self.ending.is_none() && self.ended.is_none() {
                    self.ended = Some(None);
                }
            }

            return;
        };
        let sorted = self.modes.take(bytes.get(..read).unwrap_or_default());
        self.input.extend(sorted.answers);
        self.output.extend(sorted.output);
        let dropped = self.output.len().saturating_sub(KEPT);
        self.output.drain(..dropped);
        self.first += dropped as u64;
        self.sent = self.sent.max(self.first);
    }

    /// Waits for the program that ended. What it wrote last may still be on its way, so the terminal is read on.
    fn reap(&mut self) {
        let mut status = 0;
        // SAFETY: the call writes the status of this process's child.
        if unsafe { libc::waitpid(self.program, &raw mut status, libc::WNOHANG) } != self.program {
            return;
        }
        self.ending = None;
        self.ended = Some(Some(status));
    }

    /// Takes what the attached app says, and answers whether the keeper is done.
    fn answer(&mut self) -> bool {
        let Some(app) = self.attached.as_mut() else {
            return false;
        };
        // What an app typed before it closed counts, so only a read that finds no more says it is gone.
        let there = app.read();
        app.write(&self.terminal);
        while let Some((kind, payload)) = self.attached.as_mut().and_then(|app| app.inbox.next()) {
            if self.ask(kind, &payload) {
                return true;
            }
        }
        if !there {
            self.attached = None;
        }

        false
    }

    fn ask(&mut self, kind: u8, payload: &[u8]) -> bool {
        match kind {
            wire::INPUT if self.ended.is_none() => self.input.extend_from_slice(payload),
            wire::RESIZE => {
                if let &[a, b, c, d] = payload {
                    let _ =
                        pty::resize(self.terminal.as_raw_fd(), u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]));
                }
            }
            wire::SIGNAL if self.ended.is_none() => {
                if let Ok(signal) = payload.try_into() {
                    // SAFETY: the call takes two numbers.
                    unsafe { libc::kill(self.program, libc::c_int::from_le_bytes(signal)) };
                }
            }
            wire::KILL if self.ended.is_none() => pty::kill_session(self.program),
            wire::READ => {
                let Ok(to) = wire::Reader(payload).number() else {
                    return false;
                };
                if to == u64::MAX {
                    let _ = std::fs::remove_file(&self.path);

                    return true;
                }
                let read = (to.saturating_sub(self.first) as usize).min(self.output.len());
                self.output.drain(..read);
                self.first += read as u64;
            }
            _ => {}
        }

        false
    }

    /// Takes the first frame of an app that connected, which makes it the attached one.
    fn greet(&mut self, at: usize) -> bool {
        let Some(app) = self.arriving.get_mut(at) else {
            return false;
        };
        let there = app.read();
        let Some((kind, path)) = app.inbox.next() else {
            if !there {
                self.arriving.remove(at);
            }

            return false;
        };
        let app = self.arriving.remove(at);
        if kind != wire::HELLO {
            return false;
        }
        if self.hear_out() {
            return true;
        }
        self.take_over(app);
        let executable = PathBuf::from(std::ffi::OsString::from_vec(path));
        if build_of(&executable).is_ok_and(|build| build != self.build) {
            // Where the other build doesn't run, this one goes on.
            let _ = self.turn_into(&executable);
        }

        false
    }

    /// Takes all the attached app said, which it said before the next one connected, and answers whether the keeper is
    /// done.
    fn hear_out(&mut self) -> bool {
        while self
            .attached
            .as_mut()
            .is_some_and(|app| app.inbox.fill(app.socket.as_raw_fd()).is_ok_and(|read| read > 0))
        {
            if self.answer() {
                return true;
            }
        }

        self.answer()
    }

    fn take_over(&mut self, mut app: App) {
        if let Some(mut older) = self.attached.take() {
            wire::frame(&mut older.waiting, wire::REPLACED, &[]);
            if older.write(&self.terminal) && !older.waiting.is_empty() {
                self.leaving.push(older);
            }
        } else {
            self.sent = self.first;
        }
        wire::frame(&mut app.waiting, wire::READY, &[&(self.program as u64).to_le_bytes()]);
        app.terminal = true;
        let modes = self.modes.replay();
        if !modes.is_empty() {
            wire::frame(&mut app.waiting, wire::OUTPUT, &[&self.first.to_le_bytes(), &modes]);
        }
        self.attached = Some(app);
        if self.ended.is_none() {
            // As `fg` of a shell does, so the program draws its whole screen.
            // SAFETY: the call takes the terminal's number.
            let front = unsafe { libc::tcgetpgrp(self.terminal.as_raw_fd()) };
            if front > 1 {
                // SAFETY: the call takes two numbers.
                unsafe { libc::kill(-front, libc::SIGCONT) };
            }
        }
    }

    /// Runs the executable of a newer build in this process, which stays the program's parent. It returns only where
    /// that fails.
    fn turn_into(&mut self, executable: &std::path::Path) -> io::Result<()> {
        for mut older in self.leaving.drain(..) {
            older.socket.set_nonblocking(false)?;
            older.write(&self.terminal);
        }
        let Some(app) = self.attached.as_ref() else {
            return Ok(());
        };
        let mut state = Vec::new();
        for number in [self.listener.as_raw_fd(), self.terminal.as_raw_fd(), app.socket.as_raw_fd(), self.program] {
            state.extend_from_slice(&(number as u64).to_le_bytes());
        }
        state.extend_from_slice(&self.first.to_le_bytes());
        state.extend_from_slice(&self.sent.to_le_bytes());
        state.extend_from_slice(&u64::from(app.terminal).to_le_bytes());
        wire::text_of(&mut state, self.path.as_os_str().as_bytes());
        wire::text_of(&mut state, &self.modes.replay());
        wire::text_of(&mut state, self.modes.held());
        let output: Vec<u8> = self.output.iter().copied().collect();
        wire::text_of(&mut state, &output);
        wire::text_of(&mut state, &self.input);
        wire::text_of(&mut state, &app.waiting);
        wire::text_of(&mut state, &app.inbox.bytes);

        let file = std::env::temp_dir().join(format!("sharp-keeper-{}", std::process::id()));
        let mut held = File::options().read(true).write(true).create_new(true).mode(0o600).open(&file)?;
        std::fs::remove_file(&file)?;
        held.write_all(&state)?;
        held.rewind()?;
        let kept = [self.listener.as_raw_fd(), self.terminal.as_raw_fd(), app.socket.as_raw_fd(), held.as_raw_fd()];
        for descriptor in kept {
            pty::close_on_exec(descriptor, false)?;
        }
        let refused =
            std::process::Command::new(executable).env(ASKED, format!("{RESUMED}{}", held.as_raw_fd())).exec();
        for descriptor in kept {
            pty::close_on_exec(descriptor, true)?;
        }

        Err(refused)
    }

    /// The keeper a keeper of another build left in the file, with the program that is still its child.
    fn resume(state: RawFd) -> io::Result<Self> {
        // SAFETY: the keeper that ran before left the file open on this number.
        let held = unsafe { File::from_raw_fd(state) };
        let mut bytes = Vec::new();
        io::BufReader::new(held).read_to_end(&mut bytes)?;
        let mut reader = wire::Reader(&bytes);
        let listener = reader.number()? as RawFd;
        let terminal = reader.number()? as RawFd;
        let socket = reader.number()? as RawFd;
        let program = reader.number()? as libc::pid_t;
        for descriptor in [listener, terminal, socket] {
            pty::close_on_exec(descriptor, true)?;
        }
        // SAFETY: each number is a descriptor the keeper before left open for this one.
        let listener = unsafe { UnixListener::from_raw_fd(listener) };
        // SAFETY: as above.
        let terminal = unsafe { OwnedFd::from_raw_fd(terminal) };
        // SAFETY: as above.
        let mut app = App::new(unsafe { UnixStream::from_raw_fd(socket) })?;
        let first = reader.number()?;
        let sent = reader.number()?;
        app.terminal = reader.number()? != 0;
        let path = PathBuf::from(std::ffi::OsString::from_vec(reader.text()?));
        let mut modes = Modes::default();
        modes.take(&reader.text()?);
        modes.take(&reader.text()?);
        let output = VecDeque::from(reader.text()?);
        let input = reader.text()?;
        app.waiting = reader.text()?;
        app.inbox.bytes = reader.text()?;

        Ok(Self {
            path,
            listener,
            terminal,
            program,
            // One that ended meanwhile is found at once: it holds its id until it is waited for.
            ending: Some(pty::ending(program)?),
            build: build_of(&std::env::current_exe()?)?,
            modes,
            output,
            first,
            sent,
            attached: Some(app),
            arriving: Vec::new(),
            leaving: Vec::new(),
            input,
            open: true,
            ended: None,
        })
    }
}
