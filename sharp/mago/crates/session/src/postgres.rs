//! PostgreSQL as a session's server, by `initdb` and `pg_ctl` of the programs installed for it. Its data stays in one
//! folder, and a server a killed session left running is taken over.

use std::fs;
use std::fs::File;
use std::io;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;

use mago_database::process;

use crate::Server;

/// The settings each server takes. An app can lock every one of its tables in one transaction of a test, and ten
/// worktrees' servers stay small enough to run at once: few buffers, and nothing that feeds a replica.
const SETTINGS: &str = "-c max_connections=200 -c max_locks_per_transaction=256 -c shared_buffers=16MB \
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

/// The server's one superuser, which runs the migrations.
pub const OWNER: &str = "sharp";

/// The user the app connects as where its code names none. No project writes its name, so a migration never creates it.
pub const APP: &str = "sharp_app";

/// One PostgreSQL, whose superuser is [`OWNER`].
pub struct Postgres {
    programs: PathBuf,
    data: PathBuf,
    password: String,
    /// The user and group the server's programs run as, where `sharp` itself runs as root.
    unprivileged: Option<(u32, u32)>,
    /// The process of the running server, by which it is ended once its folder is deleted.
    process: Mutex<Option<i32>>,
}

impl Postgres {
    /// The PostgreSQL of the conda packages installed into `programs`, whose data stays in the folder `data`, and whose
    /// user has `password`.
    #[must_use]
    pub fn new(programs: PathBuf, data: PathBuf, password: String) -> Self {
        // PostgreSQL refuses to run as root, as `sharp` does in a container, so it runs as `nobody` there.
        let unprivileged = runs_as_root().then(nobody).flatten();

        Self { programs, data, password, unprivileged, process: Mutex::new(None) }
    }

    fn program(&self, name: &str) -> Command {
        let mut command = self.command(name);
        command.arg("-D").arg(&self.data).stdin(Stdio::null()).stdout(Stdio::null());

        command
    }

    /// The server's program `name`, run as the user the server runs as.
    fn command(&self, name: &str) -> Command {
        let mut command = Command::new(self.programs.join("bin").join(name));
        if let Some((user, group)) = self.unprivileged {
            // The folder `sharp` runs in may be closed to that user.
            command.uid(user).gid(group).current_dir("/");
        }

        command
    }

    /// Makes the file or folder at `path` the server's own.
    fn hand_over(&self, path: &Path) -> io::Result<()> {
        match self.unprivileged {
            Some((user, group)) => std::os::unix::fs::chown(path, Some(user), Some(group)),
            None => Ok(()),
        }
    }

    /// Makes an empty database folder. It is made beside its place and moved there once whole, so a start that was
    /// interrupted leaves none.
    fn create(&self) -> io::Result<()> {
        let unfinished = self.data.with_extension("unfinished");
        if unfinished.exists() {
            fs::remove_dir_all(&unfinished)?;
        }
        let password = self.data.with_extension("password");
        if let Some(parent) = self.data.parent() {
            fs::create_dir_all(parent)?;
        }
        if self.unprivileged.is_some() {
            fs::create_dir_all(&unfinished)?;
            self.hand_over(&unfinished)?;
        }
        fs::write(&password, &self.password)?;
        fs::set_permissions(&password, fs::Permissions::from_mode(0o600))?;
        self.hand_over(&password)?;
        let made = process::output(
            self.command("initdb")
                .arg("-D")
                .arg(&unfinished)
                .arg(format!("--username={OWNER}"))
                .args(["--auth=scram-sha-256", "--encoding=UTF8", "--no-locale"])
                .arg(format!("--pwfile={}", password.display())),
        );
        fs::remove_file(&password)?;
        let made = made?;
        if !made.status.success() {
            return Err(io::Error::other(String::from_utf8_lossy(&made.stderr).into_owned()));
        }

        fs::rename(unfinished, &self.data)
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
                self.hand_over(&log)?;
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

/// Whether this process runs as root.
#[must_use]
pub fn runs_as_root() -> bool {
    // SAFETY: `geteuid` reads this process's own user and no memory of the caller's.
    unsafe { libc::geteuid() == 0 }
}

/// The user and group of `nobody`, which every system has.
fn nobody() -> Option<(u32, u32)> {
    // SAFETY: the name ends in a null byte.
    let record = unsafe { libc::getpwnam(c"nobody".as_ptr()) };
    // SAFETY: the record is null or `getpwnam`'s own, read before any other call of it.
    unsafe { record.as_ref() }.map(|user| (user.pw_uid, user.pw_gid))
}

/// The outermost folder of `path`, itself included, that a user who owns none of them can't enter.
///
/// # Errors
///
/// When a folder of `path` can't be read.
pub fn closed_to_others(path: &Path) -> io::Result<Option<PathBuf>> {
    let path = fs::canonicalize(path)?;
    let mut closed = None;
    for folder in path.ancestors() {
        if fs::metadata(folder)?.permissions().mode() & 0o001 == 0 {
            closed = Some(folder.to_path_buf());
        }
    }

    Ok(closed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::unwrap_used)]
    fn the_outermost_folder_closed_to_other_users_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let top = fs::canonicalize(folder.path()).unwrap();
        let home = top.join("home");
        let data = home.join("shop/.data");
        fs::create_dir_all(&data).unwrap();
        for (path, mode) in [(&top, 0o755), (&home, 0o700), (&data, 0o700)] {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        }

        // The temporary folder's own parents are open, so the home is the first that stops another user.
        assert_eq!(closed_to_others(&data).unwrap(), Some(home), "the outermost closed folder");
    }
}
