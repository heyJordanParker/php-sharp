//! PHP#'s browser. `sharp test` starts it once for a run, and each test of the run that opens a page talks to it over a
//! socket. It has no network of its own: whatever a page asks for, the test's own app answers.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;

mod broken;
mod fonts;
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

/// Gives each visitor a process of its own, as V8 takes one lock for the whole process each time it clears a page's
/// memory. So a page that breaks its process ends no other one.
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
    for stream in socket.incoming() {
        Command::new(&program).args([PAGE, &snapshot.as_raw_fd().to_string()]).stdin(OwnedFd::from(stream?)).spawn()?;
    }
    Ok(())
}

/// Serves the visitor whose line is the standard input.
fn serve(snapshot: i32) -> std::io::Result<()> {
    // SAFETY: the process that started this one left the file open, and each reads it from its start.
    let file = ManuallyDrop::new(unsafe { File::from_raw_fd(snapshot) });
    let mut made = vec![0; usize::try_from(file.metadata()?.len()).map_err(std::io::Error::other)?];
    file.read_exact_at(&mut made, 0)?;
    // SAFETY: as above, for the standard input.
    let stream = unsafe { UnixStream::from_raw_fd(0) };
    broken::keep();
    scripts::start_engine(Some(made));
    watch::keep_watch();
    let page = std::thread::Builder::new().name("page".to_owned()).stack_size(STACK);
    let served = page.spawn(move || {
        // What the page holds goes with the process.
        let mut session = ManuallyDrop::new(session::Session::new(stream));
        match session.serve() {
            // A test that ends while its page still asks for something closes the socket.
            Err(error) if !matches!(error.kind(), ErrorKind::BrokenPipe | ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof) => {
                eprintln!("browser-engine: {error}");
                std::process::exit(1);
            }
            _ => std::process::exit(0),
        }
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
