//! PHP#'s browser. `sharp test` starts it once for a run, and each test of the run that opens a page talks to it over a
//! socket. It has no network of its own: whatever a page asks for, the test's own app answers.

use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener;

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

fn main() {
    // SAFETY: the program is still one thread, and nothing read the zone yet.
    unsafe { std::env::set_var("TZ", "UTC") };
    let socket = match std::env::args().nth(1) {
        Some(path) => UnixListener::bind(&path).unwrap_or_else(|error| {
            eprintln!("browser-engine: {path}: {error}");
            std::process::exit(1);
        }),
        // SAFETY: `sharp test` hands the socket it listens on over as the standard input.
        None => unsafe { UnixListener::from_raw_fd(0) },
    };
    end_with_the_run();
    broken::keep();
    scripts::start_engine();
    watch::keep_watch();
    for stream in socket.incoming() {
        let Ok(stream) = stream else { continue };
        let started = std::thread::Builder::new().name("page".to_owned()).stack_size(STACK).spawn(move || {
            if let Err(error) = session::Session::new(stream).serve() {
                // A test that ends while its page still asks for something closes the socket.
                if !matches!(error.kind(), std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::UnexpectedEof) {
                    eprintln!("browser-engine: {error}");
                }
            }
        });
        if let Err(error) = started {
            eprintln!("browser-engine: no thread for a page: {error}");
        }
    }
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
