//! `mago compile`: checks every PHP# file, the ones in `vendor/` too, and writes the `.sharpc` file the engine runs
//! for each accepted one.
//!
//! Every compiled file lives in one `.sharp` folder at the workspace root, at the real path of its source relative to
//! the root, with `.sharp` replaced by `.sharpc`. The folder mirrors the accepted sources exactly: a refused, removed
//! or renamed source loses its compiled file. It writes nothing outside that folder.
//!
//! It writes `autoload.php` in the `.sharp` folder too, which requires the project's Composer autoloader for a program,
//! spec section 27.
//!
//! A compile keeps a record of everything it read and wrote, and of what it printed, in the `.sharp` folder, and the
//! next compile checks it before any analysis: when every input and output is as it was, it prints the same outcome, a
//! failure's issues and errors included, exits as it did, and does nothing else. A compile whose law checker refused a file keeps none, since what the checker does depends on no input. A
//! project with an extension host enabled records each file and environment variable its hosts read, and a compile whose
//! recorded files and variables are all unchanged runs no hook. A host's hooks give the same answer from the same files,
//! variables and codebase.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;
use std::time::SystemTime;

use clap::ColorChoice;
use clap::Parser;
use rayon::iter::IntoParallelRefIterator;
use rayon::iter::ParallelIterator;
use serde::Deserialize;
use serde::Serialize;

use bytes::Bytes;
use mago_allocator::LocalArena;
use mago_analyzer::error::AnalysisError;
use mago_analyzer::external::ExternalAnalyzerError;
use mago_analyzer::external::ExternalAnalyzerHandle;
use mago_analyzer::plugin::PluginError;
use mago_analyzer::reach::TestHash;
use mago_codex::metadata::CodebaseMetadata;
use mago_composer::autoload::MAPS;
use mago_composer::autoload::vendor_folder;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::DatabaseReader;
use mago_database::ReadDatabase;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_database::loader::ListedFolder;
use mago_database::loader::ListedFolders;
use mago_database::loader::Listing;
use mago_database::loader::Manifests;
use mago_database::loader::STANDARD_LIBRARY_PACKAGE;
use mago_database::loader::Status;
use mago_database::loader::nearest_manifest;
use mago_database::loader::read_listed;
use mago_database::membership::CanonicalFolders;
use mago_engine::Engine;
use mago_extension::backstop;
use mago_extension::hosts::Reads;
use mago_extension_api::Value;
use mago_extension_api::WorkerError;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_hash::HashSetExt;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_objects::Batch;
use mago_objects::Kind;
use mago_objects::MappedFile;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::Operation;
use mago_objects::read_ref;
use mago_objects::write_ref;
use mago_orchestrator::Autoloader;
use mago_orchestrator::Orchestrator;
use mago_orchestrator::OrchestratorError;
use mago_orchestrator::service::incremental_analysis::Scans;
use mago_orchestrator::service::incremental_analysis::StoredAnalysis;
use mago_orchestrator::service::incremental_analysis::codex::CodexError;
use mago_orchestrator::service::incremental_analysis::codex::LIBRARY_CODEX;
use mago_orchestrator::service::incremental_analysis::codex::LibraryCodex;
use mago_orchestrator::service::incremental_analysis::compile::Compilation;
use mago_orchestrator::service::incremental_analysis::compile::Compiled;
use mago_orchestrator::service::incremental_analysis::compile::CompiledFiles;
use mago_orchestrator::service::incremental_analysis::compile::ExternAttributes;
use mago_orchestrator::service::incremental_analysis::compile::ExternEffects;
use mago_orchestrator::service::incremental_analysis::compile::Family;
use mago_orchestrator::service::incremental_analysis::compile::Folder;
use mago_orchestrator::service::incremental_analysis::compile::Listener;
use mago_orchestrator::service::incremental_analysis::compile::McpServer;
use mago_orchestrator::service::incremental_analysis::compile::RecordedModule;
use mago_orchestrator::service::phase::Phase;
use mago_prelude::Prelude;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_reporting::ReportingFormat;
use mago_reporting::ReportingTarget;
use mago_reporting::color::ColorChoice as ReportingColorChoice;
use mago_reporting::reporter::Reporter;
use mago_reporting::reporter::ReporterConfig;
use mago_server::Server;
use mago_server::server::reported_file;
use mago_sharp_bridge::unit;
use mago_sharp_lean::Lean;
use mago_sharp_lean::PACKAGE_FOLDER;
use mago_sharp_lean::PROOFS;
use mago_span::Position;
use mago_span::Span;
use mago_syntax::dialect::Dialect;
use mago_syntax::parser::parse_file_with_settings;
use mago_word::Word;

use crate::commands::analyze::analyze_the_whole_workspace_without_paths;
use crate::commands::analyze::decode_prelude;
use crate::commands::analyze::server_settings;
use crate::commands::args::reporting::default_reporting_format;
use crate::commands::extension_list;
use crate::commands::outcome::AnalyzedTests;
use crate::commands::outcome::BesideBuild;
use crate::commands::outcome::CommandOutcome;
use crate::commands::packages;
use crate::commands::project_shape;
use crate::commands::task;
use crate::commands::test_processes;
use crate::commands::test_store;
use crate::config::Configuration;
use crate::config::Environment;
use crate::config::extension::ExtensionHostConfiguration;
use crate::consts::BUILD_ID;
use crate::consts::VERSION;
use crate::error::Error;
use crate::extensions::host_code_folder;
use crate::extensions::host_reads;
use crate::extensions::host_source_files;
use crate::extensions::start_external_analyzer;
use crate::utils::create_orchestrator;
use crate::utils::rename_into;
use crate::utils::temp_file_in;
use crate::utils::write_by_rename;

/// The folder Composer installs packages into.
const VENDOR: &[u8] = b"vendor/";

/// The registry in the `.sharp` folder's generation, which the engine reads to run each PHP# listener, spec section 15.
/// Every compile of a project with a PHP# file writes it, listeners or none, so the engine can tell when it is out of
/// date.
const LISTENERS: &str = "registry.json";

/// The settings in the `.sharp` folder's generation that php-http serves the build with, the `[server]` table with each
/// default filled in. Every compile that publishes a generation writes it, one with nothing else to do included.
const SERVER_SETTINGS: &str = "server.json";

/// The script in the `.sharp` folder that requires the project's Composer autoloader, spec section 27, which a program
/// loads before it builds its class.
pub(crate) const AUTOLOAD: &str = "autoload.php";

/// The class map in the `.sharp` folder, which the PHP# package's `autoload.php` reads at its first class lookup: each
/// class the project's compiled files and the standard library run as, mapped to its `.sharp` source.
pub(crate) const CLASSES: &str = "classes.php";

/// The script in the `.sharp` folder that declares each global function an `[Export("name")]` method gives, spec
/// section 23, which the PHP# package's `autoload.php` requires as it loads.
pub(crate) const EXPORTS: &str = "exports.php";

/// The record of everything the last compile read and wrote, in the `.sharp` folder and in the hosts' folder, which the
/// next compile checks before any analysis: when every input and output is as it was, the compile has nothing to do. A
/// compile that was interrupted or had a file refused by the law checker leaves none, and so does one whose
/// output changed while it ran.
const INPUTS: &str = "inputs.bin";

/// What a record's file starts with, before the marker and the record. A change to what a [`Record`] holds changes it, so
/// a compile reads no record of another layout.
const INPUTS_START: &[u8; 16] = b"sharp inputs v3\n";

/// The record of what the last compile kept of each PHP# file it accepted, in the `.sharp` folder and in the hosts'
/// folder, as `CompiledFiles::encode` writes it, so the next compile keeps the compiled file of each file whose key
/// holds instead of lowering it again.
const COMPILED_FILES: &str = "compiled.bin";

/// The [`Built`] of the last whole build, in a [`sources_folder`].
const BUILT: &str = "built.bin";

/// The folder of the `.sharp` folder that holds one folder for each list of sources a command compiled, as
/// [`sources_folder`] names it.
const SOURCES: &str = "sources";

/// The ref, in a [`sources_folder`], that names the root tree of the last generation a compile of its sources published.
const GENERATION: &str = "generation";

/// The ref, in a [`sources_folder`], that names the tree of the last compile's analysis in the
/// project's [`ANALYSIS_OBJECTS`] store beside it, as `Server::persist` stores it under [`analysis_key`]: the codebase
/// part of each file, the reference graphs and each file's state, and beside them what the analysis with the extension
/// hosts after the compile holds apart from them, under the [`hosts_key`] of those hosts. A compile whose record holds
/// in all but its source files restores it and rechecks the files that changed since, as watch mode does, and the
/// hosts' analysis after it rechecks from the hosts' part. A compile into the hosts' folder whose record took the
/// marker of the `.sharp` folder's restores it too. Every other compile analyzes from scratch, and the compile with
/// nothing to do never reads it.
const ANALYSIS: &str = "analysis";

/// The project's content-addressed store of its analysis, in its `.sharp` folder beside the [`SOURCES`] whose
/// [`ANALYSIS`] refs name its trees, as Git keeps `.git/objects` beside `.git/refs`, so a copy of the project carries
/// both. The folder's
/// generations keep their own [`sharp::OBJECTS`] store, so a read of the analysis indexes and maps none of their
/// objects.
const ANALYSIS_OBJECTS: &str = "analysis-objects";

/// The analysis store in the `.sharp` folder `compiled_folder`.
pub(crate) fn objects(compiled_folder: &Path) -> Objects {
    Objects::at(compiled_folder.join(ANALYSIS_OBJECTS))
}

/// The folder in mago's cache that holds each project's hosts' folder, its store.
const HOSTS: &str = "hosts";

/// The file in [`HOSTS`] whose modification time is when [`clean_hosts`] last deleted the stores no command used.
const LAST_CLEAN: &str = "last-clean";

/// How long a store keeps its place after a command last used it, as Cargo's `gc.auto` keeps what it can recreate
/// locally for `max-src-age`, a month.
const KEPT_UNUSED: Duration = Duration::from_hours(30 * 24);

/// How often [`clean_hosts`] looks for stores no command used, as Cargo's `gc.auto.frequency`, once a day.
const CLEAN_EVERY: Duration = Duration::from_hours(24);

/// How old a store's modification time is before a use sets it to now, so a busy store costs one `stat` per command
/// and one write per hour.
const MARKED_EVERY: Duration = Duration::from_hours(1);

/// The file in a project's hosts' folder that names the project's root, which [`delete_stores_of_gone_projects`] reads.
const ROOT: &str = "root";

fn hex(hash: [u8; 16]) -> String {
    format!("{:032x}", u128::from_be_bytes(hash))
}

/// The folder of the `.sharp` folder `compiled_folder` that holds what a compile with `configuration` keeps for the
/// next one: its record, its [`ANALYSIS`] ref, its [`COMPILED_FILES`] and its hosts' run. It is named by the
/// [`configuration_hash`], as [`hosts_folder_of`] names a hosts' folder, so `sharp build`, which leaves the tests out,
/// and `sharp test`, which reads them, each keep their own, as Cargo keeps a fingerprint for each in one `target/`.
pub(crate) fn sources_folder(configuration: &Configuration, compiled_folder: &Path) -> PathBuf {
    compiled_folder.join(SOURCES).join(hex(configuration_hash(configuration)))
}

/// Whether a compile of the project at `workspace` left its record, so the next one may start from it.
pub(crate) fn was_compiled(workspace: &Path) -> bool {
    std::fs::read_dir(workspace.join(unit::COMPILED_FOLDER).join(SOURCES))
        .is_ok_and(|folders| folders.flatten().any(|folder| folder.path().join(INPUTS).exists()))
}

/// What the ref `name` of each [`sources_folder`] of `compiled_folder` names.
fn sources_refs(compiled_folder: &Path, name: &'static str) -> impl Iterator<Item = ObjectId> {
    std::fs::read_dir(compiled_folder.join(SOURCES))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(move |entry| read_ref(&entry.path().join(name)))
}

/// Deletes each [`sources_folder`] of `compiled_folder` that no command used in the [`KEPT_UNUSED`] before `now`, as
/// [`clean_hosts`] deletes a hosts' folder. One it can't delete stays for the next clean.
fn clean_sources(compiled_folder: &Path, now: SystemTime) {
    for store in unused_folders(&compiled_folder.join(SOURCES), now) {
        if let Err(error) = std::fs::remove_dir_all(&store) {
            tracing::debug!("The unused folder {} stays for the next clean: {error}.", store.display());
        }
    }
}

/// Each folder in `folder` that no command used in the [`KEPT_UNUSED`] before `now`, by its modification time, as
/// [`mark_used`] sets it.
fn unused_folders(folder: &Path, now: SystemTime) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().filter_map(move |entry| {
        let metadata = entry.metadata().ok()?;
        let unused = metadata.modified().is_ok_and(|used| now.duration_since(used).is_ok_and(|age| age > KEPT_UNUSED));

        (metadata.is_dir() && unused).then(|| entry.path())
    })
}

/// The hosts' folder of the project at `root` under `configuration`, in the cache of `configuration`'s environment,
/// marked used when it is there, as [`mark_used`] marks it, so [`clean_hosts`] keeps it. The folder is named by the
/// project's root and the [`configuration_hash`], so two configurations of one project keep a compile and a lock each,
/// and two runs of one configuration share both. It makes nothing: a writer makes the folder with
/// [`make_hosts_folder`], so a run that only reads leaves none behind.
///
/// # Errors
///
/// Returns the error of finding mago's cache.
pub(crate) fn hosts_folder_of(configuration: &Configuration, root: &Path) -> Result<PathBuf, Error> {
    let key = [root.as_os_str().as_encoded_bytes(), &configuration_hash(configuration)].concat();
    let project = hex(unit::source_hash(&key));
    let folder = mago_sharp_lean::cache_root(&configuration.environment)
        .map_err(|error| OrchestratorError::General(error.to_string()))?
        .join(HOSTS)
        .join(project);
    if folder.is_dir() {
        mark_used(&folder, SystemTime::now());
    }

    Ok(folder)
}

/// Makes `folder`, the hosts' folder of the project at `root`, when it isn't there, naming `root` in its [`ROOT`] file,
/// after [`delete_stores_of_gone_projects`] deletes the folders in its parent whose project is gone, as pnpm's store
/// prune deletes what no project links. The two writers of a store call it before their first write, the hosts'
/// compile's lock and [`store_analysis`], so a project's first compile, which costs seconds already, pays for it, and
/// no edit's compile does. A folder the cache can't take fails the write that follows, which says so, and a root that
/// isn't UTF-8 goes unnamed, so the age clean alone deletes its folder.
fn make_hosts_folder(folder: &Path, root: &Path) {
    if folder.is_dir() {
        return;
    }
    if let Some(hosts) = folder.parent() {
        delete_stores_of_gone_projects(hosts);
    }
    if let Err(error) = std::fs::create_dir_all(folder).and_then(|()| {
        root.to_str()
            .map_or(Ok(()), |root| write_by_rename(&folder.join(ROOT), root.as_bytes()).map_err(std::io::Error::other))
    }) {
        tracing::debug!("The hosts' folder {} names no project: {error}.", folder.display());
    }
}

/// Deletes each project's hosts' folder in `hosts` whose [`ROOT`] file names a folder that is gone, as a deleted
/// temporary project or a moved checkout leaves it: no compile can read it again. A folder that names no root, as each
/// one 0.8.107 wrote, is left to [`clean_hosts`], and one it can't delete stays for the next try.
fn delete_stores_of_gone_projects(hosts: &Path) {
    let Ok(entries) = std::fs::read_dir(hosts) else {
        return;
    };
    for entry in entries.flatten() {
        let store = entry.path();
        let Ok(root) = std::fs::read_to_string(store.join(ROOT)) else {
            continue;
        };
        if matches!(Path::new(&root).try_exists(), Ok(false))
            && let Err(error) = std::fs::remove_dir_all(&store)
        {
            tracing::debug!("The hosts' folder {} of the gone project {root} stays: {error}.", store.display());
        }
    }
}

/// Sets the modification time of `store`, a project's hosts' folder, to `now` when it is more than [`MARKED_EVERY`]
/// older, which is the store's last use to [`clean_hosts`]. A store that isn't there yet, or one whose time can't be
/// set, stays as it is: the first compile writes the one, and the other is only deleted sooner.
fn mark_used(store: &Path, now: SystemTime) {
    let Ok(modified) = std::fs::metadata(store).and_then(|metadata| metadata.modified()) else {
        return;
    };
    if now.duration_since(modified).is_ok_and(|age| age > MARKED_EVERY)
        && let Err(error) = std::fs::File::open(store).and_then(|folder| folder.set_modified(now))
    {
        tracing::debug!("The hosts' folder {} keeps its time: {error}.", store.display());
    }
}

/// Deletes each project's hosts' folder in mago's cache of `environment` that no command used in the [`KEPT_UNUSED`]
/// before `now`, by its modification time, as [`mark_used`] sets it, once per [`CLEAN_EVERY`], which [`LAST_CLEAN`]
/// records, as Cargo's `gc.auto` cleans its cache. A project compiled again after its folder is gone builds it again,
/// as a first compile does. A folder it can't delete stays for the next clean, and no error fails the command.
pub(crate) fn clean_hosts(environment: &Environment, now: SystemTime) {
    let Ok(cache) = mago_sharp_lean::cache_root(environment) else {
        return;
    };
    let hosts = cache.join(HOSTS);
    let last_clean = hosts.join(LAST_CLEAN);
    let cleaned = std::fs::metadata(&last_clean).and_then(|metadata| metadata.modified());
    if cleaned.is_ok_and(|cleaned| !now.duration_since(cleaned).is_ok_and(|age| age > CLEAN_EVERY)) {
        return;
    }
    if !hosts.is_dir() {
        return;
    }
    for store in unused_folders(&hosts, now) {
        if let Err(error) = std::fs::remove_dir_all(&store) {
            tracing::debug!("The unused hosts' folder {} stays for the next clean: {error}.", store.display());
        }
    }
    if let Err(error) = std::fs::File::create(&last_clean).and_then(|file| file.set_modified(now)) {
        tracing::debug!("The clean of {} isn't recorded: {error}.", hosts.display());
    }
}

/// The tree of the analysis the last compile that keeps into `folder`, a [`sources_folder`], stored, which the folder's
/// [`ANALYSIS`] ref names.
pub(crate) fn stored_analysis(folder: &Path) -> Option<ObjectId> {
    read_ref(&folder.join(ANALYSIS))
}

/// Stores the analysis `server` holds under `key`, with `marker`, the start of the compile `key` names, in the
/// [`ANALYSIS_OBJECTS`] store of the `.sharp` folder `compiled_folder`, makes the hosts' folder `hosts_folder` of the
/// project at `root` as [`make_hosts_folder`] makes it, points the [`ANALYSIS`] ref of `compiled_folder`
/// at its tree, unless `stored`, the tree the run read the ref names, is that tree, and then deletes
/// each object that ref doesn't reach, as `git gc` keeps what each ref reaches. Gives whether it stored one, which the
/// server leaves out when its analysis holds state no store keeps. A store mago's cache can't take never fails the
/// compile, as a build cache never fails a build: the compile warns once, naming the store's folder, and keeps no
/// analysis, so the next one analyzes from scratch.
///
/// # Errors
///
/// Returns the error of writing the ref.
fn store_analysis(
    server: &Server,
    configuration: &Configuration,
    hosts_folder: &Path,
    root: &Path,
    compiled_folder: &Path,
    marker: i64,
    stored: Option<ObjectId>,
) -> Result<bool, Error> {
    make_hosts_folder(hosts_folder, root);
    let sources_folder = sources_folder(configuration, compiled_folder);
    let key = analysis_key(configuration, marker);

    write_analysis(server, &sources_folder, compiled_folder, &key, marker, stored, || {
        sources_refs(compiled_folder, ANALYSIS).collect()
    })
}

/// Stores the analysis `server` holds under `key` in the store of `store_folder`, as [`store_analysis`] stores it, points
/// the [`ANALYSIS`] ref of `ref_folder` at it, and then deletes each object that none of `reached` reaches.
fn write_analysis(
    server: &Server,
    ref_folder: &Path,
    store_folder: &Path,
    key: &[u8],
    marker: i64,
    stored: Option<ObjectId>,
    reached: impl FnOnce() -> Vec<ObjectId>,
) -> Result<bool, Error> {
    let path = ref_folder.join(ANALYSIS);
    let objects = objects(store_folder);
    let root = match server.persist(key, marker, &objects) {
        Ok(root) => root,
        Err(error) => {
            tracing::warn!(
                "The analysis isn't kept, since mago's cache can't store it in {}: {error}",
                objects.folder().display()
            );
            return Ok(false);
        }
    };
    if stored != Some(root) {
        std::fs::create_dir_all(ref_folder).map_err(|error| store_error(error, IOAction::CreateFolder, ref_folder))?;
        write_ref(&path, root).map_err(|error| store_error(error, IOAction::WriteFile, &path))?;
    }
    if let Err(error) = objects.collect(&reached()) {
        tracing::warn!(
            "The analysis store in {} keeps objects no analysis reaches: {error}",
            objects.folder().display()
        );
    }

    Ok(true)
}

/// The file in the `.sharp` folder whose lock the engine holds while it runs `sharp.compile_command`, so a project
/// compiles once at a time on demand, and in the hosts' folder whose lock [`compile_for_hosts`] takes the same way. The
/// compile keeps it, since a lock on a file it deleted would lock nothing.
const COMPILE_LOCK: &str = "compile.lock";

/// The file in the `.sharp` folder whose exclusive lock each run that writes the folder holds, from before it reads the
/// folder's record to after it deletes what it did not write, so two runs of one tree take turns on it. It is not
/// [`COMPILE_LOCK`], which the engine holds while the compile it runs takes this one. The compile keeps it.
pub(crate) const WRITE_LOCK: &str = "write.lock";

/// What this process holds of each hosts' folder it compiled into.
static HOSTS_FOLDERS: Mutex<BTreeMap<PathBuf, HeldFolder>> = Mutex::new(BTreeMap::new());

/// A hosts' folder as this process last held it.
struct HeldFolder {
    /// The lock of the folder's [`COMPILE_LOCK`], shared while the process's hosts may read the folder, and none
    /// between a watch's analyses. A process holds one descriptor per folder, since two descriptors of one process
    /// lock each other out.
    lock: Option<std::fs::File>,
    /// The hash of the folder's [`INPUTS`] when the process last held the folder, or none when the folder kept no
    /// record.
    record: Option<[u8; 16]>,
}

/// A hosts' folder as [`HostsCompile::lock`] locked it for a run: the lock of its [`COMPILE_LOCK`], what the process
/// held of the folder before, whether the lock is exclusive, whether the folder needs the compile, and its [`INPUTS`]
/// as the run read it, once, with the hash of its bytes, or none when the folder keeps no record.
struct Locked {
    lock: std::fs::File,
    held: Option<HeldFolder>,
    exclusive: bool,
    stale: bool,
    record: Option<Record>,
    recorded: Option<[u8; 16]>,
}

/// A folder's [`INPUTS`] as the run read it, once: the record it holds, the hash of its bytes, or none when no record
/// the compile reads is there, and the status its file had then, so a later step of the run reads it again only when
/// that status changed, as another run's compile changes it.
struct RecordFile {
    path: PathBuf,
    status: Option<Status>,
    hash: Option<[u8; 16]>,
    record: Option<Record>,
}

impl RecordFile {
    /// The record at `path`.
    fn read(path: PathBuf) -> Self {
        Self::read_beside(path, |_| ()).0
    }

    /// The record at `path`, and what `walk` gives for its [`Self::listed_folders`], which are decoded first, so the walk
    /// of the project goes on beside the decode of the rest.
    fn read_beside<T>(path: PathBuf, walk: impl FnOnce(&ListedFolders) -> T + Send) -> (Self, T)
    where
        T: Send,
    {
        let status = Self::status(&path);
        let bytes = std::fs::read(&path).ok();
        let folders = bytes.as_deref().and_then(Record::decode_folders);
        let (marker, mut folders, rest) = folders.unwrap_or_default();
        let unsettled: ListedFolders = folders.extract_if(.., |_, folder| !is_settled(folder, marker)).collect();
        let ((hash, rest), walked) =
            rayon::join(|| (bytes.as_deref().map(unit::source_hash), Record::decode_rest(rest)), || walk(&folders));
        folders.extend(unsettled);

        let record = rest.map(|record| record.with_folders(folders));

        (Self { status, hash, record, path }, walked)
    }

    /// The status of the file at `path` now, or none when no file is there.
    fn status(path: &Path) -> Option<Status> {
        std::fs::metadata(path).ok().map(|metadata| Status::of(&metadata))
    }

    /// Reads the file again when its status changed since the run read it. Returns whether its bytes changed.
    fn read_again(&mut self) -> bool {
        let status = Self::status(&self.path);
        if status == self.status {
            return false;
        }
        let again = Self::read(self.path.clone());
        let changed = again.hash != self.hash;
        *self = again;

        changed
    }

    /// The folders the record holds that [`is_settled`] says the next walk may keep.
    fn listed_folders(&self) -> ListedFolders {
        let Some(record) = &self.record else {
            return ListedFolders::new();
        };
        let mut folders = record.folders.clone();
        folders.retain(|_, folder| is_settled(folder, record.marker));

        folders
    }
}

/// Command that compiles every PHP# file into the `.sharp` folder.
#[derive(Parser, Debug, Default)]
#[command(name = "compile")]
pub struct CompileCommand {}

impl CompileCommand {
    /// Checks every PHP# file the analyzer loads, writes the compiled file of each accepted one, and deletes every
    /// other file in the `.sharp` folder.
    ///
    /// Fails when a file is refused, a plain PHP file whose class doesn't satisfy a PHP# type it extends or implements
    /// included, when a source is a link to a file outside the workspace, when a package in `vendor/` holds a `.sharp`
    /// folder of its own, or when a PHP file someone wrote sits where a source's PHP file goes. Every accepted file is
    /// written either way.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        compile(&configuration, color_choice)
    }
}

/// The environment variable that names the project root to a worker of an extension host, which the engine reads.
const HOST_ROOT: &str = "SHARP_ROOT";

/// The environment variable that names to a worker of an extension host the folder its engine reads the project's
/// compiled files from.
const HOST_COMPILED: &str = "SHARP_COMPILED";

/// The checker's report of the files a compile refused, in the hosts' folder and in each build generation whose compile
/// refused a file, which the engine reads for a request's refusal of such a file.
const REPORT: &str = "report.json";

/// Compiles every PHP# file of the project for its extension hosts, so a host loads the project's own classes as on
/// plain PHP, on a fresh or read-only tree and after any change. Returns the project's hosts, each enabled one given
/// the folder through [`HOST_ROOT`] and [`HOST_COMPILED`], which every command starts its hosts from, and what changed
/// in the folder's tree since this process last held it, whichever run changed it, so a watch starts again the workers
/// that loaded a class that changed. The folder is the
/// project's in mago's cache, outside the project, and only the hosts' engine reads it, so the project's `.sharp`
/// folder holds only what `mago compile` accepted.
///
/// The compile runs without the hosts and lowers every file that lowers, whatever the analysis says of it: a host sees
/// the project as it is, as a Roslyn analyzer gets the compilation with its errors and `tsc` emits despite type errors.
/// A file that does not lower is in the folder's [`REPORT`], so a worker that loads it gets the checker's errors.
/// It runs only when a file is missing from the folder or out of date, and silences its own thread's log: the run with
/// the hosts that follows reports the project's errors.
///
/// Runs that start together take turns on the folder's [`COMPILE_LOCK`], as requests take turns on the engine's: a run
/// checks the folder under the shared lock, and one that finds it stale compiles under the exclusive lock, which it
/// takes once no other run's hosts read the folder. A run that waited for another's compile checks again and reuses
/// its tree. The process then holds the shared lock while its hosts read the folder, so no other run rewrites it under
/// them, until it exits or [`release_hosts_folders`] lets it go. The kernel frees the lock of a run that dies.
///
/// # Errors
///
/// Returns the error that stops the compile.
pub(crate) fn compile_for_hosts(
    configuration: &Configuration,
) -> Result<(BTreeMap<String, ExtensionHostConfiguration>, bool), Error> {
    let hosts = HostsCompile::new(configuration)?;
    let compiled = if hosts.enabled {
        let phase = Phase::start("hosts");
        let compiled = silenced(|| hosts.compile_whole())?;
        phase.end();
        compiled
    } else {
        false
    };

    Ok((hosts.extension_hosts, compiled))
}

/// The project's extension hosts, each enabled one given the folder [`compile_for_hosts`] compiles into, for a run whose
/// own compile of that folder is current, as the compile of a `build` that reaches its lint is.
///
/// # Errors
///
/// Returns the error of reading the project's folders.
pub(crate) fn hosts_of_current_compile(
    configuration: &Configuration,
) -> Result<BTreeMap<String, ExtensionHostConfiguration>, Error> {
    Ok(HostsCompile::new(configuration)?.extension_hosts)
}

/// Runs `compile` with its own thread's log silenced, as the hosts' compile runs: the run with the hosts that follows
/// reports the project's errors.
fn silenced<T>(compile: impl FnOnce() -> T) -> T {
    let outer = tracing::dispatcher::get_default(Clone::clone);
    let previous = HOSTS_LOG.with(|log| log.replace(Some(outer)));
    let result = tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), compile);
    HOSTS_LOG.with(|log| log.replace(previous));

    result
}

thread_local! {
    /// The log of the run whose hosts' compile [`silenced`] runs, which [`end_hosts_step`] logs its steps to.
    static HOSTS_LOG: std::cell::RefCell<Option<tracing::Dispatch>> = const { std::cell::RefCell::new(None) };
}

/// Ends `step`, a step of the hosts' compile, as "Phase hosts load took 0.12 s.", in the log of the run [`silenced`]
/// silenced, so each step's time shows beside the `hosts` phase it is part of.
fn end_hosts_step(step: Phase) {
    match HOSTS_LOG.with(|log| log.borrow().clone()) {
        Some(outer) => tracing::dispatcher::with_default(&outer, || step.end()),
        None => step.end(),
    }
}

/// Lets go of the lock of each hosts' folder this process holds, as its exit does.
#[cfg(test)]
pub(crate) fn release_hosts_folders() {
    for held in HOSTS_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner).values_mut() {
        held.lock = None;
    }
}

/// The compile of a project for its extension hosts, as [`compile_for_hosts`] runs it.
pub(crate) struct HostsCompile {
    /// The project's configuration with no extension host, which the compile runs under.
    configuration: Configuration,
    /// The project's hosts, each enabled one given the folder through [`HOST_ROOT`] and [`HOST_COMPILED`].
    extension_hosts: BTreeMap<String, ExtensionHostConfiguration>,
    /// Whether a host is enabled, without which there is nothing to compile.
    enabled: bool,
    /// The project's canonical root.
    root: PathBuf,
    /// The hosts' folder in mago's cache.
    folder: PathBuf,
}

/// The hash of the bytes of the [`INPUTS`] a run wrote last in a hosts' folder, or none when the run wrote none, so the
/// run reads it back only when another run wrote it since.
#[derive(Clone, Copy, Default)]
struct FolderHashes {
    record: Option<[u8; 16]>,
}

impl HostsCompile {
    /// The compile for the hosts of `configuration`'s project, which has compiled nothing yet.
    ///
    /// # Errors
    ///
    /// Returns the error of finding the project's root or mago's cache.
    pub(crate) fn new(configuration: &Configuration) -> Result<Self, Error> {
        let mut extension_hosts = configuration.extension_hosts.clone();
        let workspace = configuration.source.workspace.clone();
        if !extension_hosts.values().any(|host| host.enabled) {
            return Ok(Self {
                configuration: configuration.clone(),
                extension_hosts,
                enabled: false,
                root: workspace,
                folder: PathBuf::new(),
            });
        }

        let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.clone(), error))?;
        let folder = hosts_folder_of(configuration, &root)?;
        for host in extension_hosts.values_mut().filter(|host| host.enabled) {
            host.environment.insert(HOST_ROOT.to_owned(), root.to_string_lossy().into_owned());
            host.environment.insert(HOST_COMPILED.to_owned(), folder.to_string_lossy().into_owned());
        }
        let mut without_hosts = configuration.clone();
        without_hosts.extension_hosts.clear();

        Ok(Self { extension_hosts, ..Self::at(&without_hosts, &root, &folder) })
    }

    /// The compile of the project at `root` with `configuration`, which enables no host, into `folder`.
    fn at(configuration: &Configuration, root: &Path, folder: &Path) -> Self {
        Self {
            configuration: configuration.clone(),
            extension_hosts: BTreeMap::new(),
            enabled: true,
            root: root.to_path_buf(),
            folder: folder.to_path_buf(),
        }
    }

    /// The project's hosts, each enabled one given the folder through [`HOST_ROOT`] and [`HOST_COMPILED`].
    pub(crate) fn extension_hosts(&self) -> &BTreeMap<String, ExtensionHostConfiguration> {
        &self.extension_hosts
    }

    /// Compiles the whole project under the lock of the folder's [`COMPILE_LOCK`], as [`compile_for_hosts`] says, and
    /// keeps the shared lock in [`HOSTS_FOLDERS`]. A project with no PHP# file gives its hosts nothing to read, so it
    /// takes no lock. When `keeping`, as a watch's compile is, it keeps what the next compile starts from, its analysis
    /// included, which a folder that was current needs the analysis of the project for. Returns what changed in the
    /// folder's tree since this process last held it: the files this compile changed, or any, when its record differs
    /// from the one the process last held, as after another run's compile between a watch's analyses. A folder that
    /// keeps no record can't tell, so any file may have changed.
    fn compile_whole(&self) -> Result<bool, Error> {
        let orchestrator = whole_workspace(&self.configuration, ColorChoice::Never, false)?;
        let file = RecordFile::read(self.folder.join(INPUTS));
        let mut listing = orchestrator.list_database(&self.configuration.source.workspace, &file.listed_folders())?;
        let mut sources = source_files(&self.root, &listing, orchestrator.autoloader().as_deref());
        if !sources.keys().any(|name| is_project_sharp_name(name)) {
            return Ok(false);
        }

        let stamps = stamps_of(&self.configuration, &self.root);
        let mut verdicts = Verdicts::new();
        let Locked { lock, held, exclusive, stale, record, recorded } =
            self.lock(file, &mut listing, &mut sources, &orchestrator, &stamps, &mut verdicts)?;
        let (configuration, root) = (&self.configuration, &self.root);
        let (compiled, recorded) = if stale {
            let (compiled, written) =
                compile_into(configuration, root, self, &orchestrator, &listing, &sources, record, &stamps)?;
            (Some(compiled), written)
        } else {
            (None, recorded)
        };

        self.hold(lock, held, exclusive, compiled, recorded)
    }

    /// Takes the lock of the folder's [`COMPILE_LOCK`] for a compile of the whole project, as
    /// [`compile_for_hosts`] says: shared while the folder holds the compile of the project whose source files are
    /// `sources`, as [`source_files`] found them in `listing`, and else exclusive. `file` is the
    /// folder's record as the run read it, which the run reads again once it holds a lock only when its status changed.
    /// A run that waited for another's compile lists the project again with `orchestrator`, finds the sources again and
    /// checks the folder again, with new `verdicts`, since that compile wrote the folder's outputs. Each check stamps the
    /// inputs from the run's `stamps`. Gives the lock, with the record the run holds.
    ///
    /// # Errors
    ///
    /// Returns the error of taking the lock or of listing the project again.
    #[allow(clippy::too_many_arguments)]
    fn lock(
        &self,
        mut file: RecordFile,
        listing: &mut Listing,
        sources: &mut BTreeMap<String, Found>,
        orchestrator: &Orchestrator<'_>,
        stamps: &unit::Stamps,
        verdicts: &mut Verdicts,
    ) -> Result<Locked, Error> {
        let Self { configuration, root, folder, .. } = self;
        make_hosts_folder(folder, root);
        let path = folder.join(COMPILE_LOCK);
        let mut held = HOSTS_FOLDERS.lock().unwrap_or_else(PoisonError::into_inner).remove(folder);
        let lock = match held.as_mut().and_then(|held| held.lock.take()) {
            Some(lock) => lock,
            None => mago_database::lock::shared(&path)?,
        };
        file.read_again();
        let current =
            every_compiled_file_is_current(configuration, root, file.record.as_ref(), sources, verdicts, stamps);
        let mut reused = false;
        if !current {
            lock.unlock()
                .and_then(|()| lock.lock())
                .map_err(|error| DatabaseError::io(IOAction::WriteFile, &path, error))?;
            // Only a compile writes the record, under the exclusive lock, so a record that changed while this run waited
            // for the lock is another run's compile, whose tree this run checks again and reuses when it is current.
            if file.read_again() {
                *verdicts = Verdicts::new();
                *listing = orchestrator.list_database(&configuration.source.workspace, &file.listed_folders())?;
                *sources = source_files(root, listing, orchestrator.autoloader().as_deref());
                reused = every_compiled_file_is_current(
                    configuration,
                    root,
                    file.record.as_ref(),
                    sources,
                    verdicts,
                    stamps,
                );
            }
        }
        let RecordFile { record, hash: recorded, .. } = file;
        let record = record.filter(|record| record.build == BUILD_ID);

        Ok(Locked { lock, held, exclusive: !current, stale: !current && !reused, record, recorded })
    }

    /// Lets `lock`, the lock [`Self::lock`] took, go back to shared when it is `exclusive`, and keeps it in
    /// [`HOSTS_FOLDERS`] while the process's hosts read the folder, with `record`, the hash of the record the folder
    /// keeps, as the run read or wrote it. Returns what changed in the folder's tree since this process last held it,
    /// as `held` holds that: the files `compiled` names, when this run compiled and a file in the folder changed, or
    /// any, when the folder's record differs from the one the process held.
    ///
    /// # Errors
    ///
    /// Returns the error of taking the shared lock.
    fn hold(
        &self,
        lock: std::fs::File,
        held: Option<HeldFolder>,
        exclusive: bool,
        compiled: Option<bool>,
        record: Option<[u8; 16]>,
    ) -> Result<bool, Error> {
        let path = self.folder.join(COMPILE_LOCK);
        if exclusive {
            lock.unlock()
                .and_then(|()| lock.lock_shared())
                .map_err(|error| DatabaseError::io(IOAction::WriteFile, &path, error))?;
        }
        let last = held.map(|held| held.record);
        HOSTS_FOLDERS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.folder.clone(), HeldFolder { lock: Some(lock), record });

        Ok(compiled == Some(true) || last.is_some_and(|last| record.is_none() || last != record))
    }
}

/// Compiles the project at `root`, whose source files are `sources`, as [`source_files`] found them in `listing`, which
/// `orchestrator` listed, into `folder` for its extension hosts, as [`compile_for_hosts`] says, from
/// an analysis of its own, as [`write_hosts_folder`] writes it, each input stamped from the run's `stamps` and each
/// output checked through the run's `verdicts`. `last_record` is the folder's record as the run read it. Returns, when a
/// file in `folder` changed, the files whose compiled file changed, and what the compile leaves for the next one to
/// start from.
#[allow(clippy::too_many_arguments)]
fn compile_into(
    configuration: &Configuration,
    root: &Path,
    hosts: &HostsCompile,
    orchestrator: &Orchestrator<'_>,
    listing: &Listing,
    sources: &BTreeMap<String, Found>,
    last_record: Option<Record>,
    stamps: &unit::Stamps,
) -> Result<(bool, Option<[u8; 16]>), Error> {
    // A record that holds in all but the source files, written with the `.sharp` folder's marker, names the analysis the
    // compile of both folders left, which this compile restores and rechecks the changed files from, as the project's
    // own compile does.
    let compiled_folder = root.join(unit::COMPILED_FOLDER);
    let kept = sources_folder(configuration, &compiled_folder);
    let restored = last_record
        .as_ref()
        .filter(|record| the_analysis_is_current(record, configuration, root, stamps))
        .and_then(|_| Some((stored_analysis(&kept)?, stored_marker(&kept)?)));
    let analysis = restored.map(|(tree, marker)| (tree, analysis_key(configuration, marker)));
    let step = Phase::start("hosts load");
    let (database, _) = with_packages(
        orchestrator.load_listed(&configuration.source.workspace, listing)?.into_static(),
        prelude_files(),
    );
    end_hosts_step(step);
    let library = standard_library(root, &database).map_err(OrchestratorError::General)?;
    let codex = library_codex(root, &database).map_err(OrchestratorError::General)?;
    let mut server = Server::new(database.into_static(), decode_prelude, server_settings(orchestrator))
        .with_library(codex)
        .keeping_lowering_inputs();
    if let Some((tree, key)) = &analysis {
        let store = objects(&root.join(unit::COMPILED_FOLDER));
        server.restore(&store, *tree, key, None, &CanonicalFolders::default())?;
    }
    let step = Phase::start("hosts analysis");
    server.analyze_changed()?;
    end_hosts_step(step);
    stamps.load(server.database().files());
    let step = Phase::start("hosts write");
    let (_, changed, recorded) = write_hosts_folder(
        configuration,
        root,
        hosts,
        last_record,
        restored.map(|(_, marker)| marker),
        listing.folders(),
        sources,
        &mut server,
        &library,
        orchestrator.autoloader().as_deref(),
        stamps,
    )?;
    end_hosts_step(step);

    Ok((changed, recorded))
}

#[allow(clippy::too_many_arguments)]
fn write_hosts(
    configuration: &Configuration,
    root: &Path,
    folder: &Path,
    sources: &BTreeMap<String, Found>,
    server: &Server,
    library: &unit::Library,
    autoloader: Option<&Autoloader>,
    (compilations, compiled_files): Compiled<Result<Written, DatabaseError>>,
    hosts: Generation<'_>,
    hashes: &mut FolderHashes,
    outputs: &Outputs,
    mut stamped: Vec<Stamp>,
    inputs: &[unit::Input],
    mut record: Option<Record>,
    stamps: &unit::Stamps,
) -> Result<bool, Error> {
    let record_path = folder.join(INPUTS);
    let database = server.database();
    stamped.extend(served_stamps(stamps, database, autoloader)?);
    let generation = stamps.generation();
    let current = hosts.current.clone();

    let mut refused = IssueCollection::default();
    let mut accepted = HashSet::new();
    for (file_id, compilation) in compilations {
        let file = database.get_ref(&file_id)?;
        let Some(compiled) = in_hosts_generation(&generation, &current, root, sources, file)? else {
            continue;
        };
        match compilation {
            Compilation::Accepted(output) => {
                output?;
                accepted.insert(file_id);
            }
            Compilation::Kept => {
                hosts.keep(&compiled)?;
                accepted.insert(file_id);
            }
            Compilation::Refused(errors) => {
                refused.extend(errors);
            }
        }
    }
    if !inputs.is_empty() {
        let listeners = server.listeners();
        let externs = server.extern_attributes();
        let tabled = |file_id: &FileId| in_listener_table(&accepted, server.database(), file_id);
        let externs: Vec<&ExternAttributes> = externs.iter().filter(|line| tabled(&line.file_id)).collect();
        let families = server.families();
        let families: Vec<&Family> = families.iter().filter(|family| tabled(&family.file_id)).collect();
        let accepted: Vec<&Listener> = listeners.iter().filter(|listener| tabled(&listener.file_id)).collect();
        let servers = server.mcp_servers();
        let servers: Vec<&McpServer> = servers.iter().filter(|served| tabled(&served.file_id)).collect();
        let effects = server.extern_effects();
        let dispatcher = server.dispatcher_namespace();
        let modules = server.modules();
        let packages = package_folders(root);
        let bytes = listener_table(
            inputs,
            &accepted,
            dispatcher,
            &packages,
            &externs,
            &effects,
            &families,
            &servers,
            &modules,
            &compiled_files,
        );
        hosts.write(&current.join(LISTENERS), &bytes)?;
    }
    hosts.write(&current.join(REPORT), &refusal_report(database.read_only(), refused)?)?;
    hosts.write(&current.join(COMPILED_FILES), &compiled_files.encode(BUILD_ID, configuration_hash(configuration))?)?;
    hosts.record_inputs(compiled_files.inputs());
    let changed = hosts.changes();
    hosts.publish(compiled_files.every_file_inputs(), folder, BUILD_ID, library)?;
    let newest = unit::newest_generation(folder);
    if let Some(record) = record.as_mut()
        && let Ok(bytes) = std::fs::read(&newest)
    {
        record.output(&newest, unit::source_hash(&bytes));
    }

    let mut kept: BTreeSet<PathBuf> =
        [COMPILE_LOCK, WRITE_LOCK, INPUTS, ROOT, unit::GENERATIONS, sharp::OBJECTS, task::RECORDS]
            .into_iter()
            .map(|name| folder.join(name))
            .collect();
    kept.extend(record.as_ref().and_then(Record::marker_path));
    let deleted = if outputs.is_empty() {
        delete_all_but(folder, &kept, None, SystemTime::now())?
    } else {
        delete_outputs_but(root, folder, outputs, &kept)?
    };
    hashes.record = match record {
        Some(record) => {
            let listed = inputs.iter().map(|input| recorded(&input.path, Some(input)));
            record
                .write(&record_path, Outcome::default(), database, stamped.into_iter().chain(listed))?
                .map(|(hash, _)| hash)
        }
        None => None,
    };

    Ok(changed || deleted > 0)
}

/// The bytes of the [`COMPILED_FILES`] of the newest generation of the hosts' `folder`, or none when it holds none,
/// read from the generation's root tree alone, so the run keeps no map of the generation's files.
fn held_compiled_files(folder: &Path) -> Option<Vec<u8>> {
    let objects = Objects::at(folder.join(sharp::OBJECTS));
    let root = read_ref(&unit::newest_generation(folder))?;
    let (_, compiled_files) = objects.read_tree(root).ok()?.get(COMPILED_FILES.as_bytes())?;

    objects.read_blob(compiled_files).ok()
}

/// The compiled file of a file of the project at `root`, whose source files are `sources`, in the hosts' generation
/// `hosts`, as [`in_hosts_generation`] places it, or none when no file is there.
fn host_compiled<'a, 'objects: 'a>(
    hosts: &'a Generation<'objects>,
    generation: &'a Path,
    root: &'a Path,
    sources: &'a BTreeMap<String, Found>,
) -> impl Fn(&File) -> Result<Option<Vec<u8>>, DatabaseError> + Sync + 'a {
    move |file: &File| match in_hosts_generation(generation, &hosts.current, root, sources, file)? {
        Some(compiled) => read_in_generation(&hosts.current, &compiled),
        None => Ok(None),
    }
}

/// Writes the compiled file of a file of the project at `root`, whose source files are `sources`, into the hosts'
/// generation `hosts`, as [`in_hosts_generation`] places it.
fn host_writes<'a, 'objects: 'a>(
    hosts: &'a Generation<'objects>,
    generation: &'a Path,
    root: &'a Path,
    sources: &'a BTreeMap<String, Found>,
) -> impl Fn(&File, Vec<u8>) -> Result<Written, DatabaseError> + Sync + 'a {
    move |file: &File, bytes: Vec<u8>| {
        let bytes = with_code(file, bytes, root, &CodesAhead::default())?;
        if let Some(compiled) = in_hosts_generation(generation, &hosts.current, root, sources, file)? {
            hosts.write(&compiled, &bytes)?;
        }

        Ok(Written { hash: unit::source_hash(&bytes) })
    }
}

/// Where a generation of the hosts' folder whose ref is `hosts` holds the compiled file of `file`, a file of the
/// project at `root` whose source files are `sources`: where [`compiled_path_of`] puts it in `generation`, a generation
/// of the project's `.sharp` folder, under `hosts` instead, or none when `file` is a link outside `root`.
fn in_hosts_generation(
    generation: &Path,
    hosts: &Path,
    root: &Path,
    sources: &BTreeMap<String, Found>,
    file: &File,
) -> Result<Option<PathBuf>, DatabaseError> {
    Ok(compiled_path_of(generation, root, sources, file)?
        .and_then(|compiled| compiled.strip_prefix(generation).ok().map(|relative| hosts.join(relative))))
}

/// What the extension hosts of the project at `root` load as their workers start, as [`hosts_reach`] finds it: files of
/// the project's database, and the folder of each enabled host by its name, from the project's root and ending in `/`.
struct HostsReach {
    root: PathBuf,
    files: HashSet<FileId>,
    folders: BTreeMap<String, String>,
}

impl HostsReach {
    /// `error`, the hosts' failure to start, as the error of the class a host loaded from outside this reach when the
    /// engine refused that class's file, of `database`: the `CompileError` a host's file threw in that file, which the
    /// compile writes for the hosts only once they started. Any other error stays.
    fn refusing(&self, database: &ReadDatabase, error: PluginError) -> PluginError {
        let PluginError::External(external) = &error else {
            return error;
        };
        let ExternalAnalyzerError::Worker(WorkerError::Load { host, thrown: Some(thrown), .. }) = external.as_ref()
        else {
            return error;
        };
        let Some(folder) = self.folders.get(host).filter(|_| thrown.class == "CompileError") else {
            return error;
        };
        let refused = File::logical_name(&self.root, &thrown.file);
        let outside =
            database.files().find(|file| *file.name == *refused && is_lowered(file) && !self.files.contains(&file.id));
        let Some(outside) = outside else {
            return error;
        };
        let name = String::from_utf8_lossy(&outside.name);
        let stem = Path::new(name.as_ref()).file_stem().unwrap_or_default().to_string_lossy();
        let class = match &outside.folder_namespace {
            Some(FolderNamespace::Namespace(namespace)) => format!("{namespace}.{stem}"),
            _ => stem.into_owned(),
        };

        PluginError::External(Arc::new(ExternalAnalyzerError::Worker(WorkerError::Load {
            host: host.clone(),
            message: format!(
                "`{class}` isn't in extension host `{host}`'s folder `{folder}` or a package it names, so it isn't \
                 compiled for the check. A check reads the app and never runs it."
            ),
            thrown: Some(thrown.clone()),
        })))
    }
}

/// What the extension hosts of `hosts` load as their workers start among the files of the project's `database` at
/// `root`: each PHP# file of the folder that holds an enabled host's file, and of each package of the project's own that
/// those files name, whole, with the packages its `composer.json` requires. A check reads the app and never runs it, so
/// no other file of the project is one of them, and nothing walks from file to file. The standard library is none of
/// them: the hosts load it from the `.sharp` folder of its package, where PHP# compiled it.
fn hosts_reach(
    configuration: &Configuration,
    root: &Path,
    hosts: &HostsCompile,
    database: &Database<'_>,
) -> HostsReach {
    let parser = configuration.parser.to_settings();
    let files: Vec<Arc<File>> = database.files().filter(|file| is_lowered(file)).collect();
    let classes = NamespaceClasses::new(std::iter::empty::<(String, bool)>());
    let names = |file: &File| {
        let arena = LocalArena::new();
        let program = parse_file_with_settings(&arena, file, parser);
        let names = NameResolver::new(&arena).resolve_in(
            program,
            &classes,
            &ChangingMembers::default(),
            &ExternNamespaces::default(),
        );

        names.iter().map(|(_, _, name, _)| String::from_utf8_lossy(name).replace('\\', ".")).collect::<Vec<_>>()
    };

    let mut reach = HashSet::default();
    let mut folders = BTreeMap::new();
    let mut named = Vec::new();
    for (name, host) in hosts.extension_hosts.iter().filter(|(_, host)| host.enabled) {
        let path = host.host_file(name).file;
        let path = path.canonicalize().unwrap_or(path);
        let folder = path.parent().and_then(|folder| folder.strip_prefix(root).ok()).map(|folder| {
            let folder = folder.to_string_lossy();
            if folder.is_empty() { String::new() } else { format!("{folder}/") }
        });
        if let Some(folder) = folder {
            for file in files.iter().filter(|file| file.name.starts_with(folder.as_bytes())) {
                reach.insert(file.id);
                named.extend(names(file));
            }
            folders.insert(name.clone(), folder);
        }
        // A host's own file may be plain PHP, which names the classes it starts.
        if let Ok(contents) = std::fs::read(&path) {
            let name = Cow::Owned(File::logical_name(root, &path));
            named.extend(names(&File::new(name, FileType::Host, Some(path), contents.into())));
        }
    }

    // Each package the project installs, with the folders its files are named under: the one it is installed in, and
    // where a link there leads in the project.
    let mut manifests = Manifests::default();
    let installed: Vec<PathBuf> =
        nearest_manifest(root, &mut manifests).map_or_else(Vec::new, |manifest| manifest.package_folders().collect());
    let mut packages: Vec<_> = installed
        .into_iter()
        .filter_map(|folder| {
            let manifest =
                nearest_manifest(&folder, &mut manifests).filter(|manifest| manifest.path().starts_with(&folder))?;
            let named: Vec<String> = [Some(folder.clone()), folder.canonicalize().ok()]
                .into_iter()
                .flatten()
                .filter_map(|folder| Some(format!("{}/", folder.strip_prefix(root).ok()?.to_string_lossy())))
                .collect();

            Some((manifest, folder, named))
        })
        .collect();
    let mut required = BTreeSet::new();
    loop {
        let (taken, left): (Vec<_>, Vec<_>) = packages.into_iter().partition(|(manifest, ..)| {
            manifest.name().is_some_and(|name| required.contains(name))
                || manifest.namespaces().any(|namespace| {
                    named.iter().any(|name| {
                        name.strip_prefix(namespace).is_some_and(|rest| namespace.is_empty() || rest.starts_with('.'))
                    })
                })
        });
        packages = left;
        if taken.is_empty() {
            break;
        }
        for (_, folder, folders) in taken {
            reach.extend(
                files
                    .iter()
                    .filter(|file| folders.iter().any(|folder| file.name.starts_with(folder.as_bytes())))
                    .map(|file| file.id),
            );
            required.extend(required_packages(&folder));
        }
    }
    #[cfg(test)]
    HOSTS_REACHES.lock().unwrap_or_else(PoisonError::into_inner).push((
        root.to_path_buf(),
        files
            .iter()
            .filter(|file| reach.contains(&file.id))
            .map(|file| String::from_utf8_lossy(&file.name).into_owned())
            .collect(),
    ));

    HostsReach { root: root.to_path_buf(), files: reach, folders }
}

/// The name of each package the `composer.json` in `folder` requires.
fn required_packages(folder: &Path) -> Vec<String> {
    std::fs::read(folder.join("composer.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|manifest| Some(manifest.get("require")?.as_object()?.keys().cloned().collect()))
        .unwrap_or_default()
}

/// Lowers what the extension hosts of `hosts` load as their workers start, [`hosts_reach`], alone into their folder of
/// the project at `root`, whose source files are `sources` in the listed `folders`, against `library`, and writes the
/// folder's record. A file whose key the folder's last compile holds keeps its compiled file. They are lowered from the
/// analysis `server` holds, the one the compile of the whole project checks, which takes each lowering in place of
/// lowering its file again, [`Server::compile_ahead`]. No law and no type error refuses a file there, spec section 27.
/// The outputs `previous`, the record of the folder's last compile, names and this one no longer writes are deleted. A
/// `marker` names the analysis the compile restored, which the record keeps. Each input is stamped from the run's
/// `stamps`. Returns that reach, whether a file in the folder changed, and the hash of its record.
///
/// # Errors
///
/// Returns the error of analyzing those files or of writing a compiled file.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn write_hosts_folder(
    configuration: &Configuration,
    root: &Path,
    hosts: &HostsCompile,
    previous: Option<Record>,
    marker: Option<i64>,
    folders: &ListedFolders,
    sources: &BTreeMap<String, Found>,
    server: &mut Server,
    library: &unit::Library,
    autoloader: Option<&Autoloader>,
    stamps: &unit::Stamps,
) -> Result<(HostsReach, bool, Option<[u8; 16]>), Error> {
    let reach = hosts_reach(configuration, root, hosts, server.database());
    let folder = &hosts.folder;
    let last = CompiledFiles::decode(
        held_compiled_files(folder).as_deref().unwrap_or_default(),
        BUILD_ID,
        configuration_hash(configuration),
    );
    make_hosts_folder(folder, root);
    // The last compile's outputs, which this one deletes when it no longer writes them.
    let outputs = previous.map(|mut record| std::mem::take(&mut record.outputs)).unwrap_or_default();
    // A record the compile can't delete is in a folder it then fails to write its compiled files to.
    let _ = std::fs::remove_file(folder.join(INPUTS));
    let record =
        Record::start(configuration, root, sources, folders.clone(), folder, autoloader, stamps).map(|record| {
            match marker {
                Some(marker) => record.with_marker(marker),
                None => record,
            }
        });
    let objects = Objects::at(folder.join(sharp::OBJECTS));
    let generation_of_hosts = Generation::start(&objects, folder)?;
    let generation = stamps.generation();
    let stamped = Mutex::new(Vec::new());
    // A file whose errors the lowering does not survive is refused, whatever panic message its lowering printed, and the
    // compile of the whole project reports it.
    let printing = std::panic::take_hook();
    std::panic::set_hook(Box::new(|panic| tracing::debug!("{panic}")));
    let compilations = {
        // `last` is the record the generation starts from holds, read under the folder's lock this compile holds, so a
        // file the compile keeps needs no look into it.
        let (compiled, mut intact, write) = (
            host_compiled(&generation_of_hosts, &generation, root, sources),
            |_: &File| true,
            host_writes(&generation_of_hosts, &generation, root, sources),
        );
        server.compile_ahead(
            reach.files.clone(),
            Folder { last, compiled: &compiled, intact: &mut intact, write: &write, lowered: &|_, _| {} },
            |path| {
                let input = stamps.stamp(path)?;
                let stamp = recorded(path, input.as_ref());
                stamped.lock().unwrap_or_else(PoisonError::into_inner).push(stamp);

                Ok(input)
            },
            library,
        )
    };
    std::panic::set_hook(printing);
    let compilations = compilations?;
    #[cfg(test)]
    HOSTS_LOWERED.lock().unwrap_or_else(PoisonError::into_inner).push((
        root.to_path_buf(),
        compilations
            .0
            .iter()
            .filter(|(_, compilation)| matches!(compilation, Compilation::Accepted(_)))
            .filter_map(|(file_id, _)| server.database().get_ref(file_id).ok())
            .map(|file| String::from_utf8_lossy(&file.name).into_owned())
            .collect(),
    ));
    let inputs = listener_inputs(server.database(), |path| stamps.stamp(path))?;
    let mut hashes = FolderHashes::default();
    let changed = write_hosts(
        configuration,
        root,
        folder,
        sources,
        server,
        library,
        autoloader,
        compilations,
        generation_of_hosts,
        &mut hashes,
        &outputs,
        in_path_order(stamped),
        &inputs,
        record,
        stamps,
    )?;

    Ok((reach, changed, hashes.record))
}

/// The checker's report of `refused`, the issues of each file a compile refused, with the files of `database` they
/// point into, as a compiled folder's [`REPORT`] holds it.
///
/// # Errors
///
/// Returns the error of writing the report.
fn refusal_report(database: ReadDatabase, refused: IssueCollection) -> Result<Vec<u8>, Error> {
    let (target, report) = ReportingTarget::buffer();
    Reporter::new(
        database,
        ReporterConfig {
            target,
            format: ReportingFormat::Json,
            color_choice: ReportingColorChoice::Never,
            filter_fixable: false,
            sort: false,
            minimum_report_level: None,
            editor_url: None,
            tool_version: VERSION,
        },
    )
    .report(refused)?;

    Ok(report.lock().unwrap_or_else(PoisonError::into_inner).clone())
}

/// The project's database: every file the analyzer loads with the prelude, each `.sharp` file of a package as a file of
/// the project, which the compile checks too, and each of the standard library as a built-in file, which no analysis
/// scans, since the library's codex stands for it, [`library_codex`]. Also gives the IDs of the packaged files the
/// compile checks.
pub(crate) fn project_database(
    orchestrator: &Orchestrator<'_>,
    workspace: &Path,
) -> Result<(Database<'static>, HashSet<FileId>), Error> {
    Ok(with_packages(orchestrator.load_database(workspace, true, None, None)?.into_static(), prelude_files()))
}

/// The files of the prelude.
fn prelude_files() -> Database<'static> {
    Prelude::decode_database(mago_prelude::ENCODED).expect("Failed to decode embedded prelude")
}

/// The project's database, as [`project_database`] gives it, from `database`, every file the analyzer loads, and the
/// files of `prelude`.
fn with_packages(mut database: Database<'static>, prelude: Database<'static>) -> (Database<'static>, HashSet<FileId>) {
    database.merge_base(prelude);
    let packaged: Vec<File> = database
        .files()
        .filter(|file| file.file_type == FileType::Vendored && Dialect::of(file).is_sharp())
        .map(|file| {
            let mut copy = File::clone(&file);
            copy.file_type = if file.is_standard_library { FileType::Builtin } else { FileType::Host };
            copy.dev_packages = Arc::default();

            copy
        })
        .collect();
    let included: HashSet<FileId> =
        packaged.iter().filter(|file| file.file_type == FileType::Host).map(|file| file.id).collect();
    for file in packaged {
        database.add(file);
    }

    (database, included)
}

/// A fresh orchestrator of the whole workspace, as `mago analyze` makes one when no path is named, with Composer's
/// autoload maps read, which drawing progress bars when `use_progress_bars` is set. It starts no extension host.
///
/// # Errors
///
/// Returns the error of reading Composer's autoload maps.
pub(crate) fn whole_workspace(
    configuration: &Configuration,
    color_choice: ColorChoice,
    use_progress_bars: bool,
) -> Result<Orchestrator<'_>, Error> {
    let mut orchestrator = create_orchestrator(configuration, color_choice, use_progress_bars, false);
    analyze_the_whole_workspace_without_paths(&mut orchestrator);
    orchestrator.autoload_vendor(&configuration.source.workspace)?;

    Ok(orchestrator)
}

/// The stamp of each file of `database` that `autoloader`'s maps served the analysis, which the record keeps as an
/// input, as [`source_files`] leaves out every file the maps serve, each as the run's `stamps` give it.
///
/// # Errors
///
/// Returns the error of reading a file.
fn served_stamps(
    stamps: &unit::Stamps,
    database: &(impl DatabaseReader + Sync),
    autoloader: Option<&Autoloader>,
) -> Result<Vec<Stamp>, Error> {
    let Some(autoloader) = autoloader else {
        return Ok(Vec::new());
    };

    let served: Vec<_> = database
        .files()
        .filter(|file| !file.name.starts_with(VENDOR))
        .filter(|file| file.path.as_deref().is_some_and(|path| autoloader.serves(path)))
        .collect();

    // Stamped at once, and the first file in order that can't be read is the one named, as one after another.
    let stamped: Vec<Result<Stamp, Error>> =
        served.par_iter().map(|file| Ok(recorded(&file.name, stamps.stamp(&file.name)?.as_ref()))).collect();

    stamped.into_iter().collect()
}

/// The path of `file`, a file of the project at `root`: its own, or its name under `root`.
fn source_path(root: &Path, file: &File) -> PathBuf {
    file.path.clone().unwrap_or_else(|| root.join(String::from_utf8_lossy(&file.name).as_ref()))
}

/// Where the compiled file of `file`, a file of the project at `root`, lives in its `.sharp` folder, as
/// [`unit::compiled_path`] places it: at the real path the walk that found the file resolved, which `sources` holds,
/// and at the real path the disk resolves for a file the walk did not list.
///
/// # Errors
///
/// Returns the error of resolving the real path of a file the walk did not list.
fn compiled_path_of(
    generation: &Path,
    root: &Path,
    sources: &BTreeMap<String, Found>,
    file: &File,
) -> Result<Option<PathBuf>, DatabaseError> {
    let name = String::from_utf8_lossy(&file.name);
    match sources.get(name.as_ref()) {
        Some(Found(_, real)) => {
            Ok(unit::compiled_path_of_real(generation, root, &root.join(real.as_deref().unwrap_or(&name))))
        }
        None => unit::compiled_path(generation, root, &source_path(root, file)),
    }
}

/// Writes `bytes` to the file at `path`, unless it holds them already, so a compile that changes nothing in it leaves
/// it as it was. Returns whether it wrote.
///
/// # Errors
///
/// Returns the error of writing the file.
fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool, DatabaseError> {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return Ok(false);
    }
    write_by_rename(path, bytes)?;

    Ok(true)
}

/// Writes `bytes`, whose hash is `hash`, to `path` as [`write_if_changed`] does, but compares them with `held`, the hash
/// of the bytes the run knows the file holds, in place of reading it, when the run knows them. Returns whether it wrote.
///
/// # Errors
///
/// Returns the error of writing the file.
fn write_unless_held(path: &Path, bytes: &[u8], hash: [u8; 16], held: Option<[u8; 16]>) -> Result<bool, DatabaseError> {
    match held {
        Some(held) if held == hash => Ok(false),
        Some(_) => write_by_rename(path, bytes).map(|()| true),
        None => write_if_changed(path, bytes),
    }
}

/// The hash of the bytes of the file at `path`, an output of a compile of the project at `root`, as `outputs`, the
/// last compile's, record it, while [`is_unchanged`] finds the file is the one recorded with the run's `verdicts`, or
/// none.
fn recorded_hash(root: &Path, outputs: &Outputs, path: &Path, verdicts: &Verdicts) -> Option<[u8; 16]> {
    let output = outputs.get(&output_name(root, path));

    output.filter(|_| is_unchanged(path, output, verdicts)).map(|(_, hash)| *hash)
}

/// How much CPU time the engine may spend compiling one file's tree to code before it is interrupted.
const CODE_DEADLINE: Duration = Duration::from_secs(60);

/// The threads that compile each file's tree to code, apart from the threads that run an extension host's worker: a
/// thread runs one interpreter, so a compile on a worker's thread would stop its interpreter, and its worker with it.
/// There are as many as the run's `--threads`, which the thread that first compiles to code belongs to a pool of, as
/// every pool of mago runs the threads its run names.
fn code_pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();

    POOL.get_or_init(build_code_pool)
}

/// The pool [`code_pool`] keeps, with as many threads as the pool the caller runs in.
fn build_code_pool() -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(rayon::current_num_threads())
        .thread_name(|index| format!("mago-code-{index}"))
        .build()
        .unwrap_or_else(|error| panic!("the threads that compile to code could not start: {error}"))
}

/// Runs `job` on a thread of [`code_pool`] and returns its result, with the calling thread blocked until it ends. The
/// call takes no other work meanwhile: `ThreadPool::install` from a thread of another pool runs the jobs of that thread's
/// pool while it waits, so each file's compile stacked another file's on top of it until the thread's stack ended.
fn on_code_pool<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
    let (sender, receiver) = std::sync::mpsc::sync_channel(1);
    code_pool().spawn(move || {
        let _ = sender.send(std::panic::catch_unwind(std::panic::AssertUnwindSafe(job)));
    });

    match receiver.recv().expect("the code pool ends each job it takes with its result") {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

/// The engine that compiles each file's tree to the code the engine loads, which runs in an interpreter of each thread
/// of [`code_pool`], with no script and no setting.
fn code_engine() -> Result<&'static Engine, DatabaseError> {
    static ENGINE: OnceLock<Result<Engine, String>> = OnceLock::new();

    ENGINE
        .get_or_init(|| Engine::new(Vec::new(), Vec::new(), Vec::new()).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(|error| failed_to_compile(Path::new(""), error))
}

fn failed_to_compile(path: &Path, error: &str) -> DatabaseError {
    DatabaseError::IOError {
        action: IOAction::WriteFile,
        path: path.to_path_buf(),
        error: std::io::Error::other(format!("the engine could not compile it to code: {error}")),
    }
}

/// The compiled file `bytes` of `file`, with the tree [`unit::encode`] wrote in it compiled to the code the engine loads,
/// as the engine's `compile` gives it, or `bytes` as they are when they hold code already, as a compiled file the compile
/// kept does. The code names the file by its name in the project, so a project run from another folder runs as it is
/// there. A file `codes` compiled ahead takes its code from there.
///
/// # Errors
///
/// Returns the error of an engine that can't compile the tree.
fn with_code(file: &File, bytes: Vec<u8>, root: &Path, codes: &CodesAhead) -> Result<Vec<u8>, DatabaseError> {
    let Some(tree) = unit::tree(&bytes) else {
        return Ok(bytes);
    };
    let path = source_path(root, file);
    let code = match codes.take(file, &bytes) {
        Some(code) => code?,
        None => compile_code(&path, tree, &file.name)?,
    };

    unit::with_code(&bytes, &code).ok_or_else(|| failed_to_compile(&path, "its compiled file holds no tree"))
}

/// Whether the project at `root` is the standard library's own package, whose compile keeps the trees of its files.
fn is_standard_library_package(root: &Path) -> bool {
    std::fs::read(root.join("composer.json"))
        .ok()
        .and_then(|manifest| serde_json::from_slice::<serde_json::Value>(&manifest).ok())
        .is_some_and(|manifest| {
            manifest.get("name").and_then(serde_json::Value::as_str) == Some(STANDARD_LIBRARY_PACKAGE)
        })
}

/// The code the engine loads for the file called `name` in its project, whose tree is `tree`, and which is at `path`.
///
/// # Errors
///
/// Returns the error of an engine that can't compile the tree.
pub(crate) fn compile_code(path: &Path, tree: &[u8], name: &[u8]) -> Result<Vec<u8>, DatabaseError> {
    let (path, tree, name) = (path.to_path_buf(), tree.to_vec(), name.to_vec());

    on_code_pool(move || compile_code_here(&path, tree, name))
}

/// What [`compile_code`] gives, compiled on the calling thread, one of [`code_pool`].
fn compile_code_here(path: &Path, tree: Vec<u8>, name: Vec<u8>) -> Result<Vec<u8>, DatabaseError> {
    let arguments = [Value::String(tree), Value::String(name)];
    let code = code_engine()?
        .call("Mago\\Engine\\compile", &arguments, CODE_DEADLINE, backstop(CODE_DEADLINE), &mut |_| {
            Err("a compile asks nothing".to_owned())
        })
        .map_err(|error| failed_to_compile(path, &error.to_string()))?;
    let Value::String(code) = code else {
        return Err(failed_to_compile(path, "it gave no code"));
    };

    Ok(code)
}

/// The code of each file that is compiled to it while the inputs of its compiled file are worked out.
#[derive(Default)]
struct CodesAhead(Mutex<HashMap<FileId, CodeAhead>>);

struct CodeAhead {
    /// The compiled file whose tree is compiled.
    tree: Vec<u8>,
    code: mpsc::Receiver<Result<Vec<u8>, DatabaseError>>,
}

impl CodesAhead {
    /// Starts to compile the tree `bytes`, the compiled file of `file`, holds.
    fn start(&self, file: &File, bytes: Vec<u8>, root: &Path) {
        let (sender, code) = mpsc::sync_channel(1);
        let (path, tree, name) = (source_path(root, file), bytes.clone(), file.name.to_vec());
        code_pool().spawn(move || {
            let _ = sender.send(compile_code_here(&path, tree, name));
        });
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(file.id, CodeAhead { tree: bytes, code });
    }

    /// The code of the tree `bytes`, the compiled file of `file`, holds, when it is that [`Self::start`] took.
    fn take(&self, file: &File, bytes: &[u8]) -> Option<Result<Vec<u8>, DatabaseError>> {
        let CodeAhead { tree, code } = self.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&file.id)?;

        unit::have_one_tree(&tree, bytes).then(|| code.recv().ok())?
    }
}

impl Drop for CodesAhead {
    /// Waits for the code nothing took, as that of a file a law refused, so no thread compiles once the process ends.
    fn drop(&mut self) {
        for CodeAhead { code, .. } in self.0.get_mut().unwrap_or_else(PoisonError::into_inner).values() {
            let _ = code.recv();
        }
    }
}

/// What a compile did with the bytes of an accepted file's compiled file, as [`Generation::write`] wrote them.
#[derive(Debug)]
struct Written {
    /// The hash of the bytes, as the record keeps it.
    hash: [u8; 16],
}

/// An error at each file of `database` the compile took the hash of from its record and then couldn't read when it
/// needed the file's bytes, as one deleted while the compile ran.
fn read_errors(database: &impl DatabaseReader) -> IssueCollection {
    database
        .files()
        .filter_map(|file| {
            let error = file.read_error()?;
            let start = Span::new(file.id, Position::zero(), Position::zero());

            Some(
                Issue::error(format!("{} couldn't be read: {error}.", String::from_utf8_lossy(&file.name)))
                    .with_annotation(Annotation::primary(start)),
            )
        })
        .collect()
}

/// The generation of the `.sharp` folder a compile writes, as Git writes a commit: each file is a blob and each folder a
/// tree of the folder's [`sharp::OBJECTS`] store, all written through one batch, so a compile adds one pack and its
/// index whatever it changed. The root tree is published as a new [`unit::GENERATIONS`] ref once the pack is in place,
/// so a process that is running keeps reading the generation it started on. It is the newest generation with the
/// files the compile wrote again and the files it neither wrote nor kept changed, so it hashes only the blobs it
/// writes and writes only the trees of the folders those files are in, as Git's index writes a commit.
struct Generation<'objects> {
    /// The `.sharp` folder's store.
    objects: &'objects Objects,
    /// The batch every blob and tree of the generation is written through.
    batch: Batch<'objects>,
    /// The ref of the newest generation of the `.sharp` folder as the compile starts, which
    /// [`unit::newest_generation`] gives.
    current: PathBuf,
    /// The number of the newest generation as the compile started its read of the project, which the generation is
    /// published after.
    from: u64,
    /// The root tree of the newest generation, or none while it has none.
    root: Option<ObjectId>,
    /// The blob of each file of the newest generation, and its number in [`Generation::seen`], by the bytes of its path
    /// under it, with `/` separators.
    held: HashMap<Vec<u8>, (ObjectId, usize)>,
    /// The blob of each file of the last generation the compile's list of sources published that the newest generation
    /// doesn't hold, as [`Generation::add_own`] reads them.
    own: HashMap<Vec<u8>, ObjectId>,
    /// Whether the compile wrote or kept each file of the newest generation, by its number.
    seen: Vec<AtomicBool>,
    /// The blob of each file the compile wrote with other bytes than the newest generation's, by the bytes of its path
    /// under it, with `/` separators.
    changed: Mutex<BTreeMap<Vec<u8>, ObjectId>>,
    /// Every input the generation's compiled files name, each once by its path and whether a file reads it through its
    /// declarations, with the stamp the compile gave it, which [`Generation::publish`] lists in its
    /// [`unit::GENERATION_INPUTS`] file.
    inputs: Mutex<HashMap<(Vec<u8>, bool), unit::Input>>,
}

/// What a generation's [`unit::GENERATION_INPUTS`] names for every file: the inputs each one reads beside its own, the
/// checker build and the standard library.
struct EveryFile {
    inputs: Vec<unit::Input>,
    checker: [u8; 16],
    library: unit::Library,
}

/// The root of each analysis a compile ran and the names of the files it analyzed, which the tests of what an edit
/// analyzes compare.
#[cfg(test)]
static ANALYZED: Mutex<Vec<(PathBuf, BTreeSet<String>)>> = Mutex::new(Vec::new());

/// The root of each compile and the name of each file it lowered, once for each time, which the tests of what an edit
/// lowers count.
#[cfg(test)]
static LOWERINGS: Mutex<Vec<(PathBuf, Vec<String>)>> = Mutex::new(Vec::new());

#[cfg(test)]
fn record_analysis(root: &Path, server: &Server) {
    let database = server.database().read_only();
    let names = server
        .analyzed_files()
        .iter()
        .filter_map(|file_id| database.get_ref(file_id).ok())
        .map(|file| String::from_utf8_lossy(&file.name).into_owned())
        .collect();
    ANALYZED.lock().unwrap_or_else(PoisonError::into_inner).push((root.to_path_buf(), names));
}

#[cfg(test)]
fn record_lowerings(root: &Path, server: &Server) {
    let database = server.database().read_only();
    let names = server
        .work()
        .lowered
        .iter()
        .filter_map(|file_id| database.get_ref(file_id).ok())
        .map(|file| String::from_utf8_lossy(&file.name).into_owned())
        .collect();
    LOWERINGS.lock().unwrap_or_else(PoisonError::into_inner).push((root.to_path_buf(), names));
}

/// The root of each compile [`write_hosts_reach`] ran and the names of the files it lowered, which the tests of what an
/// edit lowers compare.
#[cfg(test)]
static HOSTS_LOWERED: Mutex<Vec<(PathBuf, BTreeSet<String>)>> = Mutex::new(Vec::new());

/// The root of each walk of [`hosts_reach`] and the names of the files it reached, which the tests of what the
/// hosts load compare.
#[cfg(test)]
static HOSTS_REACHES: Mutex<Vec<(PathBuf, BTreeSet<String>)>> = Mutex::new(Vec::new());

impl<'objects> Generation<'objects> {
    /// Starts a generation of the `.sharp` folder `compiled_folder`, whose store is `objects`, from the files of its
    /// newest generation.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the newest generation's trees, or of starting the batch.
    fn start(objects: &'objects Objects, compiled_folder: &Path) -> Result<Self, DatabaseError> {
        let current = unit::newest_generation(compiled_folder);
        let from = sharp::generation_number(&current);
        let root = read_ref(&current);
        let held = generation_files(objects, &current, root)?;
        let seen = held.iter().map(|_| AtomicBool::new(false)).collect();
        let batch = objects.batch().map_err(|error| store_error(error, IOAction::WriteFile, objects.folder()))?;

        let (changed, inputs) = (Mutex::default(), Mutex::default());

        Ok(Self { objects, batch, current, from, root, held, own: HashMap::default(), seen, changed, inputs })
    }

    /// Reads the last generation a compile of the sources of `sources_folder` published, which its [`GENERATION`] ref
    /// names, so a compile keeps a file a compile of another list of sources left out of the newest generation, as the
    /// tests are left out by `sharp build`. A tree the store can't give adds nothing, and the compile lowers those files.
    fn add_own(&mut self, sources_folder: &Path) {
        let path = sources_folder.join(GENERATION);
        let root = read_ref(&path).filter(|root| Some(*root) != self.root);
        let Ok(files) = generation_files(self.objects, &path, root) else {
            return;
        };
        let left_out = files.into_iter().filter(|(file, _)| !self.held.contains_key(file));
        self.own = left_out.map(|(file, (id, _))| (file, id)).collect();
    }

    /// The bytes of the file readers find at `path` under the newest generation, or else of the one
    /// [`Generation::add_own`] read for it, or none when neither holds it.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the newest generation's store.
    fn compiled(&self, path: &Path) -> Result<Option<Vec<u8>>, DatabaseError> {
        let newest = read_in_generation(&self.current, path)?;

        Ok(newest.or_else(|| self.objects.read_blob(*self.own.get(self.relative(path))?).ok()))
    }

    /// The bytes of the path under the newest generation of `path`, a file readers will find there.
    fn relative<'path>(&self, path: &'path Path) -> &'path [u8] {
        bytes_under(&self.current, path).unwrap_or(path.as_os_str().as_encoded_bytes())
    }

    /// Writes `bytes` as the file readers will find at `path`, under the newest generation: the newest generation's blob
    /// when it holds them, else a new blob. Returns whether it wrote one.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the blob.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<bool, DatabaseError> {
        let relative = self.relative(path);
        let id = ObjectId::of_blob(bytes);
        let held = self.held.get(relative);
        if let Some((_, number)) = held {
            self.seen[*number].store(true, Ordering::Relaxed);
        }
        let unchanged = held.is_some_and(|(held, _)| *held == id);
        if unchanged {
            self.changed.lock().unwrap_or_else(PoisonError::into_inner).remove(relative);
        } else {
            self.batch.write_blob(bytes).map_err(|error| store_error(error, IOAction::WriteFile, path))?;
            self.changed.lock().unwrap_or_else(PoisonError::into_inner).insert(relative.to_vec(), id);
        }

        Ok(!unchanged)
    }

    /// Keeps the compiled file at `path` under the newest generation, the newest generation's or else the one
    /// [`Generation::add_own`] read, in the generation, whose inputs the compile's record gives
    /// [`Generation::record_inputs`].
    ///
    /// # Errors
    ///
    /// Returns an error when neither holds a file at `path`.
    fn keep(&self, path: &Path) -> Result<(), DatabaseError> {
        let relative = self.relative(path);
        let Some((_, number)) = self.held.get(relative) else {
            if let Some(id) = self.own.get(relative) {
                self.changed.lock().unwrap_or_else(PoisonError::into_inner).insert(relative.to_vec(), *id);
                return Ok(());
            }
            return Err(DatabaseError::io(IOAction::ReadFile, path, std::io::ErrorKind::NotFound.into()));
        };
        self.seen[*number].store(true, Ordering::Relaxed);
        self.changed.lock().unwrap_or_else(PoisonError::into_inner).remove(relative);

        Ok(())
    }

    /// Keeps the inputs the newest generation's [`unit::GENERATION_INPUTS`] lists for its compiled files, and gives the
    /// inputs every file reads, with the checker and the library it names, or none when it lists none this build reads.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the newest generation's store.
    fn keep_inputs(&self) -> Result<Option<EveryFile>, DatabaseError> {
        let listed = read_in_generation(&self.current, &self.current.join(unit::GENERATION_INPUTS))?;
        let Some((header, mut inputs)) = listed.as_deref().and_then(unit::generation_header) else {
            return Ok(None);
        };
        let every_file = inputs.drain(..header.every_file_count as usize).collect();
        self.record_inputs(inputs);

        Ok(Some(EveryFile { inputs: every_file, checker: header.checker, library: header.library }))
    }

    /// Keeps every file of the newest generation in the generation, whatever the compile writes or keeps, as a compile
    /// of some of the files keeps the rest.
    fn keep_all(&self) {
        for (_, number) in self.held.values() {
            self.seen[*number].store(true, Ordering::Relaxed);
        }
    }

    /// Whether the generation differs from the newest one so far: the compile wrote a file with other bytes, or
    /// neither wrote nor kept one of the newest generation's files.
    fn changes(&self) -> bool {
        !self.changed.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
            || self.seen.iter().any(|seen| !seen.load(Ordering::Relaxed))
    }

    /// Lists `inputs` in the generation, each in place of the stamp the generation lists for its path and way of being
    /// read.
    fn record_inputs(&self, inputs: Vec<unit::Input>) {
        let mut listed = self.inputs.lock().unwrap_or_else(PoisonError::into_inner);
        for input in inputs {
            listed.insert((input.path.clone(), input.declarations_hash != [0; 16]), input);
        }
    }

    /// Writes the generation's [`unit::GENERATION_INPUTS`] file, which lists `every_file`, the inputs every compiled
    /// file reads beside its own, first, and publishes the generation as
    /// [`sharp::publish_generation`] publishes one, after which [`collect_generations`] deletes each generation and
    /// object of `compiled_folder` no process reads. Gives the inputs file's path and the hash of its bytes, which the record keeps as an output, so a
    /// compile with nothing else to do writes it again when it is gone. Gives none when another publish overtook the
    /// compile.
    ///
    /// # Errors
    ///
    /// Returns the error of writing a blob, a tree, the pack or the ref.
    fn publish(
        self,
        every_file: Vec<unit::Input>,
        compiled_folder: &Path,
        checker: [u8; 16],
        library: &unit::Library,
    ) -> Result<Option<(PathBuf, [u8; 16])>, DatabaseError> {
        let inputs = std::mem::take(&mut *self.inputs.lock().unwrap_or_else(PoisonError::into_inner));
        let listed = unit::generation_inputs(every_file, inputs.into_values().collect(), checker, library);
        let list = self.current.join(unit::GENERATION_INPUTS);
        self.write(&list, &listed)?;
        let Self { objects, batch, from, root, held, seen, changed, .. } = self;
        let gone = held.into_iter().filter(|(_, (_, number))| !seen[*number].load(Ordering::Relaxed));
        let changes = changed
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .into_iter()
            .map(|(path, id)| (path, Some(id)))
            .chain(gone.map(|(path, _)| (path, None)));
        let published = sharp::publish_generation(objects, batch, compiled_folder, from, root, changes)
            .map_err(|error| store_error(error, IOAction::ReadFile, objects.folder()))?;
        if published.is_none() {
            return Ok(None);
        }

        Ok(Some((list, unit::source_hash(&listed))))
    }
}

/// The error of an operation of the store: the file operation and the path its error names, or else, for a store's
/// object that doesn't decode, `action` on `path`.
fn store_error(error: std::io::Error, action: IOAction, path: &Path) -> DatabaseError {
    match mago_objects::operation_error(error) {
        Ok(failed) => {
            let action = match failed.operation {
                Operation::CreateFile => IOAction::CreateFile,
                Operation::ReadFile => IOAction::ReadFile,
                Operation::WriteFile => IOAction::WriteFile,
                Operation::RenameFile => IOAction::RenameFile,
                Operation::DeleteFile => IOAction::DeleteFile,
                Operation::OpenFolder => IOAction::OpenFolder,
                Operation::WalkFolder => IOAction::WalkFolder,
                Operation::CreateFolder => IOAction::CreateFolder,
                Operation::DeleteFolder => IOAction::DeleteFolder,
            };

            DatabaseError::io(action, &failed.path, failed.source)
        }
        Err(error) => DatabaseError::io(action, path, error),
    }
}

/// The blob of each file of the generation whose ref is `current` and whose root tree in `objects` is `root`, and its
/// number, by the bytes of its path under the generation, with `/` separators.
///
/// # Errors
///
/// Returns the error of reading the generation's trees.
fn generation_files(
    objects: &Objects,
    current: &Path,
    root: Option<ObjectId>,
) -> Result<HashMap<Vec<u8>, (ObjectId, usize)>, DatabaseError> {
    let mut held = HashMap::default();
    let mut trees: Vec<(Vec<u8>, ObjectId)> = root.map(|root| (Vec::new(), root)).into_iter().collect();
    while let Some((folder, tree)) = trees.pop() {
        let read = objects.read_tree(tree).map_err(|error| store_error(error, IOAction::ReadFile, current))?;
        for (name, kind, id) in read.iter() {
            let mut path = folder.clone();
            if !path.is_empty() {
                path.push(b'/');
            }
            path.extend_from_slice(name);
            match kind {
                Kind::Blob => {
                    let number = held.len();
                    held.insert(path, (id, number));
                }
                Kind::Tree => trees.push((path, id)),
            }
        }
    }

    Ok(held)
}

/// The bytes of the file at `path` under the generation whose ref is `generation`, as every reader of a generation
/// reads them, or none when it holds no such file.
///
/// # Errors
///
/// Returns the error of reading the generation's store.
fn read_in_generation(generation: &Path, path: &Path) -> Result<Option<Vec<u8>>, DatabaseError> {
    sharp::generation_file(generation, bytes_under(generation, path).map_or(path, path_of))
        .map_err(|error| DatabaseError::io(IOAction::ReadFile, path, error))
}

/// Whether the generation whose ref is `generation` holds the file at `path`, as [`read_in_generation`] finds it, with no
/// read of its bytes.
fn has_in_generation(generation: &Path, path: &Path) -> bool {
    sharp::generation_has_file(generation, bytes_under(generation, path).map_or(path, path_of)).unwrap_or(false)
}

/// The bytes of `path` after `folder` and the `/` that follows it, or none when `path` names no file under `folder`.
fn bytes_under<'path>(folder: &Path, path: &'path Path) -> Option<&'path [u8]> {
    path.as_os_str().as_encoded_bytes().strip_prefix(folder.as_os_str().as_encoded_bytes())?.strip_prefix(b"/")
}

/// The path whose bytes are `bytes`, a part of a path's bytes that starts and ends at its ends or beside a `/`.
fn path_of(bytes: &[u8]) -> &Path {
    // SAFETY: `bytes` is a part of a path's encoded bytes split only beside an ASCII `/`, where `OsStr` may be split.
    Path::new(unsafe { OsStr::from_encoded_bytes_unchecked(bytes) })
}

/// The bytes that open the folder of the generations' refs, wherever a `.sharp` folder is: `/.sharp/generations/`.
static GENERATIONS_FOLDER: LazyLock<Vec<u8>> =
    LazyLock::new(|| format!("/{}/{}/", unit::COMPILED_FOLDER, unit::GENERATIONS).into_bytes());

/// The ref of the generation of a `.sharp` folder that `path` names a file of, or none when it names no such file.
/// It finds the last [`GENERATIONS_FOLDER`] in the path's bytes, then the generation's name up to the next `/`, since a
/// compile asks it of each output it checks.
fn generation_of(path: &Path) -> Option<&Path> {
    let bytes = path.as_os_str().as_encoded_bytes();
    let folder = GENERATIONS_FOLDER.as_slice();
    let opens = (0..=bytes.len().checked_sub(folder.len())?)
        .rev()
        .find(|&at| bytes[at] == b'/' && bytes[at..].starts_with(folder))?;
    let name = opens + folder.len();
    let ends = name + bytes[name..].iter().position(|&byte| byte == b'/')?;

    (ends > name && ends + 1 < bytes.len()).then(|| path_of(&bytes[..ends]))
}

/// The file whose status stands for the output at `path`: the ref of the generation it is a file of, since a
/// generation's files never change while its ref is there, or else the file itself.
fn status_path(path: &Path) -> &Path {
    generation_of(path).unwrap_or(path)
}

/// The status of the file at `path`, or none when it can't be read.
pub(crate) fn status_of(path: &Path) -> Option<Status> {
    std::fs::metadata(path).ok().map(|metadata| Status::of(&metadata))
}

/// The bytes of the file at `path`, an output of a compile: read through its generation's ref when it is a file of one,
/// or else from the disk, or none when it can't be read.
fn read_output(path: &Path) -> Option<Vec<u8>> {
    match generation_of(path) {
        Some(generation) => read_in_generation(generation, path).ok().flatten(),
        None => std::fs::read(path).ok(),
    }
}

/// The bytes of the [`SERVER_SETTINGS`] file of `configuration`.
///
/// # Errors
///
/// Returns the error of serializing the settings.
fn server_json(configuration: &Configuration) -> Result<Vec<u8>, Error> {
    let mut bytes = serde_json::to_vec_pretty(&configuration.server)?;
    bytes.push(b'\n');

    Ok(bytes)
}

/// Publishes a generation whose [`SERVER_SETTINGS`] are `configuration`'s when the current generation of the `.sharp`
/// folder `compiled_folder` holds others, as a compile with nothing else to do finds after an edit of `[server]` alone:
/// every other file of the current generation is kept by its blob, with the inputs its [`unit::GENERATION_INPUTS`]
/// lists. A folder whose newest generation names no tree gets none, as a compile that refused its standard library
/// leaves.
///
/// # Errors
///
/// Returns the error of serializing the settings, of reading the current generation, or of publishing the new one.
///
/// Gives false when another publish overtook the compile, which started its read of the project on the generation
/// numbered `from`.
fn publish_server_settings(
    compiled_folder: &Path,
    configuration: &Configuration,
    folders: &ListedFolders,
    sources: &BTreeMap<String, Found>,
    from: u64,
) -> Result<bool, Error> {
    let current = unit::newest_generation(compiled_folder);
    let settings = server_json(configuration)?;
    let path = current.join(SERVER_SETTINGS);
    let scan_path = current.join(extension_list::SCAN);
    let last_scan = read_in_generation(&current, &scan_path)?;
    let extensions = extension_list::extensions_json(
        compiled_folder.parent().unwrap_or(compiled_folder),
        folders,
        &|name| sources.get(name).map(|Found(status, _)| *status),
        last_scan.as_deref(),
        BUILD_ID,
    )?;
    let list = current.join(extension_list::EXTENSIONS);
    if read_ref(&current).is_none()
        || (read_in_generation(&current, &path)?.as_deref() == Some(settings.as_slice())
            && read_in_generation(&current, &list)?.as_deref() == Some(extensions.json.as_slice()))
    {
        return Ok(true);
    }
    let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
    let generation = Generation { from, ..Generation::start(&objects, compiled_folder)? };
    generation.keep_all();
    let Some(every_file) = generation.keep_inputs()? else {
        return Ok(true);
    };
    generation.write(&path, &settings)?;
    generation.write(&list, &extensions.json)?;
    if !configuration.publishing {
        generation.write(&scan_path, &extensions.scan)?;
    }
    let published = generation.publish(every_file.inputs, compiled_folder, every_file.checker, &every_file.library)?;
    if published.is_some() {
        collect_generations(&objects, compiled_folder)?;
    }

    Ok(published.is_some())
}

/// Deletes each generation of the `.sharp` folder `compiled_folder` no process reads, then each object of its store,
/// `objects`, that no generation left reaches, as `git gc` deletes what no ref reaches. The generations left are the
/// newest one and each other one whose ref a process holds a shared lock on: one whose exclusive lock the compile gets
/// without waiting is no generation, and the compile holds that lock while it deletes the ref, so no process takes the
/// shared one meanwhile. A generation an earlier release wrote, which [`old_generations`] lists, goes by the same lock
/// check first, so a process still reading one keeps its files.
///
/// # Errors
///
/// Returns the error of reading the folder or a ref, of opening a ref or a lock file, or of deleting a file, a folder
/// or an object.
fn collect_generations(objects: &Objects, compiled_folder: &Path) -> Result<(), DatabaseError> {
    collect_old_generations(compiled_folder)?;
    let newest = unit::newest_generation(compiled_folder);
    let generations = compiled_folder.join(unit::GENERATIONS);
    let listed = match std::fs::read_dir(&generations) {
        Ok(listed) => listed.collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(DatabaseError::io(IOAction::OpenFolder, &generations, error)),
    };
    let mut roots: Vec<ObjectId> = read_ref(&newest).into_iter().collect();
    roots.extend(sources_refs(compiled_folder, GENERATION));
    for entry in listed {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, &generations, error))?;
        let path = entry.path();
        let is_ref =
            entry.file_type().map_err(|error| DatabaseError::io(IOAction::WalkFolder, &generations, error))?.is_file()
                && entry.file_name().to_str().is_some_and(|name| name.parse::<u64>().is_ok());
        if path == newest || !is_ref {
            continue;
        }
        let held = std::fs::File::open(&path).map_err(|error| DatabaseError::io(IOAction::ReadFile, &path, error))?;
        if held.try_lock().is_err() {
            roots.extend(read_ref(&path));
            continue;
        }
        std::fs::remove_file(&path).map_err(|error| DatabaseError::io(IOAction::DeleteFile, &path, error))?;
        drop(held);
    }
    objects.collect(&roots).map_err(|error| store_error(error, IOAction::DeleteFile, objects.folder()))?;

    Ok(())
}

/// The file each process reading a generation an earlier release wrote holds a shared lock on, in the generation's
/// folder.
const OLD_GENERATION_LOCK: &str = "generation.lock";

/// The folder an earlier release kept the trees of its generations in, of the `.sharp` folder.
const OLD_TREES: &str = "trees";

/// The first part of the name of each generation folder an earlier release wrote in the `.sharp` folder, a whole copy
/// of the compiled files.
const OLD_GENERATION_PREFIX: &str = "generation-";

/// Deletes each generation an earlier release wrote in the `.sharp` folder `compiled_folder`, which
/// [`old_generations`] lists, unless a process holds the shared lock of one of its [`OLD_GENERATION_LOCK`] files.
///
/// # Errors
///
/// Returns the error of reading a folder, of opening a lock file, or of deleting a file or a folder.
fn collect_old_generations(compiled_folder: &Path) -> Result<(), DatabaseError> {
    for path in old_generations(compiled_folder)? {
        let folders = if path == compiled_folder.join(OLD_TREES) {
            std::fs::read_dir(&path)
                .map_err(|error| DatabaseError::io(IOAction::OpenFolder, &path, error))?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|error| DatabaseError::io(IOAction::WalkFolder, &path, error))?
        } else {
            vec![path.clone()]
        };
        let mut locks = Vec::new();
        for folder in folders {
            let lock_path = folder.join(OLD_GENERATION_LOCK);
            match std::fs::File::open(&lock_path) {
                Ok(lock) => locks.push(lock),
                Err(error)
                    if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {}
                Err(error) => return Err(DatabaseError::io(IOAction::ReadFile, &lock_path, error)),
            }
        }
        if locks.iter().any(|lock| lock.try_lock().is_err()) {
            continue;
        }
        if path.is_symlink() {
            std::fs::remove_file(&path).map_err(|error| DatabaseError::io(IOAction::DeleteFile, &path, error))?;
        } else {
            std::fs::remove_dir_all(&path).map_err(|error| DatabaseError::io(IOAction::DeleteFolder, &path, error))?;
        }
        drop(locks);
    }

    Ok(())
}

/// Each generation an earlier release wrote in the `.sharp` folder `compiled_folder`: each generation folder, the
/// [`OLD_TREES`] folder, and each [`unit::GENERATIONS`] entry that links to a tree of it or is a folder of compiled
/// files, as an earlier release published the standard library's.
///
/// # Errors
///
/// Returns the error of reading `compiled_folder` or its [`unit::GENERATIONS`] folder.
fn old_generations(compiled_folder: &Path) -> Result<Vec<PathBuf>, DatabaseError> {
    let mut old = Vec::new();
    let generations = compiled_folder.join(unit::GENERATIONS);
    match std::fs::read_dir(&generations) {
        Ok(listed) => {
            for entry in listed {
                let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, &generations, error))?;
                let kind =
                    entry.file_type().map_err(|error| DatabaseError::io(IOAction::WalkFolder, &generations, error))?;
                if kind.is_symlink() || kind.is_dir() {
                    old.push(entry.path());
                }
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(DatabaseError::io(IOAction::OpenFolder, &generations, error)),
    }
    for entry in std::fs::read_dir(compiled_folder)
        .map_err(|error| DatabaseError::io(IOAction::OpenFolder, compiled_folder, error))?
    {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, compiled_folder, error))?;
        let name = entry.file_name();
        let old_folder = name == OLD_TREES || name.to_string_lossy().starts_with(OLD_GENERATION_PREFIX);
        if old_folder && entry.path().is_dir() {
            old.push(entry.path());
        }
    }

    Ok(old)
}

/// Whether the compile lowers `file`, a PHP# file of the project, which is the scope of its analysis. The compile
/// refuses a PHP# file for the errors reported in it, and a node-analysis hook reports only in the file it inspects, so
/// the hooks run only in these files, as they run only in the named files of `mago analyze <paths>`.
fn is_lowered(file: &File) -> bool {
    file.file_type == FileType::Host && Dialect::of(file).is_sharp()
}

/// The run's table of the stamps of the inputs under `root`.
fn stamps_of(configuration: &Configuration, root: &Path) -> unit::Stamps {
    let stamps = unit::Stamps::new(root);

    if configuration.publishing { stamps.untimed() } else { stamps }
}

/// Checks every PHP# file the analyzer loads, writes the compiled file of each accepted one, and deletes every other
/// file in the `.sharp` folder, as [`CompileCommand::execute`] says.
///
/// Spec section 27: the `.sharp` folder holds the one compile of a tree, from the analysis without the extension hosts,
/// as `mago --no-extensions compile` and a whole `mago analyze` write it, so the three keep each other's. With a host
/// enabled, the run compiles as a whole `mago analyze` does, the hosts' folder included, and the hosts' analysis then
/// runs over the files it wrote, as [`hosted`] runs it: their rules only report, and each error they report in a PHP#
/// file fails the run.
fn compile(configuration: &Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
    // The run's one map of real paths, which every classification of a vendor file in the run reads.
    let folders = CanonicalFolders::default();
    if !configuration.extension_hosts.values().any(|host| host.enabled) {
        let (outcome, database, ..) =
            compiled(configuration, color_choice, None, Keeping::Nothing, &folders, &BesideBuild::default())?;

        return outcome.print(database, configuration, color_choice);
    }

    let hosts = HostsCompile::new(configuration)?;
    let key = hosts_key(configuration);
    let keeping = Keeping::Hosts(key);
    let (outcome, compiled_database, loaded, started, mut kept) = compiled(
        &without_hosts(configuration),
        color_choice,
        Some(&hosts),
        keeping,
        &folders,
        &BesideBuild::default(),
    )?;
    if outcome.refused() {
        write_pending(configuration, kept)?;

        return outcome.print(compiled_database, configuration, color_choice);
    }
    if let Some(errors) = kept.as_ref().and_then(|kept| kept.hosts_errors.clone()) {
        return outcome.with_hosts_errors(errors).print(compiled_database, configuration, color_choice);
    }
    let held = kept.as_mut().map(|kept| (kept.marker, std::mem::take(&mut kept.names)));
    // The hosts run while this holds them, so their reads are there once the analysis is done.
    let running = started.clone();
    let (server, issues, sealed) = match hosted(configuration, color_choice, started, loaded, kept, &folders) {
        Ok(hosted) => hosted,
        Err(failure) => return failed_host(failure, outcome)?.print(compiled_database, configuration, color_choice),
    };
    let held = match (held, sealed) {
        (Some((marker, _)), Some(sealed)) => Some((marker, sealed)),
        (held, _) => held,
    };
    let database = server.database().read_only();
    let lowered = |issue: &Issue| reported_file(issue).is_none_or(|file| database.get_ref(&file).is_ok_and(is_lowered));
    let errors = issues.into_iter().filter(|issue| {
        issue.level == Level::Error && lowered(issue) && !outcome.issues.iter().any(|refused| refused == issue)
    });
    let errors = IssueCollection::from(errors);
    if let (Some((marker, held)), Some(reads)) = (&held, host_reads(hosts.extension_hosts())) {
        keep_hosts_run(configuration, *marker, held, key, &reads, &errors, &database)?;
    }
    drop(running);
    let printed = outcome.with_hosts_errors(errors).print(database, configuration, color_choice);
    server.leak();

    printed
}

/// The outcome a run prints when a host failed to start or exited while it ran: a host may have loaded a file with an
/// error and run its code, so the run prints the host's `failure`, then the compile's errors that explain it, and fails.
/// A failure with no error of the compile to explain it stays the run's error.
///
/// # Errors
///
/// Returns `failure` when the compile reported no error.
fn failed_host(failure: Error, outcome: Outcome) -> Result<Outcome, Error> {
    let host_failure = crate::commands::fix::host_failure(&failure);
    if !matches!(failure, Error::Orchestrator(_) | Error::Analysis(_))
        || (outcome.issues.is_empty() && host_failure.is_none())
    {
        return Err(failure);
    }
    let Some(host_failure) = host_failure else {
        tracing::error!("{failure}");
        let failed_host = crate::commands::fix::failed_host(&failure);

        return Ok(Outcome { failed: true, refused: true, failed_host, ..outcome });
    };
    let mut issues = outcome.issues;
    issues.push(host_failure.issue());
    let (failed_host, refused_host) =
        if host_failure.refused_by_engine { (None, Some(host_failure.host)) } else { (Some(host_failure.host), None) };

    Ok(Outcome { issues, failed: true, refused: true, failed_host, refused_host, ..outcome })
}

/// The server that analyzes the project as a compile does, with the settings and the extension hosts of
/// `orchestrator`: over the project's database, as [`project_database`] gives it, with the standard library from its
/// codex, and each Composer package's `.sharp` file checked as a file of the project.
///
/// # Errors
///
/// Returns the error of loading the project or of reading the library's codex.
fn project_server(configuration: &Configuration, orchestrator: &Orchestrator<'_>) -> Result<Server, Error> {
    let database = orchestrator.load_database(&configuration.source.workspace, true, None, None)?;

    server_over(database.into_static(), configuration, orchestrator)
}

/// The [`project_server`] over `database`, the project's files as the loader read them, which reports in the files the
/// compile's own analysis reports in: every file but the packages' `.sharp` files.
///
/// # Errors
///
/// Returns the error of reading the library's codex.
fn server_over(
    database: Database<'static>,
    configuration: &Configuration,
    orchestrator: &Orchestrator<'_>,
) -> Result<Server, Error> {
    let (database, included) = with_packages(database, prelude_files());
    let codex = library_codex(&configuration.source.workspace, &database).map_err(OrchestratorError::General)?;

    Ok(Server::new(database, decode_prelude, server_settings(orchestrator))
        .with_library(codex)
        .with_included_files(included.clone())
        .scoped_to(move |file: &File| !included.contains(&file.id)))
}

/// The [`project_server`] with the analysis the last compile of the project left restored while every input of that
/// compile but the source files is current, so its first pass rechecks only what changed since: with the part of the
/// extension hosts whose key is `hosts`, as [`hosted`] restores it, or without it. The compile keeps that analysis under
/// the key of `configuration` without its extension hosts, and never writes it here. Each file whose status the
/// compile's record holds loads with the hash it recorded, and is read only when its bytes are needed. Also gives whether
/// it restored one, which no project has until this build of the checker has compiled it.
///
/// # Errors
///
/// Returns the error of loading the project, of reading the library's codex, or of restoring the analysis.
pub(crate) fn restored_server(
    configuration: &Configuration,
    orchestrator: &Orchestrator<'_>,
    hosts: Option<&[u8]>,
) -> Result<(Server, bool), Error> {
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let compiled_folder = root.join(unit::COMPILED_FOLDER);
    let recorded = RecordFile::read(sources_folder(configuration, &compiled_folder).join(INPUTS));
    let mut listing = orchestrator.list_database(workspace, &recorded.listed_folders())?;
    let sources = source_files(&root, &listing, orchestrator.autoloader().as_deref());
    // As the compile's own load takes the hash of each source file whose status the record holds, and reads the file
    // only when something needs its bytes.
    if let Some(record) = &recorded.record {
        listing.reuse_source_hashes(|listed| {
            let name = source_name(&root, &listed.path);

            record.source_hash(&name, sources.get(&name)?)
        });
    }
    let mut server =
        server_over(orchestrator.load_listed(workspace, &listing)?.into_static(), configuration, orchestrator)?;
    let stamps = stamps_of(configuration, &root);
    stamps.load(server.database().files());
    let restored = match recorded.record {
        Some(record) if the_analysis_is_current(&record, configuration, &root, &stamps) => {
            restore_kept(&mut server, configuration, &compiled_folder, &record, hosts)?
        }
        _ => false,
    };

    Ok((server, restored))
}

/// The folder in a `.sharp` folder that keeps the analysis a check of unsaved text made of the saved project, with no law
/// proved, where no compile left one.
const CHECKED: &str = "check";

fn checked_folder(configuration: &Configuration) -> Result<PathBuf, Error> {
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;

    Ok(root.join(unit::COMPILED_FOLDER).join(CHECKED))
}

/// Restores into `server` the analysis [`keep_checked_analysis`] kept of the project, with the part of the extension
/// hosts whose key is `hosts`, or without it. Gives whether it took it.
///
/// # Errors
///
/// Returns the error of restoring the analysis.
pub(crate) fn restore_checked_analysis(
    server: &mut Server,
    configuration: &Configuration,
    hosts: Option<&[u8]>,
) -> Result<bool, Error> {
    let folder = checked_folder(configuration)?;
    let Some(tree) = stored_analysis(&folder) else {
        return Ok(false);
    };
    let key = analysis_key(configuration, 0);

    Ok(server.restore(&objects(&folder), tree, &key, hosts, &CanonicalFolders::default())?)
}

/// Keeps the analysis `server` holds of the saved project for [`restore_checked_analysis`], so a later check of unsaved
/// text compares with it. Its marker is older than every file, so a restore reads each vendor file again.
///
/// # Errors
///
/// Returns the error of making the folder, of locking it or of writing the analysis.
pub(crate) fn keep_checked_analysis(server: &Server, configuration: &Configuration) -> Result<(), Error> {
    let folder = checked_folder(configuration)?;
    std::fs::create_dir_all(&folder).map_err(|error| store_error(error, IOAction::CreateFolder, &folder))?;
    let _writing = mago_database::lock::exclusive(&folder.join(WRITE_LOCK))?;
    let stored = stored_analysis(&folder);
    write_analysis(server, &folder, &folder, &analysis_key(configuration, 0), 0, stored, || {
        stored_analysis(&folder).into_iter().collect()
    })?;

    Ok(())
}

/// The [`restored_server`] of a compile that had nothing to do, over the listing that compile made, whose record held
/// every input it checked, so the run lists no file again and checks no input again.
///
/// # Errors
///
/// Returns the error of loading the project, of reading the library's codex, or of restoring the analysis.
pub(crate) fn restored_unchanged(
    configuration: &Configuration,
    orchestrator: &Orchestrator<'_>,
    unchanged: Unchanged,
) -> Result<Server, Error> {
    let Unchanged { listing, record } = unchanged;
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let mut server =
        server_over(orchestrator.load_listed(workspace, &listing)?.into_static(), configuration, orchestrator)?;
    restore_kept(&mut server, configuration, &root.join(unit::COMPILED_FOLDER), &record, None)?;

    Ok(server)
}

/// Gives `server` the analysis the compile of `record` kept in `compiled_folder`, when it kept one: with the part of the
/// extension hosts whose key is `hosts`, or without it. Gives whether it took it.
fn restore_kept(
    server: &mut Server,
    configuration: &Configuration,
    compiled_folder: &Path,
    record: &Record,
    hosts: Option<&[u8]>,
) -> Result<bool, Error> {
    let Some(tree) = stored_analysis(&sources_folder(configuration, compiled_folder)) else {
        return Ok(false);
    };
    let store = objects(compiled_folder);
    let key = analysis_key(configuration, record.marker);

    Ok(server.restore(&store, tree, &key, hosts, &CanonicalFolders::default())?)
}

/// The analysis of the project with the extension hosts `started`, which runs after the compile into both folders and
/// reads its files, and its issues in every file but the packages' `.sharp` files, as a whole `mago analyze` reports
/// them. It rechecks with the hosts over `loaded`, the compile's own analysis, or, when the compile had nothing to do,
/// over the analysis that compile kept, restored with its hosts' part, as [`Server::analyze_with_hosts`] says. It keeps
/// the analysis of both for the next compile under the key of `kept`, the record the compile kept, in one store, and
/// reads neither that record nor its ref again. Each vendor file is classified with `folders`, the run's real paths,
/// which the compile classified with too.
///
/// # Errors
///
/// Returns the error of loading the project, of analyzing it, or of keeping its analysis.
fn hosted(
    configuration: &Configuration,
    color_choice: ColorChoice,
    started: Started,
    loaded: Loaded,
    kept: Option<Kept>,
    folders: &CanonicalFolders,
) -> Result<(Server, IssueCollection, Option<Held>), Error> {
    let orchestrator = whole_workspace(configuration, color_choice, true)?;
    if let Some(started) = started {
        orchestrator.set_external_analyzer_handle(started);
    }
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let compiled_folder = root.join(unit::COMPILED_FOLDER);
    let hosts_folder = hosts_folder_of(configuration, &root)?;
    let hosts = hosts_key(configuration);
    let mut server = match loaded {
        Loaded::Analysis(server, _) => *server,
        _ => {
            let mut server = project_server(configuration, &orchestrator)?;
            if let Some(Kept { marker, analysis: Some(tree), .. }) = &kept {
                let key = analysis_key(configuration, *marker);
                server.restore(&objects(&compiled_folder), *tree, &key, Some(&hosts), folders)?;
            }
            server
        }
    };
    orchestrator.add_external_initialization_files(server.database_mut())?;
    let issues =
        server.analyze_with_hosts(orchestrator.get_analyzer_plugin_registry(), hosts.to_vec(), folders)?.issues;
    let mut sealed = None;
    if let Some(Kept { marker, analysis, pending, .. }) = kept {
        let _writing = mago_database::lock::exclusive(&compiled_folder.join(WRITE_LOCK))?;
        store_analysis(&server, configuration, &hosts_folder, &root, &compiled_folder, marker, analysis)?;
        sealed = pending.map(Pending::write).transpose()?.flatten();
    }

    Ok((server, issues, sealed))
}

/// Writes the record `kept` holds unwritten, for a run that ends without the hosts' analysis that would store the analysis
/// the record names: it refused the project before it.
///
/// # Errors
///
/// Returns the error of locking or of writing the record.
fn write_pending(configuration: &Configuration, kept: Option<Kept>) -> Result<(), Error> {
    let Some(Kept { names, pending, .. }) = kept else {
        return Ok(());
    };
    drop_beside(names);
    let Some(pending) = pending else {
        return Ok(());
    };
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let _writing = mago_database::lock::exclusive(&root.join(unit::COMPILED_FOLDER).join(WRITE_LOCK))?;
    pending.write()?;

    Ok(())
}

/// Keeps the extension hosts' run in the `.sharp` folder's [`HOSTED`] file, for the compile whose record's marker is
/// `marker`: the hosts' `key`, the stamp of each path of `reads` that the record's inputs and files don't hold, each
/// variable of `reads`, their `errors`, and the files `errors` point into, so a compile that finds every one unchanged
/// runs no hook. A record another run's compile replaced since, and a path whose stamp can't be taken, keep nothing,
/// and the next compile runs the hooks.
///
/// # Errors
///
/// Returns the error of locking, serializing or writing the file.
fn keep_hosts_run(
    configuration: &Configuration,
    marker: i64,
    held: &Held,
    key: [u8; 16],
    reads: &Reads,
    errors: &IssueCollection,
    database: &impl DatabaseReader,
) -> Result<(), Error> {
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let compiled_folder = root.join(unit::COMPILED_FOLDER);
    let _writing = mago_database::lock::exclusive(&compiled_folder.join(WRITE_LOCK))?;
    let kept = sources_folder(configuration, &compiled_folder);
    let stamps = stamps_of(configuration, &root);
    let mut paths = Vec::new();
    for path in &reads.paths {
        let name = source_name(&root, path);
        if held.holds(&name) {
            continue;
        }
        let Ok(input) = stamps.stamp(name.as_bytes()) else {
            return Ok(());
        };
        paths.push(recorded(name.as_bytes(), input.as_ref()));
    }
    let files: BTreeSet<(FileId, String)> = errors
        .iter()
        .flat_map(|issue| &issue.annotations)
        .filter_map(|annotation| database.get_ref(&annotation.span.file_id).ok())
        .map(|file| (file.id, String::from_utf8_lossy(&file.name).into_owned()))
        .collect();
    let code = configuration
        .extension_hosts
        .iter()
        .filter(|(_, host)| host.enabled)
        .map(|(name, host)| host_code_folder(name, host).unwrap_or_else(|| host.host_file(name).file))
        .collect();
    let hosted = Hosted {
        marker,
        key,
        paths,
        code,
        variables: reads.variables.iter().map(|(name, value)| (name.clone(), value.clone())).collect(),
        errors: errors.clone(),
        files: files.into_iter().collect(),
    };

    Ok(write_by_rename(&kept.join(HOSTED), &serde_json::to_vec(&hosted)?)?)
}

/// What a whole `mago analyze` reports from, of what its compile loaded and analyzed.
pub(crate) enum Loaded {
    /// Nothing, when the compile had nothing to do: the run loads the files itself.
    Nothing,
    /// Every file the compile loaded, as `mago analyze` loads them with no extension host started, which the run's own
    /// analysis reads instead of loading them again, and the first scan of each file the compile's analysis scanned,
    /// which it takes for each file it holds as that analysis did instead of scanning it again.
    Files(Box<Database<'static>>, Scans),
    /// The analysis the run reports instead of analyzing again, and its issues: the compile's own, which a project with
    /// no extension host enabled reports and the analysis with the hosts rechecks over, or else that analysis with the
    /// hosts, as [`hosted`] runs it. Its database holds each package's `.sharp` file as a file of the project, which
    /// the compile checks too, and it reports in every file but those, whose refusals the compile's outcome holds.
    Analysis(Box<Server>, IssueCollection),
    /// The listing of the project and the record, when the compile had nothing to do, so the run's load takes the one
    /// listing the compile's check made, each file's hash taken from the record, in place of listing the project again.
    Unchanged(Box<Unchanged>),
}

/// What a compile with nothing to do hands the analysis after it: the project's listing, with each file's hash the
/// record holds, and the record.
pub(crate) struct Unchanged {
    listing: Listing,
    record: Record,
}

impl Unchanged {
    /// Each folder of the project the listing read or kept.
    pub(crate) fn into_folders(self) -> ListedFolders {
        let Self { listing, record } = self;
        drop_beside(record);

        listing.into_folders()
    }
}

/// Drops `held` on another thread, so a run that is about to end doesn't wait while what it read is freed piece by piece.
fn drop_beside(held: impl Send + 'static) {
    rayon::spawn(move || drop(held));
}

/// A record's marker and the files and inputs it holds.
type Marked = (i64, Held);

/// The hash of a record's bytes and the files and inputs it holds.
type Sealed = ([u8; 16], Held);

/// Whether the time of `folder`, which a compile with the marker `marker` walked, is older than that, so the next walk
/// keeps it while its status holds. A folder changed in the marker's tick may have changed again since without a change to
/// its status, as git's racy-git check finds for a file, so the walk reads it again.
fn is_settled(folder: &ListedFolder, marker: i64) -> bool {
    folder.status().is_older_than(marker)
}

/// The files and inputs a record holds, which a run keeps in place of reading the record back.
#[derive(Default)]
struct Held {
    files: BTreeMap<String, (Found, [u8; 16])>,
    inputs: Vec<Stamp>,
}

impl Held {
    /// Whether the record holds `name` as a file or as an input.
    fn holds(&self, name: &str) -> bool {
        self.files.contains_key(name) || self.inputs.iter().any(|(held, ..)| held == name)
    }
}

/// The record the `.sharp` folder keeps once [`compiled`] is done, as the run holds it in place of reading it again:
/// its marker, and the tree its [`ANALYSIS`] ref names, when the run read the ref.
struct Kept {
    marker: i64,
    /// The files and inputs the record holds.
    names: Held,
    analysis: Option<ObjectId>,
    /// The errors the extension hosts reported the last time they ran, when that run stands for this one: the record
    /// holds them, and every file and variable the hosts read is as they read it. The run prints them and starts no
    /// hook.
    hosts_errors: Option<IssueCollection>,
    /// The record of a compile whose analysis the hosts' analysis after it stores, which that analysis writes once it
    /// stored the analysis, so a run that ends before it leaves the record of the compile before, which names the
    /// analysis stored with it.
    pending: Option<Pending>,
}

/// A record the compile finished and left unwritten, with what [`Record::write`] takes.
struct Pending {
    record: Record,
    path: PathBuf,
    outcome: Outcome,
    database: ReadDatabase,
    inputs: Vec<Stamp>,
}

impl Pending {
    /// Writes the record, under the `.sharp` folder's write lock the caller holds. Gives the files and inputs it holds,
    /// or none when it wrote none.
    ///
    /// # Errors
    ///
    /// Returns the error of reading a file or of writing the record.
    fn write(self) -> Result<Option<Held>, Error> {
        Ok(self.record.write(&self.path, self.outcome, &self.database, self.inputs)?.map(|(_, names)| names))
    }
}

/// What [`compiled`] keeps for a whole `mago analyze`, as [`Loaded`] gives it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Keeping {
    /// Nothing, as `mago compile` keeps, whose process exits once it prints the outcome, so the compile ends its server
    /// with [`Server::leak`].
    Nothing,
    /// Every file it loads, and the first scan of each file when it analyzes from scratch, for the analysis after it to
    /// read and scan as it did. It restores and stores its own analysis as [`Keeping::Nothing`] does.
    Files,
    /// Its own analysis, which a run with no host enabled reports. It restores and stores its own analysis as
    /// [`Keeping::Nothing`] does.
    Analysis,
    /// Its own analysis, which the analysis with the extension hosts whose [`hosts_key`] this holds rechecks over, as
    /// [`hosted`] runs it, and stores with its own. It restores the hosts' analysis with its own, stores neither, and
    /// keeps the first scan of each file when it analyzes from scratch, as [`Keeping::Files`] does.
    Hosts([u8; 16]),
}

/// The extension hosts a run started, or none when it enables no host.
pub(crate) type Started = Option<Arc<ExternalAnalyzerHandle>>;

/// Compiles the project as `mago analyze` does before it reports: into the `.sharp` folder as
/// `mago compile --no-extensions` does, and into the hosts' folder as [`compile_for_hosts`] does while it is out of
/// date, from one analysis without the hosts and one lowering. The project's hosts start beside the compile once the
/// hosts' folder holds the files each host's code reaches. Returns the started hosts, the outcome of the compile into
/// the `.sharp` folder, and what the run reports from when `analysis` is set, as a run that analyzes the files as the
/// compile reads them sets it: the compile's analysis when no host is enabled, and the whole project's analysis with
/// the hosts after the compile, as [`hosted`] runs it, when one is. With `analysis` unset, the run reports from the
/// files it loaded.
///
/// # Errors
///
/// Returns the error that stops the compile.
pub(crate) fn compile_with_hosts(
    configuration: &Configuration,
    color_choice: ColorChoice,
    analysis: bool,
    keeps_hosts_run: bool,
    beside: &BesideBuild,
) -> Result<(Started, Outcome, Loaded), Error> {
    let hosts = HostsCompile::new(configuration)?;
    let keeping = match (analysis, hosts.enabled) {
        (true, true) => Keeping::Hosts(hosts_key(configuration)),
        (true, false) => Keeping::Analysis,
        (false, _) => Keeping::Files,
    };
    // The run's one map of real paths, which every classification of a vendor file in the run reads.
    let folders = CanonicalFolders::default();
    let (outcome, _, loaded, started, mut kept) = compiled(
        &without_hosts(configuration),
        color_choice,
        hosts.enabled.then_some(&hosts),
        keeping,
        &folders,
        beside,
    )?;
    if !(analysis && hosts.enabled) || outcome.refused {
        write_pending(configuration, kept)?;

        return Ok((started, outcome, loaded));
    }
    let held = kept.as_mut().map(|kept| (kept.marker, std::mem::take(&mut kept.names)));
    let (server, issues, sealed) = match hosted(configuration, color_choice, started.clone(), loaded, kept, &folders) {
        Ok(hosted) => hosted,
        Err(failure) => return failed_host(failure, outcome).map(|outcome| (started, outcome, Loaded::Nothing)),
    };
    let held = match (held, sealed) {
        (Some((marker, _)), Some(sealed)) => Some((marker, sealed)),
        (held, _) => held,
    };
    if let (true, Some((marker, held)), Some(reads)) = (keeps_hosts_run, &held, host_reads(hosts.extension_hosts())) {
        let database = server.database().read_only();
        let lowered =
            |issue: &Issue| reported_file(issue).is_none_or(|file| database.get_ref(&file).is_ok_and(is_lowered));
        let errors = issues
            .iter()
            .filter(|issue| {
                issue.level == Level::Error && lowered(issue) && !outcome.issues.iter().any(|refused| refused == *issue)
            })
            .cloned();
        let errors = IssueCollection::from_iter(errors);
        keep_hosts_run(configuration, *marker, held, hosts_key(configuration), &reads, &errors, &database)?;
    }

    Ok((started, outcome, Loaded::Analysis(Box::new(server), issues)))
}

/// Compiles the project with `configuration`, which enables no extension host, into its `.sharp` folder, as [`compile`]
/// does, and into the folder of `hosts`, when given, while that folder is out of date, under the folder's lock as
/// [`compile_for_hosts`] takes it. Each folder is current by its own record, so a `.sharp` folder whose record holds is
/// left as it is, and a hosts' folder out of date beside it, as a cleared cache leaves it, compiles alone as
/// [`compile_for_hosts`] compiles it. Else both compile from the same analysis and lowerings.
///
/// The hosts of `hosts` start beside the compile, once their folder holds a current compiled file of each file
/// [`hosts_reach`] finds a host's code reaches, since a host's file runs as its worker starts, before the compile reads
/// what the host registers, and may construct a class there, as a host that builds its rules or its services does. A
/// stale folder gets those files lowered alone into it first, so the hosts start on them as they are now, and the rest
/// of the project compiles beside the hosts. A compile that refuses the project's standard library starts no host and
/// leaves the hosts' folder as it is, since a host's code compiles against the library, so the run reports the refusal
/// alone. Returns the outcome of the compile into
/// the `.sharp` folder, with the database its issues point into, what `keeping` names, nothing when the compile had
/// nothing to do or when its analysis reports in no file of the project, the started hosts, and the record the `.sharp`
/// folder keeps, with the tree its ref names when the run read it, for [`hosted`] when `keeping` names the hosts. Each
/// vendor file the restored analysis reads is classified with `folders`, the run's real paths. The compile reads each
/// record of either folder once, and never reads back one it wrote.
///
/// A compile another publish overtook, as on a folder two machines share, whose write lock holds off neither, starts
/// again from its read of the project.
///
/// # Errors
///
/// Returns the error that stops the compile.
fn compiled(
    configuration: &Configuration,
    color_choice: ColorChoice,
    hosts: Option<&HostsCompile>,
    keeping: Keeping,
    folders: &CanonicalFolders,
    beside: &BesideBuild,
) -> Result<CompiledProject, Error> {
    loop {
        let compile = || compiled_unless_overtaken(configuration, color_choice, hosts, keeping, folders, beside);
        // On a thread of the pool, each piece of work the compile splits starts without waking another thread. One that
        // waits for extension hosts stays off it, since a pool of one thread would then wait for itself.
        let compiled = if hosts.is_none() { rayon::scope(|_| compile()) } else { compile() };
        if let Some(compiled) = compiled? {
            return Ok(compiled);
        }
    }
}

/// What [`compiled`] gives.
type CompiledProject = (Outcome, ReadDatabase, Loaded, Started, Option<Kept>);

/// What a compile leaves but the hosts it started, or none when another publish overtook it.
type WrittenProject = Option<(Outcome, ReadDatabase, Loaded, Option<Kept>)>;

/// What the last whole build of a project left in its [`sources_folder`], the analysis, the linter and the guard included,
/// when it found no issue, so a build that finds everything it read unchanged has nothing to do.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Built {
    /// The hash of the compile's record, which names each input of the build and its stamp.
    record: [u8; 16],
    /// The hash of every setting the build ran under.
    settings: [u8; 16],
    /// Each line the build printed before its last one.
    pub(crate) lines: Vec<String>,
    /// Each test of the project, with the hash of what it can reach.
    pub(crate) tests: Vec<TestHash>,
}

impl Built {
    /// The build that left the record whose hash is `record`, under `configuration`.
    pub(crate) fn of(
        configuration: &Configuration,
        record: [u8; 16],
        lines: Vec<String>,
        tests: Vec<TestHash>,
    ) -> Self {
        Self { record, settings: settings_hash(configuration), lines, tests }
    }

    /// The last whole build under `configuration`, when it is the one that left the record whose hash is `record`.
    pub(crate) fn read(configuration: &Configuration, record: [u8; 16]) -> Option<Self> {
        let bytes = std::fs::read(Self::path(configuration)?).ok()?;
        let (built, _): (Self, usize) = bincode::serde::decode_from_slice(&bytes, bincode::config::standard()).ok()?;

        (built.record == record && built.settings == settings_hash(configuration)).then_some(built)
    }

    /// Writes the build for the next one. One that can't be written is only run again.
    pub(crate) fn keep(&self, configuration: &Configuration) {
        let Some(path) = Self::path(configuration) else {
            return;
        };
        let written = bincode::serde::encode_to_vec(self, bincode::config::standard())
            .map_err(|error| error.to_string())
            .and_then(|bytes| write_by_rename(&path, &bytes).map_err(|error| error.to_string()));
        if let Err(error) = written {
            tracing::debug!("The next build runs again, since {} can't be written: {error}.", path.display());
        }
    }

    fn path(configuration: &Configuration) -> Option<PathBuf> {
        let root = configuration.source.workspace.canonicalize().ok()?;

        Some(sources_folder(configuration, &root.join(unit::COMPILED_FOLDER)).join(BUILT))
    }
}

/// The hash of every setting of `configuration` that changes what a build finds, those the [`configuration_hash`] leaves
/// out included. The threads a build works on change nothing it finds, and it reads no variable of the environment but
/// for its extension hosts, and no build with one is kept.
fn settings_hash(configuration: &Configuration) -> [u8; 16] {
    let mut settings = configuration.clone();
    settings.environment.clear();
    settings.threads = 0;

    unit::source_hash(format!("{settings:?}").as_bytes())
}

/// The project a compile loads.
struct LoadedProject {
    database: Database<'static>,
    /// The files under `includes`, which the compile reports nothing in.
    included: HashSet<FileId>,
    /// The files as they were loaded, for a run that loads them again.
    loaded_files: Option<Database<'static>>,
    /// The library, its codex and its classes, or the outcome of a project the compile refuses.
    library: Result<LoadedLibrary, Box<Outcome>>,
}

/// The standard library, its codex, and each of its classes with the name the project gives its source.
type LoadedLibrary = (unit::Library, Option<Arc<LibraryCodex>>, Vec<(Word, Vec<u8>)>);

/// The files a compile accepted and refused.
struct Sorted {
    /// The compiled file of each one it accepted, with the hash of its bytes.
    published: Vec<(PathBuf, [u8; 16])>,
    accepted: HashSet<FileId>,
    refused: IssueCollection,
    refused_files: usize,
    refused_php_files: usize,
    packaged_refusals: Vec<String>,
}

/// What a compile wrote for the tests once its generation was current, and whether what it found so far fails it.
struct Delivered {
    /// Each script beside the generation, with the hash of its bytes.
    scripts: Vec<(PathBuf, [u8; 16])>,
    /// The errors of the files that could not be read.
    unreadable: IssueCollection,
    failed: bool,
}

/// What a compile's published generation holds, which its outcome and its record name.
struct Published {
    /// Each file of the generation, with the hash of its bytes.
    published: Vec<(PathBuf, [u8; 16])>,
    /// The sources of the compile in the `.sharp` folder.
    generated: Vec<PathBuf>,
    stamped: Vec<Stamp>,
    accepted: usize,
    refused: IssueCollection,
    refused_files: usize,
    refused_php_files: usize,
    packaged_refusals: Vec<String>,
    inputs: Vec<unit::Input>,
}

/// What a compile reports once its generation is published, while its analysis is stored.
struct Reported {
    /// The compile's record, with the bytes it is written as in `sealed` when nothing more goes into it.
    record: Option<Record>,
    outcome: Outcome,
    /// The stamps of the record's other inputs, which `sealed` holds already.
    inputs: Vec<Stamp>,
    sealed: Option<Vec<u8>>,
    /// Each file of the compiled folder that the compile wrote or kept.
    written: BTreeSet<PathBuf>,
}

/// The compile [`compiled`] runs, or none when another publish overtook it.
fn compiled_unless_overtaken(
    configuration: &Configuration,
    color_choice: ColorChoice,
    hosts: Option<&HostsCompile>,
    keeping: Keeping,
    folders: &CanonicalFolders,
    beside: &BesideBuild,
) -> Result<Option<CompiledProject>, Error> {
    let start = || {
        hosts.and_then(|hosts| {
            start_external_analyzer(
                &hosts.extension_hosts,
                configuration.php_version,
                &[],
                false,
                &configuration.environment,
            )
        })
    };
    let workspace = configuration.source.workspace.as_path();
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.to_path_buf(), error))?;
    let compiled_folder = root.join(unit::COMPILED_FOLDER);
    let kept_folder = sources_folder(configuration, &compiled_folder);
    let record_path = kept_folder.join(INPUTS);
    // Read before the project, so the compile publishes only over a generation its read of the project came after.
    let from = sharp::generation_number(&unit::newest_generation(&compiled_folder));
    // The run's one table of its inputs' stamps, each taken the first time the run asks for it.
    let stamps = stamps_of(configuration, &root);
    let orchestrator = whole_workspace(configuration, color_choice, true)?;
    let autoloader = orchestrator.autoloader();
    let load = Phase::start("load");
    // The last compile's record, read once, and again under the write lock only when another run's compile changed it.
    // The one walk of the project: the record's source files come from it, and the load reads the files it lists. It
    // keeps the entries the last compile's walk read of each folder whose status holds.
    let (mut file, listing) =
        RecordFile::read_beside(record_path.clone(), |folders| orchestrator.list_database(workspace, folders));
    let mut listing = listing?;
    stamps.list(listing.folders());
    let mut sources = source_files(&root, &listing, autoloader.as_deref());
    // The run's one table of its outputs' verdicts, each taken the first time the run checks the output.
    let mut verdicts = Verdicts::new();
    // The hosts' folder, locked, while the project has a PHP# file for the hosts to load, with whether it is out of
    // date.
    let hosts = match hosts.filter(|_| sources.keys().any(|name| is_project_sharp_name(name))) {
        Some(hosts) => {
            let hosts_file = RecordFile::read(hosts.folder.join(INPUTS));
            let locked = hosts.lock(hosts_file, &mut listing, &mut sources, &orchestrator, &stamps, &mut verdicts)?;
            Some((hosts, locked))
        }
        None => None,
    };
    // A project with no PHP# file gets no `.sharp` folder to lock. The run takes the write lock once it holds the hosts'
    // folder's, and lets it go before it gives that one back as shared, which may wait, so a run that holds the write
    // lock waits on no other lock.
    let writing = sources
        .keys()
        .any(|name| is_project_sharp_name(name))
        .then(|| mago_database::lock::exclusive(&compiled_folder.join(WRITE_LOCK)))
        .transpose()?;
    if writing.is_some() {
        std::fs::create_dir_all(&kept_folder)
            .map_err(|error| DatabaseError::io(IOAction::CreateFolder, &kept_folder, error))?;
        mark_used(&kept_folder, SystemTime::now());
    }
    // A run that published while this one waited for the lock overtook it: it starts again here, before it analyzes.
    if writing.is_some() && sharp::generation_number(&unit::newest_generation(&compiled_folder)) != from {
        return Ok(None);
    }
    file.read_again();
    stamps.read_generation_again();
    let mut last = file.record;
    if let Some(record) = &last {
        record.give_unchanged(&stamps);
    }
    // As git takes the hash its index holds for a file whose status matches, the load takes the last compile's hash of
    // each source file whose status that compile recorded, and reads the file only when something needs its bytes.
    if let Some(record) = &last {
        listing.reuse_source_hashes(|listed| {
            let name = source_name(&root, &listed.path);

            record.source_hash(&name, sources.get(&name)?)
        });
    }
    let (all_but_the_sources, the_sources) = last.as_ref().map_or((false, false), |record| {
        rayon::join(
            || every_input_but_the_sources_is_current(record, configuration, &root, &verdicts, &stamps),
            || the_sources_are_current(record, &root, &sources, &verdicts, &stamps),
        )
    });
    if all_but_the_sources
        && the_sources
        && let Some(record) = last.as_mut()
        && let Some(database) = record.outcome.report_database(&root)?
    {
        if writing.is_some() {
            if !publish_server_settings(&compiled_folder, configuration, listing.folders(), &sources, from)? {
                return Ok(None);
            }
            collect_generations(&Objects::at(compiled_folder.join(sharp::OBJECTS)), &compiled_folder)?;
        }
        drop(writing);
        let refused = record.outcome.refused;
        if let Some((hosts, Locked { lock, held, exclusive, stale, record: hosts_record, recorded })) = hosts {
            let (compiled, recorded) = if stale && !refused {
                let phase = Phase::start("hosts");
                let (changed, written) = silenced(|| {
                    compile_into(configuration, &root, hosts, &orchestrator, &listing, &sources, hosts_record, &stamps)
                })?;
                phase.end();
                (Some(changed), written)
            } else {
                (None, recorded)
            };
            hosts.hold(lock, held, exclusive, compiled, recorded)?;
        }
        // The analysis the hosts' analysis after this compile restores, which a run that keeps no hosts never reads.
        let analysis = matches!(keeping, Keeping::Hosts(_)).then(|| stored_analysis(&kept_folder)).flatten();
        // The hosts' last run stands for this one when every file it read is among the inputs that held above, and the
        // variables it read are as it read them: the run starts no host.
        let hosts_run = match keeping {
            Keeping::Hosts(key) if !refused => {
                Hosted::read(&kept_folder, record.marker).filter(|hosted| hosted.is_current(key, &root, &stamps))
            }
            _ => None,
        };
        let (hosts_errors, database) = match hosts_run {
            Some(hosted) => {
                record.outcome.issue_files.extend(hosted.files);
                record.outcome.issue_files.sort_unstable();
                record.outcome.issue_files.dedup();

                match record.outcome.report_database(&root)? {
                    Some(reported) => (Some(hosted.errors), reported),
                    None => (None, database),
                }
            }
            None => (None, database),
        };

        let mut outcome = std::mem::take(&mut record.outcome);
        outcome.record = file.hash;
        drop_beside(sources);
        let marker = record.marker;
        let names = Held { files: std::mem::take(&mut record.files), inputs: std::mem::take(&mut record.inputs) };
        let loaded = last.map_or(Loaded::Nothing, |record| Loaded::Unchanged(Box::new(Unchanged { listing, record })));

        return Ok(Some((
            outcome,
            database,
            loaded,
            (!refused && hosts_errors.is_none()).then(start).flatten(),
            Some(Kept { marker, names, analysis, hosts_errors, pending: None }),
        )));
    }
    if let BesideBuild(Some(beside)) = beside {
        beside.changed();
    }
    // A record whose analysis is current names it, which this compile restores
    // and rechecks the changed files from, as watch mode does, with the analysis of the hosts after it when one follows.
    let analysis = last
        .as_ref()
        .filter(|record| the_analysis_is_current(record, configuration, &root, &stamps))
        .and_then(|record| Some((stored_analysis(&kept_folder)?, analysis_key(configuration, record.marker))));
    // The tree the `.sharp` folder's ref names, as the run read it, which the store of this compile's analysis compares.
    let stored_tree = analysis.as_ref().map(|(tree, _)| *tree);
    let hosts_key = match keeping {
        Keeping::Hosts(hosts) => Some(hosts),
        _ => None,
    };
    let (hosts, held) = match hosts {
        Some((hosts, Locked { lock, held, exclusive, stale, record, recorded })) => {
            (stale.then_some((hosts, record)), Some((hosts, lock, held, exclusive, recorded)))
        }
        None => (None, None),
    };
    // A current hosts' folder lets the hosts start while the compile loads the project. A stale one first gets the files
    // the hosts load as their workers start, once the project is loaded.
    let mut started = hosts.is_none().then(start).flatten();
    // The last compile's outputs, which this one keeps unread while their status holds.
    let outputs = last.as_mut().map(|record| std::mem::take(&mut record.outputs)).unwrap_or_default();
    // A record the compile can't delete is in a folder it then fails to write its compiled files to.
    let _ = std::fs::remove_file(&record_path);
    // A project with no PHP# file gets no `.sharp` folder to keep a record in.
    // Its marker is made before a source is read, and its inputs are stamped while they are.
    let marker =
        sources.keys().any(|name| is_project_sharp_name(name)).then(|| Record::mark(&compiled_folder)).flatten();
    let compiled_files_path = kept_folder.join(COMPILED_FILES);
    let host_entries = configuration
        .extension_hosts
        .values()
        .chain(hosts.iter().flat_map(|(hosts, ..)| hosts.extension_hosts.values()));
    // Spec section 35: a file outside the project's shape refuses the compile here, before the analysis, as a library the
    // compile can't read does.
    let load_project = || -> Result<LoadedProject, Error> {
        let (database, prelude) = rayon::join(|| orchestrator.load_listed(workspace, &listing), prelude_files);
        let database = database?.into_static();
        let loaded_files = (keeping == Keeping::Files).then(|| database.clone());
        let (database, included) = with_packages(database, prelude);
        stamps.load(database.files());
        let outside = outside_the_shape(
            &database,
            &configuration.source.workspace,
            &configuration.project,
            configuration.is_sharp_toml_project,
            host_entries,
        );
        let library = match outside {
            Some(outcome) => Err(Box::new(outcome)),
            None => standard_library(&root, &database)
                .and_then(|library| {
                    let codex = library_codex(&root, &database)?;
                    let classes = library_classes(&root, &database, codex.as_deref());

                    Ok((library, codex, classes))
                })
                .map_err(|refusal| {
                    Box::new(Outcome { summary: refusal, failed: true, refused: true, ..Outcome::default() })
                }),
        };

        Ok(LoadedProject { database, included, loaded_files, library })
    };
    // What the last compile left is read while the project loads, and so is what the analysis takes of no file.
    let ((last_analysis, last_compiled), ((mut record, settings), project)) = rayon::join(
        || {
            rayon::join(
                || {
                    let (tree, key) = analysis.as_ref()?;

                    StoredAnalysis::read(&objects(&compiled_folder), *tree, key)
                },
                || {
                    let bytes = std::fs::read(&compiled_files_path).ok();
                    let hash = configuration_hash(configuration);

                    (
                        CompiledFiles::decode(bytes.as_deref().unwrap_or_default(), BUILD_ID, hash),
                        bytes.as_deref().map(unit::source_hash),
                    )
                },
            )
        },
        || {
            rayon::join(
                || {
                    rayon::join(
                        || {
                            let listed = listing.folders().clone();
                            let autoloader = autoloader.as_deref();

                            Record::start_at(marker?, configuration, &root, &sources, listed, autoloader, &stamps)
                        },
                        || server_settings(&orchestrator),
                    )
                },
                load_project,
            )
        },
    );
    let LoadedProject { database, included, loaded_files, library } = project?;
    load.end();

    let mut errors = Vec::new();
    // The library's own package, whose root is the project's, compiles the library once for every platform, as PHP#
    // releases it, so each of its compiled files names the release in place of this checker build.
    let releases_library = database.files().any(|file| {
        file.is_standard_library
            && file.file_type == FileType::Host
            && library_package(&root, &file).is_some_and(|package| package == root)
    });
    let released_sources = releases_library.then(|| {
        let library: Vec<Arc<File>> =
            database.files().filter(|file| file.is_standard_library && file.file_type == FileType::Host).collect();
        library_sources(&root, &root, &library)
    });
    let checker = if releases_library { library_checker() } else { BUILD_ID };
    let reports = keeping == Keeping::Analysis
        && database.files().any(|file| file.file_type == FileType::Host && !included.contains(&file.id));
    let (library, codex, library_classes) = match library {
        Ok(library) => library,
        Err(outcome) => {
            let (outcome, database, kept) = finish(record, &record_path, *outcome, &database, Vec::new())?;
            drop(writing);
            if let Some((hosts, lock, held, exclusive, recorded)) = held {
                hosts.hold(lock, held, exclusive, None, recorded)?;
            }

            return Ok(Some((
                outcome,
                database,
                loaded_files.map_or(Loaded::Nothing, |files| Loaded::Files(Box::new(files), Scans::default())),
                started,
                kept.map(|(marker, names)| Kept { marker, names, analysis: None, hosts_errors: None, pending: None }),
            )));
        }
    };
    let server = Server::new(database.into_static(), decode_prelude, settings)
        .keeping_lowering_inputs()
        .with_included_files(included.clone());
    // The analysis after this one, which reads the files this compile loaded or rechecks over this one, takes this
    // analysis's scan of each when it analyzes from scratch.
    let server = if loaded_files.is_some() || hosts_key.is_some() { server.keeping_scans() } else { server };
    // The library is compiled on one machine and loaded on others, which hold its package and nothing beside it.
    let server = if releases_library { server.with_package_sources_only() } else { server };
    // The analysis runs the node-analysis hooks in every file but the `.sharp` files under `includes`, as a whole `mago
    // analyze` reports them, so the one stored analysis holds what the compile and the analyze both report.
    let mut server = server.scoped_to(move |file: &File| !included.contains(&file.id)).recording_work();
    // The engine the changed files are compiled with starts meanwhile, and a file that needs it sooner waits for it.
    rayon::spawn(|| {
        let _ = code_engine();
    });
    let (last, compiled_files_hash) = last_compiled;
    // The analysis the last compile left, taken as this one's, rechecks only what changed since. Without one the server
    // analyzes the whole workspace.
    if let Some(last) = last_analysis {
        server.take_stored(last, hosts_key.as_ref().map(<[u8; 16]>::as_slice), folders)?;
    }
    let mut server = server.with_library(codex.clone());
    let issues = server.analyze_changed()?.issues;
    #[cfg(test)]
    record_analysis(&root, &server);
    let mut reach = None;
    // Whether the hosts' folder was written, and then the hash of the record it keeps.
    let mut hosts_written = None;
    if let Some((hosts, previous)) = hosts {
        let phase = Phase::start("hosts");
        let (walked, changed, written) = silenced(|| {
            write_hosts_folder(
                configuration,
                &root,
                hosts,
                previous,
                None,
                listing.folders(),
                &sources,
                &mut server,
                &library,
                autoloader.as_deref(),
                &stamps,
            )
        })?;
        reach = Some(walked);
        hosts_written = Some((changed, written));
        phase.end();
        started = start();
    }

    let loading_database = server.database().read_only();
    let (loaded_hosts, hosts_loaded) = mpsc::sync_channel::<bool>(1);
    let reach_of_the_hosts = reach.as_ref();
    let read_database = server.database().read_only();
    let tail = move || -> Result<WrittenProject, Error> {
        let hosts_failed = OnceCell::new();
        let hosts_failed = || *hosts_failed.get_or_init(|| hosts_loaded.recv().unwrap_or(false));
        let lean = Lean::new(&root, configuration.threads, &configuration.environment);
        // A law Lean judged is an error of its program, which `PROOFS` keeps, as the record keeps every other refusal. A law
        // checker that couldn't be installed, or a law a generated module refused, depends on what no record holds, so such a
        // compile keeps no record, and the next one checks the law again.
        let mut outcomes_kept = true;
        let stamped = Mutex::new(Vec::new());
        let current = stamps.generation();
        // The generation of the `.sharp` folder the compile writes, while the project has a PHP# file to compile.
        let objects = Objects::at(compiled_folder.join(sharp::OBJECTS));
        let mut generation = writing
            .as_ref()
            .map(|_| Generation::start(&objects, &compiled_folder).map(|started| Generation { from, ..started }))
            .transpose()?;
        if let Some(generation) = &mut generation {
            generation.add_own(&kept_folder);
        }
        let compiled = |file: &File| match compiled_path_of(&current, &root, &sources, file)? {
            Some(compiled) => match &generation {
                Some(generation) => generation.compiled(&compiled),
                None => read_in_generation(&current, &compiled),
            },
            None => Ok(None),
        };
        let keeps_trees = is_standard_library_package(&root);
        let codes = CodesAhead::default();
        let lowered = |file: &File, bytes: Vec<u8>| {
            if !keeps_trees {
                codes.start(file, bytes, &root);
            }
        };
        let write = |file: &File, bytes: Vec<u8>| -> Result<Written, DatabaseError> {
            // The standard library's own compile keeps trees, since the code is of one engine build: `sharp publish`
            // writes it for the build of the engine it runs on. A library file a project compiles itself has its code,
            // and so does a test of the library, which the engine build doesn't hold.
            let is_shipped = file.is_standard_library && file.folder_namespace != Some(FolderNamespace::Test);
            let bytes = if keeps_trees && is_shipped { bytes } else { with_code(file, bytes, &root, &codes)? };
            if let (Some(compiled), Some(generation)) =
                (compiled_path_of(&current, &root, &sources, file)?, &generation)
            {
                generation.write(&compiled, &bytes)?;
            }

            Ok(Written { hash: unit::source_hash(&bytes) })
        };
        let mut intact = |file: &File| match compiled_path_of(&current, &root, &sources, file) {
            Ok(Some(compiled)) => is_unchanged(&compiled, outputs.get(&output_name(&root, &compiled)), &verdicts),
            _ => false,
        };
        // A run that reports from this analysis names what each test reaches, which is worked out meanwhile.
        if keeping == Keeping::Analysis {
            server.walk_tests_ahead(configuration.stack_size);
            if let BesideBuild(Some(beside)) = beside {
                let tests = AnalyzedTests { tests: server.tests_ahead(), database: read_database.clone() };
                Arc::clone(beside).analyzed(tests, listing.folders());
            }
        }
        if !matches!(keeping, Keeping::Hosts(_)) && record.is_some() {
            server.persist_after_compile();
        }
        let compilations = server.compile(
            Folder { last, compiled: &compiled, intact: &mut intact, write: &write, lowered: &lowered },
            recording_stamp(&stamps, &stamped),
            |translations, reach, errored| {
                lean.check(translations, reach, errored).map(|checked| {
                    outcomes_kept = checked.outcomes_kept;
                    checked.issues
                })
            },
            &library,
            |issues| issues,
        );
        #[cfg(test)]
        record_lowerings(&root, &server);
        let (compilations, mut compiled_files) = compilations?;
        if !outcomes_kept {
            compiled_files.forget_law_refusals();
        }
        let codex_bytes = match released_sources {
            Some(sources) => Some(server.library_codex(|issues| issues)?.encode(VERSION, sources)?),
            None => None,
        };
        let write_phase = Phase::start("write");
        let database = server.database();
        // The analysis this compile ran, which a run that passes its analysis on leaves to the hosts' analysis, is stored
        // while the compile writes its files. The record, which names it, is written once both are.
        let stores_now = outcomes_kept && !matches!(keeping, Keeping::Hosts(_));
        let marker = record.as_ref().map(|record| record.marker).filter(|_| stores_now);
        let store = |marker: i64| {
            let hosts_folder = hosts_folder_of(configuration, &root)?;

            store_analysis(&server, configuration, &hosts_folder, &root, &compiled_folder, marker, stored_tree)
        };
        let report = || -> Result<Option<Reported>, Error> {
            let class_map = || {
                // A sharp.toml project lists no autoload folders, so its class map holds its plain PHP classes too.
                let plain_classes = if configuration.is_sharp_toml_project {
                    plain_classes(database, server.codebase())
                } else {
                    Vec::new()
                };

                class_map(&compiled_files, &library_classes, &plain_classes)
            };
            let has_generation = generation.is_some();
            let listed_extensions = || -> Result<_, Error> {
                if !has_generation {
                    return Ok(None);
                }
                let last_scan = read_in_generation(&current, &current.join(extension_list::SCAN))?;
                let extensions = extension_list::extensions_json(
                    &root,
                    listing.folders(),
                    &|name| sources.get(name).map(|Found(status, _)| *status),
                    last_scan.as_deref(),
                    BUILD_ID,
                )?;

                Ok(Some((extensions, last_scan)))
            };
            let listened = || listener_inputs(database, |path| stamps.stamp(path));
            // What the listener table names, before the files the compile refused are left out of it.
            let named = || {
                rayon::join(
                    || (server.listeners(), server.extern_attributes(), server.families(), server.mcp_servers()),
                    || (server.extern_effects(), server.dispatcher_namespace(), server.modules()),
                )
            };
            let sorted = || -> Result<Sorted, Error> {
                // Each file of the generation and the hash of its bytes, which the record keeps once the generation is current.
                let mut published = Vec::new();
                let mut accepted = HashSet::new();
                let mut refused = IssueCollection::default();
                let mut refused_files = 0;
                let mut refused_php_files = 0;
                let mut packaged_refusals = Vec::new();
                for (file_id, compilation) in compilations {
                    let file = database.get_ref(&file_id)?;
                    let name = String::from_utf8_lossy(&file.name);
                    let Some(compiled) = compiled_path_of(&current, &root, &sources, file)? else {
                        let source = source_path(&root, file);
                        errors.push(format!(
                    "{name} is a link to {}, outside the project, so it was not compiled. Install the package as a copy instead of a link.",
                    source
                        .canonicalize()
                        .map_err(|error| DatabaseError::io(IOAction::ResolvePath, &source, error))?
                        .display()
                ));
                        continue;
                    };

                    match compilation {
                        Compilation::Accepted(output) => {
                            let Written { hash, .. } = output?;
                            published.push((compiled, hash));
                            accepted.insert(file_id);
                        }
                        Compilation::Kept => {
                            let hash = outputs.get(&output_name(&root, &compiled)).map(|(_, hash)| *hash);
                            if let Some(generation) = &generation {
                                generation.keep(&compiled)?;
                            }
                            if let Some(hash) = hash {
                                published.push((compiled, hash));
                            }
                            accepted.insert(file_id);
                        }
                        Compilation::Refused(issues) => {
                            refused.extend(issues);
                            if Dialect::of(file).is_sharp() {
                                refused_files += 1;
                            } else {
                                refused_php_files += 1;
                            }
                            if let Some(package) = package_of(&file.name) {
                                packaged_refusals.push(packaged_refusal(&root, &name, &package));
                            }
                        }
                    }
                }

                Ok(Sorted { published, accepted, refused, refused_files, refused_php_files, packaged_refusals })
            };
            // What needs nothing of the others is worked out at once.
            let ((class_map, sorted), ((listed_extensions, inputs), named)) = rayon::join(
                || rayon::join(class_map, sorted),
                || rayon::join(|| rayon::join(listed_extensions, listened), named),
            );
            let publish = || -> Result<Option<Published>, Error> {
                let Sorted { mut published, accepted, refused, refused_files, refused_php_files, packaged_refusals } =
                    sorted?;
                let mut stamped = in_path_order(stamped);
                stamped.extend(served_stamps(&stamps, database, autoloader.as_deref())?);
                let ((listeners, externs, families, servers), (effects, dispatcher, modules)) = named;
                let inputs = inputs?;
                if !inputs.is_empty() {
                    let tabled = |file_id: &FileId| in_listener_table(&accepted, server.database(), file_id);
                    let externs: Vec<&ExternAttributes> = externs.iter().filter(|line| tabled(&line.file_id)).collect();
                    let families: Vec<&Family> = families.iter().filter(|family| tabled(&family.file_id)).collect();
                    let accepted: Vec<&Listener> =
                        listeners.iter().filter(|listener| tabled(&listener.file_id)).collect();
                    let servers: Vec<&McpServer> = servers.iter().filter(|served| tabled(&served.file_id)).collect();
                    let table = current.join(LISTENERS);
                    let packages = package_folders(&root);
                    let bytes = listener_table(
                        &inputs,
                        &accepted,
                        dispatcher,
                        &packages,
                        &externs,
                        &effects,
                        &families,
                        &servers,
                        &modules,
                        &compiled_files,
                    );
                    if let Some(generation) = &generation {
                        generation.write(&table, &bytes)?;
                        published.push((table, unit::source_hash(&bytes)));
                    }
                }
                if let (Some(generation), Some((extensions, last_scan))) = (generation, listed_extensions?) {
                    let settings = current.join(SERVER_SETTINGS);
                    generation.write(&settings, &server_json(configuration)?)?;
                    let scan_path = current.join(extension_list::SCAN);
                    generation.write(&current.join(extension_list::EXTENSIONS), &extensions.json)?;
                    // The scan records each file of vendor/ as this checkout holds it, for the next compile to read, so a
                    // publish holds none.
                    if !configuration.publishing {
                        if last_scan.as_deref() == Some(extensions.scan.as_slice()) {
                            generation.keep(&scan_path)?;
                        } else {
                            generation.write(&scan_path, &extensions.scan)?;
                        }
                    }
                    if !refused.is_empty() {
                        let report = current.join(REPORT);
                        let bytes = refusal_report(read_database.clone(), refused.clone())?;
                        generation.write(&report, &bytes)?;
                        published.push((report, unit::source_hash(&bytes)));
                    }
                    generation.record_inputs(compiled_files.inputs());
                    let Some(listed) =
                        generation.publish(compiled_files.every_file_inputs(), &compiled_folder, checker, &library)?
                    else {
                        return Ok(None);
                    };
                    published.push(listed);
                    if let Some(tree) = read_ref(&unit::newest_generation(&compiled_folder)) {
                        let path = kept_folder.join(GENERATION);
                        write_ref(&path, tree).map_err(|error| store_error(error, IOAction::WriteFile, &path))?;
                    }
                }
                // The program a design-time build generates in the folder is a source of the compile, which it never wrote.
                let generated = database
                    .files()
                    .map(|file| source_path(&root, &file))
                    .filter(|path| path.starts_with(&compiled_folder))
                    .collect();

                Ok(Some(Published {
                    published,
                    generated,
                    stamped,
                    accepted: accepted.len(),
                    refused,
                    refused_files,
                    refused_php_files,
                    packaged_refusals,
                    inputs,
                }))
            };
            let record_files = || {
                let bytes = compiled_files.encode(BUILD_ID, configuration_hash(configuration))?;
                let hash = unit::source_hash(&bytes);

                Ok::<_, Error>((bytes, hash))
            };
            // The tests need the generation and the scripts beside it, so they start before the record of the files is
            // written and the analysis is stored. An extension host may still find an error.
            let deliver = |published: &Published| -> Result<Delivered, Error> {
                let mut scripts = Vec::new();
                if compiled_folder.is_dir() {
                    // The last compile's record holds each of these files' hash, which the write compares in place of their bytes.
                    for (name, bytes) in codex_bytes.map(|bytes| (LIBRARY_CODEX, bytes)).into_iter().chain([
                        (AUTOLOAD, autoload_script(&root)?),
                        (CLASSES, class_map),
                        (EXPORTS, exports_script(&compiled_files)),
                    ]) {
                        let path = compiled_folder.join(name);
                        let hash = unit::source_hash(&bytes);
                        write_unless_held(&path, &bytes, hash, recorded_hash(&root, &outputs, &path, &verdicts))?;
                        scripts.push((path, hash));
                    }
                }
                for folder in package_compiled_folders(&root, database) {
                    errors.push(format!(
                        "{folder} is a compiled folder inside a package, and the engine would read it instead of the project's .sharp folder. Delete {folder}."
                    ));
                }
                errors.extend(published.packaged_refusals.iter().cloned());
                let unreadable = read_errors(database);
                let refused = published.refused_files > 0 || published.refused_php_files > 0;
                let failed = refused || !errors.is_empty() || !unreadable.is_empty();
                if let BesideBuild(Some(beside)) = beside
                    && keeping == Keeping::Analysis
                    && !failed
                    && !issues.iter().any(|issue| issue.level == Level::Error)
                {
                    beside.published();
                }

                Ok(Delivered { scripts, unreadable, failed })
            };
            let publish = || match publish()? {
                Some(published) => deliver(&published).map(|delivered| Some((published, delivered))),
                None => Ok::<_, Error>(None),
            };
            let (published, files_record) = rayon::join(publish, record_files);
            let Some((published, Delivered { scripts, unreadable, failed })) = published? else {
                return Ok(None);
            };
            let Published {
                published,
                generated,
                stamped,
                accepted,
                refused,
                refused_files,
                refused_php_files,
                inputs,
                ..
            } = published;
            let collect = || match has_generation {
                true => collect_generations(&objects, &compiled_folder),
                false => Ok(()),
            };
            let report = || -> Result<Option<Reported>, Error> {
                let mut refused = refused;
                if let Some(record) = record.as_mut() {
                    record.read = stamps.statuses();
                    record.generation(&unit::newest_generation(&compiled_folder), &published);
                }
                let mut written = BTreeSet::new();
                if compiled_folder.is_dir() {
                    let (bytes, hash) = files_record?;
                    write_unless_held(&compiled_files_path, &bytes, hash, compiled_files_hash)?;
                    if let Some(record) = record.as_mut() {
                        record.output(&compiled_files_path, hash);
                    }
                    written.insert(compiled_files_path);
                    written.insert(compiled_folder.join(PROOFS));
                    for (path, hash) in scripts {
                        if let Some(record) = record.as_mut() {
                            record.output(&path, hash);
                        }
                        written.insert(path);
                    }
                    written.extend(generated);
                }

                let mut summary = match (accepted, refused_files) {
                    (0, 0) => "No PHP# files found to compile.".to_string(),
                    (compiled, _) => format!("Compiled {} into .sharp/.", files(compiled)),
                };
                let mut refusals = Vec::new();
                match refused_files {
                    0 => {}
                    1 => refusals.push("1 PHP# file was refused".to_string()),
                    refused => refusals.push(format!("{refused} PHP# files were refused")),
                }
                match refused_php_files {
                    0 => {}
                    1 => refusals.push("1 plain PHP file was refused".to_string()),
                    refused => refusals.push(format!("{refused} plain PHP files were refused")),
                }
                if !refusals.is_empty() {
                    summary
                        .push_str(&format!(" {}: fix the errors and run sharp build again.", refusals.join(", and ")));
                }
                refused.extend(unreadable);
                let outcome = Outcome::new(refused, database, std::mem::take(&mut errors), summary, failed);
                let mut record = record.take().filter(|_| outcomes_kept);
                let listed = inputs.iter().map(|input| recorded(&input.path, Some(input)));
                let mut inputs: Vec<Stamp> = stamped.into_iter().chain(listed).collect();
                // A record no hosts' analysis follows holds all it will, so its bytes are made before the analysis is stored.
                let sealed = match record.as_mut() {
                    Some(record) if stores_now => {
                        record.seal(outcome.clone(), database, std::mem::take(&mut inputs))?
                    }
                    _ => None,
                };

                Ok(Some(Reported { record, outcome, inputs, sealed, written }))
            };
            // What no process reads any more is deleted while the rest is written.
            let (collected, reported) = rayon::join(collect, report);
            collected?;

            reported
        };
        let (reported, stored_now) = rayon::join(report, || marker.map(&store).transpose());
        let Some(Reported { record, outcome, inputs, sealed, mut written }) = reported? else {
            return Ok(None);
        };
        // A run that passes its analysis on stores none, and neither does one the hosts' analysis follows, which keeps
        // both, unless a host failed to load, which refuses the run before that analysis, so the next edit restores this
        // one.
        let stored = match record.as_ref() {
            Some(_) if stores_now => stored_now?.unwrap_or(false),
            Some(record) if hosts_failed() => store(record.marker)?,
            Some(_) => hosts_key.is_some(),
            None => false,
        };
        if compiled_folder.is_dir() {
            if stored {
                written.insert(compiled_folder.join(ANALYSIS_OBJECTS));
            }
            let kept: BTreeSet<PathBuf> = written
                .into_iter()
                .chain(record.as_ref().and_then(Record::marker_path))
                .chain([
                    compiled_folder.join(COMPILE_LOCK),
                    compiled_folder.join(WRITE_LOCK),
                    compiled_folder.join(SOURCES),
                    compiled_folder.join(unit::GENERATIONS),
                    compiled_folder.join(sharp::OBJECTS),
                    compiled_folder.join(task::RECORDS),
                    compiled_folder.join(test_store::STORE),
                    compiled_folder.join(test_processes::RUNNER),
                ])
                .chain(old_generations(&compiled_folder)?)
                .collect();
            clean_sources(&compiled_folder, SystemTime::now());
            delete_all_but(&compiled_folder, &kept, Some(&compiled_folder.join(PACKAGE_FOLDER)), SystemTime::now())?;
        }
        // The record is the compile's commit point, written once the analysis it names is stored. A compile the hosts'
        // analysis follows stores that analysis there, after the hosts ran, so the record waits for it.
        let (outcome, database, kept, pending) = match record {
            Some(record) if !hosts_failed() && matches!(keeping, Keeping::Hosts(_)) => {
                let marker = record.marker;
                let pending = Pending {
                    record,
                    path: record_path,
                    outcome: outcome.clone(),
                    database: database.read_only(),
                    inputs,
                };

                (outcome, database.read_only(), Some((marker, Held::default())), Some(pending))
            }
            Some(record) if sealed.is_some() => {
                let marker = record.marker;
                let written = sealed.map(|bytes| record.keep(&record_path, &bytes)).transpose()?.flatten();
                let outcome = Outcome { record: written.as_ref().map(|(hash, _)| *hash), ..outcome };

                (outcome, database.read_only(), written.map(|(_, names)| (marker, names)), None)
            }
            record => {
                let (outcome, database, kept) = finish(record, &record_path, outcome, database, inputs)?;

                (outcome, database, kept, None)
            }
        };
        write_phase.end();
        drop(writing);
        if let Some((hosts, lock, held, exclusive, recorded)) = held {
            let (changed, recorded) = match hosts_written {
                Some((changed, written)) => (Some(changed), written),
                None => (None, recorded),
            };
            hosts.hold(lock, held, exclusive, changed, recorded)?;
        }
        let loaded = match loaded_files {
            _ if reports => Loaded::Analysis(Box::new(server), issues),
            _ if hosts_key.is_some() => Loaded::Analysis(Box::new(server.unscoped()), issues),
            Some(files) => Loaded::Files(Box::new(files), server.take_scans()),
            None if keeping == Keeping::Nothing => {
                server.leak();
                Loaded::Nothing
            }
            None => Loaded::Nothing,
        };
        let kept =
            kept.map(|(marker, names)| Kept { marker, names, analysis: stored_tree, hosts_errors: None, pending });
        drop_beside((listing, sources));

        Ok(Some((outcome, database, loaded, kept)))
    };

    // A host that fails to load fails the run once the compile wrote both folders without the hosts, so the next run
    // starts from them.
    let load = |started: &Arc<ExternalAnalyzerHandle>| {
        let error = started.prepare().map_err(PluginError::from).err()?;
        let error = match reach_of_the_hosts {
            Some(reach) => reach.refusing(&loading_database, error),
            None => error,
        };

        Some(AnalysisError::from(error))
    };
    let (compiled, unloaded) = match &started {
        Some(started) => std::thread::scope(|scope| {
            let compiling = std::thread::Builder::new()
                .stack_size(configuration.stack_size)
                .spawn_scoped(scope, tail)
                .map_err(Error::BuildingRuntime)?;
            let unloaded = load(started);
            // The compile is gone only when it failed before asking.
            let _ = loaded_hosts.send(unloaded.is_some());
            let compiled = compiling.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;

            Ok::<_, Error>((compiled, unloaded))
        })?,
        None => {
            drop(loaded_hosts);

            (tail()?, None)
        }
    };
    let Some((outcome, database, loaded, kept)) = compiled else {
        return Ok(None);
    };
    let outcome = match unloaded {
        Some(error) => failed_host(error.into(), outcome)?,
        None => outcome,
    };

    Ok(Some((outcome, database, loaded, started, kept)))
}

/// The refusal of a project that has a PHP# file outside `app/` and `tests/`, spec section 35, with one `project-shape`
/// error for each, or none when every PHP# file of the project holds the shape.
/// `hosts` are the project's `[extension-hosts]` entries, whose files `workspace` resolves. `project` is the manifest
/// the command loaded, which `is_sharp_toml` says a `sharp.toml` made.
fn outside_the_shape<'a>(
    database: &Database<'_>,
    workspace: &Path,
    project: &serde_json::Value,
    is_sharp_toml: bool,
    hosts: impl Iterator<Item = &'a ExtensionHostConfiguration>,
) -> Option<Outcome> {
    let issues: Vec<Issue> = shape_refusals(database, workspace, project, is_sharp_toml, hosts)
        .into_iter()
        .map(|(issue, _)| issue)
        .collect();
    let refused = match issues.len() {
        0 => return None,
        1 => "1 PHP# file was refused".to_string(),
        count => format!("{count} PHP# files were refused"),
    };
    let summary = format!("{refused}: fix the errors and run sharp build again.");

    Some(Outcome {
        refused: true,
        ..Outcome::new(IssueCollection::from_iter(issues), database, Vec::new(), summary, true)
    })
}

/// The fixes `sharp format` applies to bring the project of `configuration` to its shape, spec section 35: those of each
/// `project-shape` error the build gives it, in the order of the errors.
///
/// # Errors
///
/// Returns the error of loading the project's files.
pub(crate) fn project_shape_fixes(configuration: &Configuration) -> Result<Vec<project_shape::ShapeFix>, Error> {
    let orchestrator = create_orchestrator(configuration, ColorChoice::Never, false, false);
    let workspace = &configuration.source.workspace;
    let (database, _) = project_database(&orchestrator, workspace)?;

    let hosts = configuration.extension_hosts.values();

    Ok(shape_refusals(&database, workspace, &configuration.project, configuration.is_sharp_toml_project, hosts)
        .into_iter()
        .flat_map(|(_, fixes)| fixes)
        .collect())
}

/// The `project-shape` error of each part of the project in `database` outside its shape, with the fixes of each.
/// `hosts` are the project's `[extension-hosts]` entries, whose files `workspace` resolves. `manifest` is the project
/// the command loaded, which `is_sharp_toml` says a `sharp.toml` made.
fn shape_refusals<'a>(
    database: &impl DatabaseReader,
    workspace: &Path,
    manifest: &serde_json::Value,
    is_sharp_toml: bool,
    hosts: impl Iterator<Item = &'a ExtensionHostConfiguration>,
) -> Vec<(Issue, Vec<project_shape::ShapeFix>)> {
    let hosts: Vec<String> = hosts
        .map(|host| {
            let file = workspace.join(&host.file);
            file.strip_prefix(workspace).unwrap_or(&file).to_string_lossy().replace('\\', "/")
        })
        .collect();
    let app_namespace =
        manifest.get("autoload").and_then(|autoload| autoload.get("psr-4")?.as_object()).and_then(|folders| {
            folders.iter().find_map(|(namespace, folder)| {
                (folder.as_str()?.trim_end_matches('/') == "app")
                    .then(|| namespace.trim_end_matches('\\').replace('\\', "."))
            })
        });
    let listed: Vec<(String, String)> = ["autoload", "autoload-dev"]
        .into_iter()
        .flat_map(|section| ["classmap", "files"].into_iter().map(move |list| (section, list)))
        .flat_map(|(section, list)| {
            manifest
                .get(section)
                .and_then(|autoload| autoload.get(list)?.as_array())
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .map(move |path| (path.to_owned(), format!("{section}.{list}")))
        })
        .collect();
    let psr4_folders = ["autoload", "autoload-dev"]
        .into_iter()
        .filter_map(|section| manifest.get(section)?.get("psr-4")?.as_object())
        .flat_map(|map| map.values())
        .flat_map(|folders| match folders {
            serde_json::Value::Array(folders) => folders.iter().filter_map(serde_json::Value::as_str).collect(),
            folder => folder.as_str().into_iter().collect::<Vec<_>>(),
        })
        .map(str::to_owned)
        .collect();
    let autoload = project_shape::Autoload { listed, psr4_folders };
    let mut refusals = project_shape::files_outside_the_shape(database, &hosts, app_namespace.as_deref(), &autoload);
    // A library's tests/ may hold files of another kind of test, as a crate's fixtures, so only a project, the type
    // sharp new writes, has its tests/ checked. A sharp.toml project's tests/ is its test folder by convention, with no
    // map to list a file in.
    if !is_sharp_toml && manifest.get("type").and_then(serde_json::Value::as_str) == Some("project") {
        refusals.extend(project_shape::unlisted_tests(workspace, &autoload));
    }

    refusals
}

/// Keeps `record` at `path`, the record of a compile whose `outcome` it prints again while every input and output is as
/// it was, with `inputs`, the stamps the compile took. An output that changes after the compile differs from the status
/// the record holds, so the next compile finds it and writes it again. Gives `outcome`, with `database`, which holds the
/// files it names, and the marker of the record it kept, or none when it kept none.
///
/// # Errors
///
/// Returns the error of writing the record.
fn finish(
    record: Option<Record>,
    path: &Path,
    mut outcome: Outcome,
    database: &Database<'_>,
    inputs: impl IntoIterator<Item = Stamp>,
) -> Result<(Outcome, ReadDatabase, Option<Marked>), Error> {
    let kept = match record {
        Some(record) => {
            let marker = record.marker;
            let written = record.write(path, outcome.clone(), database, inputs)?;
            outcome.record = written.as_ref().map(|(hash, _)| *hash);

            written.map(|(_, names)| (marker, names))
        }
        None => None,
    };

    Ok((outcome, database.read_only(), kept))
}

/// What a compile printed once it was done, which [`Record`] keeps, so a compile with nothing to do prints it again,
/// a failure included, until an input changes.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Outcome {
    /// The issues of each file the compile refused, which the checker's report prints.
    issues: IssueCollection,
    /// The id and the name of each file an issue points into, whose lines the report prints. A file of the standard
    /// library is named by its path in the project and identified by its path in the library's package, so the id
    /// can't be computed from the name.
    issue_files: Vec<(FileId, String)>,
    /// Each other error the compile found, as a PHP file someone wrote where a source's PHP file goes.
    errors: Vec<String>,
    /// The line the compile printed last.
    summary: String,
    /// Whether the compile failed, which its exit status says.
    failed: bool,
    /// Whether the compile refused the project before any analysis, for its standard library, the summary, or for a
    /// file outside its shape, so the run starts no extension host, whose code compiles against the library, and
    /// reports the refusal alone.
    refused: bool,
    /// The hash of the record that holds this outcome, or none when the compile kept none.
    #[serde(skip)]
    record: Option<[u8; 16]>,
    /// The extension host whose failure refused the run, which a fix pass leaves out to fix what made it fail.
    #[serde(skip)]
    failed_host: Option<String>,
    /// The extension host the engine refused to load, which no fix in the project changes, so a fix pass stops.
    #[serde(skip)]
    refused_host: Option<String>,
}

impl Outcome {
    /// The outcome of a compile that refused `issues`, each in a file of `database`, found `errors` beside them, and
    /// printed `summary` last, which `failed` or succeeded.
    fn new(
        issues: IssueCollection,
        database: &impl DatabaseReader,
        errors: Vec<String>,
        summary: String,
        failed: bool,
    ) -> Self {
        let issue_files = issues
            .iter()
            .flat_map(|issue| &issue.annotations)
            .filter_map(|annotation| database.get_ref(&annotation.span.file_id).ok())
            .map(|file| (file.id, String::from_utf8_lossy(&file.name).into_owned()))
            .collect::<BTreeSet<(FileId, String)>>()
            .into_iter()
            .collect();

        Self {
            issues,
            issue_files,
            errors,
            summary,
            failed,
            refused: false,
            record: None,
            failed_host: None,
            refused_host: None,
        }
    }

    /// Whether the compile refused the project before any analysis, which the run reports alone.
    pub(crate) fn refused(&self) -> bool {
        self.refused
    }

    /// The extension host whose failure refused the run, when a host's failure did.
    pub(crate) fn failed_host(&self) -> Option<&str> {
        self.failed_host.as_deref()
    }

    /// The extension host the engine refused to load, when it refused one.
    pub(crate) fn refused_host(&self) -> Option<&str> {
        self.refused_host.as_deref()
    }

    /// Prints a refusal, which the files named by its issues are in `root`, and gives the run's exit status.
    ///
    /// # Errors
    ///
    /// Returns the error of reading the files or of printing the report.
    pub(crate) fn print_refusal(
        self,
        root: &Path,
        configuration: &Configuration,
        color_choice: ColorChoice,
    ) -> Result<CommandOutcome, Error> {
        match self.report_database(root)? {
            Some(database) => self.print(database, configuration, color_choice),
            // A file the refusal names that the run can't read, as one outside the project, is named by its path.
            None => {
                for line in self.unreadable_report() {
                    tracing::error!("{line}");
                }
                tracing::error!("{}", self.summary);

                Ok(ExitCode::FAILURE.into())
            }
        }
    }

    /// Each issue of the outcome as one line that names its file by its path, for a report whose files can't be read.
    fn unreadable_report(&self) -> Vec<String> {
        self.issues
            .iter()
            .map(|issue| {
                let file = issue
                    .primary_span()
                    .and_then(|span| self.issue_files.iter().find(|(id, _)| *id == span.file_id))
                    .map_or("", |(_, name)| name.as_str());
                let code = issue.code.as_deref().map(|code| format!("[{code}]")).unwrap_or_default();

                format!("{file}: {}{code}: {}", issue.level, issue.message)
            })
            .collect()
    }

    /// The hash of the record that holds this outcome, or none when the compile kept none.
    pub(crate) fn record(&self) -> Option<[u8; 16]> {
        self.record
    }

    /// The line the compile prints last.
    pub(crate) fn summary(&self) -> &str {
        &self.summary
    }

    /// The issues of each file the compile refused, and each other error it found.
    pub(crate) fn into_parts(self) -> (IssueCollection, Vec<String>) {
        (self.issues, self.errors)
    }

    /// This outcome with `errors` beside its issues: the errors the extension hosts' analysis reported in the project's
    /// PHP# files that the compile's own analysis did not. The hosts' rules only report, so each file keeps its compiled
    /// file, and the errors fail the run.
    fn with_hosts_errors(mut self, errors: IssueCollection) -> Self {
        let (reported, them) = match errors.len() {
            0 => return self,
            1 => ("1 error".to_string(), "it"),
            count => (format!("{count} errors"), "them"),
        };
        self.issues.extend(errors);
        self.summary.push_str(&format!(
            " The extension hosts reported {reported} in PHP# files: fix {them} and run sharp build again."
        ));
        self.failed = true;

        self
    }

    /// The files the issues point into, for the report of a compile with nothing to do: each file in the project of
    /// `root`, as the compile read it, which every input being as it was keeps, under the id its issues point at it
    /// by, and each of the prelude's. None when
    /// [`read_listed`] finds one of the project's gone since the record was checked, which makes the record stale.
    ///
    /// # Errors
    ///
    /// Returns the error of [`read_listed`].
    fn report_database(&self, root: &Path) -> Result<Option<ReadDatabase>, Error> {
        let mut database = Database::new(DatabaseConfiguration::new(root, vec![], vec![], vec![], vec![]));
        let mut prelude = None;
        for (id, name) in &self.issue_files {
            let path = root.join(name);
            if let Some(contents) = read_listed(&path)? {
                let mut file = File::new(name.as_bytes().to_vec().into(), FileType::Host, Some(path), contents.into());
                file.id = *id;
                database.add(file);
                continue;
            }
            let prelude = prelude.get_or_insert_with(|| {
                Prelude::decode_database(mago_prelude::ENCODED).expect("Failed to decode embedded prelude")
            });
            let Ok(file) = prelude.get_by_name(name.as_bytes()) else {
                return Ok(None);
            };
            database.add(File::new(
                file.name.clone(),
                file.file_type,
                file.path.clone(),
                Cow::Owned(file.contents().to_vec()),
            ));
        }

        Ok(Some(database.read_only()))
    }

    /// Prints the outcome: the checker's report of each issue, with `configuration`'s editor links and in
    /// `color_choice`, its lines read from `database`, then each other error, then the summary. Gives the compile's
    /// exit status.
    ///
    /// # Errors
    ///
    /// Returns the error of printing the report.
    fn print(
        self,
        database: ReadDatabase,
        configuration: &Configuration,
        color_choice: ColorChoice,
    ) -> Result<CommandOutcome, Error> {
        if !self.issues.is_empty() {
            let reporter = Reporter::new(
                database,
                ReporterConfig {
                    target: Default::default(),
                    format: default_reporting_format(),
                    color_choice: match color_choice {
                        ColorChoice::Auto => ReportingColorChoice::Auto,
                        ColorChoice::Always => ReportingColorChoice::Always,
                        ColorChoice::Never => ReportingColorChoice::Never,
                    },
                    filter_fixable: false,
                    sort: false,
                    minimum_report_level: None,
                    editor_url: configuration.editor_url.clone(),
                    tool_version: VERSION,
                },
            );
            reporter.report(self.issues)?;
        }
        for error in &self.errors {
            tracing::error!("{error}");
        }
        if self.failed {
            tracing::error!("{}", self.summary);

            return Ok(ExitCode::FAILURE.into());
        }
        tracing::info!("{}", self.summary);

        Ok(ExitCode::SUCCESS.into())
    }
}

/// Whether the hosts' compile of the project at `root` has nothing to do: the project has no PHP# file for the hosts to
/// load, or `record`, the record of the compile's last run in the hosts' folder, stands for a compile with
/// `configuration` now, whose source files are `sources`, as [`every_input_is_current`] checks it with the run's
/// `verdicts` and `stamps`.
fn every_compiled_file_is_current(
    configuration: &Configuration,
    root: &Path,
    record: Option<&Record>,
    sources: &BTreeMap<String, Found>,
    verdicts: &Verdicts,
    stamps: &unit::Stamps,
) -> bool {
    !sources.keys().any(|name| is_project_sharp_name(name))
        || record.is_some_and(|record| every_input_is_current(record, configuration, root, sources, verdicts, stamps))
}

/// The status and hash of each file a compile wrote or kept, by name, as [`Record`] keeps them.
type Outputs = BTreeMap<String, (Status, [u8; 16])>;

/// The file in the `.sharp` folder that [`Hosted`] is kept in, beside the record, so a run that reads the record alone
/// never parses it.
const HOSTED: &str = "hosted.json";

pub(crate) struct ReadByABuild {
    pub(crate) build: Vec<PathBuf>,
    /// The marker of the record, which each record a compile writes changes.
    pub(crate) marker: i64,
    /// Each source file and folder of `build`, with its status as the compile found it.
    pub(crate) found: BTreeMap<PathBuf, Status>,
    /// Each folder the compile read, with the names it held.
    pub(crate) folders: BTreeMap<PathBuf, BTreeSet<OsString>>,
    pub(crate) hosts: Vec<PathBuf>,
    pub(crate) hosts_code: Vec<PathBuf>,
}

pub(crate) fn read_by_the_last_build(configuration: &Configuration, root: &Path) -> Option<ReadByABuild> {
    let kept = sources_folder(configuration, &root.join(unit::COMPILED_FOLDER));
    let record = RecordFile::read(kept.join(INPUTS)).record?;
    let hosted = std::fs::read(kept.join(HOSTED)).ok().and_then(|bytes| serde_json::from_slice::<Hosted>(&bytes).ok());
    let build = record
        .files
        .keys()
        .chain(record.folders.keys())
        .chain(record.inputs.iter().map(|(name, ..)| name))
        .map(|name| root.join(name))
        .collect();
    let found = record
        .files
        .iter()
        .map(|(name, (Found(status, _), _))| (root.join(name), *status))
        .chain(record.folders.iter().map(|(name, folder)| (root.join(name), folder.status())))
        .collect();
    let folders = record
        .folders
        .iter()
        .map(|(name, folder)| (root.join(name), folder.entries().iter().map(|(entry, _)| entry.into()).collect()))
        .collect();
    let (hosts, hosts_code) = hosted.map_or_else(Default::default, |hosted| {
        (hosted.paths.iter().map(|(name, ..)| root.join(name)).collect(), hosted.code)
    });

    Some(ReadByABuild { build, marker: record.marker, found, folders, hosts, hosts_code })
}

/// What the extension hosts' analysis that followed a compile left in the `.sharp` folder's [`HOSTED`] file: the marker
/// of the record it followed, the [`hosts_key`] the hosts ran under, the stamp of each path they read that the record's
/// inputs and source files don't hold, each environment variable they read from the process's own with its value, or
/// none when it was unset, the errors they reported in the project's PHP# files, and the id and name of each file those
/// errors point into. A compile that finds the same record, and every one of these unchanged, prints those errors and
/// runs no hook.
#[derive(Serialize, Deserialize)]
struct Hosted {
    marker: i64,
    key: [u8; 16],
    paths: Vec<Stamp>,
    code: Vec<PathBuf>,
    variables: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    errors: IssueCollection,
    files: Vec<(FileId, String)>,
}

impl Hosted {
    /// The hosts' run the `.sharp` folder `compiled_folder` holds, when it followed the record whose marker is `marker`.
    fn read(sources_folder: &Path, marker: i64) -> Option<Self> {
        let bytes = std::fs::read(sources_folder.join(HOSTED)).ok()?;

        serde_json::from_slice::<Self>(&bytes).ok().filter(|hosted| hosted.marker == marker)
    }

    /// Whether the hosts that left this ran under `key`, each path they read of the project at `root` has the stamp in
    /// the run's `stamps` that it holds, and the process holds each variable they read as they read it.
    fn is_current(&self, key: [u8; 16], root: &Path, stamps: &unit::Stamps) -> bool {
        self.key == key
            && self.variables.iter().all(|(name, value)| {
                let held =
                    std::str::from_utf8(name).ok().map(|name| std::env::var_os(name).map(OsString::into_encoded_bytes));

                held.as_ref() == Some(value)
            })
            && self.paths.par_iter().all(|input| input_is_current(root, stamps, input))
    }
}

/// The map `deserializer` holds, whose keys are written in order, so it is built whole in place of key by key.
fn sorted_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct Entries<V>(std::marker::PhantomData<V>);

    impl<'de, V> serde::de::Visitor<'de> for Entries<V>
    where
        V: Deserialize<'de>,
    {
        type Value = BTreeMap<String, V>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a map")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            // A damaged record may name any size.
            let mut entries = Vec::with_capacity(map.size_hint().unwrap_or_default().min(1 << 16));
            while let Some(entry) = map.next_entry()? {
                entries.push(entry);
            }

            Ok(entries.into_iter().collect())
        }
    }

    deserializer.deserialize_map(Entries(std::marker::PhantomData))
}

/// What a compile read and wrote, as [`INPUTS`] holds it: the header the compile ran under, each source file as the
/// compile found it before it read it, with the hash of the bytes it read, the stamp of each other input, and the
/// status of each file it wrote or kept right after, with the hash of its bytes.
#[derive(Serialize, Deserialize)]
struct Record {
    /// The build ID of the checker that wrote it.
    build: [u8; 16],
    /// The root of the project this compile runs in, which no record stores, so a project moved with its `.sharp`
    /// folder finds its record current.
    #[serde(skip)]
    root: PathBuf,
    /// The hash of the configuration, as [`configuration_hash`] gives it.
    configuration: [u8; 16],
    /// What the compile printed once it was done, a failure's issues and errors included.
    outcome: Outcome,
    /// The modification time of the record's own temp file, which the compile created when it started, in nanoseconds
    /// since the epoch, as the filesystem's clock gave it.
    marker: i64,
    /// Each file [`source_files`] found other than an output, by name.
    #[serde(deserialize_with = "sorted_map")]
    files: BTreeMap<String, (Found, [u8; 16])>,
    /// Each folder the compile's walk read, with its status and entries, which the next compile's walk keeps. They are
    /// stored apart, so that walk starts before the rest is decoded.
    #[serde(skip)]
    folders: ListedFolders,
    /// Each other input, as [`recorded`] holds it.
    inputs: Vec<Stamp>,
    /// The status of the file of some of `inputs`, by its place there, before the compile or one before it read it.
    statuses: Vec<(usize, Status)>,
    /// The [`unit::Stamps::statuses`] of the compile, which `statuses` is made from.
    #[serde(skip)]
    read: HashMap<Vec<u8>, Status>,
    /// Each file the compile wrote or kept, by name.
    #[serde(deserialize_with = "sorted_map")]
    outputs: Outputs,
    /// The record's own temp file, whose modification time is the marker, which the compile keeps until it is done.
    #[serde(skip)]
    marker_file: Option<tempfile::NamedTempFile>,
    /// Whether an output's status or an input's stamp couldn't be taken, so the record can't stand for the compile.
    #[serde(skip)]
    lost: bool,
}

#[cfg(test)]
impl Record {
    /// The record at `path`, or none when no record the compile reads is there.
    fn read(path: &Path) -> Option<Self> {
        Self::decode(&std::fs::read(path).ok()?)
    }
}

impl Record {
    /// Gives `stamps` the hash the record holds of each input whose file has the status the record holds, so the run
    /// doesn't read it again to find it current.
    fn give_unchanged(&self, stamps: &unit::Stamps) {
        self.statuses.par_iter().filter(|(_, status)| status.is_older_than(self.marker)).for_each(|(at, status)| {
            if let Some((path, _, hash)) = self.inputs.get(*at) {
                stamps.take_unchanged(path.as_bytes(), *status, *hash);
            }
        });
    }

    /// The record with `marker` as its marker, the start of an earlier compile whose analysis this one restored, so a
    /// later compile restores that analysis under the same key. A marker older than the compile only makes the next
    /// walk read again the folders that changed since it.
    fn with_marker(mut self, marker: i64) -> Self {
        self.marker = marker;

        self
    }

    /// The record with the folders it is stored apart from.
    fn with_folders(mut self, folders: ListedFolders) -> Self {
        self.folders = folders;

        self
    }

    /// The record `bytes` hold, or none when they hold no record the compile reads.
    #[cfg(test)]
    fn decode(bytes: &[u8]) -> Option<Self> {
        let (_, folders, rest) = Self::decode_folders(bytes)?;

        Self::decode_rest(rest).map(|record| record.with_folders(folders))
    }

    /// The marker and the folders of the record `bytes` hold, and the bytes of the rest of it.
    #[allow(clippy::little_endian_bytes)]
    fn decode_folders(bytes: &[u8]) -> Option<(i64, ListedFolders, &[u8])> {
        let (marker, record) = bytes.strip_prefix(INPUTS_START)?.split_first_chunk()?;
        let (folders, read) = bincode::serde::decode_from_slice(record, bincode::config::standard()).ok()?;

        Some((i64::from_le_bytes(*marker), folders, record.get(read..)?))
    }

    /// The record without its folders, from the bytes [`Self::decode_folders`] leaves.
    fn decode_rest(rest: &[u8]) -> Option<Self> {
        bincode::serde::decode_from_slice(rest, bincode::config::standard()).ok().map(|(record, _)| record)
    }

    /// The bytes [`Self::decode`] reads, whose marker [`stored_marker`] reads alone.
    #[allow(clippy::little_endian_bytes)]
    fn encode(&self) -> Result<Vec<u8>, Error> {
        let mut bytes = INPUTS_START.to_vec();
        bytes.extend(self.marker.to_le_bytes());
        let failed = |error| OrchestratorError::General(format!("The compile's record does not encode: {error}."));
        bytes.extend(bincode::serde::encode_to_vec(&self.folders, bincode::config::standard()).map_err(failed)?);
        bytes.extend(bincode::serde::encode_to_vec(self, bincode::config::standard()).map_err(failed)?);

        Ok(bytes)
    }

    /// Starts the record of a compile of the project at `root` with `configuration` in `folder`, before the compile
    /// reads a file: creates the record's own temp file there and takes its modification time as the marker, keeps
    /// `sources`, and stamps each input the loader and the compile read apart from the analysis. Those are the
    /// `composer.json` and `sharp.toml` of each PHP# source's folder, or of the nearest folder above it that holds one,
    /// as the loader reads it, each absent one below it, Composer's `installed.json`, the autoload maps of `autoloader`,
    /// the `.sharp` folder of each folder that holds a package's PHP# file but the standard library's, whose package
    /// holds the one PHP# compiled it into, absent unless the compile refuses it, and that package's codex, so a codex
    /// that changes makes the next compile check it again, as cargo's fingerprint of a dependency does, each from the
    /// run's `stamps`. It keeps `listed`, the folders the compile's walk read. Gives none when the temp file can't be created or an input can't
    /// be stamped, and the compile then keeps no record.
    #[allow(clippy::too_many_arguments)]
    fn start(
        configuration: &Configuration,
        root: &Path,
        sources: &BTreeMap<String, Found>,
        listed: ListedFolders,
        folder: &Path,
        autoloader: Option<&Autoloader>,
        stamps: &unit::Stamps,
    ) -> Option<Self> {
        Self::start_at(Self::mark(folder)?, configuration, root, sources, listed, autoloader, stamps)
    }

    /// The file in `folder` whose time marks the start of a compile, which the compile makes before it reads a source.
    fn mark(folder: &Path) -> Option<tempfile::NamedTempFile> {
        std::fs::create_dir_all(folder).ok()?;

        temp_file_in(folder).ok()
    }

    /// Starts a record as [`Self::start`] does, of a compile [`Self::mark`] marked the start of as `marker_file`.
    fn start_at(
        marker_file: tempfile::NamedTempFile,
        configuration: &Configuration,
        root: &Path,
        sources: &BTreeMap<String, Found>,
        listed: ListedFolders,
        autoloader: Option<&Autoloader>,
        stamps: &unit::Stamps,
    ) -> Option<Self> {
        let marker = Status::of(&marker_file.as_file().metadata().ok()?).1;
        let stamp = |path: &[u8]| stamps.stamp(path).ok().map(|input| recorded(path, input.as_ref()));
        let mut inputs = Vec::new();
        let mut folders = HashSet::new();
        let mut library_codex_stamped = false;
        let library_folder = crate::config::standard_library_folder();
        for name in sources.keys().filter(|name| mago_database::markup::is_sharp_name(name.as_bytes())) {
            for folder in root.join(name).ancestors().skip(1) {
                if !folders.insert(folder.to_path_buf()) {
                    break;
                }
                let manifest = folder.join("composer.json");
                let sharp_toml = folder.join(mago_database::project::FILE);
                inputs.push(stamp(source_name(root, &manifest).as_bytes())?);
                inputs.push(stamp(source_name(root, &sharp_toml).as_bytes())?);
                inputs.push(stamp(source_name(root, &folder.join(mago_database::project::LOCK)).as_bytes())?);
                let holds = |file: &Path| {
                    !std::fs::metadata(file).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                };
                if holds(&manifest) || holds(&sharp_toml) {
                    break;
                }
            }
            let library = library_folder.as_deref().filter(|library| Path::new(name).starts_with(library));
            match package_of(name.as_bytes()) {
                _ if let Some(library) = library => {
                    if !library_codex_stamped {
                        let codex = library.join(unit::COMPILED_FOLDER).join(LIBRARY_CODEX);
                        inputs.push(stamp(codex.to_string_lossy().as_bytes())?);
                        inputs.push(stamp(library.join("native.php").to_string_lossy().as_bytes())?);
                        library_codex_stamped = true;
                    }
                }
                Some(_) => {
                    for folder in package_compiled_folders_of(name) {
                        inputs.push(stamp(folder.as_bytes())?);
                    }
                }
                None => {}
            }
        }
        inputs.push(stamp(b"vendor/composer/installed.json")?);
        for file in mago_database::workspace::files_read(root) {
            inputs.push(stamp(source_name(root, &file).as_bytes())?);
        }
        if let Some(autoloader) = autoloader {
            let composer = autoloader.vendor().join("composer");
            for map in MAPS {
                inputs.push(stamp(source_name(root, &composer.join(map)).as_bytes())?);
            }
        }

        Some(Self {
            build: BUILD_ID,
            root: root.to_path_buf(),
            configuration: configuration_hash(configuration),
            outcome: Outcome::default(),
            marker,
            files: sources.iter().map(|(name, found)| (name.clone(), (found.clone(), [0; 16]))).collect(),
            folders: listed,
            inputs,
            statuses: Vec::new(),
            read: HashMap::default(),
            outputs: BTreeMap::new(),
            marker_file: Some(marker_file),
            lost: false,
        })
    }

    /// The path of the record's own temp file, which the compile keeps in its folder until it is done.
    /// The hash this record holds of the bytes of the source file `name`, whose status is now `found`, while that is
    /// the status it recorded and its modification time is older than the marker. A file written in the marker's tick
    /// may have changed again since without a change to its status, as git's racy-clean rule finds, so its bytes are
    /// read.
    fn source_hash(&self, name: &str, found: &Found) -> Option<[u8; 16]> {
        let (recorded, hash) = self.files.get(name)?;

        (recorded == found && found.0.is_older_than(self.marker)).then_some(*hash)
    }

    fn marker_path(&self) -> Option<PathBuf> {
        self.marker_file.as_ref().map(|file| file.path().to_path_buf())
    }

    /// Keeps the file at `path`, which the compile wrote or kept with bytes whose [`unit::source_hash`] is `hash`, as an
    /// output with its status now.
    fn output(&mut self, path: &Path, hash: [u8; 16]) {
        let on_disk = status_path(path);
        match std::fs::metadata(on_disk) {
            Ok(metadata) => {
                let name = output_name(&self.root, path);
                let status = Status::of(&metadata);
                self.files.remove(&name);
                self.outputs.insert(name, (status, hash));
            }
            Err(_) => self.lost = true,
        }
    }

    /// Keeps each file of `published`, which the compile published in the generation whose ref is `newest`, with the
    /// hash of its bytes, as an output at its path in that generation, with the status of the ref, taken once: a
    /// generation's files never change while its ref is there.
    fn generation(&mut self, newest: &Path, published: &[(PathBuf, [u8; 16])]) {
        if published.is_empty() {
            return;
        }
        let Some(status) = status_of(newest) else {
            self.lost = true;
            return;
        };
        for (path, hash) in published {
            let name = output_name(&self.root, &in_generation(&self.root, newest, path));
            self.files.remove(&name);
            self.outputs.insert(name, (status, *hash));
        }
    }

    /// Writes the record to `path` once the compile is done with `outcome`: hashes each source file's bytes as
    /// `database` read them, or as the file holds them when the database didn't read it, and adds `inputs`, the stamps
    /// the compile took. Each output keeps the status [`Self::output`] took when the compile wrote or kept it, so an
    /// output that changes after that, as a file someone swapped in or a compile that ran at once changes it, differs
    /// from its record, and the next compile writes it again. A compile one of whose outputs had no status keeps no
    /// record. Gives the hash of the record's bytes, which the run holds in place of reading the record back, and the
    /// files and inputs it holds, or none when it keeps no record.
    ///
    /// # Errors
    ///
    /// Returns the error of reading a file or of writing the record.
    fn write(
        mut self,
        path: &Path,
        outcome: Outcome,
        database: &impl DatabaseReader,
        inputs: impl IntoIterator<Item = Stamp>,
    ) -> Result<Option<Sealed>, Error> {
        match self.seal(outcome, database, inputs)? {
            Some(bytes) => self.keep(path, &bytes),
            None => Ok(None),
        }
    }

    /// The first half of [`Self::write`]: completes the record and gives its bytes, or none when it can't stand for the
    /// compile.
    ///
    /// # Errors
    ///
    /// Returns the error of reading a file or of encoding the record.
    fn seal(
        &mut self,
        outcome: Outcome,
        database: &impl DatabaseReader,
        inputs: impl IntoIterator<Item = Stamp>,
    ) -> Result<Option<Vec<u8>>, Error> {
        if self.lost {
            return Ok(None);
        }
        let mut files = BTreeMap::new();
        for (name, (found, _)) in std::mem::take(&mut self.files) {
            let hash = match database.get_by_name(name.as_bytes()) {
                // A file the compile couldn't read keeps no hash, so the next compile reads it again.
                Ok(file) if file.read_error().is_some() => continue,
                Ok(file) => file.source_hash(),
                Err(_) => match read_listed(&self.root.join(&name))? {
                    Some(bytes) => unit::source_hash(&bytes),
                    None => continue,
                },
            };
            files.insert(name, (found, hash));
        }
        self.inputs.extend(inputs);
        self.inputs.retain(|(path, ..)| !files.contains_key(path));
        self.inputs.sort_unstable();
        self.inputs.dedup();
        let read = std::mem::take(&mut self.read);
        let status = |path: &String| read.get(path.as_bytes()).copied();
        self.statuses =
            self.inputs.iter().enumerate().filter_map(|(at, (path, ..))| Some((at, status(path)?))).collect();
        self.files = files;
        self.outcome = outcome;

        self.encode().map(Some)
    }

    /// The other half of [`Self::write`]: writes `bytes`, which [`Self::seal`] gave, to `path`.
    ///
    /// # Errors
    ///
    /// Returns the error of writing the record.
    fn keep(mut self, path: &Path, bytes: &[u8]) -> Result<Option<Sealed>, Error> {
        let Some(file) = self.marker_file.take() else {
            return Ok(None);
        };

        match rename_into(path, file, bytes) {
            // A compile that ran at once deleted the record's temp file with the other files it didn't write, so the
            // folder may hold its outputs, and this compile keeps no record.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            written => {
                written.map_err(|error| DatabaseError::io(IOAction::WriteFile, path, error))?;

                let names = Held { files: std::mem::take(&mut self.files), inputs: std::mem::take(&mut self.inputs) };

                Ok(Some((unit::source_hash(bytes), names)))
            }
        }
    }
}

/// A record that is never written deletes its temp file, and then its folder when that holds nothing else, as the
/// `.sharp` folder of a project whose first compile had a file refused by the law checker doesn't, so no compile leaves
/// an empty folder.
impl Drop for Record {
    fn drop(&mut self) {
        if let Some(file) = self.marker_file.take() {
            let folder = file.path().parent().map(Path::to_path_buf);
            drop(file);
            if let Some(folder) = folder {
                // Fails, as it should, while the folder holds a file.
                let _ = std::fs::remove_dir(folder);
            }
        }
    }
}

/// Whether `record` stands for a compile of the project at `root` with `configuration` now, whose source files are
/// `sources`: its header names this checker build, `root` and `configuration`, it holds the same source files at the
/// same real paths, each output is unchanged, each other input's stamp in the run's `stamps` is the one it holds, and
/// each source file is unchanged. A source file is unchanged when its status is and its modification time is older than
/// the record's marker, or else when its bytes hash as the compile's did. A status that changed only makes the file's
/// bytes hashed, as git hashes a racily clean file of its index, so a write in the same tick as the compile's read is
/// caught. An output is unchanged when its status is, or else when its bytes hash the same. The run's `verdicts` tell each output's status. A record that can't be checked is not current, and the full compile
/// reports what fails.
fn every_input_is_current(
    record: &Record,
    configuration: &Configuration,
    root: &Path,
    sources: &BTreeMap<String, Found>,
    verdicts: &Verdicts,
    stamps: &unit::Stamps,
) -> bool {
    every_input_but_the_sources_is_current(record, configuration, root, verdicts, stamps)
        && the_sources_are_current(record, root, sources, verdicts, stamps)
}

/// Whether `record` stands for a compile of the project at `root` with `configuration` now in all but its source
/// files: the analysis it left holds, as [`the_analysis_is_current`] finds it, and each output is unchanged, as the
/// run's `verdicts` find it, as [`every_input_is_current`] checks them.
fn every_input_but_the_sources_is_current(
    record: &Record,
    configuration: &Configuration,
    root: &Path,
    verdicts: &Verdicts,
    stamps: &unit::Stamps,
) -> bool {
    let generation = stamps.generation();

    the_analysis_is_current(record, configuration, root, stamps)
        && record.outputs.iter().all(|(name, output)| {
            let path = output_path(root, &generation, name);
            is_unchanged(&path, Some(output), verdicts) || verdicts.hashes_as(&path, &output.1)
        })
}

/// Whether the analysis the compile of `record` left in [`ANALYSIS`] stands for the project at `root` with
/// `configuration` now: the record's header names this checker build and `configuration`, and each input's stamp in the
/// run's `stamps`, the source files and their folders' listings aside, is the one it holds. A compile rechecks the
/// sources from that analysis. The outputs don't count, since a compile of another [`sources_folder`] writes its own
/// over them, and no analysis reads one.
fn the_analysis_is_current(record: &Record, configuration: &Configuration, root: &Path, stamps: &unit::Stamps) -> bool {
    record.build == BUILD_ID
        && record.configuration == configuration_hash(configuration)
        && record
            .inputs
            .par_iter()
            .filter(|(path, ..)| !path.ends_with(unit::SOURCE_LISTING))
            .all(|input| input_is_current(root, stamps, input))
}

/// Whether each folder listing among `record`'s inputs, which a source file joining or leaving its folder changes, has
/// the stamp in the run's `stamps` that it holds, as [`every_input_is_current`] checks them. A listing belongs with the
/// source files, so a compile whose sources changed restores the analysis its last compile left.
fn the_listings_are_current(record: &Record, root: &Path, stamps: &unit::Stamps) -> bool {
    record
        .inputs
        .par_iter()
        .filter(|(path, ..)| path.ends_with(unit::SOURCE_LISTING))
        .all(|input| input_is_current(root, stamps, input))
}

/// Whether the recorded input `(path, size, hash)` of the project at `root` has that stamp in the run's `stamps`.
fn input_is_current(root: &Path, stamps: &unit::Stamps, (path, size, hash): &Stamp) -> bool {
    if (*size, *hash) == (0, [0; 16]) && stamps.is_unlisted(path.as_bytes()) {
        return true;
    }
    match stamps.stamp(path.as_bytes()) {
        Ok(Some(input)) => (input.size, input.hash) == (*size, *hash),
        // On a disk that ignores case, the loader reads a file whose name differs only in case.
        Ok(None) => (*size, *hash) == (0, [0; 16]) && !root.join(path).exists(),
        Err(_) => false,
    }
}

/// Whether `record` holds the source files `sources` of the project at `root`, and no other, each unchanged, and each
/// folder listing among its inputs with the stamp in the run's `stamps` that it holds, as [`every_input_is_current`]
/// checks them.
fn the_sources_are_current(
    record: &Record,
    root: &Path,
    sources: &BTreeMap<String, Found>,
    verdicts: &Verdicts,
    stamps: &unit::Stamps,
) -> bool {
    let found: Vec<(&String, &Found)> =
        sources.iter().filter(|(name, _)| !record.outputs.contains_key(name.as_str())).collect();

    found.len() == record.files.len()
        && found.iter().all(|(name, found)| the_source_is_current(record, root, name, found, verdicts))
        && the_listings_are_current(record, root, stamps)
}

/// Whether `record` holds the source file `name` of the project at `root`, which the run found as `found`, at the same
/// real path and unchanged: by its status, when the file was last written before the record's compile started, or else
/// by the hash of its bytes, which the run's `verdicts` take once.
fn the_source_is_current(
    record: &Record,
    root: &Path,
    name: &str,
    Found(status, real): &Found,
    verdicts: &Verdicts,
) -> bool {
    record.files.get(name).is_some_and(|(Found(recorded, recorded_real), hash)| {
        real == recorded_real
            && ((status == recorded && status.is_older_than(record.marker))
                || verdicts.hashes_as(&root.join(name), hash))
    })
}

/// The marker of the record `sources_folder` holds, which keys the analysis it stores, or none when
/// it holds no record the compile reads.
#[allow(clippy::little_endian_bytes)]
fn stored_marker(sources_folder: &Path) -> Option<i64> {
    let bytes = std::fs::read(sources_folder.join(INPUTS)).ok()?;

    bytes.strip_prefix(INPUTS_START)?.first_chunk().map(|marker| i64::from_le_bytes(*marker))
}

/// The key of the analysis a compile with `configuration` writes beside its record, whose marker is `marker`: this
/// checker build, the configuration's hash and the marker, so the analysis stands only for the compile whose record
/// holds, whose other inputs' stamps that record checks.
#[allow(clippy::little_endian_bytes)]
fn analysis_key(configuration: &Configuration, marker: i64) -> Vec<u8> {
    let mut key = BUILD_ID.to_vec();
    key.extend(configuration_hash(configuration));
    key.extend(marker.to_le_bytes());

    key
}

/// Whether the file at `path`, an output a compile recorded as `output`, is the one it wrote, as the run's `verdicts`
/// find it: its status is the one recorded.
fn is_unchanged(path: &Path, output: Option<&(Status, [u8; 16])>, verdicts: &Verdicts) -> bool {
    output.is_some_and(|(status, _)| verdicts.held(path, *status))
}

/// The hash a file's bytes were checked against, and whether they hashed as it.
type Checked = ([u8; 16], bool);

/// The run's verdict on each source file and each output a compile recorded, taken the first time the run checks it, as
/// [`unit::Stamps`] takes each input's stamp once in the run: whether its status was the recorded one, and whether its
/// bytes hashed as recorded, where the status says nothing. Nothing writes a source file or an output between a run's checks of it, so each later
/// check reads the first one's verdict, and the run reads a file's bytes at most once to find whether it changed.
struct Verdicts {
    /// Whether the status of each output the run checked was the recorded one, by the bytes of its status path.
    held: Mutex<HashMap<Vec<u8>, bool>>,
    /// The hash each file the run hashed was checked against, and whether its bytes hashed as that, by the bytes of its
    /// path.
    hashed: Mutex<HashMap<Vec<u8>, Checked>>,
}

impl Verdicts {
    /// A run's table of verdicts.
    fn new() -> Self {
        Self { held: Mutex::default(), hashed: Mutex::default() }
    }

    /// Whether the bytes of the file at `path` hash to `hash`, as `unit::source_hash` hashes them, read once in the run
    /// for each path and hash.
    fn hashes_as(&self, path: &Path, hash: &[u8; 16]) -> bool {
        let key = path.as_os_str().as_encoded_bytes();
        if let Some((checked, hashed)) = self.hashed.lock().unwrap_or_else(PoisonError::into_inner).get(key)
            && checked == hash
        {
            return *hashed;
        }
        let hashed = read_output(path).is_some_and(|bytes| unit::source_hash(&bytes) == *hash);
        self.hashed.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_vec(), (*hash, hashed));

        hashed
    }

    /// Whether the status of the output at `path`, the status of its [`status_path`], is `recorded`, read once in the
    /// run for each status path.
    fn held(&self, path: &Path, recorded: Status) -> bool {
        let on_disk = status_path(path);
        let key = on_disk.as_os_str().as_encoded_bytes();
        if let Some(held) = self.held.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return *held;
        }
        let held = std::fs::metadata(on_disk).is_ok_and(|metadata| Status::of(&metadata) == recorded);
        self.held.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_vec(), held);

        held
    }
}

/// An input as [`Record`] holds it: its path, size and hash, both zero when no file is there.
type Stamp = (String, u64, [u8; 16]);

/// The `stamp` a compile takes, which stamps each input it is given from the run's `stamps`, and keeps the stamp in
/// `stamped`, from whichever thread stamps it.
fn recording_stamp<'a>(
    stamps: &'a unit::Stamps,
    stamped: &'a Mutex<Vec<Stamp>>,
) -> impl Fn(&[u8]) -> Result<Option<unit::Input>, DatabaseError> + Sync + 'a {
    move |path| {
        let input = stamps.stamp(path)?;
        let stamp = recorded(path, input.as_ref());
        stamped.lock().unwrap_or_else(PoisonError::into_inner).push(stamp);

        Ok(input)
    }
}

/// The stamps [`recording_stamp`] kept, in path order, which no order of the threads that took them changes.
fn in_path_order(stamped: Mutex<Vec<Stamp>>) -> Vec<Stamp> {
    let mut stamped = stamped.into_inner().unwrap_or_else(PoisonError::into_inner);
    stamped.sort_unstable();

    stamped
}

/// The stamp of the input at `path`, as [`unit::Stamps::stamp`] gave it.
fn recorded(path: &[u8], input: Option<&unit::Input>) -> Stamp {
    match input {
        Some(input) => (String::from_utf8_lossy(&input.path).into_owned(), input.size, input.hash),
        None => (String::from_utf8_lossy(path).into_owned(), 0, [0; 16]),
    }
}

/// A source file as [`source_files`] finds it: its status, and the name of its real path when that differs from its
/// own, as a file reached through a link has.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Found(Status, Option<String>);

/// The hash of the settings of `configuration` that change what a compile writes: the PHP version, the sources, and the
/// parser's settings, from their debug form, which holds every field. The hash holds no path of the project's own
/// folder, so a copy of the project shares its compile: the sources' workspace is left empty. The extension hosts, the
/// threads, the stack size, the version checks, the editor URL and the command-line flags change nothing a compile
/// writes, since every compile lowers from the analysis without the hosts, and the hosts'
/// analysis after it only reports, so runs that differ only there share one compile. [`hosts_key`] keys the hosts'.
fn configuration_hash(configuration: &Configuration) -> [u8; 16] {
    let Configuration { php_version, source, parser, .. } = configuration;
    let mut source = source.clone();
    source.workspace = PathBuf::new();
    // A build that reads one generated file of the compiled folder besides the project writes what a build of the project
    // alone does, so the folder's entries stay out of the hash, and the one entry that stands for the whole project, `.`,
    // is no entry, as a build with no `paths` reads the whole project too.
    source.paths.retain(|path| !Path::new(path).starts_with(unit::COMPILED_FOLDER));
    if source.paths == ["."] {
        source.paths.clear();
    }

    unit::source_hash(format!("{php_version:?}{source:?}{parser:?}").as_bytes())
}

/// The key the analysis with the extension hosts of `configuration` is stored under after the [`analysis_key`] of the
/// compile it follows: the hash of each enabled host's name, file, environment and PHP settings and of each file of its
/// code, as [`host_source_files`] names them, so a changed host, or a changed rule of it, analyzes every file again once.
pub(crate) fn hosts_key(configuration: &Configuration) -> [u8; 16] {
    let hosts: Vec<String> = configuration
        .extension_hosts
        .iter()
        .filter(|(_, host)| host.enabled)
        .map(|(name, host)| {
            let code: Vec<(PathBuf, Option<[u8; 16]>)> = host_source_files(name, host)
                .into_iter()
                .map(|file| {
                    let hash = std::fs::read(&file).ok().map(|bytes| unit::source_hash(&bytes));
                    (file.strip_prefix(host.directory()).map(Path::to_path_buf).unwrap_or(file), hash)
                })
                .collect();
            format!("{name}{:?}{:?}{:?}{code:?}", host.file, host.environment, host.ini)
        })
        .collect();

    unit::source_hash(format!("{hosts:?}").as_bytes())
}

/// `configuration` with no extension host, as the compile before the hosts' analysis runs with it.
fn without_hosts(configuration: &Configuration) -> Configuration {
    let mut without_hosts = configuration.clone();
    without_hosts.extension_hosts.clear();

    without_hosts
}

/// Each file the loader reads, as the walk of `listing` found it, by the name the database gives it, as [`Found`]
/// holds it: its status, from the metadata the walk read before any file was read, and its real path's name when that
/// differs. Each file `autoloader`'s maps serve is left out, which the record stamps when the analysis reads it.
fn source_files(root: &Path, listing: &Listing, autoloader: Option<&Autoloader>) -> BTreeMap<String, Found> {
    let mut files = BTreeMap::new();
    for listed in listing.files() {
        if autoloader.is_some_and(|autoloader| autoloader.serves(&listed.path)) {
            continue;
        }
        let name = source_name(root, &listed.path);
        let real = Some(source_name(root, &listed.real)).filter(|real| *real != name);
        files.insert(name, Found(Status::of(&listed.metadata), real));
    }

    files
}

/// The path below a generation of the `.sharp` folder of `root` that `path` names, none when it names no file of one.
fn below_generation<'path>(root: &Path, path: &'path Path) -> Option<&'path Path> {
    let below = path.strip_prefix(root.join(unit::COMPILED_FOLDER).join(unit::GENERATIONS)).ok()?;
    let mut parts = below.components();
    parts.next()?;

    Some(parts.as_path())
}

/// The file at `path`, at the same path in `generation` when it is a file of another generation of the `.sharp` folder
/// of `root`, as a compile's own files are in the generation it published.
fn in_generation(root: &Path, generation: &Path, path: &Path) -> PathBuf {
    below_generation(root, path).map_or_else(|| path.to_path_buf(), |below| generation.join(below))
}

/// The name the record of a compile keeps the output at `path` under: the name [`source_name`] gives, with no
/// generation's number in it, so each compile finds the outputs of the generation before its own.
fn output_name(root: &Path, path: &Path) -> String {
    let mut name = source_name(root, path);
    if let Some(numbered) = name.strip_prefix(GENERATIONS_PREFIX.as_str()) {
        let number = numbered.find('/').map_or(numbered.len(), |slash| slash + 1);
        let start = GENERATIONS_PREFIX.len();
        name.replace_range(start..start + number, "");
    }

    name
}

/// The start of the name [`source_name`] gives each file of a generation of the `.sharp` folder.
static GENERATIONS_PREFIX: LazyLock<String> =
    LazyLock::new(|| format!("{}/{}/", unit::COMPILED_FOLDER, unit::GENERATIONS));

/// The file the record of a compile keeps under `name`, an [`output_name`]: in `generation`, a generation of the
/// `.sharp` folder of `root`, when the name is of a generation's file.
fn output_path(root: &Path, generation: &Path, name: &str) -> PathBuf {
    name.strip_prefix(GENERATIONS_PREFIX.as_str()).map_or_else(|| root.join(name), |below| generation.join(below))
}

/// The name the database gives the file at `path` in the project at `root`, as [`File::logical_name`] gives it.
/// Whether the source `name` is a PHP# file of the project, as the library beside sharp, named by its absolute path,
/// is not.
fn is_project_sharp_name(name: &str) -> bool {
    mago_database::markup::is_sharp_name(name.as_bytes()) && !Path::new(name).is_absolute()
}

fn source_name(root: &Path, path: &Path) -> String {
    String::from_utf8_lossy(&File::logical_name(root, path)).into_owned()
}

/// The standard library the project's files compile against: the native fingerprint its `native.php` gives, which the
/// engine compares with its own, and sharp's release. A library that declares no native bodies compiles against none,
/// an all-zero fingerprint.
pub(crate) fn standard_library(root: &Path, database: &impl DatabaseReader) -> Result<unit::Library, String> {
    let Some(file) = database.files().find(|file| file.is_standard_library) else {
        return Ok(unit::Library::default());
    };
    let Some(package) = library_package(root, &file) else {
        return Ok(unit::Library::default());
    };

    let native = package.join("native.php");
    if !native.exists() {
        return Ok(unit::Library::default());
    }
    let fingerprint = std::fs::read_to_string(&native).ok().and_then(|code| {
        let hex = code.split_once("'fingerprint' => '")?.1.get(..32)?;
        let mut fingerprint = [0; 16];
        for (byte, pair) in fingerprint.iter_mut().zip(hex.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }

        Some(fingerprint)
    });
    let Some(native_fingerprint) = fingerprint else {
        return Ok(unit::Library::default());
    };

    Ok(unit::Library { native_fingerprint, version: VERSION.as_bytes().to_vec() })
}

/// The folder of the standard library that holds `file`, a file of the standard library of the project at `root`: the
/// folder above it that holds the library's `composer.json`.
fn library_package(root: &Path, file: &File) -> Option<PathBuf> {
    let source = source_path(root, file);

    source.ancestors().skip(1).find(|folder| folder.join("composer.json").is_file()).map(Path::to_path_buf)
}

/// The checker the standard library's generation names: the release `VERSION`, which every `mago` of that release
/// on every platform reads, or, in a build that names no release, that version with the layout of the entries the
/// build stores, which every binary built from one tree shares, so a library a build of another layout compiled is
/// refused rather than decoded.
fn library_checker() -> [u8; 16] {
    if VERSION == env!("CARGO_PKG_VERSION") {
        unit::release_checker(&format!("{VERSION} {:032x}", mago_build_id::LAYOUT_ID))
    } else {
        unit::release_checker(VERSION)
    }
}

/// What a refusal of the installed standard library says to do.
const REINSTALL: &str = "Reinstall PHP#.";

/// The standard library's codex, which the project's analysis takes the library from: the one PHP# wrote at its release
/// into the `.sharp` folder of the library's package, beside a compiled file of each of the library's files, which the
/// engine runs. None when the project installs no standard library, or holds the library's own sources, as the
/// library's package does.
///
/// Fails when the folder lacks the codex or a compiled file of a library file, when another release wrote one, since
/// the library's code is the code of the release that compiled it, or when the codex was compiled from other sources
/// than the library's files beside it, as a crate whose hash differs from the one its dependent recorded is refused.
///
/// `sharp/bin/package-library` lists what a package's `.sharp` folder ships for this function and the engine to read,
/// so a change to what they read changes that list with it.
pub(crate) fn library_codex(root: &Path, database: &impl DatabaseReader) -> Result<Option<Arc<LibraryCodex>>, String> {
    let library: Vec<Arc<File>> =
        database.files().filter(|file| file.is_standard_library && file.file_type == FileType::Builtin).collect();
    let Some(first) = library.first() else {
        return Ok(None);
    };
    let Some(package) = library_package(root, first) else {
        return Ok(None);
    };
    let folder = package.join(unit::COMPILED_FOLDER);
    let path = folder.join(LIBRARY_CODEX);
    // SAFETY: a release lays its library out in a folder of its own, and a compile of the library renames a new codex over
    // the last one.
    let Ok(bytes) = (unsafe { MappedFile::open(&path) }) else {
        return Err(format!("{} is missing, so the PHP# standard library can't be read. {REINSTALL}", path.display()));
    };
    let bytes = Bytes::from_owner(bytes);
    // The files beside the codex are checked while it is decoded.
    let (decoded, (sources, checked)) = rayon::join(
        || LibraryCodex::decode(&bytes, VERSION),
        || {
            let sources = library_sources(root, &package, &library);

            (sources, library_files(root, &package, &library))
        },
    );
    let (mut codex, compiled_from) = decoded.map_err(|error| match error {
        CodexError::OtherRelease(release) => format!(
            "This project's PHP# standard library was compiled by PHP# {release}, and mago is {VERSION}. {REINSTALL}"
        ),
        CodexError::Unreadable => format!("{} is damaged. {REINSTALL}", path.display()),
    })?;
    if compiled_from != sources {
        return Err(format!(
            "This project's PHP# standard library doesn't match its compiled codex: the codex was compiled from other \
             sources. {REINSTALL}"
        ));
    }
    codex.relocate(checked?);

    Ok(Some(Arc::new(codex)))
}

/// Each of `library`, the standard library's files in the folder `package`, by the ID the release gave it, with the ID
/// and the name the project at `root` gives it, which names it from its own folder. Fails when the package's `.sharp`
/// folder lacks the compiled file of one, or another release wrote it.
fn library_files(
    root: &Path,
    package: &Path,
    library: &[Arc<File>],
) -> Result<HashMap<FileId, (FileId, Vec<u8>)>, String> {
    let release = library_checker();
    let generation = unit::newest_generation(&package.join(unit::COMPILED_FOLDER));
    let stamps = generation.join(unit::GENERATION_INPUTS);
    let released = read_in_generation(&generation, &stamps).ok().flatten();
    if !released.as_deref().and_then(unit::generation_header).is_some_and(|(header, _)| header.checker == release) {
        return Err(format!(
            "{} was compiled by another release of PHP#, and mago is {VERSION}. {REINSTALL}",
            stamps.display()
        ));
    }
    let mut moved: HashMap<FileId, (FileId, Vec<u8>)> = HashMap::default();
    let mut compiled_files: Vec<(PathBuf, PathBuf)> = Vec::new();
    for file in library {
        let source = source_path(root, file);
        let Ok(relative) = source.strip_prefix(package) else {
            continue;
        };
        moved.insert(released_id(root, package, file), (file.id, file.name.to_vec()));
        compiled_files.push((generation.join(relative).with_extension("sharpc"), source));
    }
    let held = sharp::generation_has_files(
        &generation,
        compiled_files
            .iter()
            .map(|(compiled, _)| bytes_under(&generation, compiled).map_or(compiled.as_path(), path_of)),
    );
    if !held.unwrap_or(false) {
        for (compiled, source) in &compiled_files {
            if !has_in_generation(&generation, compiled) {
                return Err(format!(
                    "{} is missing, so {} can't run. {REINSTALL}",
                    compiled.display(),
                    source.display()
                ));
            }
        }
    }

    Ok(moved)
}

/// The ID the release gave `file`, a standard library file of the project at `root`, whose package is the folder
/// `package`: the release named each library file from the package's folder, and the project names it from its own.
fn released_id(root: &Path, package: &Path, file: &File) -> FileId {
    FileId::new(&File::logical_name(package, &source_path(root, file)))
}

/// The hash of `library`, the standard library's PHP# files of the project at `root`, whose package is the folder
/// `package`: each file's name in the package and the hash of its bytes, in name order, so the codex a release writes names the
/// sources it was compiled from, and a project's compile finds whether the library beside the codex is those sources.
#[allow(clippy::little_endian_bytes)]
fn library_sources(root: &Path, package: &Path, library: &[Arc<File>]) -> [u8; 16] {
    let mut sources: Vec<(Vec<u8>, [u8; 16])> = library
        .iter()
        .map(|file| (File::logical_name(package, &source_path(root, file)), file.source_hash()))
        .collect();
    sources.sort_unstable();
    let mut bytes = Vec::new();
    for (name, hash) in sources {
        bytes.extend((name.len() as u64).to_le_bytes());
        bytes.extend(name);
        bytes.extend(hash);
    }

    unit::source_hash(&bytes)
}

/// The inputs of the listener table, stamped as the engine reads them, which it checks only while it compiles on
/// demand: every PHP# file, which an `on` clause or a module binding the dispatcher may join, and the listing of the
/// folder of each and of each folder above it, which a PHP# file or a namespace folder joining or leaving changes, each
/// as `stamp` gives it. A project with no PHP# file has none.
fn listener_inputs(
    database: &impl DatabaseReader,
    stamp: impl Fn(&[u8]) -> Result<Option<unit::Input>, DatabaseError> + Sync,
) -> Result<Vec<unit::Input>, Error> {
    let mut paths = BTreeSet::new();
    for file in database.files().filter(|file| file.file_type == FileType::Host && Dialect::of(file).is_sharp()) {
        paths.insert(file.name.to_vec());
        let mut folder = &file.name[..];
        while let Some(slash) = folder[..folder.len().saturating_sub(1)].iter().rposition(|byte| *byte == b'/') {
            folder = &folder[..=slash];
            paths.insert([folder, unit::SOURCE_LISTING.as_bytes()].concat());
        }
        paths.insert(unit::SOURCE_LISTING.as_bytes().to_vec());
    }

    let paths: Vec<Vec<u8>> = paths.into_iter().collect();
    // Stamped at once, and the first file in order that can't be read is the one named, as one after another.
    let stamped: Vec<Result<Option<unit::Input>, DatabaseError>> = paths.par_iter().map(|path| stamp(path)).collect();
    let stamped: Vec<Option<unit::Input>> = stamped.into_iter().collect::<Result<_, _>>()?;

    Ok(stamped.into_iter().flatten().collect())
}

/// Whether the listener table names the lines, families and listeners of `file_id`, a file of `database`: one the compile
/// `accepted`, or one of the standard library, which PHP# compiled at its release.
fn in_listener_table(accepted: &HashSet<FileId>, database: &Database<'_>, file_id: &FileId) -> bool {
    accepted.contains(file_id) || database.get_ref(file_id).is_ok_and(|file| file.is_standard_library)
}

/// The registry, one JSON object the engine decodes once per process. Its `inputs` are the files whose change makes the
/// registry out of date, each as its workspace-relative path, size, modification time and hash. Its `listeners` are one
/// row per listener, in the order the engine runs them, of its class, its method, the events its `on` clause lists, and
/// whether it takes the event. Its `dispatcher` is the namespace, in lowercase, of the app's modules whose binding of
/// the dispatcher serves the whole app, or `null`. Its `packages` are the folders Composer installs the project's
/// packages in, as [`package_folders`] gives them, in which the engine finds a plain PHP method's own package, spec
/// section 29. Its `attributes` are, for each plain PHP class, method and function an `extern` line gives attributes,
/// the files whose lines do, which the engine compiles when reflection reads its attributes, spec section 29. A class
/// is keyed by its full name, a method as `class::method`, and a function as `function()`, each in lowercase. Its
/// `effects` are, keyed the same way, the effects the first `extern` line of each plain PHP class and method declares,
/// the standard library's included, by their dotted full names, or `null` for a line that says `uses any`, which
/// `Method.createDelegate` holds a plain PHP method to, spec section 25. Its `tags` are, for each family, spec section
/// 10, under its full name, the key its `[Tag]` names and each variant's class under the variant's name, which a
/// family's `parse` and `withTag` read. Its `modules` are the classes of the base modules of each namespace, under the
/// namespace in lowercase, and those of its environment modules, under the namespace, a space and the environment's
/// name, which the engine loads for a class of the namespace or of a namespace below it wherever the class's file is,
/// spec section 32. Each module's class is the one `classes.php` maps its file to, from `compiled`, so a module whose
/// file declares no class, as one with no bindings, has none to read. Its `tools` are, for each class with methods
/// marked `[McpTool]`, under its full name, each tool's name, method, description and the full name of the struct it
/// takes, which `routes.mcp` lists and calls, spec section 29.
#[allow(clippy::too_many_arguments)]
fn listener_table(
    inputs: &[unit::Input],
    listeners: &[&Listener],
    dispatcher: Option<Word>,
    packages: &[String],
    externs: &[&ExternAttributes],
    effects: &[ExternEffects],
    families: &[&Family],
    servers: &[&McpServer],
    modules: &[RecordedModule],
    compiled: &CompiledFiles,
) -> Vec<u8> {
    let mut table = b"{\"inputs\": [".to_vec();
    for (index, input) in inputs.iter().enumerate() {
        let hash = hex(input.hash);
        json_entry(&mut table, index);
        table.push(b'[');
        json_string(&mut table, &input.path);
        table.extend_from_slice(format!(", {}, {}, \"{hash}\"]", input.size, input.mtime_ns).as_bytes());
    }
    table.extend_from_slice(b"\n],\n\"listeners\": [");
    for (index, listener) in listeners.iter().enumerate() {
        json_entry(&mut table, index);
        table.push(b'[');
        json_string(&mut table, listener.class.as_bytes());
        table.extend_from_slice(b", ");
        json_string(&mut table, listener.method.as_bytes());
        table.extend_from_slice(b", ");
        json_list(&mut table, listener.events.iter().map(String::as_bytes));
        table.extend_from_slice(format!(", {}]", listener.takes_event).as_bytes());
    }
    table.extend_from_slice(b"\n],\n\"dispatcher\": ");
    match dispatcher {
        Some(namespace) => json_string(&mut table, namespace.as_bytes()),
        None => table.extend_from_slice(b"null"),
    }
    table.extend_from_slice(b",\n\"packages\": [");
    for (index, folder) in packages.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, folder.as_bytes());
    }
    // `externs` holds each declaration's lines together.
    let mut declarations: Vec<(Word, Vec<Word>)> = Vec::new();
    for line in externs {
        match declarations.last_mut() {
            Some((declaration, files)) if *declaration == line.declaration => files.push(line.file),
            _ => declarations.push((line.declaration, vec![line.file])),
        }
    }
    table.extend_from_slice(b"\n],\n\"attributes\": {");
    for (index, (declaration, files)) in declarations.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, declaration.as_bytes());
        table.extend_from_slice(b": ");
        json_list(&mut table, files.iter().map(Word::as_bytes));
    }
    table.extend_from_slice(b"\n},\n\"effects\": {");
    for (index, declared) in effects.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, declared.declaration.as_bytes());
        table.extend_from_slice(b": ");
        match &declared.effects {
            Some(listed) => json_list(&mut table, listed.iter().map(String::as_bytes)),
            None => table.extend_from_slice(b"null"),
        }
    }
    table.extend_from_slice(b"\n},\n\"tags\": {");
    for (index, family) in families.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, family.class.as_bytes());
        table.extend_from_slice(b": [");
        json_string(&mut table, family.key.as_bytes());
        table.extend_from_slice(b", {");
        for (place, (name, variant)) in family.variants.iter().enumerate() {
            if place > 0 {
                table.extend_from_slice(b", ");
            }
            json_string(&mut table, name.as_bytes());
            table.extend_from_slice(b": ");
            json_string(&mut table, variant.as_bytes());
        }
        table.extend_from_slice(b"}]");
    }
    // `modules` holds each key's modules together.
    let classes: BTreeMap<&[u8], Word> = compiled.classes().map(|(class, file)| (file, class)).collect();
    let mut keyed: Vec<(String, Vec<Word>)> = Vec::new();
    for module in modules {
        let Some(&class) = classes.get(module.file.as_bytes()) else {
            continue;
        };
        let key = match module.environment {
            Some(environment) => format!("{} {environment}", module.namespace),
            None => module.namespace.to_string(),
        };
        match keyed.last_mut() {
            Some((last, classes)) if *last == key => classes.push(class),
            _ => keyed.push((key, vec![class])),
        }
    }
    table.extend_from_slice(b"\n},\n\"tools\": {");
    for (index, served) in servers.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, served.class.as_bytes());
        table.extend_from_slice(b": [");
        for (place, tool) in served.tools.iter().enumerate() {
            if place > 0 {
                table.extend_from_slice(b", ");
            }
            table.push(b'[');
            json_string(&mut table, tool.name.as_bytes());
            table.extend_from_slice(b", ");
            json_string(&mut table, tool.method.as_bytes());
            table.extend_from_slice(b", ");
            json_string(&mut table, &tool.description);
            table.extend_from_slice(b", ");
            json_string(&mut table, tool.argument.as_bytes());
            table.push(b']');
        }
        table.push(b']');
    }
    table.extend_from_slice(b"\n},\n\"modules\": {");
    for (index, (key, classes)) in keyed.iter().enumerate() {
        json_entry(&mut table, index);
        json_string(&mut table, key.as_bytes());
        table.extend_from_slice(b": ");
        json_list(&mut table, classes.iter().map(Word::as_bytes));
    }
    table.extend_from_slice(b"\n}}\n");

    table
}

/// Starts the entry at `index` of a list or an object of the registry, each on a line of its own.
fn json_entry(table: &mut Vec<u8>, index: usize) {
    if index > 0 {
        table.push(b',');
    }
    table.push(b'\n');
}

/// Appends `text` to `table` as a JSON string.
fn json_string(table: &mut Vec<u8>, text: &[u8]) {
    table.push(b'"');
    for &byte in text {
        match byte {
            b'"' | b'\\' => table.extend_from_slice(&[b'\\', byte]),
            0..0x20 => table.extend_from_slice(format!("\\u{byte:04x}").as_bytes()),
            _ => table.push(byte),
        }
    }
    table.push(b'"');
}

/// Appends `texts` to `table` as a JSON list of strings on one line.
fn json_list<'a>(table: &mut Vec<u8>, texts: impl Iterator<Item = &'a [u8]>) {
    table.push(b'[');
    for (index, text) in texts.enumerate() {
        if index > 0 {
            table.extend_from_slice(b", ");
        }
        json_string(table, text);
    }
    table.push(b']');
}

/// The folder Composer installs each package of the project at `root` in, as its nearest `composer.json` and
/// `composer.lock` list them under its `config.vendor-dir`, from `root` and ending in `/`, as `vendor/acme/format/`.
fn package_folders(root: &Path) -> Vec<String> {
    nearest_manifest(root, &mut Manifests::default()).map_or_else(Vec::new, |manifest| {
        manifest.package_folders().map(|folder| format!("{}/", source_name(root, &folder))).collect()
    })
}

/// The PHP source of `autoload.php`, spec section 27, which requires the autoloader of the standard library of the PHP#
/// engine that runs it, `Sharp\Internal\libraryFolder()`, then the Composer autoloader of the vendor folder of `root`, the one `composer.json`'s
/// `config.vendor-dir` names, else `vendor`, when the project has one. A vendor folder inside the project is named from
/// the `.sharp` folder, so the project runs wherever it is moved.
///
/// # Errors
///
/// Returns the error of reading `composer.json`.
fn autoload_script(root: &Path) -> Result<Vec<u8>, Error> {
    let vendor = vendor_folder(root).map_err(|error| OrchestratorError::General(error.to_string()))?;
    let autoloader = vendor.join("autoload.php");
    let mut script =
        b"<?php\n\n// mago compile writes this file, the project's autoloader. It rewrites it on every compile.\n\n"
            .to_vec();
    // The standard library of the PHP# engine that runs the project loads first, so a copy of it in vendor/ is never
    // read, and the project holds no path of the machine that built it.
    script.extend_from_slice(
        b"$GLOBALS['sharpProjects'][] = dirname(__DIR__);\nrequire_once \\Sharp\\Internal\\libraryFolder() . '/autoload.php';\n",
    );
    script.extend_from_slice(b"if (is_file($autoloader = ");
    match autoloader.strip_prefix(root) {
        Ok(inside) => {
            script.extend_from_slice(b"__DIR__ . ");
            quoted(&mut script, &[b"/../", inside.as_os_str().as_encoded_bytes()].concat());
        }
        Err(_) => quoted(&mut script, autoloader.as_os_str().as_encoded_bytes()),
    }
    script.extend_from_slice(b")) {\n    require_once $autoloader;\n}\n");

    Ok(script)
}

/// Each class-like a plain PHP file of `app/` or `tests/` declares, by its name as declared, with the name the project
/// gives its file, so the autoloader finds it whatever its folder is named. The files are in reverse order, so of two
/// that declare one name, the map keeps the first.
fn plain_classes(database: &impl DatabaseReader, codebase: &CodebaseMetadata) -> Vec<(Word, Vec<u8>)> {
    let mut classes: Vec<(Vec<u8>, Word)> = codebase
        .class_like_rows()
        .values()
        .filter(|class| !class.original_name.as_bytes().starts_with(b"{"))
        .filter_map(|class| {
            let file = database.get_ref(&class.file_id).ok()?;
            let in_shape = file.name.starts_with(b"app/") || file.name.starts_with(b"tests/");
            let plain = file.file_type == FileType::Host && !file.is_standard_library && !Dialect::of(file).is_sharp();

            (plain && in_shape).then(|| (file.name.to_vec(), class.original_name))
        })
        .collect();
    classes.sort_unstable_by(|(left, _), (right, _)| right.cmp(left));

    classes.into_iter().map(|(file, class)| (class, file)).collect()
}

/// The PHP source of `classes.php`, in class name order: each class a file of `compiled` runs as, each class-like a
/// file it refused declares, so loading one gives the file's refusal, each class of `plain`, and each class of `library`, the standard
/// library's, mapped to its `.sharp` source, named from the `.sharp` folder as `autoload_script` names the vendor folder,
/// or, in the standard library beside sharp, from the library of the engine that runs it, `Sharp\Internal\libraryFolder()`.
fn class_map(compiled: &CompiledFiles, library: &[(Word, Vec<u8>)], plain: &[(Word, Vec<u8>)]) -> Vec<u8> {
    let shipped = crate::config::standard_library_folder();
    let shipped = shipped.as_deref().map(|folder| folder.as_os_str().as_encoded_bytes());
    let held = plain.iter().chain(library).map(|(class, file)| (*class, file.as_slice()));
    let classes: BTreeMap<Vec<u8>, &[u8]> =
        held.chain(compiled.classes()).map(|(class, file)| (class.as_bytes().to_vec(), file)).collect();
    let mut script =
        b"<?php\n\n// mago compile writes this file, the project's class map. It rewrites it on every compile.\n\nreturn [\n"
            .to_vec();
    for (class, file) in classes {
        script.extend_from_slice(b"    ");
        quoted(&mut script, &class);
        script.extend_from_slice(b" => ");
        if let Some(inside) =
            shipped.and_then(|folder| file.strip_prefix(folder)).filter(|inside| inside.starts_with(b"/"))
        {
            script.extend_from_slice(b"\\Sharp\\Internal\\libraryFolder() . ");
            quoted(&mut script, inside);
        } else if file.starts_with(b"/") {
            quoted(&mut script, file);
        } else {
            script.extend_from_slice(b"__DIR__ . ");
            quoted(&mut script, &[b"/../", file].concat());
        }
        script.extend_from_slice(b",\n");
    }
    script.extend_from_slice(b"];\n");

    script
}

/// The PHP source of `exports.php`, spec section 23: each global function a file of `compiled` exports, in name order,
/// which passes its arguments, named ones included, to its method and returns the method's result. The file is strict,
/// so an argument crosses into the method's types as PHP# checks them, never PHP's weak mode.
fn exports_script(compiled: &CompiledFiles) -> Vec<u8> {
    let exports: BTreeMap<Word, Word> = compiled.exports().collect();
    let mut script =
        b"<?php\n\n// mago compile writes this file, the project's exported functions. It rewrites it on every compile.\n\ndeclare(strict_types=1);\n"
            .to_vec();
    for (function, method) in exports {
        script.extend_from_slice(format!("\nfunction {function}(mixed ...$arguments): mixed\n").as_bytes());
        script.extend_from_slice(format!("{{\n    return \\{method}(...$arguments);\n}}\n").as_bytes());
    }

    script
}

/// Each class of the standard library's `codex`, by its PHP name, with the name the project at `root` gives its source.
fn library_classes(root: &Path, database: &impl DatabaseReader, codex: Option<&LibraryCodex>) -> Vec<(Word, Vec<u8>)> {
    let library: Vec<Arc<File>> =
        database.files().filter(|file| file.is_standard_library && file.file_type == FileType::Builtin).collect();
    let (Some(codex), Some(Some(package))) = (codex, library.first().map(|first| library_package(root, first))) else {
        return Vec::new();
    };
    let names: HashMap<FileId, &[u8]> =
        library.iter().map(|file| (released_id(root, &package, file), file.name.as_ref())).collect();

    codex.classes().filter_map(|(class, file_id)| Some((class, names.get(&file_id)?.to_vec()))).collect()
}

/// Appends `text` to `table` as a PHP single-quoted string.
fn quoted(table: &mut Vec<u8>, text: &[u8]) {
    table.push(b'\'');
    for byte in text {
        if matches!(byte, b'\'' | b'\\') {
            table.push(b'\\');
        }
        table.push(*byte);
    }
    table.push(b'\'');
}

/// `count` PHP# files, in words.
fn files(count: usize) -> String {
    if count == 1 { "1 PHP# file".to_string() } else { format!("{count} PHP# files") }
}

/// Deletes each file of `outputs`, the files the last compile into `folder` of the project at `root` wrote or kept, that
/// is not in `kept` or under a folder of it, then each folder under `folder` those deletes leave empty, so a file mago
/// never wrote stays, as git leaves a file it doesn't track. Returns how many files it deleted.
fn delete_outputs_but(
    root: &Path,
    folder: &Path,
    outputs: &Outputs,
    kept: &BTreeSet<PathBuf>,
) -> Result<usize, DatabaseError> {
    let mut deleted = 0;
    let mut emptied = BTreeSet::new();
    for path in outputs.keys().map(|name| root.join(name)) {
        if kept.iter().any(|kept| path.starts_with(kept)) || !path.starts_with(folder) {
            continue;
        }
        match std::fs::remove_file(&path) {
            Ok(()) => deleted += 1,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(DatabaseError::io(IOAction::DeleteFile, &path, error)),
        }
        emptied.extend(path.ancestors().skip(1).take_while(|parent| *parent != folder).map(Path::to_path_buf));
    }
    for parent in emptied.iter().rev() {
        match std::fs::remove_dir(parent) {
            Ok(()) => {}
            Err(error)
                if matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty) => {}
            Err(error) => return Err(DatabaseError::io(IOAction::DeleteFolder, parent, error)),
        }
    }

    Ok(deleted)
}

/// The age under which a cleanup leaves a temporary file, past the time any build lasts, as `git gc` leaves a recent
/// object.
const TEMPORARY_AGE: Duration = Duration::from_secs(60 * 60);

/// Whether `entry` is a temporary file of a write, younger than [`TEMPORARY_AGE`] at `now`, or gone since the folder was
/// listed, renamed to its name by the build that wrote it.
fn is_young_temporary(entry: &std::fs::DirEntry, now: SystemTime) -> Result<bool, DatabaseError> {
    if !entry.file_name().as_encoded_bytes().starts_with(b".tmp") {
        return Ok(false);
    }
    match entry.metadata().and_then(|metadata| metadata.modified()) {
        Ok(modified) => Ok(now.duration_since(modified).ok().is_none_or(|age| age < TEMPORARY_AGE)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(DatabaseError::io(IOAction::ReadMetadata, &entry.path(), error)),
    }
}

/// Deletes every file under `folder` that is not in `kept` and not under the folder `owned`, which the Lean step owns
/// when there is one, then every folder left empty, `folder` included. A temporary file younger than
/// [`TEMPORARY_AGE`] at `now` stays, since a build still running may rename it: one of another machine holds no write
/// lock this one sees. Returns how many files it deleted.
fn delete_all_but(
    folder: &Path,
    kept: &BTreeSet<PathBuf>,
    owned: Option<&Path>,
    now: SystemTime,
) -> Result<usize, DatabaseError> {
    let open = |error| DatabaseError::io(IOAction::OpenFolder, folder, error);
    let mut deleted = 0;
    for entry in std::fs::read_dir(folder).map_err(open)? {
        let entry = entry.map_err(|error| DatabaseError::io(IOAction::WalkFolder, folder, error))?;
        let path = entry.path();
        if owned == Some(path.as_path()) || kept.contains(&path) || is_young_temporary(&entry, now)? {
            continue;
        }
        if entry.file_type().map_err(|error| DatabaseError::io(IOAction::ReadMetadata, &path, error))?.is_dir() {
            deleted += delete_all_but(&path, kept, owned, now)?;
        } else {
            std::fs::remove_file(&path).map_err(|error| DatabaseError::io(IOAction::DeleteFile, &path, error))?;
            deleted += 1;
        }
    }
    if std::fs::read_dir(folder).map_err(open)?.next().is_none() {
        std::fs::remove_dir(folder).map_err(|error| DatabaseError::io(IOAction::DeleteFolder, folder, error))?;
    }

    Ok(deleted)
}

/// Whether `file` is a file of a Composer package, under `vendor/`.
pub(crate) fn is_package_file(file: &File) -> bool {
    package_of(&file.name).is_some()
}

/// What to do about an error in the file `name` of the installed package `package` of the project at `root`.
fn packaged_refusal(root: &Path, name: &str, package: &str) -> String {
    let file = root.join(name);
    for (neighbor, copy) in packages::neighbors(root).unwrap_or_default() {
        if let Ok(inside) = file.strip_prefix(&copy) {
            let own = mago_database::workspace::relative(root, &neighbor.join(inside));

            return format!("{name} is a copy of {own}. Fix it there.");
        }
    }

    format!(
        "{name} comes from the Composer package {package}. Update the package, or report the error to its maintainers."
    )
}

/// The Composer package of the file named `name`, as `vendor/package`, or none outside `vendor/`.
fn package_of(name: &[u8]) -> Option<String> {
    let mut parts = name.strip_prefix(VENDOR)?.splitn(3, |byte| *byte == b'/');
    let (vendor, package, _) = (parts.next()?, parts.next()?, parts.next()?);

    Some(format!("{}/{}", String::from_utf8_lossy(vendor), String::from_utf8_lossy(package)))
}

/// The workspace-relative name of each `.sharp` folder in a folder that holds a loaded PHP# file of `vendor/`, with `/`
/// between its parts as in every file name the database holds.
fn package_compiled_folders(root: &Path, database: &impl DatabaseReader) -> BTreeSet<String> {
    database
        .files()
        .filter(|file| file.name.starts_with(VENDOR) && Dialect::of(file).is_sharp() && !file.is_standard_library)
        .flat_map(|file| package_compiled_folders_of(&String::from_utf8_lossy(&file.name)).collect::<Vec<_>>())
        .filter(|compiled| root.join(compiled).is_dir())
        .collect()
}

/// The workspace-relative name of the `.sharp` folder of each folder that holds the package file `name`, up to
/// `vendor/`.
fn package_compiled_folders_of(name: &str) -> impl Iterator<Item = String> {
    let mut folder = name;
    std::iter::from_fn(move || {
        let (parent, _) = folder.rsplit_once('/')?;
        folder = parent;

        Some(format!("{parent}/{}", unit::COMPILED_FOLDER))
    })
}

#[cfg(test)]
mod tests {
    use mago_php_version::PHPVersion;

    use super::*;
    use crate::config::CliOverrides;
    use crate::config::test_environment;

    fn write(root: &Path, name: &str, contents: &str) {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    #[test]
    fn make_hosts_folder_keeps_the_folder_of_each_project_built_at_once() {
        let projects = |thread: u32| (0..10).map(move |project| format!("{thread}-{project}"));

        // Many short rounds, since each new project's folder makes its build read every folder the round holds.
        for round in 0..10 {
            let cache = tempfile::tempdir().unwrap();
            let roots = tempfile::tempdir().unwrap();
            let hosts = cache.path().join("hosts");

            std::thread::scope(|scope| {
                for thread in 0..8 {
                    let (hosts, roots) = (&hosts, roots.path());
                    scope.spawn(move || {
                        for name in projects(thread) {
                            let root = roots.join(&name);
                            std::fs::create_dir(&root).unwrap();
                            make_hosts_folder(&hosts.join(&name), &root);
                        }
                    });
                }
            });

            let lost: Vec<String> = (0..8)
                .flat_map(projects)
                .filter(|name| {
                    std::fs::read_to_string(hosts.join(name).join(ROOT)).ok().as_deref()
                        != roots.path().join(name).to_str()
                })
                .collect();
            assert_eq!(lost, Vec::<String>::new(), "round {round}");
        }
    }

    /// `Acme\Rate` in `vendor/`, whose `percent()` returns `returned`.
    fn rate(returned: &str) -> String {
        format!(
            "<?php\n\nnamespace Acme;\n\nfinal class Rate\n{{\n    public static function percent(): {returned}\n    {{\n        return 5;\n    }}\n}}\n"
        )
    }

    /// A project with `app/Order.sharp`, and `app/Paced.sharp`, which calls `Acme\Rate` in `vendor/`, and its
    /// configuration.
    fn project() -> (tempfile::TempDir, PathBuf, Configuration) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        write(&root, "composer.json", "{\"require\": {\"php\": \"^8.4\"}, \"autoload\": {\"classmap\": [\"app/\"]}}\n");
        write(&root, "composer.lock", "{}\n");
        write(&root, "vendor/acme/rate/src/Rate.php", &rate("int"));
        write(&root, "app/Order.sharp", "namespace App;\n\npublic class Order\n{\n    public int total() => 1;\n}\n");
        write(
            &root,
            "app/Paced.sharp",
            "namespace App;\n\nimport Acme.Rate;\n\npublic class Paced\n{\n    public int percent() => Rate.percent();\n}\n",
        );
        let configuration = Configuration::load(
            CliOverrides { workspace: Some(root.clone()), no_version_check: true, ..Default::default() },
            test_environment(),
        )
        .unwrap();

        (directory, root, configuration)
    }

    /// The `composer.json` of [`boxed_project`]'s host with a PSR-4 map, as a project and as a library.
    const HOSTED_PSR4: &str = r#"{"autoload": {"psr-4": {"App\\": "app/"}},
        "extra": {"sharp": {"extension-hosts": {"boxes": {"file": "app/Checks/host.php"}}}}}"#;
    const HOSTED_LIBRARY: &str = r#"{"type": "library", "autoload": {"psr-4": {"App\\": "app/"}},
        "extra": {"sharp": {"extension-hosts": {"boxes": {"file": "app/Checks/host.php"}}}}}"#;

    /// [`boxed_project`] with a PSR-4 map and its host in `app/Checks/`, where a check of PHP# sits.
    fn checked_project() -> (tempfile::TempDir, PathBuf, Configuration) {
        let (directory, root, configuration) = boxed_project();
        write(&root, "composer.json", HOSTED_PSR4);
        write(&root, "app/Checks/host.php", BOX_HOST);
        let configuration = reloaded(&configuration);

        (directory, root, configuration)
    }

    /// `configuration` loaded again, which reads the files the check's folder holds now.
    fn reloaded(configuration: &Configuration) -> Configuration {
        Configuration::load(configuration.cli_overrides.clone(), test_environment()).unwrap()
    }

    /// Fails the test unless the PHP SDK's Composer dependencies are installed, which `sharp/bin/build-mago` installs.
    fn require_php_sdk() {
        assert!(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/autoload.php").is_file(),
            "The PHP SDK isn't installed: run `composer install` in sharp/mago."
        );
    }

    /// An extension host whose return-type provider types each call of `App\Box::value()` as `string`.
    const BOX_HOST: &str = r#"<?php

declare(strict_types=1);

use Sharp\Analysis\Analyzer\MethodReturnTypeProvider;
use Sharp\Analysis\Analyzer\MethodTarget;
use Sharp\Analysis\Analyzer\Plugin;
use Sharp\Analysis\Analyzer\PluginDefinition;
use Sharp\Analysis\Analyzer\PluginRegistry;
use Sharp\Analysis\Analyzer\ReturnTypeProviderContext;
use Sharp\Analysis\Type;
use Sharp\Analysis\Extension;
use Sharp\Analysis\Worker;

final class Boxes implements Plugin, MethodReturnTypeProvider
{
    public PluginDefinition $definition { get
    {
        return new PluginDefinition('boxes', 'Boxes', 'Types the value of a box.');
    } }

    public function register(PluginRegistry $registry): void
    {
        $registry->registerMethodReturnTypeProvider($this);
    }

    public array $targets { get
    {
        return [MethodTarget::allMethods('App\\Box')];
    } }

    public function returnType(ReturnTypeProviderContext $context): ?Type
    {
        return $context->invocation->name === 'value' ? Type::string() : null;
    }
}

(new Worker(new Extension('boxes', 'Boxes', '0.0.0', analyzerPlugins: [new Boxes()])))->run();
"#;

    /// Each file under `folder`, its record of inputs included, by its path, with its modification time and its bytes.
    fn files_as_written(folder: &Path) -> BTreeMap<PathBuf, (std::time::SystemTime, Vec<u8>)> {
        let mut files = BTreeMap::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(next) = folders.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
                    files.insert(path.clone(), (modified, std::fs::read(&path).unwrap()));
                }
            }
        }
        files
    }

    /// Each file of the newest generation of the hosts' `folder`, by its path in the generation, with its bytes, a compiled
    /// file's engine code set to zero, which two compiles of one file write in different bytes.
    fn held_files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let newest = unit::newest_generation(folder);
        let objects = Objects::at(folder.join(sharp::OBJECTS));

        generation_files(&objects, &newest, read_ref(&newest))
            .unwrap()
            .into_iter()
            .map(|(path, (id, _))| {
                let bytes = objects.read_blob(id).unwrap();

                (PathBuf::from(String::from_utf8(path).unwrap()), unit::with_code_zeroed(&bytes).unwrap_or(bytes))
            })
            .collect()
    }

    /// Each file under `folder` that `run` wrote, added or deleted.
    fn written_under(folder: &Path, run: impl FnOnce()) -> BTreeSet<PathBuf> {
        let before = files_as_written(folder);
        run();
        let after = files_as_written(folder);

        before.keys().chain(after.keys()).filter(|path| before.get(*path) != after.get(*path)).cloned().collect()
    }

    /// The project of [`project`] with `App\Box`, whose `value()` the extension host [`BOX_HOST`] types, a plain PHP
    /// function that reads it, and the host enabled, with its configuration.
    fn boxed_project() -> (tempfile::TempDir, PathBuf, Configuration) {
        let (directory, root, _) = project();
        write(
            &root,
            "app/Box.php",
            "<?php\n\nnamespace App;\n\nfinal class Box\n{\n    public function value()\n    {\n        return 1;\n    }\n}\n",
        );
        write(
            &root,
            "app/Reader.php",
            "<?php\n\nnamespace App;\n\nfunction read_value(Box $box): string\n{\n    return $box->value();\n}\n",
        );
        write(&root, "tools/host.php", BOX_HOST);
        write(
            &root,
            "composer.json",
            r#"{"require": {"php": "^8.4"}, "autoload": {"classmap": ["app/"]},
                "extra": {"sharp": {"extension-hosts": {"boxes": {"file": "tools/host.php"}}}}}"#,
        );
        let configuration = Configuration::load(
            CliOverrides { workspace: Some(root.clone()), no_version_check: true, ..Default::default() },
            test_environment(),
        )
        .unwrap();

        (directory, root, configuration)
    }

    /// Spec section 27: the `.sharp` folder holds the one compile of a tree, written from the analysis without the
    /// extension hosts whichever command writes it, so with a host that types a call, `mago compile` and the compile a
    /// whole `mago analyze` runs each leave what the other wrote, in either order.
    /// A refusal whose file the run can't read, as a file outside the project, names that file by its path, where its
    /// report once panicked.
    #[test]
    fn a_refusal_whose_file_is_unreadable_names_the_file_by_its_path() {
        let file = FileId::new(b"vendor/acme/Gone.sharp");
        let issue = Issue::error("`Gone` isn't declared.")
            .with_code("non-existent-class-like")
            .with_annotation(Annotation::primary(Span::new(file, Position::zero(), Position::zero())));
        let outcome = Outcome {
            issues: IssueCollection::from(vec![issue]),
            issue_files: vec![(file, "vendor/acme/Gone.sharp".to_owned())],
            ..Outcome::default()
        };
        let root = tempfile::tempdir().unwrap();

        assert!(outcome.report_database(root.path()).unwrap().is_none());
        assert_eq!(
            outcome.unreadable_report(),
            ["vendor/acme/Gone.sharp: error[non-existent-class-like]: `Gone` isn't declared."]
        );
    }

    #[test]
    fn a_compile_and_a_whole_analyze_s_compile_of_a_tree_the_other_left_current_write_nothing() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        let folder = root.join(unit::COMPILED_FOLDER);
        let mago_compile = || {
            compile(&configuration, ColorChoice::Never).unwrap();
        };
        let whole_analyze = || {
            compile_with_hosts(&configuration, ColorChoice::Never, true, false, &BesideBuild::default()).unwrap();
        };

        mago_compile();
        assert_eq!(written_under(&folder, whole_analyze), BTreeSet::new(), "the whole analyze after the compile");
        assert_eq!(written_under(&folder, mago_compile), BTreeSet::new(), "the compile after the whole analyze");
    }

    /// `sharp build` keeps the extension hosts' run in `.sharp/hosted.json`, as `mago compile` does, and `mago analyze`
    /// keeps none.
    #[test]
    fn a_whole_analyze_keeps_the_hosts_run_only_when_asked() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        let hosted = sources_folder(&configuration, &root.join(unit::COMPILED_FOLDER)).join(HOSTED);

        compile_with_hosts(&configuration, ColorChoice::Never, true, false, &BesideBuild::default()).unwrap();
        assert!(!hosted.exists(), "the analyze that keeps nothing");

        compile_with_hosts(&configuration, ColorChoice::Never, true, true, &BesideBuild::default()).unwrap();
        assert!(hosted.exists(), "the analyze that keeps the hosts' run");
    }

    /// Spec section 27: the hosts' folder is a cache of its own, current by its own record, so a run whose hosts'
    /// folder lost its record, as a cleared cache leaves it, compiles the hosts' folder alone and writes nothing under
    /// a `.sharp` folder whose record holds.
    #[test]
    fn a_compile_whose_hosts_folder_alone_is_stale_writes_nothing_under_sharp() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        let hosts = HostsCompile::new(&configuration).unwrap().folder;
        let mago_compile = || {
            compile(&configuration, ColorChoice::Never).unwrap();
        };
        mago_compile();
        std::fs::remove_file(hosts.join(INPUTS)).unwrap();

        assert_eq!(written_under(&root.join(unit::COMPILED_FOLDER), mago_compile), BTreeSet::new());
        assert!(Record::read(&hosts.join(INPUTS)).is_some(), "the hosts' folder is compiled again");
    }

    /// A file the hosts' compile refuses, here for a parse error, is refused again by the next compile of the same
    /// files, so the hosts' folder keeps its record, and a compile with nothing changed compiles nothing into it.
    #[test]
    fn a_hosts_folder_with_a_refused_file_keeps_its_record_and_a_compile_with_no_change_writes_nothing_there() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        write(&root, "app/Broken.sharp", "namespace App;\n\npublic class Broken\n{\n    public int count( => 1;\n}\n");
        let hosts = HostsCompile::new(&configuration).unwrap().folder;
        let mago_compile = || {
            compile(&configuration, ColorChoice::Never).unwrap();
        };
        mago_compile();

        assert!(Record::read(&hosts.join(INPUTS)).is_some(), "the hosts' folder kept no record");
        assert_eq!(written_under(&hosts, mago_compile), BTreeSet::new());
    }

    /// A file the hosts load that the last compile refused has no compiled file, so an edit of a file they don't load
    /// lowers nothing for them.
    #[test]
    fn an_edit_outside_the_hosts_reach_lowers_nothing_for_them_while_a_file_they_load_stays_refused() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Tally.sharp",
            "namespace App.Checks;\n\npublic class Tally\n{\n    public int count() => 1;\n}\n",
        );
        write(
            &root,
            "app/Checks/Unfit.sharp",
            "namespace App.Checks;\n\npublic class Unfit\n{\n    public int count( => 1;\n}\n",
        );
        let configuration = reloaded(&configuration);
        let lowered = || {
            compile(&configuration, ColorChoice::Never).unwrap();
            let mut compiles = HOSTS_LOWERED.lock().unwrap_or_else(PoisonError::into_inner);
            let names = compiles.iter().rev().find(|(compiled, _)| *compiled == root).map(|(_, names)| names.clone());
            compiles.retain(|(compiled, _)| *compiled != root);

            names
        };

        let cold = lowered().expect("the first compile lowers what the hosts reach");
        write(
            &root,
            "app/Outside.sharp",
            "namespace App;\n\ninternal class Outside\n{\n    public int count() => 1;\n}\n",
        );
        lowered();
        append_newline(&root, "app/Outside.sharp");

        let edit = lowered();

        assert!(cold.contains("app/Checks/Tally.sharp") && !cold.contains("app/Order.sharp"), "{cold:?}");
        assert_eq!(edit, Some(BTreeSet::new()), "an edit of the app lowers nothing for the hosts");
    }

    /// A source file that leaves the project between two compiles takes its compiled file in the hosts' folder with it,
    /// and the folder that file leaves empty, while a file someone else put in the hosts' folder stays.
    #[test]
    fn a_compile_deletes_the_hosts_compiled_file_of_a_source_that_left_and_keeps_a_file_it_never_wrote() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Gone/Leaving.sharp",
            "namespace App.Checks.Gone;\n\ninternal class Leaving\n{\n    public int count() => 1;\n}\n",
        );
        let configuration = reloaded(&configuration);
        compile(&configuration, ColorChoice::Never).unwrap();
        let hosts = HostsCompile::new(&configuration).unwrap().folder;
        let leaving = held_files(&hosts)
            .into_keys()
            .find(|path| path.components().any(|part| part.as_os_str() == "Gone"))
            .expect("the hosts' folder holds the compiled file of app/Checks/Gone/Leaving.sharp");
        let foreign = hosts.join("notes.txt");
        std::fs::write(&foreign, "kept\n").unwrap();

        std::fs::remove_dir_all(root.join("app/Checks/Gone")).unwrap();
        let configuration = reloaded(&configuration);
        compile(&configuration, ColorChoice::Never).unwrap();
        let held = held_files(&hosts);

        assert!(!held.contains_key(&leaving), "{} is still there", leaving.display());
        let left = leaving.parent().unwrap();
        assert!(!held.keys().any(|path| path.starts_with(left)), "{} is still there", left.display());
        assert_eq!(std::fs::read_to_string(&foreign).ok().as_deref(), Some("kept\n"));
    }

    /// The compile of both folders keeps one analysis, which the `.sharp` folder names, and the compile after an edit
    /// that fixes the file it refused restores that analysis and leaves the hosts' folder with the report and the
    /// compiled files a compile of the edited files from scratch leaves.
    #[test]
    fn a_hosts_compile_after_an_edit_restores_its_analysis_and_compiles_what_a_compile_from_scratch_compiles() {
        require_php_sdk();
        const BROKEN: &str = "namespace App;\n\npublic class Broken\n{\n    public int count( => 1;\n}\n";
        const FIXED: &str = "namespace App;\n\npublic class Broken\n{\n    public int count() => 1;\n}\n";
        let hosts_folder = |root: &Path, configuration: &Configuration| {
            compile(configuration, ColorChoice::Never).unwrap();
            let folder = HostsCompile::new(configuration).unwrap().folder;
            let held = held_files(&folder);
            let report = String::from_utf8(held[Path::new(REPORT)].clone()).unwrap();
            let compiled: BTreeSet<PathBuf> = held
                .into_keys()
                .filter(|path| path.extension().is_some_and(|extension| extension == "sharpc"))
                .collect();

            (folder, report.replace(&root.display().to_string(), "<root>"), compiled)
        };
        let (_directory, root, configuration) = boxed_project();
        write(&root, "app/Broken.sharp", BROKEN);
        hosts_folder(&root, &configuration);
        assert!(
            sources_folder(&configuration, &root.join(unit::COMPILED_FOLDER)).join(ANALYSIS).is_file(),
            "the compile keeps no analysis"
        );
        write(&root, "app/Broken.sharp", FIXED);
        let seeded = hosts_folder(&root, &configuration);

        let (_scratch_directory, scratch_root, scratch_configuration) = boxed_project();
        write(&scratch_root, "app/Broken.sharp", FIXED);
        let scratch = hosts_folder(&scratch_root, &scratch_configuration);

        assert_eq!((seeded.1, seeded.2), (scratch.1, scratch.2));
    }

    /// A hosts' compile after an edit restores the analysis the compile of both folders stored, and keeps its marker,
    /// so the hosts' compile after a second edit restores that analysis again instead of analyzing the whole project.
    #[test]
    fn a_hosts_compile_after_two_edits_restores_the_stored_analysis_each_time() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Counted.sharp",
            "namespace App.Checks;\n\npublic class Counted\n{\n    public int count() => 1;\n}\n",
        );
        let configuration = reloaded(&configuration);
        compile(&configuration, ColorChoice::Never).unwrap();
        let stored = Record::read(&sources_folder(&configuration, &root.join(unit::COMPILED_FOLDER)).join(INPUTS))
            .expect("the compile keeps its record");
        let hosts = HostsCompile::new(&configuration).unwrap().folder;

        write(
            &root,
            "app/Checks/Counted.sharp",
            "namespace App.Checks;\n\npublic class Counted\n{\n    public int count() => 2;\n}\n",
        );
        compile_for_hosts(&configuration).unwrap();
        release_hosts_folders();
        write(
            &root,
            "app/Checks/Counted.sharp",
            "namespace App.Checks;\n\npublic class Counted\n{\n    public int count() => 3;\n}\n",
        );
        compile_for_hosts(&configuration).unwrap();
        release_hosts_folders();
        let second = Record::read(&hosts.join(INPUTS)).expect("the hosts' compile keeps its record");

        assert_eq!(second.marker, stored.marker, "the second hosts' compile names no stored analysis");
    }

    /// A hosts' folder that is gone and compiled again beside a current `.sharp` folder holds a record of its own, so a
    /// hosts' compile after an edit still restores the analysis the `.sharp` folder stores, and every one after it.
    #[test]
    fn a_hosts_compile_restores_the_stored_analysis_after_its_folder_is_gone() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        let counted = |count: u32| {
            format!("namespace App.Checks;\n\npublic class Counted\n{{\n    public int count() => {count};\n}}\n")
        };
        write(&root, "app/Checks/Counted.sharp", &counted(1));
        let configuration = reloaded(&configuration);
        compile(&configuration, ColorChoice::Never).unwrap();
        let stored = Record::read(&sources_folder(&configuration, &root.join(unit::COMPILED_FOLDER)).join(INPUTS))
            .expect("the compile keeps its record");
        let hosts = HostsCompile::new(&configuration).unwrap().folder;
        release_hosts_folders();
        std::fs::remove_dir_all(&hosts).unwrap();
        compile(&configuration, ColorChoice::Never).unwrap();

        write(&root, "app/Checks/Counted.sharp", &counted(2));
        compile_for_hosts(&configuration).unwrap();
        release_hosts_folders();
        write(&root, "app/Checks/Counted.sharp", &counted(3));
        compile_for_hosts(&configuration).unwrap();
        release_hosts_folders();
        let second = Record::read(&hosts.join(INPUTS)).expect("the hosts' compile keeps its record");

        assert_eq!(second.marker, stored.marker, "the hosts' compile names no stored analysis");
    }

    /// Two configurations of one project keep a hosts' compile each: a compile with the first, after the second's
    /// compile, writes nothing into the first's hosts' folder, where one shared folder would be compiled again for each.
    #[test]
    fn two_configurations_of_one_project_keep_separate_hosts_compiles() {
        require_php_sdk();
        let (_directory, root, first) = boxed_project();
        write(
            &root,
            "composer.json",
            r#"{"require": {"php": "^8.3"}, "autoload": {"classmap": ["app/"]},
                "extra": {"sharp": {"extension-hosts": {"boxes": {"file": "tools/host.php"}}}}}"#,
        );
        let second = Configuration::load(
            CliOverrides { workspace: Some(root.clone()), no_version_check: true, ..Default::default() },
            test_environment(),
        )
        .unwrap();
        compile(&first, ColorChoice::Never).unwrap();
        compile(&second, ColorChoice::Never).unwrap();
        let folder = HostsCompile::new(&first).unwrap().folder;

        let written = written_under(&folder, || {
            compile(&first, ColorChoice::Never).unwrap();
        });

        assert_eq!(written, BTreeSet::new(), "the first configuration's compile after the second's");
    }

    /// A fresh `mago analyze` after an edit of one file lowers that file alone into the hosts' folder, and keeps the
    /// compiled file of each other file the hosts reach. Both `App\Order` and `App\Paced` are named by the host, which
    /// Composer loads from `app/`.
    #[test]
    fn a_fresh_analyze_after_a_one_file_edit_lowers_only_that_file() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Tally.sharp",
            "namespace App.Checks;\n\npublic class Tally\n{\n    public int count() => 1;\n}\n",
        );
        write(
            &root,
            "app/Checks/Shelf.sharp",
            "namespace App.Checks;\n\npublic class Shelf\n{\n    public int count() => 1;\n}\n",
        );
        let configuration = reloaded(&configuration);
        let lowered = || {
            compile(&configuration, ColorChoice::Never).unwrap();
            let mut compiles = HOSTS_LOWERED.lock().unwrap_or_else(PoisonError::into_inner);
            let names = compiles.iter().rev().find(|(compiled, _)| *compiled == root).map(|(_, names)| names.clone());
            compiles.retain(|(compiled, _)| *compiled != root);

            names
        };

        let cold = lowered().expect("the first compile lowers what the hosts reach");
        append_newline(&root, "app/Checks/Tally.sharp");
        let edit = lowered();

        assert!(cold.contains("app/Checks/Tally.sharp") && cold.contains("app/Checks/Shelf.sharp"), "{cold:?}");
        assert_eq!(
            edit,
            Some(BTreeSet::from(["app/Checks/Tally.sharp".to_owned()])),
            "the edit lowers the edited file alone"
        );
    }

    /// A compile after an edit of one file analyzes, for the hosts, that file and the files that depend on it, and no
    /// other file the hosts reach, where an analysis from scratch analyzes every one. `App\Shelf` and `App\Paced` are
    /// named by the host, which Composer loads from `app/`, and nothing depends on `App\Order`.
    #[test]
    fn after_an_edit_the_hosts_analyze_only_the_changed_file() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        write(&root, "composer.json", "{\"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n");
        write(&root, "app/Shelf.sharp", "namespace App;\n\npublic class Shelf\n{\n    public int count() => 1;\n}\n");
        write(
            &root,
            "tools/host.php",
            &BOX_HOST.replace(
                "(new Worker",
                "\\App\\Order::class;\n\\App\\Paced::class;\n\\App\\Shelf::class;\n\n(new Worker",
            ),
        );
        let analyzed = || {
            compile(&configuration, ColorChoice::Never).unwrap();
            let mut compiles = ANALYZED.lock().unwrap_or_else(PoisonError::into_inner);
            let names = compiles.iter().rev().find(|(compiled, _)| *compiled == root).map(|(_, names)| names.clone());
            compiles.retain(|(compiled, _)| *compiled != root);

            names
        };

        let cold = analyzed().expect("the first compile analyzes what the hosts reach");
        append_newline(&root, "app/Order.sharp");
        let edit = analyzed();

        for name in ["app/Order.sharp", "app/Paced.sharp", "app/Shelf.sharp"] {
            assert!(cold.contains(name), "{cold:?}");
        }
        assert_eq!(
            edit,
            Some(BTreeSet::from(["app/Order.sharp".to_owned()])),
            "the edit analyzes the edited file alone"
        );
    }

    /// A compile after an edit of one file analyzes, for the hosts, that file alone and lowers only the files the hosts
    /// reach, in a project whose `Module.sharp` no host reaches: the module leaves no file of the reach deleted from
    /// the analysis the hosts' reach restores, so the edit of `App\Order` rechecks no other file of its namespace, and
    /// the module is lowered for no host.
    #[test]
    fn a_module_outside_the_hosts_reach_leaves_an_edit_s_recheck_to_the_edited_file() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Tally.sharp",
            "namespace App.Checks;\n\npublic class Tally\n{\n    public int count() => 1;\n}\n",
        );
        write(
            &root,
            "app/Checks/Shelf.sharp",
            "namespace App.Checks;\n\npublic class Shelf\n{\n    public int count() => 1;\n}\n",
        );
        write(&root, "app/Module.sharp", "namespace App;\n\nmodule\n{\n    singleton Order = Order;\n}\n");
        let configuration = reloaded(&configuration);
        let hosts_compile = |compiles: &Mutex<Vec<(PathBuf, BTreeSet<String>)>>| {
            let mut compiles = compiles.lock().unwrap_or_else(PoisonError::into_inner);
            let names = compiles.iter().rev().find(|(compiled, _)| *compiled == root).map(|(_, names)| names.clone());
            compiles.retain(|(compiled, _)| *compiled != root);

            names
        };
        let run = || {
            compile(&configuration, ColorChoice::Never).unwrap();

            (hosts_compile(&ANALYZED), hosts_compile(&HOSTS_LOWERED))
        };

        let (_, cold) = run();
        append_newline(&root, "app/Checks/Tally.sharp");
        let (analyzed, lowered) = run();

        let cold = cold.expect("the first compile lowers what the hosts reach");
        assert!(
            ["app/Checks/Tally.sharp", "app/Checks/Shelf.sharp"].iter().all(|name| cold.contains(*name)),
            "{cold:?}"
        );
        assert!(!cold.contains("app/Module.sharp"), "{cold:?}");
        assert_eq!(
            analyzed,
            Some(BTreeSet::from(["app/Checks/Tally.sharp".to_owned()])),
            "the edit analyzes the edited file alone"
        );
        assert_eq!(
            lowered,
            Some(BTreeSet::from(["app/Checks/Tally.sharp".to_owned()])),
            "the edit lowers the edited file alone"
        );
    }

    /// The hosts' folder holds the check's folder alone, and with a package of the project the check names, that
    /// package's files too, never a file of the app.
    #[test]
    fn the_hosts_folder_holds_the_check_s_folder_and_the_packages_it_names() {
        require_php_sdk();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        write(
            &root,
            "sharp.toml",
            "[workspace]\nname = \"acme/shop\"\nnamespace = \"App\"\nlibrary = true\n\n[dependencies]\n\"acme/money\" = { path = \"packages/money\" }\n\n[extension-hosts.boxes]\nfile = \"app/Checks/host.php\"\n",
        );
        write(
            &root,
            "sharp.lock",
            "version: 1\nenvironments:\n  default:\n    packages:\n    - composer: acme/money\npackages:\n- composer: acme/money\n  version: 1.0.0\n  url: packages/money\n",
        );
        write(
            &root,
            "packages/money/composer.json",
            "{\"name\": \"acme/money\", \"version\": \"1.0.0\", \"autoload\": {\"psr-4\": {\"Acme\\\\Money\\\\\": \"src/\"}}}\n",
        );
        write(
            &root,
            "packages/money/src/Money.sharp",
            "namespace Acme.Money;\n\npublic class Money\n{\n    public static int one() => 1;\n}\n",
        );
        std::fs::create_dir_all(root.join("vendor/acme")).unwrap();
        std::os::unix::fs::symlink("../../packages/money", root.join("vendor/acme/money")).unwrap();
        write(&root, "app/Order.sharp", "namespace App;\n\npublic class Order\n{\n    public int total() => 1;\n}\n");
        write(&root, "app/Checks/host.php", BOX_HOST);
        let reached = |rule: &str| {
            write(&root, "app/Checks/Rule.sharp", rule);
            release_hosts_folders();
            let configuration = Configuration::load(
                CliOverrides { workspace: Some(root.clone()), no_version_check: true, ..Default::default() },
                test_environment(),
            )
            .unwrap();
            compile(&configuration, ColorChoice::Never).unwrap();
            let mut reaches = HOSTS_REACHES.lock().unwrap_or_else(PoisonError::into_inner);
            let reach = reaches.iter().rev().find(|(walked, _)| *walked == root).map(|(_, reach)| reach.clone());
            reaches.retain(|(walked, _)| *walked != root);

            reach.expect("the compile finds what the hosts load")
        };

        let alone = reached(
            "namespace App.Checks;\n\nimport App.Order;\n\npublic class Rule\n{\n    public string named() => nameof(Order.total);\n}\n",
        );
        let shared = reached(
            "namespace App.Checks;\n\nimport Acme.Money.Money;\n\npublic class Rule\n{\n    public int one() => Money.one();\n}\n",
        );

        assert_eq!(alone, BTreeSet::from(["app/Checks/Rule.sharp".to_owned()]));
        assert_eq!(
            shared,
            BTreeSet::from(["app/Checks/Rule.sharp".to_owned(), "vendor/acme/money/src/Money.sharp".to_owned()])
        );
    }

    #[test]
    fn a_law_broken_in_a_file_a_host_loads_is_refused_on_each_compile() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(&root, "composer.json", HOSTED_LIBRARY);
        let money = "namespace App.Checks;\n\npublic final class Money\n{\n    public Money(public int amount { get; }) { }\n\n    public static int operator <=>(Money a, Money b) => a.amount <=> b.amount;\n}\n";
        write(&root, "app/Checks/Money.sharp", money);
        write(
            &root,
            "app/Checks/Till.sharp",
            "namespace App.Checks;\n\npublic final class Till\n{\n    law ordersByAmount(int low, int high) when low < high => new Money(low) < new Money(high);\n}\n",
        );
        let configuration = reloaded(&configuration);
        let unproven = || {
            compile(&configuration, ColorChoice::Never).unwrap();
            let report = held_files(&root.join(unit::COMPILED_FOLDER)).remove(Path::new(REPORT)).unwrap_or_default();

            String::from_utf8_lossy(&report).contains("law-unproven")
        };

        assert!(!unproven(), "the law holds");
        let hosts = HostsCompile::new(&configuration).unwrap().folder;
        assert!(held_files(&hosts).contains_key(Path::new("app/Checks/Till.sharpc")), "a host loads the law's file");
        let held =
            held_files(&hosts).remove(Path::new("app/Checks/Money.sharpc")).expect("a host loads the rule's file");
        write(&root, "app/Checks/Money.sharp", &money.replace("a.amount <=> b.amount", "b.amount <=> a.amount"));

        assert!(unproven(), "the edit breaks the law");
        assert_ne!(
            held_files(&hosts).remove(Path::new("app/Checks/Money.sharpc")),
            Some(held),
            "the hosts get the edited rule"
        );
        assert!(unproven(), "the next compile refuses it again");
    }

    #[test]
    fn after_an_edit_a_compile_with_a_host_analyzes_once_and_lowers_the_edited_file_once() {
        require_php_sdk();
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Tally.sharp",
            "namespace App.Checks;\n\npublic class Tally\n{\n    public int count() => 1;\n}\n",
        );
        let configuration = reloaded(&configuration);
        compile(&configuration, ColorChoice::Never).unwrap();
        ANALYZED.lock().unwrap_or_else(PoisonError::into_inner).retain(|(compiled, _)| *compiled != root);
        LOWERINGS.lock().unwrap_or_else(PoisonError::into_inner).retain(|(compiled, _)| *compiled != root);

        append_newline(&root, "app/Checks/Tally.sharp");
        compile(&configuration, ColorChoice::Never).unwrap();

        let analyses = ANALYZED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(compiled, _)| *compiled == root)
            .count();
        let lowerings = LOWERINGS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(compiled, _)| *compiled == root)
            .flat_map(|(_, names)| names.clone())
            .filter(|name| name == "app/Checks/Tally.sharp")
            .count();
        assert_eq!((analyses, lowerings), (1, 1));
    }

    #[test]
    fn a_host_that_fails_to_load_fails_the_compile_and_the_next_one_analyzes_only_its_edit() {
        require_php_sdk();
        let (_directory, root, configuration) = boxed_project();
        std::fs::remove_file(root.join("app/Paced.sharp")).unwrap();
        write(&root, "composer.json", "{\"type\": \"library\", \"autoload\": {\"psr-4\": {\"App\\\\\": \"app/\"}}}\n");
        write(
            &root,
            "tools/host.php",
            &BOX_HOST.replace(
                "(new Worker",
                "\\App\\Order::class;\nif (is_file(__DIR__ . '/broken')) {\n    throw new \\RuntimeException('broken');\n}\n\n(new Worker",
            ),
        );
        let whole = compile(&configuration, ColorChoice::Never).unwrap();
        assert!(whole.exit_code == ExitCode::SUCCESS, "the project compiles");

        write(&root, "tools/broken", "");
        append_newline(&root, "app/Order.sharp");
        let broken = compile(&configuration, ColorChoice::Never).unwrap();
        std::fs::remove_file(root.join("tools/broken")).unwrap();
        ANALYZED.lock().unwrap_or_else(PoisonError::into_inner).retain(|(compiled, _)| *compiled != root);
        append_newline(&root, "app/Order.sharp");
        let repaired = compile(&configuration, ColorChoice::Never).unwrap();

        assert!(broken.exit_code != ExitCode::SUCCESS, "a host that fails to load fails the compile");
        assert!(repaired.exit_code == ExitCode::SUCCESS, "the repaired host loads");
        let analyzed: Vec<BTreeSet<String>> = ANALYZED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(compiled, _)| *compiled == root)
            .map(|(_, names)| names.clone())
            .collect();
        assert_eq!(analyzed, [BTreeSet::from(["app/Order.sharp".to_owned()])]);
    }

    /// A `vendor/` file a PHP# file calls is no input of its compiled file, which `composer.lock` stands for, so the
    /// record of the hosts' compile's source files is what sees an edit of it.
    #[test]
    fn the_hosts_compile_runs_again_after_an_edit_of_a_vendor_file() {
        let (_directory, root, configuration) = checked_project();
        write(
            &root,
            "app/Checks/Priced.sharp",
            "namespace App.Checks;\n\nimport Acme.Rate;\n\npublic class Priced\n{\n    public int percent() => Rate.percent();\n}\n",
        );
        let configuration = reloaded(&configuration);
        let folder = tempfile::tempdir().unwrap();
        let compile = || {
            let hosts = HostsCompile::at(&configuration, &root, folder.path());

            HostsCompile { extension_hosts: configuration.extension_hosts.clone(), ..hosts }.compile_whole().unwrap()
        };
        assert!(compile(), "a fresh folder is written");
        // A compile that runs writes its record anew, though every compiled file it writes is the same.
        let recorded = || std::fs::metadata(folder.path().join(INPUTS)).unwrap().modified().unwrap();
        let written = recorded();
        assert!(!compile(), "nothing changed");
        assert_eq!(recorded(), written, "the compile had nothing to do");

        write(&root, "vendor/acme/rate/src/Rate.php", &rate("string"));
        let paced = || held_files(folder.path()).remove(Path::new("app/Checks/Priced.sharpc")).unwrap();
        let before = paced();

        assert!(compile(), "the vendor edit compiles again");
        assert_ne!(paced(), before);
    }

    /// The project of [`project`] as a library, so spec section 5's rules for a project refuse none of its unused
    /// classes, with `App\Shelf`, which reads `App\Order` through its declarations, and `app/Legacy.php`, which no
    /// PHP# file reads.
    fn shelved_project() -> (tempfile::TempDir, PathBuf, Configuration) {
        const SHELF: &str = "namespace App;\n\npublic class Shelf\n{\n    public int count(Order order) => 1;\n}\n";
        let (directory, root, configuration) = project();
        write(&root, "composer.json", "{\"type\": \"library\"}\n");
        write(&root, "app/Shelf.sharp", SHELF);
        write(&root, "app/Legacy.php", "<?php\n\nnamespace App;\n\nfinal class Legacy {}\n");

        (directory, root, configuration)
    }

    /// The bytes of the generation's inputs file of the project at `root`.
    fn generation_inputs(root: &Path) -> Vec<u8> {
        let generation = unit::newest_generation(&root.join(unit::COMPILED_FOLDER));

        read_in_generation(&generation, &generation.join(unit::GENERATION_INPUTS)).unwrap().unwrap()
    }

    /// `name` with a newline appended, as an edit that changes no declaration leaves it.
    fn append_newline(root: &Path, name: &str) {
        let contents = std::fs::read_to_string(root.join(name)).unwrap();
        write(root, name, &format!("{contents}\n"));
    }

    /// A compile after an edit lists the generation's inputs a compile of the edited tree from scratch lists: a newline
    /// keeps `App\Order`'s declarations, which `App\Shelf` reads.
    #[test]
    fn an_edit_compile_writes_the_generation_inputs_of_a_clean_compile() {
        let (_directory, root, configuration) = shelved_project();
        let compiled = root.join(unit::COMPILED_FOLDER);
        compile(&configuration, ColorChoice::Never).unwrap();
        append_newline(&root, "app/Order.sharp");

        compile(&configuration, ColorChoice::Never).unwrap();
        let edited = generation_inputs(&root);
        std::fs::remove_dir_all(&compiled).unwrap();
        compile(&configuration, ColorChoice::Never).unwrap();

        assert!(edited == generation_inputs(&root), "the edit compile's generation inputs aren't a clean compile's");
    }

    /// A compile that rewrites no PHP# file still lists `composer.lock`, which every compiled file of the project names,
    /// in the generation's inputs, so the engine finds the generation stale once Composer changes `vendor/`.
    #[test]
    fn a_compile_that_rewrites_no_sharp_file_lists_composer_lock_in_the_generation() {
        let (_directory, root, configuration) = shelved_project();
        compile(&configuration, ColorChoice::Never).unwrap();
        append_newline(&root, "app/Legacy.php");

        compile(&configuration, ColorChoice::Never).unwrap();
        let (_, listed) = unit::generation_header(&generation_inputs(&root)).unwrap();

        assert!(listed.iter().any(|input| input.path == b"composer.lock"), "{listed:?}");
    }

    /// The bytes of each compiled file of the project at `root`'s newest generation, by its source's name.
    fn compiled_files(root: &Path, names: &[&str]) -> Vec<Vec<u8>> {
        let generation = unit::newest_generation(&root.join(unit::COMPILED_FOLDER));

        names
            .iter()
            .map(|name| {
                let compiled = generation.join(name).with_extension("sharpc");

                read_in_generation(&generation, &compiled).unwrap().unwrap()
            })
            .collect()
    }

    /// A `composer update` that rewrites `composer.lock` with the same packages publishes a new generation whose
    /// inputs list names the new `composer.lock`, and whose compiled files are the bytes the last compile wrote.
    #[test]
    fn a_changed_composer_lock_writes_no_compiled_file_again() {
        let names = ["app/Order.sharp", "app/Shelf.sharp"];
        let (_directory, root, configuration) = shelved_project();
        write(&root, "composer.lock", "{\"content-hash\": \"1\", \"packages\": []}\n");
        compile(&configuration, ColorChoice::Never).unwrap();
        let before = compiled_files(&root, &names);
        write(&root, "composer.lock", "{\"content-hash\": \"2\", \"packages\": []}\n");

        compile(&configuration, ColorChoice::Never).unwrap();
        let (_, listed) = unit::generation_header(&generation_inputs(&root)).unwrap();
        let lock = std::fs::read(root.join("composer.lock")).unwrap();

        assert!(
            listed.iter().any(|input| input.path == b"composer.lock" && input.hash == unit::source_hash(&lock)),
            "{listed:?}"
        );
        assert!(compiled_files(&root, &names) == before, "a compiled file was written again");
    }

    /// A compile's walk keeps the entries the last compile's walk read of each folder whose status holds, so after an
    /// edit of a file's bytes it lists the files a compile from scratch lists, and a file added to a folder since is
    /// compiled, as a compile from scratch compiles it.
    #[test]
    fn a_compile_after_an_edit_lists_what_a_compile_from_scratch_lists_and_compiles_an_added_file() {
        let (_directory, root, configuration) = shelved_project();
        let compiled_folder = root.join(unit::COMPILED_FOLDER);
        compile(&configuration, ColorChoice::Never).unwrap();
        write(&root, "app/Order.sharp", "namespace App;\n\npublic class Order\n{\n    public int total() => 2;\n}\n");
        let names = |listing: Listing| -> BTreeSet<String> {
            listing.files().iter().map(|listed| source_name(&root, &listed.path)).collect()
        };
        let after_the_edit = whole_workspace(&configuration, ColorChoice::Never, false)
            .unwrap()
            .list_database(
                &configuration.source.workspace,
                &RecordFile::read(sources_folder(&configuration, &compiled_folder).join(INPUTS)).listed_folders(),
            )
            .unwrap();

        assert_eq!(names(after_the_edit), names(listing(&configuration)));

        write(&root, "app/Added.sharp", "namespace App;\n\npublic class Added\n{\n    public int count() => 1;\n}\n");
        compile(&configuration, ColorChoice::Never).unwrap();
        let added = generation_inputs(&root);
        std::fs::remove_dir_all(&compiled_folder).unwrap();
        compile(&configuration, ColorChoice::Never).unwrap();

        let (_, inputs) = unit::generation_header(&added).unwrap();
        assert!(inputs.iter().any(|input| input.path == b"app/Added.sharp"), "the added file is compiled: {inputs:?}");
        assert!(added == generation_inputs(&root), "the compile after the add isn't a compile from scratch");
    }

    /// Every file a compile from scratch of the project of `configuration` walks to, as [`compiled`] lists them.
    fn listing(configuration: &Configuration) -> Listing {
        whole_workspace(configuration, ColorChoice::Never, false)
            .unwrap()
            .list_database(&configuration.source.workspace, &ListedFolders::new())
            .unwrap()
    }

    /// A source file the record holds the hash of is read again when its times aren't older than the record's marker,
    /// since a write in the marker's tick can leave its status as recorded, and the hash is taken only once they are.
    #[test]
    fn a_file_changed_within_the_record_s_second_is_read_again() {
        let (_directory, root, configuration) = project();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let sources = source_files(&root, &listing(&configuration), None);
        let stamps = unit::Stamps::new(&root);
        let record =
            Record::start(&configuration, &root, &sources, ListedFolders::new(), folder, None, &stamps).unwrap();
        let name = "app/Order.sharp";
        let hash = unit::source_hash(&std::fs::read(root.join(name)).unwrap());

        let written_in_its_tick = Found(Status(sources[name].0.0, record.marker, 0, 0), None);
        let mut recorded = record;
        recorded.files.insert(name.to_owned(), (written_in_its_tick.clone(), hash));
        assert_eq!(recorded.source_hash(name, &written_in_its_tick), None, "a file of the marker's tick is read");

        let written_before = Found(Status(sources[name].0.0, recorded.marker - 1, 0, 0), None);
        recorded.files.insert(name.to_owned(), (written_before.clone(), hash));
        assert_eq!(recorded.source_hash(name, &written_before), Some(hash), "an older file takes the recorded hash");
    }

    /// A source file the compile took the hash of from its record and that is deleted before the compile reads it gets
    /// an error at the file, and the record keeps no hash of it, so the next compile reads it again.
    #[cfg(unix)]
    #[test]
    fn a_file_deleted_during_a_compile_is_reported_and_read_again() {
        let (_directory, root, configuration) = project();
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let mut listed = listing(&configuration);
        let sources = source_files(&root, &listed, None);
        let name = "app/Order.sharp";
        let hash = unit::source_hash(&std::fs::read(root.join(name)).unwrap());
        listed.reuse_source_hashes(|file| (source_name(&root, &file.path) == name).then_some(hash));
        let orchestrator = whole_workspace(&configuration, ColorChoice::Never, false).unwrap();
        let database = orchestrator.load_listed(&configuration.source.workspace, &listed).unwrap();
        std::fs::remove_file(root.join(name)).unwrap();

        assert_eq!(database.get_by_name(name.as_bytes()).unwrap().contents(), b"");
        let issues = read_errors(&database);
        let messages: Vec<&str> = issues.iter().map(|issue| issue.message.as_str()).collect();
        assert_eq!(messages, ["app/Order.sharp couldn't be read: No such file or directory (os error 2)."]);

        let stamps = unit::Stamps::new(&root);
        let record =
            Record::start(&configuration, &root, &sources, ListedFolders::new(), folder, None, &stamps).unwrap();
        record.write(&folder.join(INPUTS), Outcome::default(), &database, []).unwrap();
        let written = Record::read(&folder.join(INPUTS)).expect("the compile keeps its record");
        assert_eq!(written.source_hash(name, &sources[name]), None, "the next compile reads the file again");
        assert!(written.files.contains_key("app/Paced.sharp"), "the record keeps every file it read");
    }

    /// Each setting that changes what a compile writes enters the record's header, the ones serde skips included, so a
    /// change to any of them makes the next compile run, and a change to any other setting keeps the record current.
    #[test]
    fn only_a_setting_that_changes_what_a_compile_writes_changes_the_configuration_hash() {
        let base = Configuration::from_workspace(PathBuf::from("/project"));
        type Change = fn(&mut Configuration);
        let written: [(&str, Change); 3] = [
            ("php-version", |changed| changed.php_version = PHPVersion::PHP80),
            ("source", |changed| changed.source.excludes.push("legacy".to_owned())),
            ("parser", |changed| changed.parser.enable_short_tags ^= true),
        ];
        let unwritten: [(&str, Change); 8] = [
            ("extension-hosts", |changed| {
                changed.extension_hosts.insert("acme".to_owned(), ExtensionHostConfiguration::default());
            }),
            ("threads", |changed| changed.threads += 1),
            ("stack-size", |changed| changed.stack_size += 1),
            ("allow-unsupported-php-version", |changed| changed.allow_unsupported_php_version ^= true),
            ("no-version-check", |changed| changed.no_version_check ^= true),
            ("server", |changed| changed.server.request_timeout = Some(30)),
            ("editor-url", |changed| changed.editor_url = Some("phpstorm://open?file=%file%".to_owned())),
            ("cli-overrides", |changed| changed.cli_overrides.threads = Some(4)),
        ];

        let hash_after = |change: Change| {
            let mut changed = base.clone();
            change(&mut changed);
            configuration_hash(&changed)
        };
        for (field, change) in written {
            assert_ne!(hash_after(change), configuration_hash(&base), "{field}");
        }
        for (field, change) in unwritten {
            assert_eq!(hash_after(change), configuration_hash(&base), "{field}");
        }
    }

    /// The report of a compile with nothing to do reads each file its issues point into, so a file gone since the
    /// record's check, deleted or moved, makes the record stale and the compile runs in full, while a file still there
    /// is read.
    #[test]
    fn a_file_the_reprinted_issues_point_into_that_is_gone_makes_the_record_stale() {
        let (_directory, root, _) = project();
        let outcome = |names: &[&str]| Outcome {
            issue_files: names.iter().map(|name| (FileId::new(name.as_bytes()), (*name).to_owned())).collect(),
            ..Outcome::default()
        };

        assert!(outcome(&["app/Order.sharp", "app/Gone.sharp"]).report_database(&root).unwrap().is_none());
        let read = outcome(&["app/Order.sharp"]).report_database(&root).unwrap().expect("app/Order.sharp is there");
        assert!(read.get_by_name(b"app/Order.sharp").is_ok());
    }

    /// The environment whose mago cache is `mago` in `cache`, and that cache's [`HOSTS`] folder.
    fn cache_at(cache: &Path) -> (Environment, PathBuf) {
        let environment = Environment::from([("XDG_CACHE_HOME".into(), cache.as_os_str().to_owned())]);

        (environment, cache.join("mago").join(HOSTS))
    }

    /// Sets the modification time of `path` to `age` before `now`.
    fn dated(path: &Path, now: SystemTime, age: Duration) {
        std::fs::File::open(path).unwrap().set_modified(now - age).unwrap();
    }

    const DAY: Duration = Duration::from_hours(24);

    /// A clean deletes each project's store no command used for 30 days, keeps one used since, and records when it
    /// ran.
    #[test]
    fn a_clean_deletes_each_hosts_store_unused_for_thirty_days_and_keeps_the_rest() {
        let cache = tempfile::tempdir().unwrap();
        let (environment, hosts) = cache_at(cache.path());
        let now = SystemTime::now();
        for (store, age) in [("unused", 31 * DAY), ("used", 29 * DAY)] {
            std::fs::create_dir_all(hosts.join(store)).unwrap();
            dated(&hosts.join(store), now, age);
        }

        clean_hosts(&environment, now);

        let mut kept: Vec<String> = std::fs::read_dir(&hosts)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        kept.sort();
        assert_eq!(kept, [LAST_CLEAN, "used"]);
    }

    /// A clean runs at most once a day: one an hour after the last deletes nothing, however long a store went unused.
    #[test]
    fn a_clean_runs_at_most_once_a_day() {
        let cache = tempfile::tempdir().unwrap();
        let (environment, hosts) = cache_at(cache.path());
        let now = SystemTime::now();
        std::fs::create_dir_all(hosts.join("unused")).unwrap();
        dated(&hosts.join("unused"), now, 31 * DAY);
        std::fs::write(hosts.join(LAST_CLEAN), "").unwrap();
        dated(&hosts.join(LAST_CLEAN), now, Duration::from_hours(1));

        clean_hosts(&environment, now);

        assert!(hosts.join("unused").is_dir());
    }

    /// The project of [`project`] with mago's cache in `cache`.
    fn project_in(cache: &Path) -> (tempfile::TempDir, PathBuf, Configuration) {
        let (directory, root, _) = project();
        let mut environment = test_environment();
        environment.insert("XDG_CACHE_HOME".into(), cache.as_os_str().to_owned());
        let configuration = Configuration::load(
            CliOverrides { workspace: Some(root.clone()), no_version_check: true, ..Default::default() },
            environment,
        )
        .unwrap();

        (directory, root, configuration)
    }

    /// The store of the project at `root`, which its compile wrote.
    fn compiled_store(configuration: &Configuration, root: &Path) -> PathBuf {
        compile(configuration, ColorChoice::Never).unwrap();
        let store = hosts_folder_of(configuration, root).unwrap();
        assert!(store.is_dir(), "the compile keeps its analysis in the store");

        store
    }

    /// A project's first compile deletes the store of each project whose folder is gone, which no compile can read
    /// again, and names its own project in its store.
    #[test]
    fn a_new_store_deletes_the_stores_whose_project_is_gone() {
        let cache = tempfile::tempdir().unwrap();
        let (gone, gone_root, gone_configuration) = project_in(cache.path());
        let gone_store = compiled_store(&gone_configuration, &gone_root);
        drop(gone);
        let (_directory, root, configuration) = project_in(cache.path());

        let store = compiled_store(&configuration, &root);

        assert!(!gone_store.exists(), "the store of the deleted project is gone");
        assert_eq!(std::fs::read_to_string(store.join(ROOT)).unwrap(), root.to_str().unwrap());
    }

    /// A project's first compile keeps the store of each project whose folder is there.
    #[test]
    fn a_store_whose_project_is_there_stays() {
        let cache = tempfile::tempdir().unwrap();
        let (_first, first_root, first) = project_in(cache.path());
        let first_store = compiled_store(&first, &first_root);
        let (_second, second_root, second) = project_in(cache.path());

        let second_store = compiled_store(&second, &second_root);

        assert!(first_store.is_dir(), "the first project's store stays");
        assert!(second_store.is_dir());
    }

    /// A compile that reads the project's store marks it used, so a store a month old that the compile reads again is
    /// dated now and no clean deletes it.
    #[test]
    fn a_compile_marks_its_hosts_store_used() {
        let cache = tempfile::tempdir().unwrap();
        let (_directory, root, configuration) = project_in(cache.path());
        compile(&configuration, ColorChoice::Never).unwrap();
        let store = hosts_folder_of(&configuration, &root).unwrap();
        assert!(store.is_dir(), "the compile keeps its analysis in the store");
        dated(&store, SystemTime::now(), 31 * DAY);
        write(&root, "app/Order.sharp", "namespace App;\n\npublic class Order\n{\n    public int total() => 2;\n}\n");
        let compiled_at = SystemTime::now();

        compile(&configuration, ColorChoice::Never).unwrap();

        let used = std::fs::metadata(&store).unwrap().modified().unwrap();
        assert!(used >= compiled_at, "{used:?} is before the compile at {compiled_at:?}");
    }

    /// A compile run with `--threads 2` starts the 2 threads that compile trees to code, whatever the machine's cores.
    #[test]
    fn the_threads_that_compile_to_code_are_as_many_as_the_run_names() {
        let run = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let names = run.install(|| build_code_pool().broadcast(|_| std::thread::current().name().map(str::to_owned)));

        assert_eq!(names, [Some("mago-code-0".to_owned()), Some("mago-code-1".to_owned())]);
    }

    /// A thread of the pool that runs each file's compile waits on the code pool without taking another file's compile
    /// from its own queue, since a file taken while it waits runs on top of the one it waits for, and a project of
    /// files stacks one compile on another until the thread's stack ends.
    #[test]
    fn a_thread_waiting_on_the_code_pool_takes_no_other_work() {
        thread_local! {
            static WAITING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }

        let (taken_sender, taken) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let pool = rayon::ThreadPoolBuilder::new().num_threads(1).build().unwrap();
        let worker = std::thread::spawn(move || {
            pool.install(|| {
                rayon::spawn(move || {
                    let _ = taken_sender.send(WAITING.get());
                });
                WAITING.set(true);
                on_code_pool(move || {
                    let _ = released.recv();
                });
                WAITING.set(false);
            });
        });

        let taken_while_waiting = taken.recv_timeout(Duration::from_millis(500));
        release.send(()).unwrap();
        worker.join().unwrap();

        assert!(taken_while_waiting.is_err(), "the thread took another job while it waited on the code pool");
    }
}
