//! The browser the tests of one `sharp test` open their pages in. It starts when the first test opens one, serves every
//! test process, and ends with the run.

use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::thread::JoinHandle;

use mago_extension_api::ProcessGroup;

/// The environment variable that tells a test where the browser listens.
pub(crate) const TEST_BROWSER: &str = "SHARP_TEST_BROWSER";

pub(crate) struct TestBrowser {
    /// The socket's file. A path in the project could be longer than a socket's name may be.
    path: PathBuf,
    /// Closed to end the browser.
    running: Option<std::io::PipeWriter>,
    keeper: Option<JoinHandle<()>>,
}

impl TestBrowser {
    /// Listens for the tests, and keeps `program` out of a run in which none opens a page.
    pub(crate) fn listen(program: &Path) -> std::io::Result<Self> {
        let path = std::env::temp_dir().join(format!("sharp-test-{}.sock", std::process::id()));
        // A run that was killed leaves its file behind.
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        let (ended, running) = std::io::pipe()?;
        let mut command = Command::new(program);
        let keeper = std::thread::Builder::new()
            .name("browser".to_owned())
            .spawn(move || keep(&mut command, listener, ended))?;

        Ok(Self { path, running: Some(running), keeper: Some(keeper) })
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TestBrowser {
    fn drop(&mut self) {
        self.running = None;
        if let Some(keeper) = self.keeper.take() {
            // A keeper that panicked printed why.
            let _ = keeper.join();
        }
        // The next run removes a file that stays behind.
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Starts the browser once a test connects, and ends it once the run does. The thread stays for all of it, because Linux
/// ends the browser with the thread that started it.
fn keep(command: &mut Command, listener: UnixListener, mut ended: std::io::PipeReader) {
    if !is_first_connected(&listener, &ended) {
        return;
    }
    command.stdin(Stdio::from(OwnedFd::from(listener)));
    match ProcessGroup::spawn(command) {
        Ok(browser) => {
            // Nothing is ever written, so the read ends when the run does.
            let _ = ended.read(&mut [0]);
            drop(browser);
        }
        Err(error) => eprintln!("error: sharp can't start the browser of the tests: {error}"),
    }
}

/// Waits until a test connects or the run ends, and returns whether a test did.
fn is_first_connected(listener: &UnixListener, ended: &std::io::PipeReader) -> bool {
    let watch = |file: i32| libc::pollfd { fd: file, events: libc::POLLIN, revents: 0 };
    let mut watched = [watch(listener.as_raw_fd()), watch(ended.as_raw_fd())];
    loop {
        // SAFETY: `watched` is an array of two, whose files stay open for the call.
        let ready = unsafe { libc::poll(watched.as_mut_ptr(), 2, -1) };
        if ready > 0 {
            return watched[0].revents != 0 && watched[1].revents == 0;
        }
        if ready < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn starts_with_the_first_page_and_ends_with_the_run() {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let (program, started) = (folder.path().join("browser"), folder.path().join("started"));
        let script = format!("#!/bin/sh\ntouch {}\nexec cat\n", started.display());
        std::fs::write(&program, script).expect("the program is written");
        std::fs::set_permissions(&program, PermissionsExt::from_mode(0o755)).expect("the program can run");

        let browser = TestBrowser::listen(&program).expect("the run listens");
        let path = browser.path().to_path_buf();
        assert!(!started.exists());
        let mut page = UnixStream::connect(&path).expect("a test connects");
        drop(browser);

        assert!(!path.exists());
        // The connection is closed with the browser.
        assert!(page.read(&mut [0]).map_or(true, |read| read == 0));
    }
}
