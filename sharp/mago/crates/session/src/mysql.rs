//! One project's MySQL, run as a process of its own in the project's `.data/`.

use std::fs;
use std::fs::File;
use std::io;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;

use mago_database::clock::poll_until;
use mago_database::process;

use crate::Server;
use crate::empty;
use crate::postgres::APP;
use crate::unprivileged::RunAs;

/// The server's one user with every right, which runs the migrations.
pub const OWNER: &str = "root";
/// The database the app's tables are made in.
pub const DATABASE: &str = "app";

/// How long a server has to answer after its start, or to end after it was asked to.
const PATIENCE: Duration = Duration::from_mins(1);

/// Small enough for every worktree of a computer to run one at once.
const SETTINGS: &str = "mysqlx=OFF\nskip-log-bin\nperformance_schema=OFF\ninnodb_buffer_pool_size=32M\n";

/// Gives [`APP`] and each of `users` a login with `password` on the server at `port`.
///
/// It connects by the `mysql` of `programs` as [`OWNER`], with the same password. A user no migration made is made, and
/// reads and writes every table of [`DATABASE`]. [`APP`] may also create them.
///
/// # Errors
///
/// When the server refuses a statement, with what it said.
pub fn give_logins(programs: &Path, port: u16, password: &str, users: &[String]) -> io::Result<()> {
    let text = |value: &str| format!("'{}'", value.replace('\\', "\\\\").replace('\'', "''"));
    let secret = text(password);
    let logins =
        std::iter::once(APP).chain(users.iter().map(String::as_str).filter(|user| ![OWNER, APP].contains(user)));
    for user in logins {
        let name = text(user);
        // A migration names the hosts its user connects from, and each of them takes the password.
        let hosts = run(programs, port, password, &format!("SELECT Host FROM mysql.user WHERE User = {name}"))?;
        let script = if hosts.trim().is_empty() {
            let rights = if user == APP { "ALL PRIVILEGES" } else { "SELECT, INSERT, UPDATE, DELETE" };

            format!("CREATE USER {name}@'%' IDENTIFIED BY {secret}; GRANT {rights} ON {DATABASE}.* TO {name}@'%';")
        } else {
            let changes: Vec<String> =
                hosts.lines().map(|host| format!("ALTER USER {name}@{} IDENTIFIED BY {secret};", text(host))).collect();

            changes.concat()
        };
        run(programs, port, password, &script)?;
    }

    Ok(())
}

/// What the `mysql` of `programs` prints for `script`, run by [`OWNER`] at `port`.
fn run(programs: &Path, port: u16, password: &str, script: &str) -> io::Result<String> {
    let ran = process::output(
        Command::new(programs.join("bin/mysql"))
            .args(["--no-defaults", "-h127.0.0.1", "--protocol=tcp", "-N", "-B"])
            .arg(format!("-u{OWNER}"))
            .arg(format!("-P{port}"))
            .args(["-e", script])
            .env("MYSQL_PWD", password)
            .stdin(Stdio::null()),
    )?;
    if !ran.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&ran.stderr).into_owned()));
    }

    Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
}

/// One MySQL, whose user with every right is [`OWNER`].
pub struct Mysql {
    programs: PathBuf,
    folder: PathBuf,
    password: String,
    run_as: RunAs,
    /// The process of the running server, by which it is ended.
    process: Mutex<Option<i32>>,
}

impl Mysql {
    /// The MySQL of the conda packages installed into `programs`, whose data stays in `folder`, and whose owner has
    /// `password`.
    #[must_use]
    pub fn new(programs: PathBuf, folder: PathBuf, password: String) -> Self {
        Self { programs, folder, password, run_as: RunAs::server(), process: Mutex::new(None) }
    }

    fn server(&self) -> Command {
        self.run_as.command(&self.programs.join("bin/mysqld"))
    }

    fn config(&self) -> PathBuf {
        self.folder.join("my.cnf")
    }

    /// Writes `content`, which may hold the password, to a file only the server's user reads.
    fn write(&self, path: &Path, content: &str) -> io::Result<()> {
        File::options()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)?
            .write_all(content.as_bytes())?;

        self.run_as.hand_over(path)
    }

    /// Makes an empty data folder, a copy of this computer's empty one. Each start gives its owner the password.
    fn create(&self) -> io::Result<()> {
        fs::create_dir_all(&self.folder)?;
        self.run_as.hand_over(&self.folder)?;
        let initialize = |folder: &Path| {
            let made = process::output(
                self.server()
                    .args(["--no-defaults", "--initialize-insecure"])
                    .arg(format!("--datadir={}", folder.display()))
                    .stdin(Stdio::null()),
            )?;
            if !made.status.success() {
                return Err(io::Error::other(String::from_utf8_lossy(&made.stderr).into_owned()));
            }

            // It names this one server, so each copy makes its own.
            fs::remove_file(folder.join("auto.cnf"))
        };

        empty::copy(&self.programs, &self.folder.join("data"), self.run_as, initialize, |_| Ok(()))
    }

    /// The process the running server wrote of itself.
    fn recorded(&self) -> Option<i32> {
        fs::read_to_string(self.folder.join("mysqld.pid")).ok()?.trim().parse().ok()
    }

    fn answers(&self, port: u16) -> bool {
        run(&self.programs, port, &self.password, "SELECT 1").is_ok()
    }

    /// The port the server of this folder listens on, or `None` when none runs.
    fn running(&self) -> Option<u16> {
        let config = fs::read_to_string(self.config()).ok()?;
        let port = config.lines().find_map(|line| line.strip_prefix("port="))?.parse().ok()?;

        self.answers(port).then_some(port)
    }

    /// Starts a server of this folder, and returns its port once it answers.
    fn launch(&self) -> io::Result<u16> {
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
        let log = self.folder.join("error.log");
        let init = self.folder.join("init.sql");
        // Run at each start, so the folder's password stays the owner's, also after an interrupted first start.
        let secret = self.password.replace('\'', "''");
        self.write(
            &init,
            &format!(
                "ALTER USER '{OWNER}'@'localhost' IDENTIFIED BY '{secret}';\n\
                 CREATE DATABASE IF NOT EXISTS {DATABASE};\n"
            ),
        )?;
        // The socket's path has a length limit that a project's folder can pass.
        let socket = format!("/tmp/sharp-mysql-{port}.sock");
        self.write(
            &self.config(),
            &format!(
                "[mysqld]\nport={port}\nbind-address=127.0.0.1\nsocket={socket}\ndatadir={}\npid-file={}\n\
                 log-error={}\ninit-file={}\n{SETTINGS}",
                quoted(&self.folder.join("data")),
                quoted(&self.folder.join("mysqld.pid")),
                quoted(&log),
                quoted(&init)
            ),
        )?;
        let mut command = self.server();
        command.arg(format!("--defaults-file={}", self.config().display()));
        // A group of its own, so what stops the session leaves the next one a server to take over.
        command.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut server = process::spawn(&mut command)?;
        let mut ended = false;
        let ready = poll_until(PATIENCE, || {
            ended = matches!(server.try_wait(), Ok(Some(_)));

            ended || self.answers(port)
        });
        if ended || !ready {
            let said = fs::read_to_string(&log).unwrap_or_default();
            return Err(io::Error::other(format!("MySQL didn't start:\n{said}")));
        }
        // Reaped once it ends, so it leaves no dead process behind.
        thread::spawn(move || server.wait());

        Ok(port)
    }
}

impl Server for Mysql {
    fn start(&self) -> io::Result<SocketAddr> {
        if !self.folder.join("data").exists() {
            self.create()?;
        }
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
        // SAFETY: `kill` takes a process number and a signal, and reads no memory. This signal shuts it down cleanly.
        unsafe { libc::kill(process, libc::SIGTERM) };
        // A start that follows must not share the data with a server that is still ending.
        // SAFETY: signal 0 sends nothing: `kill` only says whether the process could be signalled.
        poll_until(PATIENCE, || unsafe { libc::kill(process, 0) } != 0);
    }
}

/// `path` as a value of MySQL's option file.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\""))
}
