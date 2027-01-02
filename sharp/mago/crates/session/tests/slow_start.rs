//! A server too slow to start or to stop is ended, so no process is left behind that nothing knows of.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use mago_session::Server;
use mago_session::mysql::Mysql;
use mago_session::redis::Redis;

const PATIENCE: Duration = Duration::from_secs(2);

/// Puts a program in `programs` that runs the shell script `script` in place of a server's.
fn program(programs: &Path, name: &str, script: &str) {
    fs::create_dir_all(programs.join("bin")).unwrap();
    let path = programs.join("bin").join(name);
    fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Whether the process whose number `file` holds runs.
fn runs(file: &Path) -> bool {
    let process = fs::read_to_string(file).unwrap().trim().parse::<i32>().unwrap();
    // SAFETY: signal 0 sends nothing: `kill` only says whether the process could be signalled.
    unsafe { libc::kill(process, 0) == 0 }
}

/// Waits until the process of `file` is gone, which a signal that was sent takes a moment to do.
fn gone(file: &Path) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while runs(file) {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::yield_now();
    }

    true
}

#[test]
fn a_redis_that_never_answers_is_ended() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let programs = folder.path().join("programs");
    // A daemon, as `daemonize yes` makes Redis, which writes its process number and never listens.
    program(
        &programs,
        "redis-server",
        "sleep 60 < /dev/null > /dev/null 2>&1 &\necho $! > \"$(sed -n 's/^pidfile \"\\(.*\\)\"$/\\1/p' \"$1\")\"",
    );
    let data = folder.path().join("redis");

    let started = Redis::new(programs, data.clone(), "secret".to_owned()).with_patience(PATIENCE).start();

    assert!(started.is_err());
    assert!(gone(&data.join("redis.pid")), "the Redis that never answered still runs");

    Ok(())
}

#[test]
fn a_mysql_that_never_answers_is_ended() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let programs = folder.path().join("programs");
    let process = folder.path().join("mysqld.process");
    program(&programs, "mysqld", &format!("echo $$ > '{}'\nexec sleep 300", process.display()));
    program(&programs, "mysql", "exit 1");
    // The empty data folder this computer made before, which a new one is a copy of.
    fs::create_dir_all(programs.with_extension("empty"))?;

    let started =
        Mysql::new(programs, folder.path().join("mysql"), "secret".to_owned()).with_patience(PATIENCE).start();

    assert!(started.is_err());
    assert!(gone(&process), "the MySQL that never answered still runs");

    Ok(())
}

#[test]
fn a_mysql_that_never_stops_is_ended() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let programs = folder.path().join("programs");
    let data = folder.path().join("mysql");
    let process = data.join("mysqld.pid");
    // It shrugs off the signal that asks it to end, as one whose data folder was deleted does.
    program(&programs, "mysqld", &format!("trap '' TERM\necho $$ > '{}'\nexec sleep 300", process.display()));
    program(&programs, "mysql", &format!("test -s '{}'", process.display()));
    fs::create_dir_all(programs.with_extension("empty"))?;
    let mysql = Mysql::new(programs, data, "secret".to_owned()).with_patience(PATIENCE);
    mysql.start()?;

    mysql.stop();

    assert!(gone(&process), "the MySQL that never stopped still runs");

    Ok(())
}

#[test]
fn a_mysql_whose_data_is_deleted_is_ended_without_being_asked_to() -> io::Result<()> {
    let folder = tempfile::tempdir()?;
    let programs = folder.path().join("programs");
    let data = folder.path().join("mysql");
    let process = folder.path().join("mysqld.process");
    let asked = folder.path().join("asked");
    // It notes each request to end, and goes on, as one with nothing left to write to does.
    program(
        &programs,
        "mysqld",
        &format!(
            "trap 'echo > \"{}\"' TERM\necho $$ > '{}'\necho $$ > '{}'\nwhile :; do sleep 1 & wait $!; done",
            asked.display(),
            data.join("mysqld.pid").display(),
            process.display()
        ),
    );
    program(&programs, "mysql", &format!("test -s '{}'", process.display()));
    fs::create_dir_all(programs.with_extension("empty"))?;
    let mysql = Mysql::new(programs, data.clone(), "secret".to_owned()).with_patience(PATIENCE);
    mysql.start()?;
    fs::remove_dir_all(data.join("data"))?;

    mysql.stop();

    assert!(gone(&process), "the MySQL whose data is deleted still runs");
    assert!(!asked.exists(), "it was asked to write what is deleted");

    Ok(())
}
