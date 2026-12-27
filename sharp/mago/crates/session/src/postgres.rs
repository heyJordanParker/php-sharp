//! PostgreSQL as a session's server, by `initdb` and `pg_ctl` of the programs installed for it. Its data stays in one
//! folder, and a server a killed session left running is taken over.

use std::fs;
use std::io;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use mago_database::process;

use crate::Server;

/// The settings each server takes. An app can lock every one of its tables in one transaction of a test, and ten
/// worktrees' servers stay small enough to run at once: few buffers, and nothing that feeds a replica.
const SETTINGS: &str = "-c max_connections=200 -c max_locks_per_transaction=256 -c shared_buffers=16MB \
                        -c max_wal_senders=0 -c wal_level=minimal -c max_logical_replication_workers=0 ";

/// The setting that reads and writes in each connection's own process, with no processes of their own for it, which
/// PostgreSQL has from this major version on.
const SYNCHRONOUS_IO: (u32, &str) = (18, "-c io_method=sync ");

/// One PostgreSQL, whose one user is `sharp`.
pub struct Postgres {
    /// The folder the conda packages were installed into.
    pub programs: PathBuf,
    /// The folder of its data, made on the first start.
    pub data: PathBuf,
    /// The password of its user, which the first start gives it.
    pub password: String,
}

impl Postgres {
    fn program(&self, name: &str) -> Command {
        let mut command = Command::new(self.programs.join("bin").join(name));
        command.arg("-D").arg(&self.data).stdin(Stdio::null()).stdout(Stdio::null());

        command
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
        fs::write(&password, &self.password)?;
        let made = process::output(
            Command::new(self.programs.join("bin/initdb"))
                .arg("-D")
                .arg(&unfinished)
                .args(["--username=sharp", "--auth=scram-sha-256", "--encoding=UTF8", "--no-locale"])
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

    /// The port the server of this folder listens on, or `None` when none runs.
    fn running(&self) -> io::Result<Option<u16>> {
        if !process::status(self.program("pg_ctl").arg("status"))?.success() {
            return Ok(None);
        }
        // The fourth line of the server's own record of itself.
        let record = fs::read_to_string(self.data.join("postmaster.pid"))?;

        Ok(record.lines().nth(3).and_then(|port| port.trim().parse().ok()))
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

        Ok((Ipv4Addr::LOCALHOST, port).into())
    }

    fn stop(&self) {
        // A server that already ended leaves `pg_ctl` nothing to stop, which it reports and nobody needs to hear.
        let _ = process::output(self.program("pg_ctl").args(["-m", "fast", "-w", "stop"]));
    }
}
