//! PHP#'s browser. `sharp test` starts it once for a run, and each test of the run that opens a page talks to it over a
//! socket. It has no network of its own: whatever a page asks for, the test's own app answers.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;

mod broken;
mod canvas;
mod fonts;
mod hand;
mod inner_text;
mod locate;
mod natives;
mod page;
mod parse;
mod picture;
mod scripts;
mod session;
mod visitor;
mod watch;
mod wire;

#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// V8 and deep pages need more than a thread's usual room.
const STACK: usize = 16 << 20;

/// The argument a page's own process starts with, before the file its snapshot is in.
const PAGE: &str = "page";

fn main() {
    // SAFETY: the program is still one thread, and nothing read the zone yet.
    unsafe { std::env::set_var("TZ", "UTC") };
    end_with_the_run();
    let given: Vec<String> = std::env::args().skip(1).collect();
    let done = match given.as_slice() {
        [page, snapshot] if page == PAGE => snapshot.parse().map_err(std::io::Error::other).and_then(serve),
        [] => {
            // SAFETY: `sharp test` hands the socket it listens on over as the standard input.
            listen(&unsafe { UnixListener::from_raw_fd(0) })
        }
        [path, ..] => UnixListener::bind(path).and_then(|socket| listen(&socket)),
    };
    if let Err(error) = done {
        eprintln!("browser-engine: {error}");
        std::process::exit(1);
    }
}

/// A process that serves one visitor after another, and the line to it.
struct Serving {
    line: UnixStream,
    is_free: bool,
}

/// Gives each visitor a process to itself, as V8 takes one lock for the whole process each time it clears a page's memory.
/// So a page that breaks its process ends no other one. A process whose visitor left gets the next one, with V8 started
/// and the app's scripts compiled.
fn listen(socket: &UnixListener) -> std::io::Result<()> {
    let path = std::env::temp_dir().join(format!("browser-engine-{}", std::process::id()));
    let mut snapshot = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&path)?;
    std::fs::remove_file(&path)?;
    snapshot.write_all(scripts::start_engine(None))?;
    // SAFETY: the call only lets the file reach the processes this one starts.
    unsafe { libc::fcntl(snapshot.as_raw_fd(), libc::F_SETFD, 0) };
    // SAFETY: the call only says that nobody asks how a process ended, so the system keeps none that did.
    unsafe { libc::signal(libc::SIGCHLD, libc::SIG_IGN) };
    let program = std::env::current_exe()?;
    let mut all: Vec<Serving> = Vec::new();
    loop {
        let mut asked: Vec<libc::pollfd> = std::iter::once(socket.as_raw_fd())
            .chain(all.iter().map(|one| one.line.as_raw_fd()))
            .map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 })
            .collect();
        // SAFETY: the list holds as many entries as it says, and each of its files is open.
        if unsafe { libc::poll(asked.as_mut_ptr(), asked.len() as libc::nfds_t, -1) } < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        let mut told = asked[1..].iter().map(|one| one.revents != 0);
        // A process says that its visitor left, or is gone itself.
        all.retain_mut(|one| {
            if told.next() == Some(true) {
                one.is_free = one.line.read(&mut [0]).is_ok_and(|read| read == 1);
                return one.is_free;
            }
            true
        });
        if asked[0].revents == 0 {
            continue;
        }
        let (visitor, _) = socket.accept()?;
        let mut is_served = false;
        // The one that was free last has most of its memory at hand.
        while let Some(free) = all.iter().rposition(|one| one.is_free).filter(|_| !is_served) {
            is_served = hand::give(&all[free].line, &visitor).is_ok();
            let mut one = all.remove(free);
            one.is_free = false;
            if is_served {
                all.push(one);
            }
        }
        if !is_served {
            let (line, theirs) = UnixStream::pair()?;
            Command::new(&program).args([PAGE, &snapshot.as_raw_fd().to_string()]).stdin(OwnedFd::from(theirs)).spawn()?;
            hand::give(&line, &visitor)?;
            all.push(Serving { line, is_free: false });
        }
    }
}

/// Serves each visitor that comes over the standard input.
fn serve(snapshot: i32) -> std::io::Result<()> {
    // SAFETY: the process that started this one left the file open, and each reads it from its start.
    let file = ManuallyDrop::new(unsafe { File::from_raw_fd(snapshot) });
    let mut made = vec![0; usize::try_from(file.metadata()?.len()).map_err(std::io::Error::other)?];
    file.read_exact_at(&mut made, 0)?;
    // SAFETY: as above, for the standard input.
    let mut line = unsafe { UnixStream::from_raw_fd(0) };
    broken::keep();
    scripts::start_engine(Some(made));
    watch::keep_watch();
    let page = std::thread::Builder::new().name("page".to_owned()).stack_size(STACK);
    let served = page.spawn(move || {
        // What is left of the last visitor goes with the process.
        let mut browser = ManuallyDrop::new(session::Browser::new());
        while let Ok(Some(visitor)) = hand::take(&line) {
            match browser.serve(visitor) {
                Ok(true) => {}
                Ok(false) => std::process::exit(0),
                Err(error) => {
                    eprintln!("browser-engine: {error}");
                    std::process::exit(1);
                }
            }
            if line.write_all(&[1]).is_err() {
                break;
            }
        }
        std::process::exit(0);
    })?;
    served.join().map_err(|_| std::io::Error::other("the page's thread broke"))
}

/// Ends the browser once the run that started it ended, also when that was stopped.
#[cfg(target_os = "linux")]
fn end_with_the_run() {
    // SAFETY: the call only names a signal.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) };
}

/// Ends the browser once the run that started it ended, also when that was stopped.
#[cfg(not(target_os = "linux"))]
fn end_with_the_run() {
    let run = std::os::unix::process::parent_id();
    std::thread::spawn(move || {
        while std::os::unix::process::parent_id() == run {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        std::process::exit(0);
    });
}
