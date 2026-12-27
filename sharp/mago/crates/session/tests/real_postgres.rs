//! A real PostgreSQL from conda-forge, installed and started as a project's session does it. It needs the network, and
//! it is what shows the installer and the server work on each system `sharp` runs on.

use std::process::Command;
use std::time::Duration;
use std::time::Instant;

use mago_database::process;
use mago_database::project::this_platform;
use mago_session::Session;
use mago_session::postgres::Postgres;

/// Stops the sessions' servers when the test ends, a failed one too, so no server outlives it.
struct Stopping(Session);

impl Drop for Stopping {
    fn drop(&mut self) {
        self.0.stop_idle(Duration::ZERO);
    }
}

#[test]
fn postgresql_from_conda_forge_answers_through_a_session() {
    let folder = tempfile::tempdir().unwrap();
    let cache = folder.path().join("cache");
    let programs = folder.path().join("programs");
    let platform = this_platform();
    let channel = "https://conda.anaconda.org/conda-forge";
    let picked = mago_conda::pick(channel, platform, &["postgresql"], &cache).unwrap();
    mago_conda::install(&picked, platform, &programs, &cache).unwrap();
    let session = Stopping(Session::new(Instant::now));
    let data = folder.path().join(".data/postgresql");
    let port = session.0.listen(Postgres { programs: programs.clone(), data, password: "secret".to_owned() }).unwrap();

    let read = process::output(
        Command::new(programs.join("bin/psql"))
            .args(["-h", "127.0.0.1", "-U", "sharp", "-d", "postgres", "-tAc", "select 6 * 7", "-p"])
            .arg(port.to_string())
            .env("PGPASSWORD", "secret"),
    )
    .unwrap();

    assert_eq!(String::from_utf8_lossy(&read.stdout), "42\n", "{}", String::from_utf8_lossy(&read.stderr));
}
