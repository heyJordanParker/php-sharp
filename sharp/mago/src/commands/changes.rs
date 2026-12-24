//! What starts the next build of `sharp build --watch` and `sharp watch`, as `dotnet watch` takes its files from the
//! project's evaluation: the paths the last build read, which its records hold, and each new source file. The standard
//! library beside `sharp` is left out, since it changes only when `sharp` does, and a watch keeps running its own.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::AtomicI32;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use clap::ColorChoice;
use notify::EventKind;
use notify::RecursiveMode;
use notify::event::ModifyKind;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::loader::Status;
use mago_database::membership::CanonicalFolders;
use mago_database::membership::WorkspaceMatcher;
use mago_database::process;
use mago_database::watcher::start_watcher;
use mago_sharp_bridge::unit;

use crate::commands::compile::read_by_the_last_build;
use crate::commands::compile::status_of;
use crate::commands::compile::whole_workspace;
use crate::commands::packages;
use crate::config::Configuration;
use crate::config::standard_library_folder;
use crate::error::Error;
use crate::extensions::is_code_file;
use crate::utils::temp_file_in;

const POLL_INTERVAL: Duration = Duration::from_secs(1);
const SETTLE: Duration = Duration::from_millis(30);

const SETTINGS: [&str; 2] = ["composer.json", "sharp.toml"];

static BUILDING: AtomicI32 = AtomicI32::new(0);

pub(crate) static RUNNING: AtomicI32 = AtomicI32::new(0);

extern "C" fn end(_signal: libc::c_int) {
    for process in [&BUILDING, &RUNNING] {
        let id = process.load(Ordering::SeqCst);
        if id > 0 {
            // SAFETY: `kill` is async-signal-safe.
            unsafe { libc::kill(id, libc::SIGTERM) };
        }
    }
    // SAFETY: `_exit` is async-signal-safe.
    unsafe { libc::_exit(0) };
}

fn watch(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    paths: &[(PathBuf, RecursiveMode)],
) -> Result<Box<dyn notify::Watcher + Send>, Error> {
    let sender = sender.clone();
    let handler = move |event| {
        let _ = sender.send(event);
    };
    let walked = |path: &Path, folder: bool| !folder || !(path.ends_with(".sharp") || path.ends_with(".git"));

    Ok(start_watcher(handler, paths, POLL_INTERVAL, walked)?)
}

/// What starts the next build: a change to a path the last build read, or a new source file.
pub(crate) struct Changes {
    root: PathBuf,
    also: Vec<PathBuf>,
    configuration: Configuration,
    settings: Vec<(PathBuf, Option<Vec<u8>>)>,
    /// The projects of the same workspace that this one builds with.
    neighbors: Vec<PathBuf>,
    /// The copies of them in `vendor/`, which each build writes, so a change to one starts none.
    copies: Vec<PathBuf>,
    sources: WorkspaceMatcher,
    read: BTreeSet<PathBuf>,
    hosts_read: BTreeSet<PathBuf>,
    hosts_code: Vec<PathBuf>,
    outside: BTreeSet<PathBuf>,
    /// Each path of the last save, with its status before the build of it started.
    saved: BTreeMap<PathBuf, Option<Status>>,
    /// The modification time of a file made when the last build started.
    started: Option<i64>,
    outside_watch: Option<Box<dyn notify::Watcher + Send>>,
    sender: mpsc::Sender<notify::Result<notify::Event>>,
    events: mpsc::Receiver<notify::Result<notify::Event>>,
    _project_watch: Box<dyn notify::Watcher + Send>,
}

impl Changes {
    /// Watches the project at `root`, and `also`, the folders the caller serves.
    pub(crate) fn of(configuration: &Configuration, also: &[&str]) -> Result<Self, Error> {
        let workspace = &configuration.source.workspace;
        let root =
            workspace.canonicalize().map_err(|error| DatabaseError::io(IOAction::ResolvePath, workspace, error))?;
        let settings = settings(&root);
        let sources = sources(configuration, &root)?;
        let (sender, events) = mpsc::channel();
        let (neighbors, copies): (Vec<PathBuf>, Vec<PathBuf>) = packages::neighbors(&root)
            .unwrap_or_default()
            .into_iter()
            .map(|(neighbor, copy)| (real(&neighbor), real(&copy)))
            .unzip();
        let watched: Vec<(PathBuf, RecursiveMode)> =
            std::iter::once(&root).chain(&neighbors).map(|folder| (folder.clone(), RecursiveMode::Recursive)).collect();
        let project_watch = watch(&sender, &watched)?;

        for signal in [libc::SIGTERM, libc::SIGINT] {
            // SAFETY: `end` only calls async-signal-safe functions.
            unsafe { libc::signal(signal, end as extern "C" fn(libc::c_int) as libc::sighandler_t) };
        }

        Ok(Self {
            also: also.iter().map(|folder| root.join(folder)).collect(),
            read: settings.iter().map(|(path, _)| path.clone()).collect(),
            neighbors,
            copies,
            hosts_read: BTreeSet::new(),
            hosts_code: Vec::new(),
            outside: BTreeSet::new(),
            saved: BTreeMap::new(),
            started: None,
            configuration: configuration.clone(),
            settings,
            root,
            sources,
            outside_watch: None,
            sender,
            events,
            _project_watch: project_watch,
        })
    }

    pub(crate) fn build(&mut self) -> Result<bool, Error> {
        self.started = now(&self.root);
        let arguments: Vec<OsString> = std::env::args_os().skip(1).collect();
        let command_at = arguments.iter().position(|argument| argument == "build" || argument == "watch");
        let (options, rest) = arguments.split_at(command_at.unwrap_or(arguments.len()));
        let sharp = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("sharp"));
        let run = |error| DatabaseError::io(IOAction::ReadFile, &sharp, error);
        let mut command = Command::new(&sharp);
        command.args(options).arg("build");
        if rest.first().is_some_and(|command| command == "build") {
            command.args(rest.iter().skip(1).filter(|argument| *argument != "--watch"));
        }
        let mut child = process::spawn(&mut command).map_err(run)?;
        BUILDING.store(i32::try_from(child.id()).unwrap_or(0), Ordering::SeqCst);
        let status = child.wait();
        BUILDING.store(0, Ordering::SeqCst);

        Ok(status.map_err(run)?.success())
    }

    /// Reads what the build that just ended read, from its record. A build that left no record leaves the last one's
    /// paths watched.
    pub(crate) fn follow_the_last_build(&mut self) {
        self.follow_the_settings();
        let Some(last) = read_by_the_last_build(&self.root) else {
            return;
        };
        self.hosts_read = last.hosts.iter().map(|path| real(path)).collect();
        self.hosts_code = last.hosts_code.iter().map(|path| real(path)).collect();
        self.read = last.build.iter().map(|path| real(path)).chain(self.hosts_read.iter().cloned()).collect();
        self.read.extend(self.settings.iter().map(|(path, _)| path.clone()));

        let library = standard_library_folder();
        let folders: BTreeSet<PathBuf> = self
            .read
            .iter()
            .filter(|path| !library.as_ref().is_some_and(|library| path.starts_with(library)))
            .filter(|path| !std::iter::once(&self.root).chain(&self.neighbors).any(|folder| path.starts_with(folder)))
            .filter_map(|path| path.ancestors().skip(1).find(|folder| folder.is_dir()))
            .map(Path::to_path_buf)
            .collect();
        tracing::debug!("The build read outside the project, in the folders {folders:?}.");
        if folders == self.outside {
            return;
        }
        let paths: Vec<(PathBuf, RecursiveMode)> =
            folders.iter().map(|folder| (folder.clone(), RecursiveMode::NonRecursive)).collect();
        match (!paths.is_empty()).then(|| watch(&self.sender, &paths)).transpose() {
            Ok(outside_watch) => self.outside_watch = outside_watch,
            Err(error) => {
                tracing::warn!("sharp can't watch the folders outside the project: {error}.");
                return;
            }
        }
        self.outside = folders;
    }

    fn follow_the_settings(&mut self) {
        let settings = settings(&self.root);
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        let (overrides, environment) = (&self.configuration.cli_overrides, &self.configuration.environment);
        let loaded = Configuration::load(overrides.clone(), environment.clone())
            .and_then(|configuration| Ok((sources(&configuration, &self.root)?, configuration)));
        // The build reports settings it can't read, and the watch keeps the last ones it could.
        if let Ok((sources, configuration)) = loaded {
            self.sources = sources;
            self.configuration = configuration;
        }
    }

    /// The first path that changed, once the changes of one save have joined.
    pub(crate) fn wait(&mut self) -> Result<PathBuf, Error> {
        let changed = loop {
            let event = self.events.recv().map_err(|_| DatabaseError::WatcherNotActive)?;
            if let Some(path) = event.ok().and_then(|event| self.changed(&event)) {
                break path;
            }
        };
        let mut saved = vec![changed.clone()];
        let clock = SystemClock;
        let mut settled = clock.now() + SETTLE;
        while let Some(left) = settled.checked_duration_since(clock.now()) {
            match self.events.recv_timeout(left) {
                Ok(Ok(event)) => {
                    if let Some(path) = self.changed(&event) {
                        saved.push(path);
                        settled = clock.now() + SETTLE;
                    }
                }
                Ok(Err(_)) => {}
                Err(_) => break,
            }
        }
        self.saved = saved
            .into_iter()
            .map(|path| {
                let status = status_of(&path);

                (path, status)
            })
            .collect();

        Ok(match changed.strip_prefix(&self.root) {
            Ok(path) if path.as_os_str().is_empty() => self.root.file_name().map_or_else(PathBuf::new, PathBuf::from),
            Ok(path) => path.to_path_buf(),
            Err(_) => changed,
        })
    }

    fn changed(&self, event: &notify::Event) -> Option<PathBuf> {
        if event.need_rescan() {
            return Some(event.paths.first().cloned().unwrap_or_else(|| self.root.clone()));
        }
        let entries = match event.kind {
            EventKind::Access(_) => return None,
            EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(_)) => true,
            _ => false,
        };
        let compiled = self.root.join(unit::COMPILED_FOLDER);
        let folders = CanonicalFolders::default();

        event
            .paths
            .iter()
            .find(|path| {
                !path.starts_with(&compiled)
                    && !self.copies.iter().any(|copy| path.starts_with(copy))
                    && (self.read.contains(*path)
                        || self.also.iter().any(|folder| path.starts_with(folder))
                        || self.neighbors.iter().any(|neighbor| {
                            path.strip_prefix(neighbor).is_ok_and(|inside| {
                                !["vendor", ".sharp", "tests", ".git"].iter().any(|out| inside.starts_with(out))
                                    && (is_code_file(inside) || inside.ends_with("sharp.toml"))
                            })
                        })
                        || self.hosts_code.iter().any(|code| path.starts_with(code) && is_code_file(path))
                        || (entries && path.parent().is_some_and(|folder| self.hosts_read.contains(folder)))
                        || self.sources.classify(path, &folders).is_some())
                    && !self.saved.get(*path).is_some_and(|kept| brings_nothing(*kept, status_of(path), self.started))
            })
            .cloned()
    }
}

/// The modification time of a file made now in the compiled folder of `root`, which tells the files written before
/// this moment from the ones written after it, on the file system's own clock.
fn now(root: &Path) -> Option<i64> {
    let folder = root.join(unit::COMPILED_FOLDER);
    std::fs::create_dir_all(&folder).ok()?;
    let marker = temp_file_in(&folder).ok()?;

    Some(Status::of(&marker.as_file().metadata().ok()?).1)
}

/// Whether an event on a path of the last save brings nothing that the build which began at `started` didn't read.
fn brings_nothing(kept: Option<Status>, found: Option<Status>, started: Option<i64>) -> bool {
    kept == found && started.is_some_and(|started| found.is_none_or(|found| found.is_older_than(started)))
}

/// Each file that sets the project at `root`, with what it holds.
fn settings(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut files: Vec<PathBuf> = SETTINGS.iter().map(|name| root.join(name)).collect();
    for file in mago_database::workspace::files_read(root) {
        let file = real(&file);
        if !files.contains(&file) {
            files.push(file);
        }
    }

    files.into_iter().map(|file| (file.clone(), std::fs::read(file).ok())).collect()
}

fn sources(configuration: &Configuration, root: &Path) -> Result<WorkspaceMatcher, Error> {
    let orchestrator = whole_workspace(configuration, ColorChoice::Never, false)?;

    Ok(WorkspaceMatcher::from_configuration(&orchestrator.database_configuration(root, true))?)
}

fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| match (path.parent(), path.file_name()) {
        (Some(folder), Some(name)) => real(folder).join(name),
        _ => path.to_path_buf(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_brings_nothing_only_when_the_file_is_as_the_build_began_with_it() {
        let saved = Some(Status(1, 10, 1, 1));

        assert!(brings_nothing(saved, saved, Some(11)));
        assert!(brings_nothing(None, None, Some(11)));
        assert!(!brings_nothing(saved, saved, Some(10)));
        assert!(!brings_nothing(saved, saved, None));
        assert!(!brings_nothing(saved, Some(Status(1, 10, 2, 1)), Some(11)));
        assert!(!brings_nothing(saved, None, Some(11)));
        assert!(!brings_nothing(None, saved, Some(11)));
    }
}
