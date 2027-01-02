//! What starts the next build of `sharp build --watch` and `sharp watch`, as `dotnet watch` takes its files from the
//! project's evaluation: the paths the last build read, which its records hold, and each new source file. The standard
//! library beside `sharp` is left out, since it changes only when `sharp` does, and a watch keeps running its own.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use clap::ColorChoice;
use notify::EventKind;
use notify::RecursiveMode;
use notify::event::ModifyKind;

use mago_database::clock::Clock;
use mago_database::clock::SystemClock;
use mago_database::error::DatabaseError;
use mago_database::error::IOAction;
use mago_database::loader::ExcludedFolders;
use mago_database::loader::Status;
use mago_database::membership::CanonicalFolders;
use mago_database::membership::WorkspaceMatcher;
use mago_database::watcher::shared_filesystem;
use mago_database::watcher::start_watcher;
use mago_extension_api::ForegroundProcess;
use mago_extension_api::exit_successfully_on_stop;
use mago_sharp_bridge::unit;

use crate::commands::changes::compared::Compared;
use crate::commands::changes::compared::interval;
use crate::commands::compile::ReadByABuild;
use crate::commands::compile::read_by_the_last_build;
use crate::commands::compile::status_of;
use crate::commands::compile::whole_workspace;
use crate::commands::packages;
use crate::config::Configuration;
use crate::config::standard_library_folder;
use crate::error::Error;
use crate::extensions::is_code_file;
use crate::utils::temp_file_in;

mod compared;

const SETTLE: Duration = Duration::from_millis(30);

const SETTINGS: [&str; 2] = ["composer.json", "sharp.toml"];

fn watch(
    sender: &mpsc::Sender<notify::Result<notify::Event>>,
    paths: &[(PathBuf, RecursiveMode)],
    excluded: &Arc<ExcludedFolders>,
) -> Result<Box<dyn notify::Watcher + Send>, Error> {
    let sender = sender.clone();
    let handler = move |event| {
        let _ = sender.send(event);
    };
    let excluded = Arc::clone(excluded);

    Ok(start_watcher(handler, paths, move |path: &Path, folder: bool| !folder || walked(&excluded, path))?)
}

/// Whether the watch reads the folder at `path`: every one but the compiled folder, `.git`, and those the project's
/// sources leave out.
fn walked(excluded: &ExcludedFolders, path: &Path) -> bool {
    !(path.ends_with(unit::COMPILED_FOLDER) || path.ends_with(".git") || excluded.contains(path))
}

/// What starts the next build: a change to a path the last build read, or a new source file.
pub(crate) struct Changes {
    root: PathBuf,
    /// The command line of the build or the test run each save starts.
    command: Vec<OsString>,
    /// Sets the project's settings as that command sets them, so the watch reads the record it writes.
    set_up: fn(&mut Configuration),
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
    /// A file `sharp` wrote itself after the last build started, with what it wrote, which no event on it saves anew.
    written: Option<(PathBuf, Vec<u8>)>,
    /// The modification time of a file made when the last build started.
    started: Option<i64>,
    outside_watch: Option<Box<dyn notify::Watcher + Send>>,
    excluded: Arc<ExcludedFolders>,
    /// The watched folders on a shared filesystem, whose paths the watch compares at intervals.
    shared: Vec<PathBuf>,
    compared: Compared,
    /// When the next comparison starts, or none when nothing is shared.
    due: Option<Instant>,
    /// The marker of the last record the comparison took statuses from.
    marker: Option<i64>,
    /// The events a comparison or the watcher gave that are not looked at yet.
    queued: VecDeque<notify::Event>,
    sender: mpsc::Sender<notify::Result<notify::Event>>,
    events: mpsc::Receiver<notify::Result<notify::Event>>,
    _project_watch: Box<dyn notify::Watcher + Send>,
}

impl Changes {
    /// Watches the project for `command`, which builds or tests it under the settings `set_up` leaves, and `also`, the
    /// folders the caller serves.
    pub(crate) fn of(
        configuration: &Configuration,
        set_up: fn(&mut Configuration),
        command: Vec<OsString>,
        also: &[&str],
    ) -> Result<Self, Error> {
        let mut configuration = configuration.clone();
        set_up(&mut configuration);
        let configuration = &configuration;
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
        let excluded = Arc::new(excluded(configuration, &root)?);
        let project_watch = watch(&sender, &watched, &excluded)?;
        let also: Vec<PathBuf> = also.iter().map(|folder| root.join(folder)).collect();
        let shared: Vec<PathBuf> = watched
            .iter()
            .map(|(folder, _)| folder)
            .filter(|folder| shared_filesystem(folder).is_some())
            .cloned()
            .collect();

        // No record lists what these folders hold, so the comparison starts from what they hold now.
        let mut compared = Compared::default();
        for folder in
            also.iter().chain(&neighbors).filter(|folder| shared.iter().any(|shared| folder.starts_with(shared)))
        {
            compared.know_tree(folder, &|path, _| {
                walked(&excluded, path) && !(path.ends_with("vendor") || path.ends_with("tests"))
            });
        }
        let due = (!shared.is_empty()).then(|| SystemClock.now() + interval(Duration::ZERO));

        exit_successfully_on_stop();

        Ok(Self {
            command,
            set_up,
            also,
            excluded,
            shared,
            compared,
            due,
            marker: None,
            queued: VecDeque::new(),
            read: settings.iter().map(|(path, _)| path.clone()).collect(),
            neighbors,
            copies,
            hosts_read: BTreeSet::new(),
            hosts_code: Vec::new(),
            outside: BTreeSet::new(),
            saved: BTreeMap::new(),
            written: None,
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
        let sharp = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("sharp"));
        let run = |error| DatabaseError::io(IOAction::ReadFile, &sharp, error);
        let mut command = Command::new(&sharp);
        command.args(&self.command);
        let status = ForegroundProcess::spawn(&mut command).map_err(run)?.wait();

        Ok(status.map_err(run)?.success())
    }

    /// Runs `write`, and takes a change it makes to the project's file `name` for its own, not for somebody's save.
    pub(crate) fn writing<T>(&mut self, name: &str, write: impl FnOnce() -> T) -> T {
        let file = self.root.join(name);
        let before = std::fs::read(&file).ok();
        let result = write();
        if let Ok(after) = std::fs::read(&file)
            && before.as_ref() != Some(&after)
        {
            self.written = Some((file, after));
        }

        result
    }

    /// Reads what the build that just ended read, from its record. A build that left no record leaves the last one's
    /// paths watched.
    pub(crate) fn follow_the_last_build(&mut self) {
        self.follow_the_settings();
        let Some(last) = read_by_the_last_build(&self.configuration, &self.root) else {
            return;
        };
        self.hosts_read = last.hosts.iter().map(|path| real(path)).collect();
        self.hosts_code = last.hosts_code.iter().map(|path| real(path)).collect();
        self.read = last.build.iter().map(|path| real(path)).chain(self.hosts_read.iter().cloned()).collect();
        self.read.extend(self.settings.iter().map(|(path, _)| path.clone()));
        self.compare_from(last);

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
        match (!paths.is_empty()).then(|| watch(&self.sender, &paths, &self.excluded)).transpose() {
            Ok(outside_watch) => self.outside_watch = outside_watch,
            Err(error) => {
                tracing::warn!("sharp can't watch the folders outside the project: {error}.");
                return;
            }
        }
        for folder in folders.iter().filter(|folder| shared_filesystem(folder).is_some()) {
            if !self.shared.contains(folder) {
                self.shared.push(folder.clone());
                self.due.get_or_insert_with(|| SystemClock.now() + interval(Duration::ZERO));
            }
        }
        self.outside = folders;
    }

    /// Has the comparison start from each shared path the last build read, as the build found it, which its record
    /// holds for a source file and a folder. A build that left no new record leaves what the watch knows.
    fn compare_from(&mut self, last: ReadByABuild) {
        let new = self.marker.replace(last.marker) != Some(last.marker);
        let found: BTreeMap<PathBuf, Status> =
            last.found.into_iter().map(|(path, status)| (real(&path), status)).collect();
        let mut folders: BTreeMap<PathBuf, BTreeSet<OsString>> =
            last.folders.into_iter().map(|(path, names)| (real(&path), names)).collect();
        for path in &self.read {
            // A folder outside the project is shared when the file the build read in it is.
            let shared = self.shared.iter().any(|shared| path.starts_with(shared))
                || (!path.starts_with(&self.root) && shared_filesystem(path).is_some());
            if !shared {
                continue;
            }
            match found.get(path) {
                Some(status) if new => {
                    self.compared.know(path.clone(), Some(*status));
                    if let Some(names) = folders.remove(path) {
                        self.compared.list(path.clone(), names);
                    }
                }
                Some(_) => {}
                // A file written since the build started may not be what the build read, so it differs.
                None if !self.compared.knows(path) => {
                    let status = status_of(path)
                        .filter(|status| self.started.is_some_and(|started| status.is_older_than(started)));
                    self.compared.know(path.clone(), status);
                }
                None => {}
            }
        }
    }

    /// The next path that changed, or none once `until` passes.
    fn next(&mut self, until: Option<Instant>) -> Result<Option<PathBuf>, Error> {
        let clock = SystemClock;
        loop {
            while let Some(event) = self.queued.pop_front() {
                if let Some(path) = self.changed(&event) {
                    if self.shared.iter().any(|shared| path.starts_with(shared)) {
                        self.compared.note(&path);
                    }

                    return Ok(Some(path));
                }
            }
            // Read from the clock, since a wait for an event never times out while events keep coming, as a log written
            // without pause sends them.
            let now = clock.now();
            if self.due.is_some_and(|due| due <= now) {
                self.compare();
                continue;
            }
            if until.is_some_and(|until| until <= now) {
                return Ok(None);
            }
            let event = match [until, self.due].into_iter().flatten().min() {
                None => self.events.recv().map_err(|_| DatabaseError::WatcherNotActive)?,
                Some(by) => match self.events.recv_timeout(by.saturating_duration_since(now)) {
                    Ok(event) => event,
                    Err(RecvTimeoutError::Disconnected) => return Err(DatabaseError::WatcherNotActive.into()),
                    Err(RecvTimeoutError::Timeout) => continue,
                },
            };
            let Ok(mut event) = event else { continue };
            if !event.need_rescan() {
                // On a shared folder an event is a hint: it can come minutes after the comparison found its change.
                event.paths.retain(|path| {
                    !self.shared.iter().any(|shared| path.starts_with(shared)) || self.compared.differs(path)
                });
            }
            self.queued.push_back(event);
        }
    }

    fn compare(&mut self) {
        let clock = SystemClock;
        let started = clock.now();
        let excluded = Arc::clone(&self.excluded);
        for (path, kind) in self.compared.changed(&|path, _| walked(&excluded, path)) {
            self.queued.push_back(notify::Event::new(kind).add_path(path));
        }
        let ended = clock.now();
        self.due = Some(ended + interval(ended.duration_since(started)));
    }

    fn follow_the_settings(&mut self) {
        let settings = settings(&self.root);
        if settings == self.settings {
            return;
        }
        self.settings = settings;
        let (overrides, environment) = (&self.configuration.cli_overrides, &self.configuration.environment);
        let loaded = Configuration::load(overrides.clone(), environment.clone()).and_then(|mut configuration| {
            (self.set_up)(&mut configuration);

            Ok((sources(&configuration, &self.root)?, configuration))
        });
        // The build reports settings it can't read, and the watch keeps the last ones it could.
        if let Ok((sources, configuration)) = loaded {
            self.sources = sources;
            self.configuration = configuration;
        }
    }

    /// The first path that changed, once the changes of one save have joined.
    pub(crate) fn wait(&mut self) -> Result<PathBuf, Error> {
        let changed = loop {
            if let Some(path) = self.next(None)? {
                break path;
            }
        };
        let mut saved = vec![changed.clone()];
        let clock = SystemClock;
        let mut settled = clock.now() + SETTLE;
        while let Some(path) = self.next(Some(settled))? {
            saved.push(path);
            settled = clock.now() + SETTLE;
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
                    && !self.written.as_ref().is_some_and(|(file, contents)| {
                        file == *path && std::fs::read(file).is_ok_and(|found| found == *contents)
                    })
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

fn excluded(configuration: &Configuration, root: &Path) -> Result<ExcludedFolders, Error> {
    let orchestrator = whole_workspace(configuration, ColorChoice::Never, false)?;

    Ok(ExcludedFolders::from_configuration(&orchestrator.database_configuration(root, true))?)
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
