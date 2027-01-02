//! One project's Redis, run as a process of its own in the project's `.data/`.

use std::fs;
use std::fs::File;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;

use mago_database::clock::poll_until;
use mago_database::process;

use crate::Server;

/// How long a server has to answer after its start, or to end after it was asked to.
const PATIENCE: Duration = Duration::from_secs(30);

/// One Redis, whose keys every client reads with the password.
pub struct Redis {
    programs: PathBuf,
    data: PathBuf,
    password: String,
    /// How long a start waits for the server to answer, and a stop for it to end.
    patience: Duration,
    /// The process of the running server, by which it is ended.
    process: Mutex<Option<i32>>,
}

impl Redis {
    /// The Redis of the conda packages installed into `programs`, whose data stays in the folder `data`.
    #[must_use]
    pub fn new(programs: PathBuf, data: PathBuf, password: String) -> Self {
        Self { programs, data, password, patience: PATIENCE, process: Mutex::new(None) }
    }

    /// With `patience` in place of the 30 seconds a start waits.
    #[must_use]
    pub fn with_patience(mut self, patience: Duration) -> Self {
        self.patience = patience;
        self
    }

    fn config(&self) -> PathBuf {
        self.data.join("redis.conf")
    }

    /// The process the running server wrote of itself.
    fn recorded(&self) -> Option<i32> {
        fs::read_to_string(self.data.join("redis.pid")).ok()?.trim().parse().ok()
    }

    /// Whether the server at `port` is ready, and takes this folder's password.
    fn answers(&self, port: u16) -> bool {
        let answer = || -> io::Result<bool> {
            let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
            connection.set_read_timeout(Some(PATIENCE))?;
            connection.write_all(format!("AUTH {}\r\nPING\r\n", self.password).as_bytes())?;
            // One line for each command. A server that still loads its data answers the second with an error.
            let mut lines = BufReader::new(connection).lines();
            let mut next = || lines.next().transpose();

            Ok(next()?.as_deref() == Some("+OK") && next()?.as_deref() == Some("+PONG"))
        };

        answer().unwrap_or(false)
    }

    /// The port the server of this folder listens on, or `None` when none runs.
    fn running(&self) -> Option<u16> {
        let config = fs::read_to_string(self.config()).ok()?;
        let port = config.lines().find_map(|line| line.strip_prefix("port "))?.parse().ok()?;

        self.answers(port).then_some(port)
    }

    /// Starts a server of this folder, and returns its port once it answers.
    fn launch(&self) -> io::Result<u16> {
        fs::create_dir_all(&self.data)?;
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let log = self.data.join("redis.log");
        let config = format!(
            "bind 127.0.0.1\nport {port}\ndir {}\nrequirepass {}\ndaemonize yes\npidfile {}\nlogfile {}\n\
             appendonly yes\nsave \"\"\n",
            quoted(&self.data),
            self.password,
            quoted(&self.data.join("redis.pid")),
            quoted(&log)
        );
        // The file holds the password, and a command line would show it to every user of the computer.
        File::options()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(self.config())?
            .write_all(config.as_bytes())?;
        let started = process::output(
            Command::new(self.programs.join("bin/redis-server")).arg(self.config()).stdin(Stdio::null()),
        )?;
        if !started.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&started.stderr).into_owned()));
        }
        if !poll_until(self.patience, || self.answers(port)) {
            // It daemonized, so nothing else would ever end it.
            if let Some(process) = self.recorded() {
                // SAFETY: `kill` takes a process number and a signal, and reads no memory.
                unsafe { libc::kill(process, libc::SIGKILL) };
            }
            let said = fs::read_to_string(&log).unwrap_or_default();
            return Err(io::Error::other(format!("Redis didn't start:\n{said}")));
        }

        Ok(port)
    }
}

impl Server for Redis {
    fn start(&self) -> io::Result<SocketAddr> {
        let port = match self.running() {
            Some(port) => port,
            None => self.launch()?,
        };
        *self.process.lock().unwrap_or_else(PoisonError::into_inner) = self.recorded();

        Ok((Ipv4Addr::LOCALHOST, port).into())
    }

    fn take_over(&self) {
        if self.running().is_some() {
            *self.process.lock().unwrap_or_else(PoisonError::into_inner) = self.recorded();
        }
    }

    fn stop(&self) {
        let Some(process) = self.process.lock().unwrap_or_else(PoisonError::into_inner).take() else {
            return;
        };
        // SAFETY: `kill` takes a process number and a signal, and reads no memory. This signal saves and ends it.
        unsafe { libc::kill(process, libc::SIGTERM) };
        // A start that follows must not share the data with a server that is still ending.
        // SAFETY: signal 0 sends nothing: `kill` only says whether the process could be signalled.
        poll_until(PATIENCE, || unsafe { libc::kill(process, 0) } != 0);
    }
}

/// `path` as a value of Redis's configuration file.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}
