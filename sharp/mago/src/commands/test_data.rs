//! The databases `sharp test` runs a project's tests on. Its servers are its own, with their data in `.data/test/`.
//! Each keeps one database the migrations and the app's `Seeding` filled, and gives each run a copy, which the run
//! removes. A changed migration or seeding empties the server and fills it again.

use std::fs::File;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::thread::JoinHandle;

use clap::ColorChoice;
use mago_analyzer::effects::Server;
use mago_packages::lock::sha256;
use mago_session::folder;
use mago_session::mysql;
use mago_session::postgres;

use crate::commands::run;
use crate::commands::supply;
use crate::commands::supply::Logins;
use crate::config::Configuration;

/// What a copy's name starts with, before the number of the run that uses it.
const COPY: &str = "sharp_test_";

/// What one run of the tests runs on, until it is dropped, which removes its copies.
#[derive(Default)]
pub struct TestData {
    /// The variables the tests run with, beside the shell's.
    pub environment: Vec<(String, String)>,
    /// The folders of the programs of `[conda-dependencies]`.
    pub programs: Vec<PathBuf>,
    servers: Vec<Logins>,
    files: Vec<PathBuf>,
    /// Held while the run uses its copies, so that no other run empties the servers meanwhile.
    _used: Option<File>,
}

impl Drop for TestData {
    fn drop(&mut self) {
        let name = format!("{COPY}{}", std::process::id());
        for logins in &self.servers {
            // The run doesn't wait for it, and the next run removes what is left.
            let removing = if logins.server == Server::MySql {
                mysql::start_dropping_database(&logins.programs, logins.port, &logins.password, &name)
            } else {
                postgres::start_dropping_database(&logins.programs, logins.port, &logins.password, &name)
            };
            if let Err(error) = removing {
                tracing::debug!("the copy {name} stays: {error}");
            }
        }
        for file in &self.files {
            remove_database_file(file);
        }
    }
}

/// The copies made while the code is checked, of what the last run filled.
pub struct Ahead(Option<JoinHandle<Option<Copied>>>);

/// This run's copies, and what each was a copy of.
type Copied = (TestData, Vec<Stamp>);

/// A file that says what a database was filled with, and what it says.
type Stamp = (PathBuf, String);

/// Starts copying what the last run of the project at `root` filled, beside the check. [`prepare`] takes the copies
/// when the code still fills the same. It says nothing of what goes wrong, which [`prepare`] says.
pub fn ahead(root: &Path) -> Ahead {
    let folder = root.join(".data/test");
    let filled = std::fs::read_dir(&folder).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| entry.path().extension().is_some_and(|kind| kind == "filled"))
    });
    if !filled {
        return Ahead(None);
    }
    let root = root.to_path_buf();

    Ahead(Some(thread::spawn(move || {
        let (mut data, databases) = supplied(&root, true).ok()?;
        let databases = databases?;
        let _making = locked(&folder.join("making.lock"), File::lock).ok()?;
        let stamps = names(&databases)
            .map(|(name, _)| {
                let stamp = folder.join(format!("{name}.filled"));

                std::fs::read_to_string(&stamp).ok().map(|key| (stamp, key))
            })
            .collect::<Option<Vec<Stamp>>>()?;
        copy_all(&mut data, databases, &folder).ok()?;

        Some((data, stamps))
    })))
}

/// Supplies what the tests of the project at `root` run on. With `reached` unset, no test reaches a server, so none
/// starts. The error is the code `sharp` exits with, after it printed what is wrong. `migrated` is the hash of what the
/// migrations and the seedings can reach.
pub fn prepare(
    root: &Path,
    configuration: &Configuration,
    color_choice: ColorChoice,
    reached: bool,
    migrated: u64,
    ahead: Ahead,
) -> Result<TestData, ExitCode> {
    // Joined first, so two never pin in sharp.lock at once. A panic of it was printed, and ends nothing.
    let early = if reached { ahead.0.and_then(|copying| copying.join().ok().flatten()) } else { None };
    let (mut data, databases) = supplied(root, reached).map_err(failed)?;
    let Some(mut databases) = databases else {
        return Ok(data);
    };
    let folder = root.join(".data/test");
    let unwritten = |error: io::Error| failed(format!("error: {} can't be written: {error}.", folder.display()));
    let unserved = |error: io::Error| failed(format!("error: sharp can't set up the tests' database: {error}"));
    let variables: Vec<&String> = data.environment.iter().map(|(name, _)| name).collect();
    let stamps: Vec<Stamp> = names(&databases)
        .map(|(name, logins)| {
            let of = logins.map(|logins| (&logins.programs, &logins.users));
            let key = sha256(format!("{migrated} {of:?} {variables:?}").as_bytes());

            (folder.join(format!("{name}.filled")), key)
        })
        .collect();
    if let Some((copied, of)) = early {
        if of == stamps {
            return Ok(copied);
        }
        // Dropped before the servers are emptied, which waits for each run that uses a copy.
        drop(copied);
    }
    std::fs::create_dir_all(&folder).map_err(unwritten)?;
    // One run at a time makes what is missing and copies it.
    let _making = locked(&folder.join("making.lock"), File::lock).map_err(unwritten)?;

    // A server whose folder was removed has lost what it was filled with.
    let stale = names(&databases)
        .zip(&stamps)
        .any(|((name, logins), (stamp, key))| logins.is_some() && !folder.join(&name).is_dir() || !holds(stamp, key));
    if stale {
        // Each run that still uses a copy ends first.
        let _emptying = locked(&folder.join("used.lock"), File::lock).map_err(unwritten)?;
        for (stamp, _) in &stamps {
            remove_file(stamp);
        }
        for logins in &databases.servers {
            let Logins { server, programs, port, password, .. } = logins;
            let emptied = if *server == Server::MySql {
                mysql::empty(programs, *port, password)
            } else {
                postgres::empty(programs, *port, password)
            };
            emptied.map_err(unserved)?;
        }
        for (_, file) in &databases.files {
            remove_database_file(file);
        }
        let filled = supply::Databases {
            owner: databases.owner.clone(),
            servers: std::mem::take(&mut databases.servers),
            files: Vec::new(),
        };
        databases.servers = run::fill(root, configuration, color_choice, data.environment.clone(), filled)?;
        for (stamp, key) in &stamps {
            std::fs::write(stamp, key).map_err(unwritten)?;
        }
    }
    copy_all(&mut data, databases, &folder).map_err(unserved)?;

    Ok(data)
}

/// What the tests run on, before any copy is made, and the databases among it.
fn supplied(root: &Path, reached: bool) -> Result<(TestData, Option<supply::Databases>), String> {
    let supplied = supply::servers_of_tests(root, reached)?;
    let mut data = TestData::default();
    data.environment = supplied.variables;
    data.programs = supplied.programs;

    Ok((data, supplied.databases))
}

/// The name of each database of `databases`, with the logins of one that a server holds.
fn names(databases: &supply::Databases) -> impl Iterator<Item = (String, Option<&Logins>)> {
    let servers = databases.servers.iter().map(|logins| {
        let name = if logins.server == Server::MySql { "mysql" } else { "postgresql" };

        (name.to_owned(), Some(logins))
    });
    let files = databases
        .files
        .iter()
        .map(|(_, file)| (file.file_name().unwrap_or_default().to_string_lossy().into_owned(), None));

    servers.chain(files)
}

/// Gives the run of `data` its copy of each of `databases`, and names the copy where `data` named the database.
fn copy_all(data: &mut TestData, databases: supply::Databases, folder: &Path) -> io::Result<()> {
    data._used = Some(locked(&folder.join("used.lock"), File::lock_shared)?);
    let name = format!("{COPY}{}", std::process::id());
    for logins in databases.servers {
        copy(&logins, folder, &name)?;
        // The address the app has for the database it was filled in now names the copy.
        let database = if logins.server == Server::MySql { mysql::DATABASE } else { "postgres" };
        let of = format!("port={};dbname={database};", logins.port);
        for (_, value) in &mut data.environment {
            *value = value.replace(&of, &format!("port={};dbname={name};", logins.port));
        }
        data.servers.push(logins);
    }
    remove_ended_files(folder);
    for (variable, file) in databases.files {
        let copied = file.with_file_name(format!("{}.{name}", file.file_name().unwrap_or_default().to_string_lossy()));
        data.files.push(copied.clone());
        for suffix in ["", "-wal"] {
            match std::fs::copy(beside(&file, suffix), beside(&copied, suffix)) {
                Ok(_) => {}
                // A database no migration made is made when a test first opens it.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        for (held, value) in &mut data.environment {
            if *held == variable {
                *value = copied.to_string_lossy().into_owned();
            }
        }
    }

    Ok(())
}

/// Makes the copy `name` of what the server of `logins` is filled with, and removes those of ended runs beside it.
fn copy(logins: &Logins, folder: &Path, name: &str) -> io::Result<()> {
    let Logins { server, programs, port, password, .. } = logins;

    thread::scope(|scope| {
        scope.spawn(|| {
            // One that stays is looked at again by the next run.
            if let Err(error) = remove_ended_copies(logins) {
                tracing::debug!("a copy of an ended run stays: {error}");
            }
        });
        if *server != Server::MySql {
            return postgres::copy_database(programs, *port, password, name);
        }
        let rows = folder.join(format!("{name}.sql"));
        let copied = mysql::copy_database(programs, *port, password, name, &rows);
        remove_file(&rows);

        copied
    })
}

fn remove_ended_copies(logins: &Logins) -> io::Result<()> {
    let Logins { server, programs, port, password, .. } = logins;
    let mysql = *server == Server::MySql;
    let databases = if mysql {
        mysql::databases(programs, *port, password)
    } else {
        postgres::databases(programs, *port, password)
    };
    for database in databases? {
        if database.strip_prefix(COPY).and_then(|run| run.parse().ok()).is_some_and(|run| !folder::lives(run)) {
            if mysql {
                mysql::drop_database(programs, *port, password, &database)?;
            } else {
                postgres::drop_database(programs, *port, password, &database)?;
            }
        }
    }

    Ok(())
}

/// The file at `path`, held by `lock` until it is dropped.
fn locked(path: &Path, lock: impl FnOnce(&File) -> io::Result<()>) -> io::Result<File> {
    let file = File::options().create(true).truncate(false).write(true).open(path)?;
    lock(&file)?;

    Ok(file)
}

fn holds(stamp: &Path, key: &str) -> bool {
    std::fs::read_to_string(stamp).is_ok_and(|held| held == key)
}

/// The file SQLite keeps beside `database`, whose name ends in `suffix`.
fn beside(database: &Path, suffix: &str) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(suffix);

    PathBuf::from(name)
}

fn remove_database_file(database: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        remove_file(&beside(database, suffix));
    }
}

/// Removes the SQLite copies of the runs that ended without removing theirs.
fn remove_ended_files(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let run = path.file_name().and_then(|name| {
            let (_, run) = name.to_str()?.split_once(COPY)?;

            run.split(['-', '.']).next()?.parse().ok()
        });
        if run.is_some_and(|run| !folder::lives(run)) {
            remove_file(&path);
        }
    }
}

fn remove_file(path: &Path) {
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::debug!("sharp can't remove {}: {error}", path.display());
    }
}

#[expect(clippy::print_stderr, reason = "what stops a command is printed whatever the log level")]
fn failed(message: impl std::fmt::Display) -> ExitCode {
    eprintln!("{message}");

    ExitCode::FAILURE
}
