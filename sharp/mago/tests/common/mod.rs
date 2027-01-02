#![allow(dead_code)]

pub mod compiling;

use std::io::BufRead;
use std::io::BufReader;
use std::path::Path;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::time::Duration;

use mago_database::process;

/// A `sharp build --watch` that a test reads the log of as the watch writes it, so the test waits for the watch's own
/// events, each wait ending at the watch's deadline. Dropping it stops the watch with SIGTERM, which the watch ends the
/// processes it started on, as a kill would not let it.
pub struct Watch {
    child: Child,
    log: Arc<(Mutex<Log>, Condvar)>,
    deadline: Duration,
}

/// What a watch wrote to its stderr so far, and whether it closed it.
#[derive(Default)]
struct Log {
    text: String,
    closed: bool,
}

impl Watch {
    /// Starts the watch `command` runs, with its stderr read line by line, each of whose waits ends at `deadline`.
    pub fn start(command: &mut Command, deadline: Duration) -> Self {
        let mut child = process::spawn(command.stderr(Stdio::piped())).unwrap();
        let mut stderr = BufReader::new(child.stderr.take().unwrap());
        let log = Arc::new((Mutex::new(Log::default()), Condvar::new()));
        let written = Arc::clone(&log);
        std::thread::spawn(move || {
            let (log, wrote) = &*written;
            let mut line = Vec::new();
            while stderr.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                log.lock().unwrap().text.push_str(&String::from_utf8_lossy(&line));
                wrote.notify_all();
                line.clear();
            }
            log.lock().unwrap().closed = true;
            wrote.notify_all();
        });

        Self { child, log, deadline }
    }

    /// Waits until `done` holds of the watch's log, and returns whether it did before the watch closed its stderr and
    /// before its deadline.
    pub fn until(&self, done: impl Fn(&str) -> bool) -> bool {
        let (log, wrote) = &*self.log;
        let (log, _) = wrote
            .wait_timeout_while(log.lock().unwrap(), self.deadline, |log| !log.closed && !done(&log.text))
            .unwrap();

        done(&log.text)
    }

    /// What the watch logged so far.
    pub fn log(&self) -> String {
        self.log.0.lock().unwrap().text.clone()
    }

    pub fn id(&self) -> u32 {
        self.child.id()
    }

    pub fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Stops the watch and returns what it logged.
    pub fn stop(mut self) -> String {
        self.terminate().unwrap();

        self.log()
    }

    /// Sends the watch SIGTERM, or kills it where there is none, and waits for it.
    fn terminate(&mut self) -> std::io::Result<()> {
        #[cfg(unix)]
        {
            let id = libc::pid_t::try_from(self.child.id()).map_err(std::io::Error::other)?;
            // SAFETY: `kill` only sends a signal, to a child that is not waited for yet, so its id still names it.
            if unsafe { libc::kill(id, libc::SIGTERM) } != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        #[cfg(not(unix))]
        self.child.kill()?;

        self.child.wait().map(drop)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if self.child.try_wait().is_ok_and(|status| status.is_none()) {
            self.terminate().ok();
        }
    }
}

/// Makes `path` a program that runs `steps` with `sh`: a link to the one checked-in script, which reads them from
/// `<path>.steps`. macOS checks each new executable file the first time it starts, one at a time for the whole machine,
/// so a test that wrote its own would wait behind every other program a busy machine starts.
#[cfg(unix)]
pub fn script(path: &Path, steps: &str) {
    let mut read = path.as_os_str().to_owned();
    read.push(".steps");
    std::fs::write(read, steps).unwrap();
    std::os::unix::fs::symlink(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/common/script"), path).unwrap();
}
