//! PostgreSQL as a session's server, by `initdb` and `pg_ctl` of the programs installed for it. Its data stays in one
//! folder, and a server a killed session left running is taken over.

use std::fs;
use std::fs::File;
use std::io;
use std::io::Write as _;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::thread;

use mago_database::process;

use crate::Server;
use crate::empty;
use crate::unprivileged::RunAs;

/// The settings each server takes. Ten worktrees' servers stay small enough to run at once: few buffers, and nothing
/// that feeds a replica. All connections share one table of 200 times 64 locks, so one transaction of a test can lock
/// far more than 64 of an app's tables while locks are free.
const SETTINGS: &str = "-c max_connections=200 -c max_locks_per_transaction=64 -c shared_buffers=16MB \
                        -c max_wal_senders=0 -c wal_level=minimal -c max_logical_replication_workers=0 ";

/// The setting that reads and writes in each connection's own process, with no processes of their own for it, which
/// PostgreSQL has from this major version on.
const SYNCHRONOUS_IO: (u32, &str) = (18, "-c io_method=sync ");

/// Gives [`APP`] and each of `users` a login with `password` on the server at `port`.
///
/// It connects by the `psql` of `programs` as [`OWNER`], with the same password. A login no migration made is made,
/// and reads and writes every table, where row security still applies to it. [`APP`] also owns the database, so an app
/// with no migrations creates its own tables. None is a superuser.
///
/// # Errors
///
/// When the server refuses a statement, with what it said.
pub fn give_logins(programs: &Path, port: u16, password: &str, users: &[String]) -> io::Result<()> {
    let text = |value: &str| format!("'{}'", value.replace('\'', "''"));
    let logins =
        std::iter::once(APP).chain(users.iter().map(String::as_str).filter(|user| ![OWNER, APP].contains(user)));
    for user in logins {
        let name = format!("\"{}\"", user.replace('"', "\"\""));
        let owns = if user == APP { format!("ALTER DATABASE postgres OWNER TO {name}; ") } else { String::new() };
        let script = format!(
            "DO $sharp$ BEGIN IF NOT EXISTS (SELECT FROM pg_roles WHERE rolname = {}) THEN CREATE ROLE {name}; \
             GRANT pg_read_all_data, pg_write_all_data TO {name}; END IF; END $sharp$; {owns}\
             ALTER ROLE {name} LOGIN NOSUPERUSER PASSWORD {};",
            text(user),
            text(password)
        );
        let given = process::output(
            Command::new(programs.join("bin/psql"))
                .args(["-h", "127.0.0.1", "-U", OWNER, "-d", "postgres", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-p"])
                .arg(port.to_string())
                .args(["-c", &script])
                .env("PGPASSWORD", password),
        )?;
        if !given.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&given.stderr).into_owned()));
        }
    }

    Ok(())
}

/// Writes everything the server at `from` holds, as SQL, and runs it on the server at `to`. Both take `password`.
/// `programs` are those of the server at `to`, the newer one.
///
/// # Errors
///
/// When either server refuses, with what it said.
/// Removes every database and role of the server at `port` but its owner's, and leaves it an empty database
/// `postgres`.
///
/// # Errors
///
/// Returns what the server says it can't do.
pub fn empty(programs: &Path, port: u16, password: &str) -> io::Result<()> {
    let databases = "SELECT datname FROM pg_database WHERE NOT datistemplate";
    for database in run(programs, port, password, databases)?.lines() {
        // A run that just ended may still be removing its copy.
        run(programs, port, password, &dropping(database))?;
    }
    let roles = format!("SELECT rolname FROM pg_roles WHERE rolname <> '{OWNER}' AND rolname NOT LIKE 'pg\\_%'");
    for role in run(programs, port, password, &roles)?.lines() {
        run(programs, port, password, &format!("DROP ROLE {}", identifier(role)))?;
    }
    run(programs, port, password, "CREATE DATABASE postgres")?;

    Ok(())
}

/// Makes the database `name` of the server at `port`, a copy of its database `postgres`, which the app owns.
///
/// # Errors
///
/// Returns what the server says it can't do, as when `postgres` is in use.
pub fn copy_database(programs: &Path, port: u16, password: &str, name: &str) -> io::Result<()> {
    let database = identifier(name);
    let create = format!("CREATE DATABASE {database} TEMPLATE postgres OWNER {APP}");
    // One `psql` for both, as each takes longer to start than a statement to run. Where this server can clone files,
    // as PostgreSQL 18 can on a Mac, that takes half the time of the copy through its log.
    let script = format!(
        "DROP DATABASE IF EXISTS {database} WITH (FORCE);\n\
         SELECT EXISTS (SELECT FROM pg_settings WHERE name = 'file_copy_method' AND 'clone' = ANY (enumvals)) AS clones \\gset\n\
         \\if :clones\n\
         SET file_copy_method = clone;\n\
         {create} STRATEGY file_copy;\n\
         \\else\n\
         {create};\n\
         \\endif\n"
    );
    let mut psql = psql(programs, port, password);
    psql.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut copying = process::spawn(&mut psql)?;
    // Closing its input ends it.
    copying.stdin.take().map_or(Ok(()), |mut input| input.write_all(script.as_bytes()))?;
    let copied = copying.wait_with_output()?;
    if !copied.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&copied.stderr).into_owned()));
    }

    Ok(())
}

/// Removes the database `name` of the server at `port`, ending its connections.
///
/// # Errors
///
/// Returns what the server says it can't do.
pub fn drop_database(programs: &Path, port: u16, password: &str, name: &str) -> io::Result<()> {
    run(programs, port, password, &dropping(name)).map(drop)
}

/// Starts removing the database `name` of the server at `port`, and doesn't wait for it: a `psql` of its own ends once
/// it is removed, also after this process has.
///
/// # Errors
///
/// When `psql` can't start.
pub fn start_dropping_database(programs: &Path, port: u16, password: &str, name: &str) -> io::Result<()> {
    let mut psql = psql(programs, port, password);
    psql.args(["-c", &dropping(name)]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut dropping = process::spawn(&mut psql)?;
    // Reaped once it ends, so it leaves no dead process behind.
    thread::spawn(move || dropping.wait());

    Ok(())
}

fn dropping(name: &str) -> String {
    format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", identifier(name))
}

/// The names of the databases of the server at `port`.
///
/// # Errors
///
/// Returns what the server says it can't do.
pub fn databases(programs: &Path, port: u16, password: &str) -> io::Result<Vec<String>> {
    let names = run(programs, port, password, "SELECT datname FROM pg_database WHERE NOT datistemplate")?;

    Ok(names.lines().map(str::to_owned).collect())
}

fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// What the `psql` of `programs` prints for `statement`, run by [`OWNER`] at `port` outside the databases it removes.
/// A `psql` of `programs` that is connected to the server at `port` as its owner, and stops at the first statement it
/// can't do.
fn psql(programs: &Path, port: u16, password: &str) -> Command {
    let mut psql = Command::new(programs.join("bin/psql"));
    psql.args(["-h", "127.0.0.1", "-U", OWNER, "-d", "template1", "-X", "-q", "-A", "-t", "-v", "ON_ERROR_STOP=1"])
        .arg("-p")
        .arg(port.to_string())
        .env("PGPASSWORD", password);

    psql
}

fn run(programs: &Path, port: u16, password: &str, statement: &str) -> io::Result<String> {
    let ran = process::output(psql(programs, port, password).args(["-c", statement]).stdin(Stdio::null()))?;
    if !ran.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&ran.stderr).into_owned()));
    }

    Ok(String::from_utf8_lossy(&ran.stdout).into_owned())
}

/// Writes everything the server at `from` holds, as SQL, and runs it on the server at `to`. Both take `password`.
/// `programs` are those of the server at `to`, the newer one.
///
/// # Errors
///
/// When either server refuses, with what it said.
pub fn copy(programs: &Path, from: u16, to: u16, password: &str, file: &Path) -> io::Result<()> {
    let run = |program: &str, port: u16, arguments: &[&str]| -> io::Result<()> {
        let done = process::output(
            Command::new(programs.join("bin").join(program))
                .args(["-h", "127.0.0.1", "-U", OWNER, "-p"])
                .arg(port.to_string())
                .args(arguments)
                .env("PGPASSWORD", password),
        )?;

        if done.status.success() { Ok(()) } else { Err(io::Error::other(String::from_utf8_lossy(&done.stderr))) }
    };
    let written = file.to_string_lossy().into_owned();
    run("pg_dumpall", from, &["-f", &written])?;
    // The new server has its owner already.
    let script: String = fs::read_to_string(file)?
        .lines()
        .filter(|line| *line != format!("CREATE ROLE {OWNER};"))
        .flat_map(|line| [line, "\n"])
        .collect();
    fs::write(file, script)?;

    run("psql", to, &["-d", "postgres", "-X", "-q", "-v", "ON_ERROR_STOP=1", "-f", &written])
}

/// The server's one superuser, which runs the migrations.
pub const OWNER: &str = "sharp";

/// The user the app connects as where its code names none. No project writes its name, so a migration never creates it.
pub const APP: &str = "sharp_app";

/// One PostgreSQL, whose superuser is [`OWNER`].
pub struct Postgres {
    programs: PathBuf,
    data: PathBuf,
    password: String,
    /// The user the server's programs run as.
    run_as: RunAs,
    /// The process of the running server, by which it is ended once its folder is deleted.
    process: Mutex<Option<i32>>,
}

impl Postgres {
    /// The PostgreSQL of the conda packages installed into `programs`, whose data stays in the folder `data`, and whose
    /// user has `password`.
    #[must_use]
    pub fn new(programs: PathBuf, data: PathBuf, password: String) -> Self {
        Self { programs, data, password, run_as: RunAs::server(), process: Mutex::new(None) }
    }

    fn program(&self, name: &str) -> Command {
        let mut command = self.command(name);
        command.arg("-D").arg(&self.data).stdin(Stdio::null()).stdout(Stdio::null());

        command
    }

    /// The server's program `name`, run as the user the server runs as.
    fn command(&self, name: &str) -> Command {
        self.run_as.command(&self.programs.join("bin").join(name))
    }

    /// Makes an empty database folder, a copy of this computer's empty one, whose owner then takes this folder's
    /// password.
    fn create(&self) -> io::Result<()> {
        empty::copy(
            &self.programs,
            &self.data,
            self.run_as,
            |folder| self.initialize(folder),
            |folder| self.own(folder),
        )
    }

    /// Makes `folder` a database folder whose owner has a password nobody keeps.
    fn initialize(&self, folder: &Path) -> io::Result<()> {
        let password = folder.with_extension("password");
        fs::write(&password, format!("{:032x}", rand::random::<u128>()))?;
        fs::set_permissions(&password, fs::Permissions::from_mode(0o600))?;
        self.run_as.hand_over(&password)?;
        let made = process::output(
            self.command("initdb")
                .arg("-D")
                .arg(folder)
                .arg(format!("--username={OWNER}"))
                .args(["--auth=scram-sha-256", "--encoding=UTF8", "--no-locale"])
                .arg(format!("--pwfile={}", password.display())),
        );
        fs::remove_file(&password)?;
        let made = made?;
        if !made.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&made.stderr).into_owned()));
        }

        Ok(())
    }

    /// Gives the owner of the database folder `folder` this folder's password, by a PostgreSQL of one process that
    /// listens nowhere.
    fn own(&self, folder: &Path) -> io::Result<()> {
        let mut command = self.command("postgres");
        command.args(["--single", "-D"]).arg(folder).arg("postgres");
        command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut server = process::spawn(&mut command)?;
        let script = format!("ALTER ROLE {OWNER} PASSWORD '{}';\n", self.password.replace('\'', "''"));
        // Closing its input ends it.
        server.stdin.take().map_or(Ok(()), |mut input| input.write_all(script.as_bytes()))?;
        let done = server.wait_with_output()?;
        if !done.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&done.stderr).into_owned()));
        }

        Ok(())
    }

    /// The settings of the server whose data this folder holds.
    fn settings(&self) -> io::Result<String> {
        let version = fs::read_to_string(self.data.join("PG_VERSION"))?;
        let (since, synchronous) = SYNCHRONOUS_IO;
        let has_it = version.trim().parse::<u32>().is_ok_and(|version| version >= since);

        Ok(if has_it { format!("{SETTINGS}{synchronous}") } else { SETTINGS.to_owned() })
    }

    /// The line of the running server's own record of itself, counted from 0.
    fn recorded(&self, line: usize) -> io::Result<Option<String>> {
        let record = fs::read_to_string(self.data.join("postmaster.pid"))?;

        Ok(record.lines().nth(line).map(|line| line.trim().to_owned()))
    }

    /// The port the server of this folder listens on, or `None` when none runs.
    fn running(&self) -> io::Result<Option<u16>> {
        if !process::status(self.program("pg_ctl").arg("status"))?.success() {
            return Ok(None);
        }
        Ok(self.recorded(3)?.and_then(|port| port.parse().ok()))
    }
}

impl Server for Postgres {
    fn start(&self) -> io::Result<SocketAddr> {
        if !self.data.join("PG_VERSION").exists() {
            self.create()?;
        }
        let port = match self.running()? {
            Some(port) => port,
            None => {
                let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port();
                // No socket file: its path has a length limit that a project's folder can pass.
                let options = format!("-p {port} -h 127.0.0.1 -k '' {}", self.settings()?);
                let log = self.data.with_extension("log");
                File::options().append(true).create(true).open(&log)?;
                self.run_as.hand_over(&log)?;
                let started = process::status(
                    self.program("pg_ctl").arg("-l").arg(&log).arg("-o").arg(options).args(["-w", "start"]),
                )?;
                if !started.success() {
                    let said = fs::read_to_string(&log).unwrap_or_default();
                    return Err(io::Error::other(format!("PostgreSQL didn't start:\n{said}")));
                }

                port
            }
        };

        *self.process.lock().unwrap_or_else(PoisonError::into_inner) =
            self.recorded(0)?.and_then(|process| process.parse().ok());

        Ok((Ipv4Addr::LOCALHOST, port).into())
    }

    fn take_over(&self) {
        if self.running().is_ok_and(|port| port.is_some()) {
            *self.process.lock().unwrap_or_else(PoisonError::into_inner) =
                self.recorded(0).ok().flatten().and_then(|process| process.parse().ok());
        }
    }

    fn stop(&self) {
        let process = self.process.lock().unwrap_or_else(PoisonError::into_inner).take();
        if self.data.exists() {
            // A server that already ended leaves `pg_ctl` nothing to stop, which it reports and nobody needs to hear.
            let _ = process::output(self.program("pg_ctl").args(["-m", "fast", "-w", "stop"]));
        } else if let Some(process) = process {
            // `pg_ctl` finds a server by its folder, which is gone. This signal is its fast stop.
            // SAFETY: `kill` takes a process number and a signal, and reads no memory.
            unsafe { libc::kill(process, libc::SIGINT) };
        }
    }
}
