//! What `sharp run` and `sharp watch` supply before the app starts: a server for each address the code reads and nobody
//! gave. Its programs come from conda-forge, `sharp.lock` pins them, the folder's session runs it, and the variable
//! holds its address.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs::File;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use mago_analyzer::effects::Server;
use mago_conda::Program;
use mago_database::project;
use mago_database::project::Source;
use mago_database::workspace::Scope;
use mago_packages::lock;
use mago_packages::lock::Lock;
use mago_session::folder;
use mago_session::folder::Wanted;
use mago_session::mysql;
use mago_session::postgres;
use mago_session::postgres::APP;
use mago_session::unprivileged::closed_to_others;
use mago_session::unprivileged::runs_as_root;
use mago_sharp_bridge::unit;

use crate::commands::compile::SERVERS;
use crate::commands::services::Services;
use crate::commands::settings::Reached;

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
    let set = |name: &str| {
        std::env::var_os(name)
            .map(|value| value.to_string_lossy().into_owned())
            .or_else(|| given.iter().find(|(variable, _)| variable == name).map(|(_, value)| value.clone()))
    };
    if set("SHARP_ENV").as_deref() == Some("Production") || !root.join(project::FILE).is_file() {
        return Ok(Supplied::default());
    }
    let failed = |error: String| format!("error: {error}");
    let runs_on = project::read_runs_on(root, project::this_platform()).map_err(failed)?;
    let programs = programs(root)?;
    let services = Services::of(runs_on.services, programs.clone(), set);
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
    if !files.is_empty() {
        folder::prepare(root).map_err(|error| format!("error: {}/.data can't be written: {error}.", root.display()))?;
        for name in files {
            let path = root.join(".data").join(format!("{}.sqlite", name.to_ascii_lowercase()));
            supplied.variables.push((name, path.to_string_lossy().into_owned()));
        }
        supplied.databases = Some(Databases { owner: Vec::new(), servers: Vec::new() });
    }
    let databases = [(Server::Postgres, servers), (Server::MySql, mysql)];
    start_servers(root, databases, caches, &services, set, &mut supplied)?;

    Ok(supplied)
}

/// Starts the session of `root` for each server that `databases` reach, the Redis that `caches` reach and each of
/// `services`, and adds their variables to `supplied`. `set` reads a variable somebody gave.
fn start_servers(
    root: &Path,
    databases: [(Server, Vec<(String, Reached)>); 2],
    caches: Vec<String>,
    services: &Services,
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
        wanted.push(match server {
            Server::MySql => {
                let programs = installed(root, "mysql-server", &["mysql-client".to_owned()])?;

                Wanted { server: "mysql-server".to_owned(), programs, service: None }
            }
            _ => Wanted { server: "postgresql".to_owned(), programs: postgresql(root)?, service: None },
        });
    }
    if !caches.is_empty() {
        let programs = installed(root, "redis-server", &[])?;
        wanted.push(Wanted { server: "redis".to_owned(), programs, service: None });
    }
    wanted.extend(services.wanted());
    if wanted.is_empty() {
        return Ok(());
    }

    let executable =
        std::env::current_exe().map_err(|error| format!("error: sharp can't find its own path: {error}."))?;
    let connected = folder::connect(root, std::process::id(), &wanted, || {
        let mut session = Command::new(executable);
        session.arg("session").arg(root);
        folder::start(session, root)
    })
    .map_err(|error| format!("error: sharp can't start a server: {error}"))?;
    if connected.ports.len() != wanted.len() {
        return Err("error: the session of this folder gave no port.".to_owned());
    }
    let password = connected.password;
    let mut started = connected.ports.into_iter().zip(wanted);
    let mut brought = Databases { owner: Vec::new(), servers: Vec::new() };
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
    if !brought.servers.is_empty() {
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
    if whole.is_file() && folder.is_dir() {
        return Ok(());
    }
    if folder.is_dir() {
        std::fs::remove_dir_all(&folder).map_err(written)?;
    }
    fill()?;

    std::fs::write(whole, "").map_err(written)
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
