//! A real MySQL from conda-forge, installed and started as a project's session does it.

use std::process::Command;
use std::time::Duration;
use std::time::Instant;

use mago_database::clock::poll_until;
use mago_database::process;
use mago_database::project::this_platform;
use mago_session::Session;
use mago_session::mysql::Mysql;
use mago_session::mysql::give_logins;

#[test]
fn mysql_from_conda_forge_keeps_its_rows_and_gives_each_user_a_login() {
    let folder = tempfile::tempdir().unwrap();
    let cache = folder.path().join("cache");
    let programs = folder.path().join("programs");
    let platform = this_platform();
    let channel = "https://conda.anaconda.org/conda-forge";
    let picked = mago_conda::pick(channel, platform, &["mysql-server", "mysql-client"], &cache).unwrap();
    mago_conda::install(&picked, platform, &programs, &cache).unwrap();
    let data = folder.path().join(".data/mysql");
    let session = Session::new(Instant::now);
    let port = session.listen(Mysql::new(programs.clone(), data, "secret".to_owned())).unwrap();
    let query = |user: &str, sql: &str| {
        let read = process::output(
            Command::new(programs.join("bin/mysql"))
                .args(["--no-defaults", "-h127.0.0.1", "--protocol=tcp", "-N", "-B", "app", "-e", sql])
                .arg(format!("-u{user}"))
                .arg(format!("-P{port}"))
                .env("MYSQL_PWD", "secret"),
        )
        .unwrap();

        String::from_utf8_lossy(if read.status.success() { &read.stdout } else { &read.stderr }).into_owned()
    };
    let stop = || {
        // The session counts a connection out on a thread of its own, after its client has left.
        assert!(poll_until(Duration::from_secs(30), || session.open_connections() == 0));
        assert!(session.stop_idle(Duration::ZERO));
    };

    query("root", "create table kept (x int); insert into kept values (1); create user 'made'@'%'");
    give_logins(&programs, port, "secret", &["made".to_owned(), "reports".to_owned()]).unwrap();
    give_logins(&programs, port, "secret", &[]).unwrap();
    stop();

    assert_eq!(query("reports", "select x from kept"), "1\n");
    query("sharp_app", "create table own (x int)");
    assert_eq!(query("sharp_app", "select count(*) from own"), "0\n");
    // A user a migration made keeps the rights the migration gave it, here none.
    assert!(query("made", "select x from kept").contains("denied"));
    assert!(query("reports", "drop table kept").contains("denied"));
    stop();
}
