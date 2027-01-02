//! The session of a project's folder, one background process for each.
//!
//! It holds the folder's `.data/`, listens for each server a command asks it for, and ends itself once nothing uses it
//! or its folder is gone. A command talks to it over a port on this computer, which `.data/session.json` names, and
//! proves it reads the folder with the folder's password.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;
use std::fs::File;
use std::hash::DefaultHasher;
use std::hash::Hash as _;
use std::hash::Hasher as _;
use std::io;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Write;
use std::net::Ipv4Addr;
use std::net::TcpListener;
use std::net::TcpStream;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::thread;
use std::time::Duration;
use std::time::Instant;

use mago_database::clock::poll_until;
use mago_database::process;
use serde::Deserialize;
use serde::Serialize;

use crate::Server;
use crate::Session;
use crate::mysql::Mysql;
use crate::postgres::Postgres;
use crate::redis::Redis;
use crate::service::Service;

/// A server stops once no connection has used it for this long.
const SERVER_IDLE: Duration = Duration::from_mins(15);

/// The session ends once it has been unused for this long: 30 minutes past the stop of its last server.
const SESSION_IDLE: Duration = Duration::from_mins(45);

/// How long a command waits for the session it started to answer, far past the moment one takes to listen.
const ANSWER: Duration = Duration::from_secs(30);

/// A server a command needs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wanted {
    /// Its name in `sharp.lock`, as `postgresql`, or `services/<name>` for one of `sharp.toml`'s services.
    pub server: String,
    /// The folder its packages were installed into.
    pub programs: PathBuf,
    /// For a service, what tells its definition apart from another one, so that a changed one takes its place.
    pub service: Option<String>,
}

/// Where the servers a command asked for listen, and the password of their user.
#[derive(Debug)]
pub struct Connected {
    /// The port of each, in the order asked for.
    pub ports: Vec<u16>,
    pub password: String,
}

#[derive(Serialize, Deserialize)]
struct Request {
    token: String,
    /// The process that uses the servers, which keeps the session while it lives.
    user: u32,
    servers: Vec<Wanted>,
    /// Whether the user connects to each server itself, and not through the session. A service is never one.
    direct: bool,
}

#[derive(Serialize, Deserialize)]
struct Reply {
    ports: Result<Vec<u16>, String>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    port: u16,
}

fn data(root: &Path) -> PathBuf {
    root.join(".data")
}

fn record(root: &Path) -> PathBuf {
    data(root).join("session.json")
}

fn password(root: &Path) -> PathBuf {
    data(root).join("password")
}

/// Makes the folder's `.data/`, which keeps itself out of version control.
///
/// # Errors
///
/// When it can't be written.
pub fn prepare(root: &Path) -> io::Result<()> {
    fs::create_dir_all(data(root))?;
    let ignore = data(root).join(".gitignore");
    if !ignore.exists() {
        fs::write(ignore, "*\n")?;
    }

    Ok(())
}

/// Starts the session of `root` as a process of its own, by `session`, the command that runs [`serve`] for it. It runs
/// on after its caller ends, and writes what goes wrong to `.data/session.log`.
///
/// # Errors
///
/// When `.data/` can't be written or the command can't be started.
pub fn start(mut session: Command, root: &Path) -> io::Result<()> {
    prepare(root)?;
    let log = File::options().create(true).append(true).open(data(root).join("session.log"))?;
    // A group of its own, so what stops its caller, as Ctrl+C, leaves it running.
    session.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(log);
    process::spawn(&mut session)?;

    Ok(())
}

/// Ends the session of `root`, with every server it runs, and returns once it has.
///
/// # Errors
///
/// When it doesn't end.
pub fn end(root: &Path) -> io::Result<()> {
    prepare(root)?;
    if record(root).exists() {
        fs::remove_file(record(root))?;
    }
    let lock = File::options().create(true).truncate(false).write(true).open(data(root).join("session.lock"))?;
    // It sees that its record is gone, stops its servers and lets the lock go.
    if poll_until(ANSWER, || lock.try_lock().is_ok()) {
        Ok(())
    } else {
        Err(io::Error::other(format!("The session of this folder didn't end within {} seconds.", ANSWER.as_secs())))
    }
}

/// The folder's password, made when it has none.
///
/// # Errors
///
/// When `.data/` can't be written.
pub fn password_of(root: &Path) -> io::Result<String> {
    prepare(root)?;

    secret(root)
}

/// Asks the session of `root` for `wanted`, on behalf of the process `user`, and starts one by `start` when none
/// answers.
///
/// # Errors
///
/// When no session can be started, or it can't listen for a server.
pub fn connect(
    root: &Path,
    user: u32,
    wanted: &[Wanted],
    direct: bool,
    start: impl FnOnce() -> io::Result<()>,
) -> io::Result<Connected> {
    let mut answer = ask(root, user, wanted, direct);
    if answer.is_none() {
        start()?;
        poll_until(ANSWER, || {
            answer = ask(root, user, wanted, direct);
            answer.is_some()
        });
    }

    answer.unwrap_or_else(|| {
        let log = data(root).join("session.log");
        Err(io::Error::other(format!(
            "The session of this folder didn't answer within {} seconds. See {}.",
            ANSWER.as_secs(),
            log.display()
        )))
    })
}

/// What the running session of `root` says to a request for `wanted`, or `None` when none runs.
fn ask(root: &Path, user: u32, wanted: &[Wanted], direct: bool) -> Option<io::Result<Connected>> {
    let record: Record = serde_json::from_slice(&fs::read(record(root)).ok()?).ok()?;
    let password = fs::read_to_string(password(root)).ok()?;
    let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, record.port)).ok()?;
    connection.set_read_timeout(Some(ANSWER)).ok()?;
    let request = Request { token: password.clone(), user, servers: wanted.to_vec(), direct };
    let mut line = serde_json::to_vec(&request).ok()?;
    line.push(b'\n');
    connection.write_all(&line).ok()?;
    let mut answer = String::new();
    BufReader::new(connection).read_line(&mut answer).ok()?;
    // A session that is ending closes without an answer, and so does another program that took a dead one's port.
    let reply: Reply = serde_json::from_str(&answer).ok()?;

    Some(reply.ports.map(|ports| Connected { ports, password }).map_err(io::Error::other))
}

/// What the name of each server of `sharp test` starts with.
pub const OF_TESTS: &str = "test/";

type Backend = dyn Fn(&Wanted, &Path, &str) -> io::Result<Box<dyn Server>> + Send + Sync;

/// The server `wanted` names, with its data in the folder `data` and `password` for its user.
///
/// # Errors
///
/// When `sharp` runs no server of that name.
pub fn backend(wanted: &Wanted, data: &Path, password: &str) -> io::Result<Box<dyn Server>> {
    if wanted.service.is_some() {
        return Ok(Box::new(Service::new(data.join(&wanted.server))));
    }
    // `sharp test` has servers of its own, whose data stays apart.
    let (data, name) = match wanted.server.strip_prefix(OF_TESTS) {
        Some(name) => (data.join(OF_TESTS), name),
        None => (data.to_path_buf(), wanted.server.as_str()),
    };
    match name {
        "postgresql" => {
            Ok(Box::new(Postgres::new(wanted.programs.clone(), data.join("postgresql"), password.to_owned())))
        }
        "mysql-server" => Ok(Box::new(Mysql::new(wanted.programs.clone(), data.join("mysql"), password.to_owned()))),
        "redis" => Ok(Box::new(Redis::new(wanted.programs.clone(), data.join("redis"), password.to_owned()))),
        other => Err(io::Error::other(format!("sharp runs no server named {other}."))),
    }
}

/// What the session's requests and its clock share.
struct Held {
    session: Session,
    /// What was asked for and the port of each server it listens for.
    listening: BTreeMap<String, (Wanted, u16)>,
    /// The processes that asked and still live.
    users: BTreeSet<u32>,
    /// When a user last lived or asked.
    used: Instant,
    ending: bool,
}

impl Held {
    fn ports(&mut self, wanted: &[Wanted], root: &Path, password: &str, backend: &Backend) -> io::Result<Vec<u16>> {
        let data = data(root);
        wanted
            .iter()
            .map(|wanted| match self.listening.get_mut(&wanted.server) {
                Some((held, port)) => {
                    // Another version was installed since, or `sharp.toml` changed, which takes the old one's place.
                    if held != wanted {
                        self.session.replace(*port, backend(wanted, &data, password)?);
                        held.clone_from(wanted);
                    }

                    Ok(*port)
                }
                None => {
                    let port = self.session.listen(backend(wanted, &data, password)?)?;
                    self.listening.insert(wanted.server.clone(), (wanted.clone(), port));

                    Ok(port)
                }
            })
            .collect()
    }
}

/// A folder a session was asked for, as the list of every one on this computer holds it.
impl Held {
    /// For a user that connects to each server itself, the port each one of `ports` listens at, started and kept while
    /// the user lives.
    fn reached(&self, ports: Vec<u16>, request: &Request) -> io::Result<Vec<u16>> {
        ports
            .into_iter()
            .zip(&request.servers)
            .map(|(port, wanted)| {
                if request.direct && wanted.service.is_none() {
                    self.session.hold(port, request.user)
                } else {
                    Ok(port)
                }
            })
            .collect()
    }
}

#[derive(Serialize, Deserialize)]
struct Listed {
    root: PathBuf,
    wanted: Vec<Wanted>,
}

/// Lists in the folder `registry` that the session of `root` runs `wanted`, so that any later command can end them when
/// that session was killed.
///
/// # Errors
///
/// When `registry` can't be written.
pub fn remember(registry: &Path, root: &Path, wanted: &[Wanted]) -> io::Result<()> {
    fs::create_dir_all(registry)?;
    let mut hasher = DefaultHasher::new();
    root.hash(&mut hasher);
    let path = registry.join(format!("{:016x}.json", hasher.finish()));
    let mut listed = Listed { root: root.to_path_buf(), wanted: wanted.to_vec() };
    // The folder's other commands asked for theirs, which this one leaves listed.
    if let Some(before) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Listed>(&bytes).ok()) {
        let kept = before.wanted.into_iter().filter(|kept| wanted.iter().all(|wanted| wanted.server != kept.server));
        listed.wanted.extend(kept);
    }

    fs::write(path, serde_json::to_vec(&listed)?)
}

/// Ends the servers of each folder `registry` lists whose session is gone, and takes the folder off the list.
///
/// `backend` makes each server. A folder that was deleted leaves the list too: nothing is left there to find a server
/// by.
pub fn end_orphans(registry: &Path, backend: impl Fn(&Wanted, &Path, &str) -> io::Result<Box<dyn Server>>) {
    let Ok(entries) = fs::read_dir(registry) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let listed = fs::read(entry.path()).ok().and_then(|bytes| serde_json::from_slice::<Listed>(&bytes).ok());
        let Some(Listed { root, wanted }) = listed else {
            continue;
        };
        let data = data(&root);
        if data.is_dir() {
            // Held while its servers end, so no new session takes them over meanwhile. A live one holds it. A session
            // makes it and the password before any server, and neither is made here: the folder may be half deleted,
            // and a new file would stop the deletion.
            let Ok(lock) = File::options().write(true).open(data.join("session.lock")) else {
                continue;
            };
            if lock.try_lock().is_err() {
                continue;
            }
            let Ok(password) = fs::read_to_string(password(&root)) else {
                continue;
            };
            for wanted in &wanted {
                if let Ok(server) = backend(wanted, &data, &password) {
                    server.take_over();
                    server.stop();
                }
            }
        }
        // One that stays listed is looked at again by the next command.
        let _ = fs::remove_file(entry.path());
    }
}

/// Runs the session of `root` until it ends, or returns at once when another one already runs. It reads the time from
/// `clock`, waits by `wait` between two looks, and makes each server by `backend`.
///
/// # Errors
///
/// When `.data/` can't be written, or no port can be listened on.
pub fn serve(
    root: &Path,
    clock: impl Fn() -> Instant + Clone + Send + Sync + 'static,
    mut wait: impl FnMut(),
    backend: impl Fn(&Wanted, &Path, &str) -> io::Result<Box<dyn Server>> + Send + Sync + 'static,
) -> io::Result<()> {
    prepare(root)?;
    // The lock is held for as long as the session lives, so a folder has one.
    let lock = File::options().create(true).truncate(false).write(true).open(data(root).join("session.lock"))?;
    let mut locked_here = false;
    // A session that is ending still holds the lock while its servers stop.
    let settled = poll_until(ANSWER, || {
        locked_here = lock.try_lock().is_ok();
        locked_here || ask(root, std::process::id(), &[], false).is_some()
    });
    if !locked_here {
        return if settled {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "Another session held {} for {} seconds without an answer.",
                data(root).join("session.lock").display(),
                ANSWER.as_secs()
            )))
        };
    }
    let password = secret(root)?;
    let control = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let held = Arc::new(Mutex::new(Held {
        session: Session::new(clock.clone()),
        listening: BTreeMap::new(),
        users: BTreeSet::new(),
        used: clock(),
        ending: false,
    }));
    write_record(root, control.local_addr()?.port())?;
    {
        let held = Arc::clone(&held);
        let clock = clock.clone();
        let root = root.to_path_buf();
        thread::Builder::new().name("sharp-session-control".to_owned()).spawn(move || {
            for connection in control.incoming().flatten() {
                // A request that can't be read or answered ends with its connection, which its sender sees.
                let _ = answer(&connection, &held, &root, &password, &backend, &clock);
            }
        })?;
    }

    loop {
        wait();
        let mut held = locked(&held);
        let now = clock();
        held.users.retain(|user| lives(*user));
        if !held.users.is_empty() {
            held.used = now;
        }
        held.session.release(lives);
        held.session.stop_idle(SERVER_IDLE);
        let gone = !record(root).exists();
        let unused = held.session.unused_for().min(now.duration_since(held.used));
        if gone || unused >= SESSION_IDLE {
            held.ending = true;
            if !gone {
                fs::remove_file(record(root))?;
            }
            held.session.stop_all();

            return Ok(());
        }
    }
}

fn answer(
    connection: &TcpStream,
    held: &Mutex<Held>,
    root: &Path,
    password: &str,
    backend: &Backend,
    clock: &impl Fn() -> Instant,
) -> io::Result<()> {
    connection.set_read_timeout(Some(ANSWER))?;
    let mut line = String::new();
    BufReader::new(connection).read_line(&mut line)?;
    let request: Request = serde_json::from_str(&line)?;
    if request.token != password {
        return Ok(());
    }
    let ports = {
        let mut held = locked(held);
        if held.ending {
            return Ok(());
        }
        // A request for nothing only looks whether a session runs.
        if !request.servers.is_empty() {
            held.users.insert(request.user);
            held.used = clock();
        }
        held.ports(&request.servers, root, password, backend)
            .and_then(|ports| held.reached(ports, &request))
            .map_err(|error| error.to_string())
    };
    let mut reply = serde_json::to_vec(&Reply { ports })?;
    reply.push(b'\n');

    let mut connection = connection;
    connection.write_all(&reply)
}

/// The folder's password, made when it has none, which only its owner can read.
fn secret(root: &Path) -> io::Result<String> {
    let path = password(root);
    match fs::read_to_string(&path) {
        Ok(secret) if !secret.is_empty() => Ok(secret),
        _ => {
            let secret = format!("{:032x}", rand::random::<u128>());
            File::options()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&path)?
                .write_all(secret.as_bytes())?;

            Ok(secret)
        }
    }
}

/// Writes where the session listens, whole or not at all.
fn write_record(root: &Path, port: u16) -> io::Result<()> {
    let unfinished = data(root).join("session.json.unfinished");
    fs::write(&unfinished, serde_json::to_vec(&Record { port })?)?;

    fs::rename(unfinished, record(root))
}

/// Whether the process `process` still runs.
#[must_use]
pub fn lives(process: u32) -> bool {
    let Ok(process) = libc::pid_t::try_from(process) else {
        return false;
    };
    // SAFETY: signal 0 sends nothing: `kill` only says whether the process could be signalled.
    let signalled = unsafe { libc::kill(process, 0) };

    signalled == 0 || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
