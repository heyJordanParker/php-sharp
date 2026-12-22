//! The watcher of folders: the operating system's, synced by a cookie file, and a poll of each folder on a filesystem
//! whose changes the operating system reports late or not at all.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::mpsc::Receiver;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use mago_hash::HashMap;
use mago_hash::HashMapExt;
use notify::Config;
use notify::Event;
use notify::EventHandler;
use notify::EventKind;
use notify::RecursiveMode;
use notify::Watcher as NotifyWatcher;
use notify::event::Flag;
use notify::event::MetadataKind;
use notify::event::ModifyKind;

use crate::clock::Clock;
use crate::clock::SystemClock;
use crate::error::DatabaseError;
use crate::filesystem;
use crate::filesystem::Filesystem;

#[cfg(target_os = "macos")]
mod fsevents;

/// The operating system's watcher: on macOS mago's own FSEvents watcher, which loads CoreServices when it starts, so
/// mago links no framework (#832), and elsewhere notify's.
#[cfg(target_os = "macos")]
type SystemWatcher = fsevents::FsEventWatcher;
#[cfg(not(target_os = "macos"))]
type SystemWatcher = notify::RecommendedWatcher;

/// The start of the name of each cookie file [`start_watcher`] writes, so every watcher leaves out every cookie.
const COOKIE_PREFIX: &str = ".mago-watch-cookie-";

const COOKIE_DEADLINE: Duration = Duration::from_secs(30);

/// Starts a watcher of each of `paths` that gives `handler` each change made after it returns, and no cookie file.
///
/// A path on a filesystem whose client caches what it reads, as [`remote_filesystem`] names it, is checked every
/// `poll_interval` by a walk that compares each file's write time and size, as `notify`'s `PollWatcher` does, since the
/// operating system reports a change there late or not at all: on a container's bind mount from macOS, inotify reports
/// an edit made on the Mac up to minutes later, while the edit is readable at once. Every other path has the operating
/// system watcher, and no poll.
///
/// An operating system watcher can start reporting some time after it is asked to: on a busy Mac, FSEvents reports a
/// stream's changes minutes late and never reports a change made before the stream started. So, as Watchman syncs its
/// clients, the watcher writes and deletes a cookie file, of a name no other watcher uses, in each watched folder once
/// it started, since it reports each later change in that folder after the cookie. The cookie is waited for however
/// late it comes, on a thread of its own, and written again at a longer interval each time while the watcher has not
/// reported it, since a watcher can miss one written as its stream starts. So this returns once the watcher started:
/// what the files were as it returned is walked first, and once a folder's cookie comes, a second walk of the folder
/// gives `handler` each change made there before it. A busy FSEvents can also report a change made before the watcher started, as the `composer.lock` a
/// project wrote just before the watch started, so `handler` gets no change the watcher reports in a folder
/// before that folder's cookie. A walk reads only the folders and files `polled` takes, as [`Walk`] says. A folder the
/// cookie cannot be written to, such as a read-only one, gets a warning that
/// names it and the error.
///
/// # Errors
///
/// Returns the error of starting the operating system watcher, of watching one of `paths`, or of starting the poll's or
/// the sync's thread.
pub fn start_watcher<H, P>(
    handler: H,
    paths: &[(PathBuf, RecursiveMode)],
    poll_interval: Duration,
    polled: P,
) -> Result<Box<dyn NotifyWatcher + Send>, DatabaseError>
where
    H: EventHandler + Clone,
    P: Fn(&Path, bool) -> bool + Send + Sync + 'static,
{
    start_watcher_of::<SystemWatcher, H, P>(
        handler,
        paths,
        &unique_cookie(),
        poll_interval,
        remote_filesystem,
        polled,
        SystemClock,
    )
}

/// An operating system watcher that stops on a thread of its own when dropped. FSEvents can take minutes to stop a
/// stream while fseventsd is behind, and notify 8.2's FSEvents watcher can wait forever for a run loop that missed its
/// stop, so the watch goes on while the watcher stops.
struct StopsAside(Option<Box<dyn NotifyWatcher + Send>>);

impl NotifyWatcher for StopsAside {
    fn new<F>(event_handler: F, config: Config) -> notify::Result<Self>
    where
        F: EventHandler,
    {
        Ok(Self(Some(Box::new(SystemWatcher::new(event_handler, config)?))))
    }

    fn watch(&mut self, path: &Path, recursive_mode: RecursiveMode) -> notify::Result<()> {
        self.0.as_mut().map_or(Ok(()), |watcher| watcher.watch(path, recursive_mode))
    }

    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.0.as_mut().map_or(Ok(()), |watcher| watcher.unwatch(path))
    }

    fn kind() -> notify::WatcherKind {
        SystemWatcher::kind()
    }
}

impl Drop for StopsAside {
    fn drop(&mut self) {
        if let Some(watcher) = self.0.take() {
            std::thread::spawn(move || drop(watcher));
        }
    }
}

struct Unsynced {
    folder: PathBuf,
    recursive_mode: RecursiveMode,
    cookie: String,
    seen: HashMap<PathBuf, Seen>,
    first_written: Instant,
}

/// A start of cookie names that no other watcher of any `mago` uses.
fn unique_cookie() -> String {
    static WATCHERS: AtomicUsize = AtomicUsize::new(0);

    format!("{COOKIE_PREFIX}{}-{}-", std::process::id(), WATCHERS.fetch_add(1, Ordering::Relaxed))
}

/// What the thread that syncs the operating system watcher of [`start_watcher_of`] hears.
enum Syncing {
    /// The watcher reported the cookie of this name.
    Reported(String),
    /// The watch stopped.
    Stop,
}

/// [`start_watcher`] with a watcher of type `W`, whose cookie in the folder at index `n` of the watched folders is
/// named `cookie` then `n`, and which polls each path `remote` names a filesystem of. A walk reads only the folders and
/// files `polled` takes, as [`Walk`] says. The cookies' waits read `clock`.
fn start_watcher_of<W, H, P>(
    handler: H,
    paths: &[(PathBuf, RecursiveMode)],
    cookie: &str,
    poll_interval: Duration,
    remote: fn(&Path) -> Option<&'static str>,
    polled: P,
    clock: impl Clock + 'static,
) -> Result<Box<dyn NotifyWatcher + Send>, DatabaseError>
where
    W: NotifyWatcher + Send + 'static,
    H: EventHandler + Clone,
    P: Fn(&Path, bool) -> bool + Send + Sync + 'static,
{
    let polled = Arc::new(polled);
    let (mut polled_paths, mut native_paths) = (Vec::new(), Vec::new());
    let mut named = Vec::new();
    for (path, recursive_mode) in paths {
        match remote(path) {
            Some(filesystem) => {
                named.push(format!("{} ({filesystem})", path.display()));
                polled_paths.push((path.clone(), *recursive_mode));
            }
            None => native_paths.push((path.clone(), *recursive_mode)),
        }
    }

    let mut watching = Watching { syncing: None, polling: None };
    if !native_paths.is_empty() {
        watching.syncing =
            Some(start_synced::<W, H, P>(handler.clone(), &native_paths, cookie, Arc::clone(&polled), clock)?);
    }
    if !polled_paths.is_empty() {
        tracing::info!(
            "The file watcher checks the files in {} every {poll_interval:?}, since that filesystem reports a change late or not at all.",
            named.join(", ")
        );
        let poll = Walk { folders: polled_paths, polled };
        // The poll reports only what changes after this first walk, which ends before the watcher is returned.
        let seen = poll.walk();
        let (stop, stopped) = mpsc::channel();
        spawn_logging("mago-watch-poll", move || poll.run(seen, handler, poll_interval, &stopped))?;
        watching.polling = Some(stop);
    }

    Ok(Box::new(watching))
}

/// Starts the operating system watcher of `paths`, and a thread that writes each folder's cookie, waits for each
/// however late it comes, and then gives `handler` each change a [`Walk`] of the folder finds since this returned, as
/// [`start_watcher`] says. Returns the sender that stops both.
///
/// # Errors
///
/// Returns the error of starting the watcher, of watching one of `paths`, or of starting the thread.
fn start_synced<W, H, P>(
    handler: H,
    paths: &[(PathBuf, RecursiveMode)],
    cookie: &str,
    polled: Arc<P>,
    clock: impl Clock + 'static,
) -> Result<mpsc::Sender<Syncing>, DatabaseError>
where
    W: NotifyWatcher + Send + 'static,
    H: EventHandler + Clone,
    P: Fn(&Path, bool) -> bool + Send + Sync + 'static,
{
    let mut handler = ReportsOnce { handler, reported: Arc::default() };
    let (syncing, heard) = mpsc::channel();
    // Whether the watcher reported every folder's cookie, from which on `handler` gets every change it reports.
    let started = Arc::new(AtomicBool::new(false));
    let native_handler = {
        let mut handler = handler.clone();
        let cookie = cookie.to_owned();
        let reported = syncing.clone();
        let started = Arc::clone(&started);
        // The folders whose cookie the watcher reported, at the real path it reports them under.
        let mut synced: Vec<PathBuf> = Vec::new();
        move |result: notify::Result<Event>| {
            let Ok(mut event) = result else {
                return handler.handle_event(result);
            };
            let named_paths = !event.paths.is_empty();
            event.paths.retain(|path| {
                let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
                if name.starts_with(&cookie) {
                    synced.extend(path.parent().map(Path::to_path_buf));
                    let _ = reported.send(Syncing::Reported(name.to_owned()));
                }

                !name.starts_with(COOKIE_PREFIX)
            });
            // A change the watcher reports in a folder before that folder's cookie was made before it started.
            let made_since = started.load(Ordering::SeqCst)
                || event.need_rescan()
                || event.paths.iter().all(|path| synced.iter().any(|folder| path.starts_with(folder)));
            if made_since && (!named_paths || !event.paths.is_empty()) {
                handler.handle_event(Ok(event));
            }
        }
    };

    // Each folder with the name of its cookie, as the watcher reports a path under the folder's real path.
    let folders: Vec<(PathBuf, RecursiveMode, String)> = paths
        .iter()
        .filter(|(path, _)| path.is_dir())
        .enumerate()
        .map(|(index, (path, recursive_mode))| (path.clone(), *recursive_mode, format!("{cookie}{index}")))
        .collect();
    // What each folder's files are as this returns, which its walk once its cookie comes is compared with.
    let before: Vec<HashMap<PathBuf, Seen>> = folders
        .iter()
        .map(|(folder, recursive_mode, _)| {
            Walk { folders: vec![(folder.clone(), *recursive_mode)], polled: Arc::clone(&polled) }.walk()
        })
        .collect();

    let starting = Instant::now();
    let mut watcher = W::new(native_handler, Config::default()).map_err(DatabaseError::WatcherInit)?;
    // All paths at once, as FSEvents stops and starts its stream again for each path watched on its own.
    let mut added = watcher.paths_mut();
    for (path, recursive_mode) in paths {
        added.add(path, *recursive_mode).map_err(DatabaseError::WatcherWatch)?;
    }
    added.commit().map_err(DatabaseError::WatcherWatch)?;
    let mut watcher = StopsAside(Some(Box::new(watcher)));

    spawn_logging("mago-watch-sync", move || {
        let mut unsynced: Vec<Unsynced> = Vec::new();
        for ((folder, recursive_mode, cookie), seen) in folders.into_iter().zip(before) {
            match write_cookie(&folder, &cookie) {
                Ok(()) => unsynced.push(Unsynced { folder, recursive_mode, cookie, seen, first_written: clock.now() }),
                Err(error) => tracing::warn!(
                    "Could not write the file watcher's cookie in {}, so a change made there as the watch starts can be missed: {error}",
                    folder.display()
                ),
            }
        }
        // A watcher can miss a cookie written as its stream starts, so each cookie it has not reported is written again,
        // a second after the last write and twice as long each time after, up to `COOKIE_DEADLINE` apart. A cookie still
        // unheard `COOKIE_DEADLINE` after its first write means the stream dropped the folder's events, as Watchman
        // treats FSEvents' dropped-events flags: the folder is reported dropped, which reads its files again, and its
        // stream is started again.
        let (mut written, mut rewrite) = (clock.now(), Duration::from_secs(1));
        loop {
            if unsynced.is_empty() && !started.swap(true, Ordering::SeqCst) {
                tracing::debug!("The file watcher reported its cookies after {:?}.", starting.elapsed());
            }
            let message = if unsynced.is_empty() {
                heard.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                clock.recv_timeout(&heard, rewrite.saturating_sub(clock.now().duration_since(written)))
            };
            match message {
                Ok(Syncing::Reported(name)) => {
                    if let Some(index) = unsynced.iter().position(|folder| folder.cookie == name) {
                        let Unsynced { folder, recursive_mode, seen, .. } = unsynced.remove(index);
                        let walk = Walk { folders: vec![(folder, recursive_mode)], polled: Arc::clone(&polled) };
                        report_changes(&seen, &walk.walk(), &mut handler);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let now = clock.now();
                    let dropped: Vec<&mut Unsynced> = unsynced
                        .iter_mut()
                        .filter(|unsynced| now.duration_since(unsynced.first_written) >= COOKIE_DEADLINE)
                        .collect();
                    if !dropped.is_empty()
                        && let Some(stream) = watcher.0.as_mut()
                    {
                        let mut restarted = stream.paths_mut();
                        let mut result = Ok(());
                        for unsynced in &dropped {
                            result = result
                                .and(restarted.remove(&unsynced.folder))
                                .and(restarted.add(&unsynced.folder, unsynced.recursive_mode));
                        }
                        if let Err(error) = result.and(restarted.commit()) {
                            let folders: Vec<String> =
                                dropped.iter().map(|unsynced| unsynced.folder.display().to_string()).collect();
                            tracing::warn!(
                                "The file watcher could not start its stream on {} again: {error}",
                                folders.join(", ")
                            );
                        }
                    }
                    for Unsynced { folder, recursive_mode, seen, first_written, .. } in dropped {
                        handler.handle_event(Ok(Event::new(EventKind::Other)
                            .set_flag(Flag::Rescan)
                            .add_path(folder.clone())));
                        *seen = Walk { folders: vec![(folder.clone(), *recursive_mode)], polled: Arc::clone(&polled) }
                            .walk();
                        *first_written = now;
                    }
                    for Unsynced { folder, cookie, .. } in &unsynced {
                        let _ = write_cookie(folder, cookie);
                    }
                    (written, rewrite) = (now, (rewrite * 2).min(COOKIE_DEADLINE));
                }
                Ok(Syncing::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        drop(watcher);
    })?;

    Ok(syncing)
}

/// Runs `work` on a thread named `name`, which logs where its caller logs.
fn spawn_logging(name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), DatabaseError> {
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || tracing::dispatcher::with_default(&dispatch, work))
        .map(drop)
        .map_err(|error| DatabaseError::WatcherInit(notify::Error::io(error)))
}

/// Writes and deletes the cookie `name` in `folder`, which the operating system watcher reports once it watches it.
fn write_cookie(folder: &Path, name: &str) -> std::io::Result<()> {
    let path = folder.join(name);
    std::fs::write(&path, b"")?;
    if let Err(error) = std::fs::remove_file(&path) {
        tracing::warn!("Could not delete the file watcher's cookie {}: {error}", path.display());
    }

    Ok(())
}

/// What a file was at a walk: its size and write time, the status a walk reads without the file's contents.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seen {
    size: u64,
    modified: Option<std::time::SystemTime>,
}

impl Seen {
    fn of(metadata: &std::fs::Metadata) -> Self {
        Self { size: metadata.len(), modified: metadata.modified().ok() }
    }
}

/// Whether an event of `kind` reports a change to its paths. The poll watcher reports an edit as a new write time, the
/// one change of metadata that counts as an edit.
fn reports_change(kind: EventKind) -> bool {
    !matches!(kind, EventKind::Other | EventKind::Any | EventKind::Access(_))
        && !matches!(kind, EventKind::Modify(ModifyKind::Metadata(kind)) if kind != MetadataKind::WriteTime)
}

#[derive(Clone)]
struct ReportsOnce<H> {
    handler: H,
    reported: Arc<Mutex<HashMap<PathBuf, Seen>>>,
}

impl<H> EventHandler for ReportsOnce<H>
where
    H: EventHandler,
{
    fn handle_event(&mut self, event: notify::Result<Event>) {
        let Ok(mut event) = event else {
            return self.handler.handle_event(event);
        };
        if event.need_rescan() || event.paths.is_empty() || !reports_change(event.kind) {
            return self.handler.handle_event(Ok(event));
        }
        let mut reported = self.reported.lock().unwrap_or_else(PoisonError::into_inner);
        event.paths.retain(|path| match std::fs::metadata(path) {
            Ok(metadata) => {
                let seen = Seen::of(&metadata);
                let last = reported.insert(path.clone(), seen.clone());
                if last.as_ref() == Some(&seen) {
                    tracing::debug!(
                        "The file watcher dropped a {:?} event of {}, reported as {last:?} and now {seen:?}.",
                        event.kind,
                        path.display()
                    );
                }

                last.as_ref() != Some(&seen)
            }
            Err(_) => {
                reported.remove(path);
                true
            }
        });
        drop(reported);
        if !event.paths.is_empty() {
            self.handler.handle_event(Ok(event));
        }
    }
}

/// A walk of folders that reads each file's status, which the poll of a folder on a filesystem [`remote_filesystem`]
/// names repeats every poll interval, and a folder's sync walks once its cookie comes.
struct Walk<P> {
    /// Each walked folder, or file, and how deep the walk reads it.
    folders: Vec<(PathBuf, RecursiveMode)>,
    /// Whether a walk reads the folder, given as `true`, or the file at a path. A folder it does not read it does not
    /// go into either.
    polled: Arc<P>,
}

impl<P> Walk<P>
where
    P: Fn(&Path, bool) -> bool,
{
    /// Walks the folders every `poll_interval`, counted from the start of the last walk, until `stopped` ends, and gives
    /// `handler` each change since the walk that gave `seen`.
    fn run<H>(self, mut seen: HashMap<PathBuf, Seen>, mut handler: H, poll_interval: Duration, stopped: &Receiver<()>)
    where
        H: EventHandler,
    {
        let mut walked = Instant::now();
        while stopped.recv_timeout(poll_interval.saturating_sub(walked.elapsed())) == Err(RecvTimeoutError::Timeout) {
            walked = Instant::now();
            let now = self.walk();
            report_changes(&seen, &now, &mut handler);
            seen = now;
        }
    }

    /// Each file of the walked folders that `polled` reads, other than a cookie, with its status now.
    fn walk(&self) -> HashMap<PathBuf, Seen> {
        let mut seen = HashMap::new();
        for (folder, recursive_mode) in &self.folders {
            let real = folder.canonicalize().unwrap_or_else(|_| folder.clone());
            let depth = if *recursive_mode == RecursiveMode::Recursive { usize::MAX } else { 1 };
            let walk = walkdir::WalkDir::new(folder).follow_links(true).max_depth(depth).into_iter();
            for entry in walk.filter_entry(|entry| {
                // A folder is matched at its real path, as the loader matches it, the walked folder itself among them.
                let relative = entry.path().strip_prefix(folder).unwrap_or(entry.path());
                !entry.file_type().is_dir()
                    || (self.polled)(&if entry.depth() == 0 { real.clone() } else { real.join(relative) }, true)
            }) {
                let Ok(entry) = entry else { continue };
                let path = entry.path();
                if entry.file_type().is_dir()
                    || path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(COOKIE_PREFIX))
                    || !(self.polled)(path, false)
                {
                    continue;
                }
                let Ok(metadata) = entry.metadata() else { continue };
                seen.insert(path.to_path_buf(), Seen::of(&metadata));
            }
        }

        seen
    }
}

/// Gives `handler` each file `now` holds that `before` lacks as made, each whose status changed as edited, and each
/// `before` holds that `now` lacks as removed.
fn report_changes<H>(before: &HashMap<PathBuf, Seen>, now: &HashMap<PathBuf, Seen>, handler: &mut H)
where
    H: EventHandler,
{
    for (path, seen) in now {
        let kind = match before.get(path) {
            None => EventKind::Create(notify::event::CreateKind::File),
            Some(earlier) if earlier != seen => EventKind::Modify(ModifyKind::Data(notify::event::DataChange::Content)),
            Some(_) => continue,
        };
        handler.handle_event(Ok(Event::new(kind).add_path(path.clone())));
    }
    for path in before.keys().filter(|path| !now.contains_key(*path)) {
        let kind = EventKind::Remove(notify::event::RemoveKind::File);
        handler.handle_event(Ok(Event::new(kind).add_path(path.clone())));
    }
}

/// The watch [`start_watcher`] gives: the stops of its poll, when it polls, and of its operating system watcher, when
/// it has one. Dropping it stops both: the poll at its next check, without waiting for a walk, and the operating system
/// watcher aside.
struct Watching {
    syncing: Option<mpsc::Sender<Syncing>>,
    #[allow(dead_code, reason = "dropping it stops the poll")]
    polling: Option<mpsc::Sender<()>>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        if let Some(syncing) = &self.syncing {
            let _ = syncing.send(Syncing::Stop);
        }
    }
}

impl NotifyWatcher for Watching {
    fn new<F>(_event_handler: F, _config: Config) -> notify::Result<Self>
    where
        F: EventHandler,
    {
        Err(notify::Error::generic("a watch starts only through start_watcher"))
    }

    fn watch(&mut self, _path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
        Err(notify::Error::generic("a watch watches only the paths start_watcher gave it"))
    }

    fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
        Err(notify::Error::generic("a watch watches only the paths start_watcher gave it"))
    }

    fn kind() -> notify::WatcherKind {
        SystemWatcher::kind()
    }
}

/// The name of the filesystem that holds `path` when its client caches a file's status and contents, so a change
/// there reaches the operating system watcher late or not at all, as [`filesystem::of`] names it.
fn remote_filesystem(path: &Path) -> Option<&'static str> {
    match filesystem::of(path) {
        Some(Filesystem::Remote(name)) => Some(name),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;

    use mago_hash::HashSet;
    use mago_hash::HashSetExt;
    use notify::WatcherKind;
    use notify::event::CreateKind;
    use notify::event::DataChange;

    use super::*;
    use crate::clock::FakeClock;
    use crate::clock::WATCH_DEADLINE;
    use crate::clock::poll_until;

    /// A project folder with an `app` and a `vendor` folder, at its real path.
    fn project() -> (tempfile::TempDir, PathBuf) {
        let directory = tempfile::tempdir().expect("a temporary folder should be made");
        let root = directory.path().canonicalize().expect("the temporary folder should have a real path");
        for folder in ["app", "vendor"] {
            std::fs::create_dir_all(root.join(folder)).expect("the project's folder should be made");
        }

        (directory, root)
    }

    /// Writes `contents` to the file `name` in `root`.
    fn write(root: &Path, name: &str, contents: &str) {
        std::fs::write(root.join(name), contents).expect("the file should be written");
    }

    /// Whether `path` names a cookie file.
    fn is_cookie(path: &Path) -> bool {
        path.file_name().is_some_and(|name| name.to_string_lossy().starts_with(COOKIE_PREFIX))
    }

    /// The paths of each event `received` gives, up to the first that names `file`, or of each within
    /// [`WATCH_DEADLINE`] when none does.
    fn paths_until(received: &Receiver<notify::Result<Event>>, file: &Path) -> Vec<PathBuf> {
        let deadline = Instant::now() + WATCH_DEADLINE;
        let mut paths = Vec::new();
        while !paths.iter().any(|path| path == file)
            && let Ok(event) = received.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            paths.extend(event.expect("the watcher should report no error").paths);
        }

        paths
    }

    /// An operating system watcher of `folder` that reports every change, cookies included, from the time it returns: it
    /// returns once it reported a file it wrote there.
    fn live_watcher(folder: &Path) -> (SystemWatcher, Receiver<notify::Result<Event>>) {
        let (events, received) = mpsc::channel();
        let mut watcher = SystemWatcher::new(events, Config::default()).expect("the watcher should start");
        watcher.watch(folder, RecursiveMode::Recursive).expect("the folder should be watched");
        let ready = folder.join("ready");
        let reported = poll_until(WATCH_DEADLINE, || {
            std::fs::write(&ready, "").expect("the file should be written");
            received
                .recv_timeout(Duration::from_millis(100))
                .is_ok_and(|event| event.is_ok_and(|event| event.paths.contains(&ready)))
        });
        assert!(reported, "the watcher reported no write of {} within {WATCH_DEADLINE:?}", ready.display());

        (watcher, received)
    }

    /// The cookies whose delete `received` reports, once `count` of them, or each within [`WATCH_DEADLINE`].
    fn removed_cookies(received: &Receiver<notify::Result<Event>>, count: usize) -> HashSet<PathBuf> {
        let deadline = Instant::now() + WATCH_DEADLINE;
        let mut removed = HashSet::new();
        while removed.len() < count
            && let Ok(event) = received.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            let event = event.expect("the watcher should report no error");
            if event.kind.is_remove() {
                removed.extend(event.paths.into_iter().filter(|path| is_cookie(path)));
            }
        }

        removed
    }

    /// No handler sees a cookie: not its watcher's own, nor the one a second watcher of the same folder writes once the
    /// first is live, and each is gone from the folder once its delete is reported.
    #[test]
    fn a_cookie_never_reaches_a_handler() {
        let (_directory, root) = project();
        let app = [(root.join("app"), RecursiveMode::Recursive)];
        let (_live, reported) = live_watcher(&root.join("app"));
        let (events, received) = mpsc::channel();

        let _watcher = start_watcher(events, &app, Duration::from_millis(50), |_: &Path, _| true)
            .expect("the watcher should start");
        let _second = start_watcher(|_: notify::Result<Event>| {}, &app, Duration::from_millis(50), |_: &Path, _| true)
            .expect("the second watcher should start");
        let cookies = removed_cookies(&reported, 2);
        assert_eq!(cookies.len(), 2, "each watcher's cookie should be deleted: {cookies:?}");
        write(&root, "app/a.php", "<?php\n\necho 1;\n");

        let file = root.join("app/a.php");
        let paths = paths_until(&received, &file);
        assert!(paths.contains(&file), "no event names {}: {paths:?}", file.display());
        assert!(!paths.iter().any(|path| is_cookie(path)), "{paths:?}");
        let names: Vec<PathBuf> = std::fs::read_dir(root.join("app"))
            .expect("the folder should be read")
            .map(|entry| entry.expect("the folder's entry should be read").path())
            .collect();
        assert!(!names.iter().any(|path| is_cookie(path)), "{names:?}");
    }

    /// The log lines a test's subscriber writes.
    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);

    impl Log {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
        }

        /// A dispatcher that writes each log line to this log. While one dispatcher exists, tracing keeps a log line's
        /// interest from the dispatcher of the first thread to reach it, so a test running beside this one with none
        /// would silence the line here: a second dispatcher, alive for the whole run, makes tracing ask every one.
        fn dispatch(&self) -> tracing::Dispatch {
            static SECOND: std::sync::LazyLock<tracing::Dispatch> =
                std::sync::LazyLock::new(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
            std::sync::LazyLock::force(&SECOND);
            let log = self.clone();

            tracing::Dispatch::new(
                tracing_subscriber::fmt()
                    .with_ansi(false)
                    .with_max_level(tracing::Level::DEBUG)
                    .with_writer(move || log.clone())
                    .finish(),
            )
        }
    }

    impl std::io::Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Runs `start` with a subscriber that keeps the log, and returns what `start` returns with the log.
    fn logged<T>(start: impl FnOnce() -> T) -> (T, String) {
        let log = Log::default();
        let started = tracing::dispatcher::with_default(&log.dispatch(), start);

        (started, log.text())
    }

    /// The name each cookie of the tests' own watchers starts with.
    const TEST_COOKIE: &str = ".mago-watch-cookie-test-";

    /// A watcher that reports the cookie of each of the first `FOLDERS` folders it watches, as it starts on the folder,
    /// and nothing else, as a native watcher whose stream of each later folder never starts.
    struct ReportsCookies<const FOLDERS: usize> {
        handler: Box<dyn EventHandler>,
        watched: usize,
    }

    impl<const FOLDERS: usize> NotifyWatcher for ReportsCookies<FOLDERS> {
        fn new<F>(handler: F, _config: Config) -> notify::Result<Self>
        where
            F: EventHandler,
        {
            Ok(Self { handler: Box::new(handler), watched: 0 })
        }

        fn watch(&mut self, path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
            if self.watched < FOLDERS {
                let cookie = path.join(format!("{TEST_COOKIE}{}", self.watched));
                self.handler.handle_event(Ok(Event::new(EventKind::Create(CreateKind::File)).add_path(cookie)));
            }
            self.watched += 1;

            Ok(())
        }

        fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    /// Starts a watcher of type `W` of `folders` on no polled filesystem, and returns it with the log its threads write.
    fn start_logged<W>(folders: &[(PathBuf, RecursiveMode)]) -> (Box<dyn NotifyWatcher + Send>, Log)
    where
        W: NotifyWatcher + Send + 'static,
    {
        let log = Log::default();
        let watcher = tracing::dispatcher::with_default(&log.dispatch(), || {
            start_watcher_of::<W, _, _>(
                |_: notify::Result<Event>| {},
                folders,
                TEST_COOKIE,
                Duration::from_millis(50),
                |_| None,
                |_: &Path, _| true,
                SystemClock,
            )
            .expect("the watcher should start")
        });

        (watcher, log)
    }

    /// Whether `log` holds `line` within [`WATCH_DEADLINE`].
    fn logs(log: &Log, line: &str) -> bool {
        poll_until(WATCH_DEADLINE, || log.text().contains(line))
    }

    /// Each FSEvents stream a watch of two folders starts watches both, as each stream FSEvents starts again per folder
    /// is one it can fail to start (#1042).
    #[cfg(target_os = "macos")]
    #[test]
    fn every_stream_of_a_watch_of_two_folders_watches_both() {
        let (_directory, root) = project();
        let folders = [(root.join("app"), RecursiveMode::Recursive), (root.join("vendor"), RecursiveMode::Recursive)];

        let (_watcher, log) = start_logged::<SystemWatcher>(&folders);

        assert!(logs(&log, "The file watcher reported its cookies after"), "{}", log.text());
        let text = log.text();
        let starts: Vec<&str> = text.lines().filter(|line| line.contains("The FSEvents stream started on")).collect();
        assert!(!starts.is_empty(), "{text}");
        assert!(starts.iter().all(|line| line.ends_with("The FSEvents stream started on 2 paths.")), "{text}");
    }

    /// A watcher that reports, in each folder it watches, a `composer.lock` written before it started and then the
    /// folder's cookie, as a busy FSEvents does.
    struct ReportsAnEarlierChange {
        handler: Box<dyn EventHandler>,
        watched: usize,
    }

    impl NotifyWatcher for ReportsAnEarlierChange {
        fn new<F>(handler: F, _config: Config) -> notify::Result<Self>
        where
            F: EventHandler,
        {
            Ok(Self { handler: Box::new(handler), watched: 0 })
        }

        fn watch(&mut self, path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
            for file in [path.join("composer.lock"), path.join(format!("{TEST_COOKIE}{}", self.watched))] {
                self.handler.handle_event(Ok(Event::new(EventKind::Create(CreateKind::File)).add_path(file)));
            }
            self.watched += 1;

            Ok(())
        }

        fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    /// A change the watcher reports before its cookies, made before it started, reaches no handler, so a watch that
    /// starts just after a project wrote its `composer.lock` does not restart for it.
    #[test]
    fn a_change_reported_before_the_cookies_reaches_no_handler() {
        let (_directory, root) = project();
        let folders = [(root.join("app"), RecursiveMode::Recursive), (root.join("vendor"), RecursiveMode::Recursive)];
        let (events, received) = mpsc::channel();
        let log = Log::default();

        let _watcher = tracing::dispatcher::with_default(&log.dispatch(), || {
            start_watcher_of::<ReportsAnEarlierChange, _, _>(
                events,
                &folders,
                TEST_COOKIE,
                Duration::from_millis(50),
                |_| None,
                |_: &Path, _| true,
                SystemClock,
            )
            .expect("the watcher should start")
        });

        assert!(logs(&log, "The file watcher reported its cookies after"), "{}", log.text());
        let reported: Vec<_> = received.try_iter().collect();
        assert!(reported.is_empty(), "{reported:?}");
    }

    /// A watcher that fails to start, as one whose operating system refuses another watch.
    struct FailsToStart;

    impl NotifyWatcher for FailsToStart {
        fn new<F>(_handler: F, _config: Config) -> notify::Result<Self>
        where
            F: EventHandler,
        {
            Err(notify::Error::generic("the operating system refused the watch"))
        }

        fn watch(&mut self, _path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
            Ok(())
        }

        fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    #[test]
    fn a_watcher_that_fails_to_start_fails_the_watch() {
        let (_directory, root) = project();

        let started = start_watcher_of::<FailsToStart, _, _>(
            |_: notify::Result<Event>| {},
            &[(root.join("app"), RecursiveMode::Recursive)],
            TEST_COOKIE,
            Duration::from_millis(50),
            |_| None,
            |_: &Path, _| true,
            SystemClock,
        );

        let Err(DatabaseError::WatcherInit(error)) = started else {
            panic!("a watcher that fails to start should fail the watch");
        };
        assert!(error.to_string().contains("the operating system refused the watch"), "{error}");
    }

    /// A watcher that never finishes stopping, as notify's FSEvents watcher waits forever for a run loop that missed its
    /// stop.
    struct NeverStops;

    impl Drop for NeverStops {
        fn drop(&mut self) {
            // Nothing ever sends on the channel while its sender lives, so the stop waits for good.
            let (_sender, never) = mpsc::channel::<()>();
            let _ = never.recv();
        }
    }

    impl NotifyWatcher for NeverStops {
        fn new<F>(_handler: F, _config: Config) -> notify::Result<Self>
        where
            F: EventHandler,
        {
            Ok(Self)
        }

        fn watch(&mut self, _path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
            Ok(())
        }

        fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    /// Dropping a watcher that never finishes stopping returns, so a watch restarts while the old watcher stops.
    #[test]
    fn dropping_a_watcher_that_never_stops_returns() {
        let (dropped, returned) = mpsc::channel();

        std::thread::spawn(move || {
            drop(StopsAside(Some(Box::new(NeverStops))));
            let _ = dropped.send(());
        });

        assert!(returned.recv_timeout(Duration::from_mins(1)).is_ok(), "the drop waited for the stop");
    }

    /// A watcher that reports the cookie of each folder starts with no warning.
    #[test]
    fn a_watcher_that_reports_each_cookie_warns_of_nothing() {
        let (_directory, root) = project();
        let folders = [(root.join("app"), RecursiveMode::Recursive), (root.join("vendor"), RecursiveMode::Recursive)];

        let (_watcher, log) = start_logged::<ReportsCookies<2>>(&folders);

        assert!(logs(&log, "The file watcher reported its cookies after"), "{}", log.text());
        assert!(!log.text().contains("WARN"), "{}", log.text());
    }

    /// A folder the cookie cannot be written to gets a warning that names it and the error, and the watcher of the
    /// other folders starts without polling.
    #[cfg(unix)]
    #[test]
    fn a_folder_that_takes_no_cookie_is_named_with_the_error() {
        use std::os::unix::fs::PermissionsExt;

        let (_directory, root) = project();
        let vendor = root.join("vendor");
        let folders = [(root.join("app"), RecursiveMode::Recursive), (vendor.clone(), RecursiveMode::Recursive)];
        std::fs::set_permissions(&vendor, std::fs::Permissions::from_mode(0o555)).expect("vendor should be read-only");

        let (_watcher, log) = start_logged::<ReportsCookies<1>>(&folders);
        let line = format!(
            "Could not write the file watcher's cookie in {}, so a change made there as the watch starts can be missed: Permission denied",
            vendor.display()
        );
        let warned = logs(&log, &line);
        std::fs::set_permissions(&vendor, std::fs::Permissions::from_mode(0o755)).expect("vendor should be writable");

        assert!(warned, "{}", log.text());
        assert!(!log.text().contains("checks the files"), "{}", log.text());
    }

    /// A folder on a filesystem whose client caches what it reads, as a container's bind mount from macOS, is polled:
    /// the log names it with its filesystem, and an edit after the watch returns reaches the handler.
    #[test]
    fn a_folder_on_a_polled_filesystem_is_polled_and_the_log_says_so() {
        let (_directory, root) = project();
        write(&root, "app/a.php", "<?php echo 1;\n");
        let (events, received) = mpsc::channel();
        let (_watcher, log) = logged(|| {
            start_watcher_of::<notify::NullWatcher, _, _>(
                events,
                &[(root.join("app"), RecursiveMode::Recursive)],
                TEST_COOKIE,
                Duration::from_millis(50),
                |_| Some("nfs"),
                |_: &Path, _| true,
                SystemClock,
            )
            .expect("the poll watcher should start")
        });

        write(&root, "app/a.php", "<?php echo 22;\n");
        let edited = root.join("app/a.php");
        let paths = paths_until(&received, &edited);

        assert!(paths.contains(&edited), "no change of app/a.php: {paths:?}");
        assert!(
            log.contains(&format!(
                "The file watcher checks the files in {} (nfs) every 50ms, since that filesystem reports a change late or not at all.",
                root.join("app").display()
            )),
            "{log}"
        );
    }

    #[test]
    fn a_walk_reads_no_folder_and_no_file_its_watch_leaves_out() {
        let (_directory, root) = project();
        std::fs::create_dir_all(root.join("app/.sharp")).expect("app/.sharp should be made");
        write(&root, "app/a.php", "<?php echo 1;\n");
        write(&root, "app/notes.txt", "notes\n");
        write(&root, "app/.sharp/b.php", "<?php echo 2;\n");
        let polled = |path: &Path, folder: bool| {
            if folder {
                !path.ends_with(".sharp")
            } else {
                path.extension().is_some_and(|extension| extension == "php")
            }
        };
        let walk = Walk { folders: vec![(root.join("app"), RecursiveMode::Recursive)], polled: Arc::new(polled) };

        let read: HashSet<PathBuf> = walk.walk().into_keys().collect();

        assert_eq!(read, std::iter::once(root.join("app/a.php")).collect::<HashSet<_>>());
    }

    /// Only a folder on a polled filesystem is polled: once the watcher of `app` synced, an edit in `vendor`, which the
    /// watch polls, reaches the handler, and one in `app`, which the operating system watcher alone reports, does not.
    #[test]
    fn a_poll_reads_only_the_folders_on_a_polled_filesystem() {
        let (_directory, root) = project();
        let folders = [(root.join("app"), RecursiveMode::Recursive), (root.join("vendor"), RecursiveMode::Recursive)];
        let (events, received) = mpsc::channel();
        let log = Log::default();
        let _watcher = tracing::dispatcher::with_default(&log.dispatch(), || {
            start_watcher_of::<ReportsCookies<1>, _, _>(
                events,
                &folders,
                TEST_COOKIE,
                Duration::from_millis(50),
                |path: &Path| path.ends_with("vendor").then_some("nfs"),
                |_: &Path, _| true,
                SystemClock,
            )
            .expect("the watcher should start")
        });
        assert!(logs(&log, "The file watcher reported its cookies after"), "{}", log.text());

        write(&root, "app/a.php", "<?php echo 1;\n");
        write(&root, "vendor/b.php", "<?php echo 2;\n");

        let polled = root.join("vendor/b.php");
        let mut paths = paths_until(&received, &polled);
        // An edit of app made before the one of vendor would come from the same poll, or from an earlier one.
        while let Ok(event) = received.recv_timeout(Duration::from_millis(250)) {
            paths.extend(event.expect("the poll should report no error").paths);
        }
        assert!(paths.contains(&polled), "{paths:?}");
        assert!(!paths.contains(&root.join("app/a.php")), "{paths:?}");
    }

    /// The handler of each folder a [`ReportsOnRequest`] watcher watches, through which its test reports what the
    /// watcher sees there.
    type Requested = Arc<Mutex<Box<dyn EventHandler>>>;
    static ON_REQUEST: Mutex<Vec<(PathBuf, Requested)>> = Mutex::new(Vec::new());

    /// A watcher that reports what its test asks through [`report`], and, when `COOKIES`, each folder's cookie as it
    /// starts on the folder.
    struct ReportsOnRequest<const COOKIES: bool> {
        handler: Requested,
        watched: usize,
    }

    impl<const COOKIES: bool> NotifyWatcher for ReportsOnRequest<COOKIES> {
        fn new<F>(handler: F, _config: Config) -> notify::Result<Self>
        where
            F: EventHandler,
        {
            Ok(Self { handler: Arc::new(Mutex::new(Box::new(handler))), watched: 0 })
        }

        fn watch(&mut self, path: &Path, _recursive_mode: RecursiveMode) -> notify::Result<()> {
            if COOKIES {
                let cookie = path.join(format!("{TEST_COOKIE}{}", self.watched));
                self.handler
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .handle_event(Ok(Event::new(EventKind::Create(CreateKind::File)).add_path(cookie)));
            }
            self.watched += 1;
            ON_REQUEST
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((path.to_path_buf(), Arc::clone(&self.handler)));

            Ok(())
        }

        fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> WatcherKind {
            WatcherKind::NullWatcher
        }
    }

    /// Has the [`ReportsOnRequest`] watcher of `folder` report that the file at `path` was edited, once it watches the
    /// folder.
    fn report(folder: &Path, path: PathBuf) {
        report_as(folder, EventKind::Modify(ModifyKind::Data(DataChange::Content)), path);
    }

    /// Has the [`ReportsOnRequest`] watcher of `folder` report an event of `kind` at `path`, once it watches the folder.
    fn report_as(folder: &Path, kind: EventKind, path: PathBuf) {
        let mut watching = None;
        let watched = poll_until(Duration::from_mins(1), || {
            watching = ON_REQUEST
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find(|(watched, _)| watched == folder)
                .map(|(_, handler)| Arc::clone(handler));
            watching.is_some()
        });
        let handler = watching.filter(|_| watched).unwrap_or_else(|| panic!("no watcher watches {}", folder.display()));
        handler.lock().unwrap_or_else(PoisonError::into_inner).handle_event(Ok(Event::new(kind).add_path(path)));
    }

    /// A cookie the watcher has not reported is written again, as one a watcher missed while its stream started would
    /// otherwise keep its folder's changes from the handler for good.
    #[test]
    fn a_cookie_the_watcher_has_not_reported_is_written_again() {
        let (_directory, root) = project();
        let app = root.join("app");
        let modified = || std::fs::metadata(&app).and_then(|metadata| metadata.modified()).expect("app should be read");
        let changed_from = |earlier| {
            poll_until(Duration::from_mins(1), || modified() != earlier);
            modified()
        };
        let before = modified();
        let _watcher = start_watcher_of::<ReportsOnRequest<false>, _, _>(
            |_: notify::Result<Event>| {},
            &[(app.clone(), RecursiveMode::Recursive)],
            TEST_COOKIE,
            Duration::from_millis(50),
            |_| None,
            |_: &Path, _| true,
            SystemClock,
        )
        .expect("the watcher should start");

        let first = changed_from(before);
        let second = changed_from(first);

        assert_ne!(first, before, "the cookie was not written");
        assert_ne!(second, first, "the cookie was not written again");
    }

    /// A watcher whose cookie comes late is waited for, never replaced by a poll: an edit made before the cookie
    /// reaches no handler until the cookie comes, and then reaches it from the walk of the folder.
    #[test]
    fn a_late_cookie_starts_no_poll_and_the_edit_made_before_it_is_reported_once_it_comes() {
        let (_directory, root) = project();
        let app = root.join("app");
        let (events, received) = mpsc::channel();
        let log = Log::default();
        let _watcher = tracing::dispatcher::with_default(&log.dispatch(), || {
            start_watcher_of::<ReportsOnRequest<false>, _, _>(
                events,
                &[(app.clone(), RecursiveMode::Recursive)],
                TEST_COOKIE,
                Duration::from_millis(50),
                |_| None,
                |_: &Path, _| true,
                SystemClock,
            )
            .expect("the watcher should start")
        });

        let edited = app.join("a.php");
        write(&root, "app/a.php", "<?php echo 1;\n");
        let before_the_cookie = received.recv_timeout(Duration::from_millis(500));
        report(&app, app.join(format!("{TEST_COOKIE}0")));
        let paths = paths_until(&received, &edited);

        assert!(before_the_cookie.is_err(), "a change reached the handler before the cookie: {before_the_cookie:?}");
        assert!(!log.text().contains("checks the files"), "{}", log.text());
        assert!(paths.contains(&edited), "the walk at the cookie reported no edit of app/a.php: {paths:?}");
    }

    #[test]
    fn an_edit_the_walk_reported_is_not_reported_again_by_its_late_event() {
        let (_directory, root) = project();
        write(&root, "app/a.php", "<?php echo 1;\n");
        let app = root.join("app");
        let (events, received) = mpsc::channel();
        let _watcher = start_watcher_of::<ReportsOnRequest<false>, _, _>(
            events,
            &[(app.clone(), RecursiveMode::Recursive)],
            TEST_COOKIE,
            Duration::from_millis(50),
            |_| None,
            |_: &Path, _| true,
            SystemClock,
        )
        .expect("the watcher should start");
        let edited = app.join("a.php");

        write(&root, "app/a.php", "<?php echo 22;\n");
        report(&app, app.join(format!("{TEST_COOKIE}0")));
        let walked = paths_until(&received, &edited);
        report(&app, edited.clone());
        let late = received.recv_timeout(Duration::from_millis(500));

        assert!(walked.contains(&edited), "the walk at the cookie reported no edit of app/a.php: {walked:?}");
        assert!(late.is_err(), "the late event of the walk's edit reached the handler: {late:?}");
    }

    #[test]
    fn a_cookie_unheard_for_its_deadline_reports_its_folder_dropped_and_restarts_its_stream() {
        let (_directory, root) = project();
        let app = root.join("app");
        let (events, received) = mpsc::channel();
        let log = Log::default();
        let watcher = tracing::dispatcher::with_default(&log.dispatch(), || {
            start_watcher_of::<ReportsOnRequest<false>, _, _>(
                events,
                &[(app.clone(), RecursiveMode::Recursive)],
                TEST_COOKIE,
                Duration::from_millis(50),
                |_| None,
                |_: &Path, _| true,
                FakeClock::new(),
            )
            .expect("the watcher should start")
        });
        let dropped = received.recv_timeout(WATCH_DEADLINE).expect("the folder should be reported dropped");
        let dropped = dropped.expect("the watcher should report no error");
        let starts = || {
            ON_REQUEST
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter(|(watched, _)| *watched == app)
                .count()
        };
        let restarted = poll_until(WATCH_DEADLINE, || starts() >= 2);
        drop(watcher);

        assert!(dropped.need_rescan() && dropped.paths.contains(&app), "{dropped:?}");
        assert!(restarted, "the stream of {} started {} times", app.display(), starts());
    }

    /// An edit the operating system's watcher reports, mago's own FSEvents watcher on macOS (#832), reaches the handler
    /// once.
    #[test]
    fn an_edit_the_operating_system_reports_reaches_the_handler() {
        let (_directory, root) = project();
        write(&root, "app/a.php", "<?php echo 1;\n");
        let (events, received) = mpsc::channel();
        let _watcher = start_watcher(
            events,
            &[(root.join("app"), RecursiveMode::Recursive)],
            Duration::from_secs(1),
            |_: &Path, _| true,
        )
        .expect("the watcher should start");

        write(&root, "app/a.php", "<?php echo 22;\n");
        let edited = root.join("app/a.php");
        let paths = paths_until(&received, &edited);

        assert!(paths.contains(&edited), "the watcher reported no edit of app/a.php: {paths:?}");
    }

    #[test]
    fn a_file_removed_and_created_again_is_reported_each_time() {
        let (_directory, root) = project();
        let edited = root.join("app/a.php");
        write(&root, "app/a.php", "<?php echo 0;\n");
        let (events, received) = mpsc::channel();
        let _watcher = start_watcher(
            events,
            &[(root.clone(), RecursiveMode::Recursive)],
            Duration::from_secs(1),
            |_: &Path, _| true,
        )
        .expect("the watcher should start");

        for round in 1..=40 {
            while received.try_recv().is_ok() {}
            std::fs::remove_file(&edited).expect("the file should be removed");
            write(&root, "app/a.php", &format!("<?php echo {};\n", "1".repeat(round)));
            let paths = paths_until(&received, &edited);

            assert!(paths.contains(&edited), "save {round} was not reported");
        }
    }
}
