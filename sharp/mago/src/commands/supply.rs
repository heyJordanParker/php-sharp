//! What `sharp run` and `sharp watch` supply before the app starts: a server for each address the code reads and nobody
//! gave. Its programs come from conda-forge, `sharp.lock` pins them, the folder's session runs it, and the variable
//! holds its address.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::File;
use std::net::Ipv4Addr;
use std::net::TcpStream;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::time::SystemTime;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mago_analyzer::effects::Server;
use mago_conda::Program;
use mago_database::project;
use mago_database::project::Source;
use mago_database::workspace::Scope;
use mago_packages::lock;
use mago_packages::lock::Lock;
use mago_packages::lock::sha256;
use mago_session::Server as _;
use mago_session::folder;
use mago_session::folder::Connected;
use mago_session::folder::Wanted;
use mago_session::mysql;
use mago_session::postgres;
use mago_session::postgres::APP;
use mago_session::postgres::Postgres;
use mago_session::unprivileged::closed_to_others;
use mago_session::unprivileged::runs_as_root;
use mago_sharp_bridge::unit;

use crate::commands::compile::SERVERS;
use crate::commands::services::Services;
use crate::commands::settings;
use crate::commands::settings::Reached;
use crate::commands::unused;

/// Where each server's programs come from.
const CHANNEL: &str = "https://conda.anaconda.org/conda-forge";

/// What [`servers`] supplies.
#[derive(Default)]
pub struct Supplied {
    /// The variables nobody gave, each with what `sharp` sets it to.
    pub variables: Vec<(String, String)>,
    /// The databases among them, which `sharp` brings up to date.
    pub databases: Option<Databases>,
    /// The folders of the programs of `[conda-dependencies]`, which each task finds first.
    pub programs: Vec<PathBuf>,
}

/// The databases `sharp` supplies to a project.
pub struct Databases {
    /// The variables that reach one as its owner, which the migrations connect with.
    pub owner: Vec<(String, String)>,
    /// The servers among them, whose users `sharp` gives their logins.
    pub servers: Vec<Logins>,
    /// The SQLite ones, each by its variable with its file.
    pub files: Vec<(String, PathBuf)>,
}

/// A server of databases `sharp` supplies to a project.
pub struct Logins {
    pub server: Server,
    /// The folder its programs are installed in.
    pub programs: PathBuf,
    /// The port its session listens at.
    pub port: u16,
    /// The password of its owner and of each of its users.
    pub password: String,
    /// The users the code connects as.
    pub users: Vec<String>,
}

/// The variables the project at `root` needs a database for and nobody gave. A server's address is that of a server
/// started when the app first connects, with each password of a connection to it, and a SQLite path is a file in
/// `.data/`. `given` holds the variables `.env` sets, over those of the shell. The error is what `sharp` prints before
/// it exits 1.
pub fn servers(root: &Path, given: &[(String, String)]) -> Result<Supplied, String> {
    supply(root, given, false, true)
}

/// What [`servers`] supplies to `sharp test`: servers of its own, whose data is in `.data/test/`, so no test meets a
/// developer's rows. It takes no address from `.env`, and one in the shell is used as it is. With `reached` unset, no
/// test it runs reaches a server, so none starts.
pub fn servers_of_tests(root: &Path, reached: bool) -> Result<Supplied, String> {
    supply(root, &[], true, reached)
}

fn supply(root: &Path, given: &[(String, String)], tests: bool, reached: bool) -> Result<Supplied, String> {
    let set = |name: &str| {
        std::env::var_os(name)
            .map(|value| value.to_string_lossy().into_owned())
            .or_else(|| given.iter().find(|(variable, _)| variable == name).map(|(_, value)| value.clone()))
    };
    if deployed(given) || !root.join(project::FILE).is_file() {
        return Ok(Supplied::default());
    }
    let failed = |error: String| format!("error: {error}");
    let runs_on = project::read_runs_on(root, project::this_platform()).map_err(failed)?;
    let programs = programs(root)?;
    let services = Services::of(runs_on.services, tests, programs.clone(), set);
    let (mut servers, mut mysql, mut files, mut caches) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (name, reached) in read(root)? {
        match reached.server {
            _ if set(&name).is_some() || services.provides(&name) => {}
            Server::Postgres => servers.push((name, reached)),
            Server::MySql => mysql.push((name, reached)),
            Server::Sqlite => files.push(name),
            Server::Redis => caches.push(name),
        }
    }
    let mut supplied = Supplied { programs, ..Supplied::default() };
    let data = if tests { ".data/test" } else { ".data" };
    if set(KEYS).is_none() && !services.provides(KEYS) {
        let key =
            key_ring(root).map_err(|error| format!("error: {}/.data can't be written: {error}.", root.display()))?;
        supplied.variables.push((KEYS.to_owned(), key));
    }
    if !reached {
        return Ok(supplied);
    }
    if !files.is_empty() {
        folder::prepare(root).map_err(|error| format!("error: {}/.data can't be written: {error}.", root.display()))?;
        std::fs::create_dir_all(root.join(data))
            .map_err(|error| format!("error: {}/{data} can't be written: {error}.", root.display()))?;
        let mut held = Vec::new();
        for name in files {
            let path = root.join(data).join(format!("{}.sqlite", name.to_ascii_lowercase()));
            supplied.variables.push((name.clone(), path.to_string_lossy().into_owned()));
            held.push((name, path));
        }
        supplied.databases = Some(Databases { owner: Vec::new(), servers: Vec::new(), files: held });
    }
    let databases = [(Server::Postgres, servers), (Server::MySql, mysql)];
    start_servers(root, databases, caches, &services, tests, set, &mut supplied)?;

    Ok(supplied)
}

/// The variable a `Secret`'s key ring is read from.
const KEYS: &str = "SHARP_KEYS";

/// The key ring of the project at `root`, of one key, the same at every run while its `.data/` lasts.
fn key_ring(root: &Path) -> std::io::Result<String> {
    let password = folder::password_of(root)?;
    let digest = sha256(format!("{password} {KEYS}").as_bytes());
    let mut bytes = [0u8; 32];
    for (byte, pair) in bytes.iter_mut().zip(digest.as_bytes().chunks(2)) {
        *byte = std::str::from_utf8(pair).ok().and_then(|pair| u8::from_str_radix(pair, 16).ok()).unwrap_or_default();
    }
    let id = sha256(digest.as_bytes());

    Ok(format!("{}:{}", &id[..8], STANDARD.encode(bytes)))
}

/// Whether the app runs where `sharp` supplies no server: in production, or in a published image, which compiles as it
/// starts when another platform published it.
fn deployed(given: &[(String, String)]) -> bool {
    let is = |name: &str, wanted: &str| match std::env::var_os(name) {
        Some(value) => value == wanted,
        None => given.iter().any(|(variable, value)| variable == name && value == wanted),
    };

    is("SHARP_ENV", "Production") || is(settings::PUBLISHED, "1")
}

/// Starts the servers the last build of the project at `root` reaches and nobody gave, so that they start while the
/// code is checked. `given` holds what [`servers`] takes. It says nothing of what goes wrong, which [`servers`] says
/// once the code is checked.
pub fn wake(root: &Path, given: &[(String, String)]) {
    let set = |name: &str| std::env::var_os(name).is_some() || given.iter().any(|(variable, _)| variable == name);
    let Ok(reached) = read(root) else {
        return;
    };
    let kinds: BTreeSet<&str> = reached
        .iter()
        .filter(|(name, _)| !set(name))
        .filter_map(|(_, reached)| match reached.server {
            Server::Postgres => Some("postgresql"),
            Server::MySql => Some("mysql"),
            Server::Redis => Some("redis"),
            Server::Sqlite => None,
        })
        .collect();
    if deployed(given) || kinds.is_empty() {
        return;
    }
    let servers = [("postgresql", Server::Postgres), ("mysql", Server::MySql), ("redis", Server::Redis)];
    let wanted: Vec<Wanted> = servers
        .into_iter()
        .filter(|(kind, _)| kinds.contains(kind))
        .filter_map(|(_, server)| wanted_server(root, server, false).ok())
        .collect();
    if let Ok(connected) = connect(root, &wanted, false) {
        // The session starts a server at its first connection.
        for port in connected.ports {
            drop(TcpStream::connect((Ipv4Addr::LOCALHOST, port)));
        }
    }
}

/// The server a session runs for a `server` the code reaches, its programs installed. SQLite has none.
fn wanted_server(root: &Path, server: Server, tests: bool) -> Result<Wanted, String> {
    let (name, programs) = match server {
        Server::MySql => ("mysql-server", installed(root, "mysql-server", &["mysql-client".to_owned()])?),
        Server::Redis => ("redis", installed(root, "redis-server", &[])?),
        Server::Postgres | Server::Sqlite => {
            let programs = postgresql(root)?;
            if tests {
                end_older_rows_of_tests(root, &programs)?;
            } else {
                check_rows(root, &programs)?;
            }

            ("postgresql", programs)
        }
    };

    Ok(Wanted { server: name.to_owned(), programs, service: None })
}

/// Takes each folder whose session is gone off this computer's list of sessions, and ends the servers it left.
pub fn end_orphans() {
    if let Ok(cache) = cache() {
        folder::end_orphans(&cache.join("sessions"), folder::backend);
    }
}

/// Asks the session of `root`, started when none runs, for `wanted`.
fn connect(root: &Path, wanted: &[Wanted], direct: bool) -> Result<Connected, String> {
    let sessions = cache()?.join("sessions");
    end_orphans();
    folder::remember(&sessions, root, wanted)
        .map_err(|error| format!("error: {} can't be written: {error}.", sessions.display()))?;
    let executable =
        std::env::current_exe().map_err(|error| format!("error: sharp can't find its own path: {error}."))?;

    folder::connect(root, std::process::id(), wanted, direct, || {
        let mut session = Command::new(executable);
        session.arg("session").arg(root);
        folder::start(session, root)
    })
    .map_err(|error| format!("error: sharp can't start a server: {error}"))
}

/// Starts the session of `root` for each server that `databases` reach, the Redis that `caches` reach and each of
/// `services`, and adds their variables to `supplied`. `set` reads a variable somebody gave.
fn start_servers(
    root: &Path,
    databases: [(Server, Vec<(String, Reached)>); 2],
    caches: Vec<String>,
    services: &Services,
    tests: bool,
    set: impl Fn(&str) -> Option<String> + Copy,
    supplied: &mut Supplied,
) -> Result<(), String> {
    let databases: Vec<(Server, Vec<(String, Reached)>)> =
        databases.into_iter().filter(|(_, reached)| !reached.is_empty()).collect();
    if !databases.is_empty()
        && runs_as_root()
        && let Some(closed) =
            closed_to_others(root).map_err(|error| format!("error: {} can't be read: {error}.", root.display()))?
    {
        return Err(format!(
            "error: a database refuses to run as root, and the user nobody can't enter {}. Keep the project in a \
             folder every user can enter, such as /app, or give the database's address.",
            closed.display()
        ));
    }
    let mut wanted = Vec::new();
    for (server, _) in &databases {
        wanted.push(wanted_server(root, *server, tests)?);
    }
    if !caches.is_empty() {
        wanted.push(wanted_server(root, Server::Redis, tests)?);
    }
    if tests {
        for wanted in &mut wanted {
            wanted.server.insert_str(0, folder::OF_TESTS);
        }
    }
    wanted.extend(services.wanted());
    if wanted.is_empty() {
        return Ok(());
    }

    // Tests connect to a server itself, because `sharp test` knows that they reach it.
    let connected = connect(root, &wanted, tests)?;
    if connected.ports.len() != wanted.len() {
        return Err("error: the session of this folder gave no port.".to_owned());
    }
    let password = connected.password;
    let mut started = connected.ports.into_iter().zip(wanted);
    let files = supplied.databases.take().map_or_else(Vec::new, |databases| databases.files);
    let mut brought = Databases { owner: Vec::new(), servers: Vec::new(), files };
    for (server, reached) in databases {
        let Some((port, Wanted { programs, .. })) = started.next() else {
            break;
        };
        let (database, superuser) =
            if server == Server::MySql { (mysql::DATABASE, mysql::OWNER) } else { ("postgres", postgres::OWNER) };
        let address = |user| format!("host=127.0.0.1;port={port};dbname={database};user={user};password={password}");
        let users: BTreeSet<String> = reached.iter().flat_map(|(_, reached)| reached.users.iter().cloned()).collect();
        let passwords: BTreeSet<String> = reached
            .iter()
            .flat_map(|(_, reached)| reached.passwords.iter().cloned())
            .filter(|name| set(name).is_none())
            .collect();
        for (name, _) in &reached {
            brought.owner.push((name.clone(), format!("{};sharp_owner=1", address(superuser))));
        }
        supplied.variables.extend(reached.into_iter().map(|(name, _)| (name, address(APP))));
        supplied.variables.extend(passwords.into_iter().map(|name| (name, password.clone())));
        let users = users.into_iter().collect();
        brought.servers.push(Logins { server, programs, port, password: password.clone(), users });
    }
    if !brought.servers.is_empty() || !brought.files.is_empty() {
        supplied.databases = Some(brought);
    }
    if !caches.is_empty()
        && let Some((port, _)) = started.next()
    {
        let address = format!("redis://:{password}@127.0.0.1:{port}");
        supplied.variables.extend(caches.into_iter().map(|name| (name, address.clone())));
    }
    let ports: Vec<u16> = started.map(|(port, _)| port).collect();
    supplied.variables.extend(services.define(root, &ports, &password, set)?);

    Ok(())
}

/// The folders that hold the programs of `[conda-dependencies]`, at what `sharp.lock` pins, which it does now when it
/// pins none that fit: conda-forge's in one folder, and each archive's in its own.
fn programs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut ranged = BTreeMap::new();
    let mut archives: BTreeMap<String, BTreeMap<&str, String>> = BTreeMap::new();
    for platform in project::PLATFORMS {
        let runs_on = project::read_runs_on(root, platform).map_err(|error| format!("error: {error}"))?;
        let mut names = Vec::new();
        for program in runs_on.programs {
            match program.source {
                Source::Range(range) => names.push((program.name, (range != "*").then_some(range))),
                Source::Url(url) => {
                    archives.entry(program.name).or_default().insert(platform, url);
                }
            }
        }
        if !names.is_empty() {
            ranged.insert(platform, names);
        }
    }

    let mut folders = Vec::new();
    if let Some(names) = ranged.get(project::this_platform()) {
        let roots: Vec<&str> = names.iter().map(|(name, _)| name.as_str()).collect();
        let pin = |lock: &mut Lock, constraints: &[(String, String)], cache: &Path| {
            lock.pin_programs("conda-dependencies", &ranged, constraints, CHANNEL, cache)
        };
        folders.push(locked(root, "conda-dependencies", &roots, pin)?.join("bin"));
    }
    for (name, urls) in archives {
        if urls.contains_key(project::this_platform()) {
            folders.push(archive(root, &name, &urls)?);
        }
    }

    Ok(folders)
}

/// The folder the archive of `name` for this platform is unpacked in, or its `bin` when it has one.
fn archive(root: &Path, name: &str, urls: &BTreeMap<&str, String>) -> Result<PathBuf, String> {
    let cache = cache()?;
    let downloads = cache.join("archives");
    let failed = |error: std::io::Error| format!("error: {} can't be written: {error}.", downloads.display());
    std::fs::create_dir_all(&downloads).map_err(failed)?;
    let mut fetched = BTreeMap::new();
    let held = pinned(root, |lock, _| {
        lock.pin_archive(name, urls, |url| {
            let bytes = mago_conda::download(url).map_err(|error| format!("{name} can't be downloaded: {error}"))?;
            fetched.insert(url.to_owned(), bytes.clone());

            Ok(bytes)
        })
    })?;
    let archive = held
        .archives
        .get(name)
        .and_then(|archives| archives.get(project::this_platform()))
        .ok_or_else(|| format!("error: sharp.lock pins no {name} here."))?;

    let shared = programs_folder(&cache);
    let folder = shared.join(&archive.sha256);
    into_place(&shared, &archive.sha256, || {
        let bytes = match fetched.remove(&archive.url) {
            Some(bytes) => bytes,
            None => mago_conda::download(&archive.url)
                .map_err(|error| format!("error: {name} can't be downloaded: {error}"))?,
        };
        let got = lock::sha256(&bytes);
        if got != archive.sha256 {
            return Err(format!(
                "error: {} has the SHA-256 {got}, and sharp.lock pins {}.",
                archive.url, archive.sha256
            ));
        }
        tar::Archive::new(flate2::read::GzDecoder::new(bytes.as_slice()))
            .unpack(&folder)
            .map_err(|error| format!("error: {name} can't be unpacked: {error}."))?;
        println!("Installed {name}.");

        Ok(())
    })?;
    let bin = folder.join("bin");

    Ok(if bin.is_dir() { bin } else { folder })
}

/// What each setting of the project at `root` that reaches a server reaches, as the last build listed them.
pub fn reached(root: &Path) -> Result<BTreeMap<String, Server>, String> {
    Ok(read(root)?.into_iter().map(|(name, reached)| (name, reached.server)).collect())
}

/// Refuses to start a PostgreSQL of `programs` on rows another major version wrote.
fn check_rows(root: &Path, programs: &Path) -> Result<(), String> {
    let (Some(written), Some(held)) = (rows_of(&root.join(".data/postgresql"))?, major_of(programs)) else {
        return Ok(());
    };
    if written == held {
        return Ok(());
    }

    Err(format!(
        "error: this folder's rows are of PostgreSQL {written}, and sharp.lock pins {held}. Run `sharp database \
         upgrade`."
    ))
}

/// Removes the rows of `sharp test` that a PostgreSQL of another major version than the one in `programs` wrote, which
/// it can't read and which the next run makes anew.
fn end_older_rows_of_tests(root: &Path, programs: &Path) -> Result<(), String> {
    let data = root.join(".data/test/postgresql");
    let (Some(written), Some(held)) = (rows_of(&data)?, major_of(programs)) else {
        return Ok(());
    };
    if written == held {
        return Ok(());
    }

    std::fs::remove_dir_all(&data).map_err(|error| format!("error: {} can't be removed: {error}.", data.display()))
}

/// The major version of the PostgreSQL that wrote the rows in `data`, if it has any.
fn rows_of(data: &Path) -> Result<Option<String>, String> {
    let path = data.join("PG_VERSION");
    match std::fs::read_to_string(&path) {
        Ok(version) => Ok(Some(version.trim().to_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("error: {} can't be read: {error}.", path.display())),
    }
}

/// The major version of the PostgreSQL installed in `programs`, as its conda record names it.
fn major_of(programs: &Path) -> Option<String> {
    let records = std::fs::read_dir(programs.join("conda-meta")).ok()?;

    records.filter_map(Result::ok).find_map(|record| {
        let name = record.file_name().into_string().ok()?;
        // Not another package of its family, as `postgresql-client-<version>`.
        let version =
            name.strip_prefix("postgresql-").filter(|rest| rest.starts_with(|first: char| first.is_ascii_digit()))?;

        version.split_once('.').map(|(major, _)| major.to_owned())
    })
}

/// The server programs `sharp` pins, each with those that come with it.
const SERVERS_PINNED: [&str; 3] = ["postgresql", "mysql-server", "redis-server"];

/// A server `sharp.lock` pins, at a newer version than before.
pub struct Moved {
    pub server: &'static str,
    pub from: String,
    pub to: String,
    /// The newest version there is, when its major one is newer than `to`'s.
    pub newer: Option<String>,
}

/// Moves each server `sharp.lock` pins to the newest version of its major one, or to the newest there is when `major`.
/// The programs of `[conda-dependencies]` move to the newest their ranges take.
pub fn update_servers(root: &Path, major: bool) -> Result<Vec<Moved>, String> {
    let mut moved = Vec::new();
    let cache = cache()?.join("conda");
    let platform = project::this_platform();
    let extensions: BTreeSet<String> = created_extensions(root)?.iter().map(|name| package_of(name)).collect();
    pinned(root, |lock, constraints| {
        let mut changed = false;
        for server in SERVERS_PINNED {
            let Some(held) = lock.server(server, platform) else {
                continue;
            };
            let version =
                |programs: &[Program]| programs.iter().find(|program| program.name() == server).map(Program::version);
            let Some(from) = version(held) else {
                continue;
            };
            let with: Vec<String> = held
                .iter()
                .map(|program| program.name().to_owned())
                .filter(|name| extensions.contains(name) || name == "mysql-client")
                .collect();
            let repin = |limits: &[(String, String)]| {
                let mut fresh = lock.clone();
                fresh.servers.remove(server);
                fresh.pin_server(server, &with, limits, CHANNEL, &cache)?;

                Ok::<_, String>(fresh)
            };
            let newest = repin(constraints);
            let same = [constraints, &[(server.to_owned(), format!("{}.*", major_part(&from)))]].concat();
            let fresh = match (major, repin(&same)) {
                (false, Ok(fresh)) => fresh,
                (false, Err(_)) => {
                    newest?;

                    return Err(format!(
                        "[constraints] asks for a new major version of {server}. Run `sharp database upgrade`."
                    ));
                }
                (true, _) => newest.clone()?,
            };
            let to = fresh.server(server, platform).and_then(version).unwrap_or_else(|| from.clone());
            let newer = newest
                .ok()
                .and_then(|newest| newest.server(server, platform).and_then(version))
                .filter(|newest| major_part(newest) != major_part(&to));
            changed |= fresh != *lock;
            *lock = fresh;
            moved.push(Moved { server, from, to, newer });
        }
        if !major && lock.server("conda-dependencies", platform).is_some() {
            // The next run picks the newest its ranges take.
            lock.servers.remove("conda-dependencies");
            changed = true;
        }

        Ok(changed)
    })?;
    if !major {
        programs(root)?;
    }

    Ok(moved)
}

fn major_part(version: &str) -> &str {
    version.split_once('.').map_or(version, |(major, _)| major)
}

/// Moves the rows of the PostgreSQL in the project's folder into the version `sharp.lock` pins, when an older one
/// wrote them: the old one is dumped and the new one loads it. The old folder stays.
pub fn move_rows(root: &Path) -> Result<(), String> {
    let Some(written) = rows_of(&root.join(".data/postgresql"))? else {
        return Ok(());
    };
    let programs = postgresql(root)?;
    if major_of(&programs).is_none_or(|held| held == written) {
        return Ok(());
    }
    let cache = cache()?;
    let platform = project::this_platform();
    let specs: Vec<String> = std::iter::once(format!("postgresql {written}.*"))
        .chain(created_extensions(root)?.iter().map(|name| package_of(name)))
        .collect();
    let specs: Vec<&str> = specs.iter().map(String::as_str).collect();
    let picked = mago_conda::pick(CHANNEL, platform, &specs, &cache.join("conda"))
        .map_err(|error| format!("error: PostgreSQL {written} can't be found: {error}"))?;
    let old = install(&["postgresql"], &picked, platform, &cache)?;

    let failed = |error: std::io::Error| format!("error: the rows can't be moved: {error}");
    folder::end(root).map_err(failed)?;
    let password = folder::password_of(root).map_err(failed)?;
    let data = root.join(".data/postgresql");
    let kept = root.join(".data").join(format!("postgresql-{written}"));
    std::fs::rename(&data, &kept).map_err(failed)?;
    let from = Postgres::new(old, kept.clone(), password.clone());
    let to = Postgres::new(programs.clone(), data.clone(), password.clone());
    let dump = root.join(".data/upgrade.sql");
    let copied = from
        .start()
        .and_then(|old| to.start().map(|new| (old, new)))
        .and_then(|(old, new)| postgres::copy(&programs, old.port(), new.port(), &password, &dump));
    from.stop();
    to.stop();
    if let Err(error) = copied {
        // The old rows take their place again, so the project runs as before once the version is pinned back.
        std::fs::remove_dir_all(&data).map_err(failed)?;
        std::fs::rename(&kept, &data).map_err(failed)?;

        return Err(failed(error));
    }
    std::fs::remove_file(dump).map_err(failed)?;
    println!("Moved the rows from PostgreSQL {written}. The old folder is .data/postgresql-{written}.");

    Ok(())
}

/// The settings that reach a server's address, as the last build listed them.
fn read(root: &Path) -> Result<BTreeMap<String, Reached>, String> {
    let path = root.join(".sharp").join(SERVERS);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("error: {} can't be read: {error}. Run sharp build.", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(format!("error: {} can't be read: {error}.", path.display())),
    }
}

/// The folder PostgreSQL is installed in, with the program of each extension the project's migrations create that
/// PostgreSQL itself doesn't hold.
fn postgresql(root: &Path) -> Result<PathBuf, String> {
    let extensions = created_extensions(root)?;
    let holds = |programs: &Path, extension: &str| {
        programs.join("share/extension").join(format!("{extension}.control")).is_file()
    };
    let programs = installed(root, "postgresql", &[])?;
    let missing: Vec<&String> = extensions.iter().filter(|extension| !holds(&programs, extension)).collect();
    if missing.is_empty() {
        return Ok(programs);
    }
    let packages: Vec<String> = missing.iter().map(|extension| package_of(extension)).collect();
    let none = |extension: &str, reason: &str| {
        format!("error: a migration creates the extension {extension}, which conda-forge has no program for. {reason}")
    };
    let programs = installed(root, "postgresql", &packages)
        .map_err(|error| none(&missing.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", "), &error))?;
    if let Some(extension) = missing.iter().find(|extension| !holds(&programs, extension)) {
        return Err(none(extension, &format!("The package {} doesn't hold it.", package_of(extension))));
    }

    Ok(programs)
}

/// The conda package that holds the extension `extension`, where it is not one of PostgreSQL's own.
fn package_of(extension: &str) -> String {
    match extension {
        "vector" => "pgvector".to_owned(),
        other => other.to_owned(),
    }
}

/// The extensions the migrations of the project at `root` create.
fn created_extensions(root: &Path) -> Result<BTreeSet<String>, String> {
    let mut extensions = BTreeSet::new();
    for migration in migrations(root)? {
        let source = std::fs::read_to_string(&migration)
            .map_err(|error| format!("error: {} can't be read: {error}.", migration.display()))?;
        extensions.extend(extensions_in(&source));
    }

    Ok(extensions)
}

/// The migration files of the project at `root`, `app/Migrations/M<time>_<Name>.sharp`.
pub fn migrations(root: &Path) -> Result<Vec<PathBuf>, String> {
    let folder = root.join("app/Migrations");
    let failed = |error: std::io::Error| format!("error: {} can't be read: {error}.", folder.display());
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(error)),
    };
    let mut migrations = Vec::new();
    for entry in entries {
        let path = entry.map_err(failed)?.path();
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        let dated = name.strip_prefix('M').is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_digit()));
        if dated && name.ends_with(".sharp") {
            migrations.push(path);
        }
    }

    Ok(migrations)
}

/// The names each `CREATE EXTENSION` of `source` gives, in any case, quoted or not.
fn extensions_in(source: &str) -> Vec<String> {
    let lower = source.to_ascii_lowercase();
    let mut words =
        lower.split(|character: char| !(character.is_ascii_alphanumeric() || character == '_' || character == '-'));
    let mut words = std::iter::from_fn(move || words.find(|word| !word.is_empty()));
    let mut extensions = Vec::new();
    while let Some(word) = words.next() {
        if word != "create" || words.next() != Some("extension") {
            continue;
        }
        let mut name = words.next();
        if name == Some("if") {
            // `IF NOT EXISTS`
            name = words.nth(2);
        }
        extensions.extend(name.map(str::to_owned));
    }

    extensions
}

/// The folder the programs of the server `name` and of its `extensions` are installed in, at the versions `sharp.lock`
/// pins, which it does now when it pins none that fit. Every project that takes the same packages shares the folder.
pub fn installed(root: &Path, name: &str, extensions: &[String]) -> Result<PathBuf, String> {
    let names: Vec<&str> = std::iter::once(name).chain(extensions.iter().map(String::as_str)).collect();

    let pin = |lock: &mut Lock, constraints: &[(String, String)], cache: &Path| {
        lock.pin_server(name, extensions, constraints, CHANNEL, cache)
    };

    locked(root, name, &names, pin)
}

/// The folder the programs `names` are installed in, which `pin` pins in `sharp.lock` under `key`.
fn locked(
    root: &Path,
    key: &str,
    names: &[&str],
    pin: impl FnOnce(&mut Lock, &[(String, String)], &Path) -> Result<bool, String>,
) -> Result<PathBuf, String> {
    let cache = cache()?;
    let lock = pinned(root, |lock, constraints| pin(lock, constraints, &cache.join("conda")))?;
    let platform = project::this_platform();
    let programs = lock.server(key, platform).ok_or_else(|| format!("error: sharp.lock pins no {key} here."))?;

    install(names, programs, platform, &cache)
}

fn cache() -> Result<PathBuf, String> {
    mago_sharp_lean::cache_root(&crate::config::process_environment())
        .map_err(|error| format!("error: no cache: {error}."))
}

/// The `sharp.lock` of the project at `root` after `pin`, written when `pin` changed it. `pin` gets the versions
/// `[constraints]` limits.
fn pinned(
    root: &Path,
    pin: impl FnOnce(&mut Lock, &[(String, String)]) -> Result<bool, String>,
) -> Result<Lock, String> {
    let failed = |error: String| format!("error: {error}");
    let constraints =
        project::read_packages(root).map_err(failed)?.map(|packages| packages.constraints).unwrap_or_default();
    let shared = match mago_database::workspace::find(root).map_err(failed)? {
        Some(Scope::Member(workspace, _)) => workspace.root,
        _ => root.to_path_buf(),
    };
    let path = shared.join(project::LOCK);
    let mut lock = match std::fs::read_to_string(&path) {
        Ok(text) => Lock::parse(&text).map_err(failed)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Lock::new(Vec::new()),
        Err(error) => return Err(format!("error: {} can't be read: {error}.", path.display())),
    };
    if pin(&mut lock, &constraints).map_err(failed)? {
        let text = lock.text().map_err(failed)?;
        std::fs::write(&path, text).map_err(|error| format!("error: {} can't be written: {error}.", path.display()))?;
    }

    Ok(lock)
}

/// Where every project's programs are unpacked. As root a server's programs run as `nobody`, which can't enter root's
/// own home.
fn programs_folder(cache: &Path) -> PathBuf {
    if runs_as_root() { PathBuf::from("/var/cache/sharp/programs") } else { cache.join("programs") }
}

/// Fills the folder `name` of `shared` by `fill`, once: a whole one stays as it is.
fn into_place(shared: &Path, name: &str, fill: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let folder = shared.join(name);
    let written = |error: std::io::Error| format!("error: {} can't be written: {error}.", folder.display());
    std::fs::create_dir_all(shared).map_err(written)?;
    // Held while it installs, so two runs never write one folder at once.
    let lock = File::options().create(true).truncate(false).write(true).open(shared.join(format!("{name}.lock")));
    let lock = lock.map_err(written)?;
    lock.lock().map_err(written)?;
    // Written last, so an interrupted install is made again.
    let whole = shared.join(format!("{name}.installed"));
    if !whole.is_file() || !folder.is_dir() {
        if folder.is_dir() {
            std::fs::remove_dir_all(&folder).map_err(written)?;
        }
        fill()?;
        std::fs::write(whole, "").map_err(written)?;
    }
    unused::used(shared, name, SystemTime::now());

    Ok(())
}

fn install(names: &[&str], programs: &[Program], platform: &str, cache: &Path) -> Result<PathBuf, String> {
    let pinned = serde_json::to_vec(programs).map_err(|error| format!("error: {error}."))?;
    let hash: String = unit::source_hash(&pinned).iter().map(|byte| format!("{byte:02x}")).collect();
    let shared = programs_folder(cache);
    let folder = shared.join(&hash);
    into_place(&shared, &hash, || {
        // Into its own place, since a conda package writes the folder's path into its programs.
        mago_conda::install(programs, platform, &folder, &cache.join("conda"))
            .map_err(|error| format!("error: {} can't be installed: {error}", names.join(", ")))?;
        for program in programs.iter().filter(|program| names.contains(&program.name())) {
            println!("Installed {} {}.", program.name(), program.version());
        }

        Ok(())
    })?;

    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_extension_a_migration_creates_is_read_however_its_statement_is_written() {
        let source = r#"schema.sql("CREATE EXTENSION IF NOT EXISTS vector");
            schema.sql("create extension \"uuid-ossp\";");
            schema.sql("CREATE TABLE extension (id int)");"#;

        assert_eq!(extensions_in(source), ["vector", "uuid-ossp"]);
    }
}
