//! What `sharp run` and `sharp watch` supply before the app starts: a server for each address the code reads and nobody
//! gave. Its programs come from conda-forge, `sharp.lock` pins them, the folder's session runs it, and the variable
//! holds its address.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use mago_analyzer::effects::Server;
use mago_conda::Program;
use mago_database::project;
use mago_database::workspace::Scope;
use mago_packages::lock::Lock;
use mago_session::folder;
use mago_session::folder::Wanted;
use mago_sharp_bridge::unit;

use crate::commands::compile::SERVERS;

/// Where each server's programs come from.
const CHANNEL: &str = "https://conda.anaconda.org/conda-forge";

/// The variables the project at `root` needs a server for and nobody gave, each with the address of one that is
/// started when the app first connects. `given` holds the variables `.env` sets, over those of the shell. The error is
/// what `sharp` prints before it exits 1.
pub fn servers(root: &Path, given: &[(String, String)]) -> Result<Vec<(String, String)>, String> {
    let set = |name: &str| {
        std::env::var_os(name)
            .map(|value| value.to_string_lossy().into_owned())
            .or_else(|| given.iter().find(|(variable, _)| variable == name).map(|(_, value)| value.clone()))
    };
    if set("SHARP_ENV").as_deref() == Some("Production") || !root.join(project::FILE).is_file() {
        return Ok(Vec::new());
    }
    let unset: Vec<String> = read(root)?
        .into_iter()
        .filter(|(name, server)| *server == Server::Postgres && set(name).is_none())
        .map(|(name, _)| name)
        .collect();
    if unset.is_empty() {
        return Ok(Vec::new());
    }

    let programs = installed(root, "postgresql")?;
    let executable =
        std::env::current_exe().map_err(|error| format!("error: sharp can't find its own path: {error}."))?;
    let wanted = [Wanted { server: "postgresql".to_owned(), programs }];
    let connected = folder::connect(root, std::process::id(), &wanted, || {
        let mut session = Command::new(executable);
        session.arg("session").arg(root);
        folder::start(session, root)
    })
    .map_err(|error| format!("error: sharp can't start PostgreSQL: {error}"))?;
    let Some(port) = connected.ports.first() else {
        return Err("error: the session of this folder gave no port.".to_owned());
    };
    let address = format!("host=127.0.0.1;port={port};dbname=postgres;user=sharp;password={}", connected.password);

    Ok(unset.into_iter().map(|name| (name, address.clone())).collect())
}

/// The settings that reach a server's address, as the last build listed them.
fn read(root: &Path) -> Result<BTreeMap<String, Server>, String> {
    let path = root.join(".sharp").join(SERVERS);
    match std::fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("error: {} can't be read: {error}. Run sharp build.", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(error) => Err(format!("error: {} can't be read: {error}.", path.display())),
    }
}

/// The folder the programs of the server `name` are installed in, at the version `sharp.lock` pins, which it does now
/// when it pins none that fits. Every project that takes the same packages shares the folder.
fn installed(root: &Path, name: &str) -> Result<PathBuf, String> {
    let failed = |error: String| format!("error: {error}");
    let constraint = project::read_packages(root)
        .map_err(failed)?
        .and_then(|packages| packages.constraints.into_iter().find(|(limited, _)| limited == name))
        .map(|(_, range)| range);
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
    let cache = mago_sharp_lean::cache_root(&crate::config::process_environment())
        .map_err(|error| format!("error: no cache: {error}."))?;
    if lock.pin_server(name, constraint.as_deref(), CHANNEL, &cache.join("conda")).map_err(failed)? {
        let text = lock.text().map_err(failed)?;
        std::fs::write(&path, text).map_err(|error| format!("error: {} can't be written: {error}.", path.display()))?;
    }
    let platform = project::this_platform();
    let programs = lock.server(name, platform).ok_or_else(|| format!("error: sharp.lock pins no {name} here."))?;

    install(name, programs, platform, &cache)
}

fn install(name: &str, programs: &[Program], platform: &str, cache: &Path) -> Result<PathBuf, String> {
    let pinned = serde_json::to_vec(programs).map_err(|error| format!("error: {error}."))?;
    let hash: String = unit::source_hash(&pinned).iter().map(|byte| format!("{byte:02x}")).collect();
    let shared = cache.join("programs");
    let folder = shared.join(&hash);
    let written = |error: std::io::Error| format!("error: {} can't be written: {error}.", folder.display());
    std::fs::create_dir_all(&shared).map_err(written)?;
    // Held while it installs, so two runs never write one folder at once.
    let lock = File::options().create(true).truncate(false).write(true).open(shared.join(format!("{hash}.lock")));
    let lock = lock.map_err(written)?;
    lock.lock().map_err(written)?;
    // Written last, so an interrupted install is made again.
    let whole = shared.join(format!("{hash}.installed"));
    if whole.is_file() && folder.is_dir() {
        return Ok(folder);
    }
    if folder.is_dir() {
        std::fs::remove_dir_all(&folder).map_err(written)?;
    }
    // Into its own place, since a conda package writes the folder's path into its programs.
    mago_conda::install(programs, platform, &folder, &cache.join("conda"))
        .map_err(|error| format!("error: {name} can't be installed: {error}"))?;
    std::fs::write(whole, "").map_err(written)?;
    let version = programs.iter().find(|program| program.name() == name).map(Program::version);
    println!("Installed {name} {}.", version.unwrap_or_default());

    Ok(folder)
}
