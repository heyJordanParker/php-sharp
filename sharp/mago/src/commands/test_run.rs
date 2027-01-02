//! `sharp test`'s run of the built tests, spec section 35: it reads its test processes while they run, so each failed
//! test is printed when it fails, a test past its limit is ended, and the cases after it run in a new process.

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::fs::File;
use std::io::BufRead;
use std::io::BufReader;
use std::io::PipeReader;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread::JoinHandle;
use std::time::Duration;
use std::time::Instant;

use mago_analyzer::reach::TestHash;
use mago_database::clock::Clock;
use mago_extension_api::ProcessGroup;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_objects::read_ref;
use mago_sharp_bridge::unit;
use mago_sharp_bridge::unit::COMPILED_FOLDER;

use crate::commands::extension_list::EXTENSIONS;
use crate::commands::restore::Install;
use crate::commands::test_store::Passed;

/// The name of the script that runs the tests in the project's compiled folder, from where the engine finds the project's
/// extensions.
pub(crate) const RUNNER: &str = "tests.php";

/// The script that runs the listed `[Test]` methods.
const TEST_RUNNER: &str = include_str!("tests.php");

/// The environment variable that hands a process the path of the pipe its run tells it what to do through. The first line
/// is the path of the file that lists the tests to run, each as `Class::method`, in JSON, since a large project's list
/// is longer than a pipe holds.
const TEST_DEALS: &str = "SHARP_TEST_DEALS";

/// The environment variable that asks the runner for each value of a failed check in full.
const TEST_DETAILED: &str = "SHARP_TEST_DETAILED";

/// How long a process that was asked what it was doing may stay silent before it is killed.
const SILENCE: Duration = Duration::from_secs(1);

/// The lines of what a test printed that its block holds, without `--output detailed`.
const PRINTED_LINES: usize = 10;

/// The line that asks a process for the name of every case.
const NAME: &str = "name";

/// The file of a run's folder that lists the tests to run.
const LIST: &str = "list.json";

/// How long the process started ahead runs a few cases alone before the run starts the others, which quick tests don't
/// need: about as long as one of the others takes to start.
const ALONE: Duration = Duration::from_millis(10);

/// The most cases that the process started ahead runs alone for that long.
const FEW_CASES: usize = 32;

/// The most cases one line deals, which keeps a line shorter than the pipe holds.
const DEALT_AT_ONCE: usize = 1_000;

/// The longest the run waits for a line while no case is running.
const IDLE: Duration = Duration::from_secs(60);

/// What starts a report on a line, as it starts a record of an RFC 7464 JSON text sequence. What a test printed before
/// it with no line break stays apart, and a passed test still writes one line.
const REPORT: char = '\u{1e}';

/// What a process reports, one line each: that it is `ready` for cases, every one of the `cases` when it is asked to name
/// them, and how the case `at` ran, in turn, or, when asked, where it was `stuck`. So the case it runs is the
/// first it was dealt and has not reported, and it prints no line for a case's start. One struct reads each of them,
/// since an untagged enum buffers every line before it reads it.
#[derive(serde::Deserialize)]
struct Reported {
    ready: Option<bool>,
    cases: Option<Vec<Case>>,
    at: Option<usize>,
    stuck: Option<Vec<String>>,
    failure: Option<String>,
}

/// One case of a test: its position among all of them, what it is called, and its test as `Class::method`.
#[derive(serde::Deserialize)]
struct Case {
    at: usize,
    label: String,
    test: String,
}

/// The limit of the case a process runs.
#[derive(Clone, Copy, Debug)]
struct Limit {
    started: Instant,
    /// When the process was asked where it was.
    asked: Option<Instant>,
    /// When the process last said anything.
    heard: Instant,
}

/// What a case's limit calls for.
#[derive(Debug, PartialEq, Eq)]
enum Due {
    /// Nothing for this long.
    Wait(Duration),
    /// The case ran past its limit: ask its process where it is.
    Ask,
    /// The process was asked and has been silent since: kill it.
    Kill,
}

impl Limit {
    fn new(now: Instant) -> Self {
        Self { started: now, asked: None, heard: now }
    }

    fn due(&self, limit: Duration, now: Instant) -> Due {
        let (end, past) = match self.asked {
            None => (self.started + limit, Due::Ask),
            Some(asked) => (asked.max(self.heard) + SILENCE, Due::Kill),
        };
        if now >= end { past } else { Due::Wait(end - now) }
    }
}

/// One of the processes of a run, which runs the cases it is dealt in turn.
#[derive(Default)]
struct Worker {
    group: Option<ProcessGroup>,
    /// The pipe the run deals it cases through.
    deals: Option<File>,
    /// Whether it said it is ready for cases.
    ready: bool,
    /// The cases it was dealt and has not run, in turn.
    left: VecDeque<usize>,
    /// The case it is running, and its limit.
    running: Option<(usize, Limit)>,
    /// What it printed since its last case ran.
    printed: Printed,
}

/// The last lines a process printed, each of them with `--output detailed`.
#[derive(Default)]
struct Printed {
    lines: VecDeque<String>,
}

impl Printed {
    fn push(&mut self, line: String, detailed: bool) {
        self.lines.push_back(line);
        if !detailed && self.lines.len() > PRINTED_LINES {
            self.lines.pop_front();
        }
    }

    fn take(&mut self) -> Vec<String> {
        let mut lines: Vec<String> = std::mem::take(&mut self.lines).into();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }

        lines
    }
}

/// The first case of a test that failed, by its place among all of them: the arguments its header names, its time and
/// the lines under its header.
struct Failed {
    at: usize,
    arguments: String,
    time: Duration,
    lines: Vec<String>,
}

/// How the cases of one test ran.
#[derive(Default)]
struct Outcome {
    cases: usize,
    passed: usize,
    failed: usize,
    first: Option<Failed>,
    printed: bool,
}

/// What a process's reader sends.
enum Sent {
    /// Every whole line one read of its pipe held.
    Lines(Vec<String>),
    End,
}

/// Where and how one `sharp test` runs its tests.
pub(crate) struct TestRun<'run> {
    pub(crate) install: &'run Install,
    pub(crate) root: &'run Path,
    pub(crate) threads: usize,
    pub(crate) limit: Duration,
    pub(crate) maximum_failed: usize,
    pub(crate) detailed: bool,
}

/// The folder of one process's test run in the project's `.sharp` folder, which the build in the same process keeps and
/// the next one removes.
pub(crate) fn own_folder(compiled_folder: &Path) -> PathBuf {
    compiled_folder.join(format!("tests-{}", std::process::id()))
}

/// [`own_folder`], made for a run, which holds the list of its tests and the pipe of each of its processes, and goes when
/// the run ends.
#[derive(Debug)]
struct RunFolder(PathBuf);

impl RunFolder {
    fn new(root: &Path) -> std::io::Result<Self> {
        let folder = own_folder(&root.join(COMPILED_FOLDER));
        std::fs::create_dir_all(&folder)?;

        Ok(Self(folder))
    }
}

impl Drop for RunFolder {
    fn drop(&mut self) {
        // A folder that stays behind is one the next build removes.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A process that started, which reads what it is told from `deals` and writes both its outputs to `reader`.
struct Started {
    group: ProcessGroup,
    deals: File,
    reader: PipeReader,
}

impl Started {
    /// Starts a test process of `install` on the project at `root`, in a group of its own, so stopping `sharp` ends it
    /// and every process it started in the group. It is the process `place` of the run whose folder is `folder`.
    fn new(install: &Install, root: &Path, folder: &Path, place: usize, detailed: bool) -> std::io::Result<Self> {
        let (reader, writer) = std::io::pipe()?;
        let (path, deals) = pipe_at(folder.join(place.to_string()))?;
        let mut command = install.program();
        command
            .current_dir(root)
            .env(TEST_DEALS, path)
            .arg(root.join(COMPILED_FOLDER).join(RUNNER))
            .args(["run", &place.to_string()])
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if detailed {
            command.env(TEST_DETAILED, "1");
        }

        Ok(Self { group: ProcessGroup::spawn(&mut command)?, deals, reader })
    }
}

/// Makes the named pipe `path`, opened to write to it. It is opened to read too, so the open waits for no reader, and a
/// write to a process that ended fails nothing.
#[cfg(unix)]
fn pipe_at(path: PathBuf) -> std::io::Result<(PathBuf, File)> {
    let name = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())?;
    // SAFETY: `mkfifo` only reads the path, which ends in a zero byte.
    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let pipe = File::options().read(true).write(true).open(&path)?;

    Ok((path, pipe))
}

#[cfg(not(unix))]
fn pipe_at(_: PathBuf) -> std::io::Result<(PathBuf, File)> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Writes the script that runs the tests where the engine finds the project's extensions.
fn write_runner(root: &Path) -> std::io::Result<()> {
    let runner = root.join(COMPILED_FOLDER).join(RUNNER);
    if std::fs::read_to_string(&runner).is_ok_and(|current| current == TEST_RUNNER) {
        return Ok(());
    }

    std::fs::write(&runner, TEST_RUNNER)
}

/// The list of the engine's extensions the newest build of the project at `root` loads, as its generation's root tree
/// names it.
fn extensions(root: &Path) -> Option<ObjectId> {
    let compiled_folder = root.join(COMPILED_FOLDER);
    let generation = read_ref(&unit::newest_generation(&compiled_folder))?;
    let files = Objects::at(compiled_folder.join(sharp::OBJECTS)).read_tree(generation).ok()?;

    files.get(EXTENSIONS.as_bytes()).map(|(_, list)| list)
}

/// The test process of a `sharp test` that starts while it builds the project, and waits for its tests, since an engine
/// takes as long to start as a small edit takes to build.
#[derive(Default)]
pub(crate) struct Ahead(Mutex<Option<JoinHandle<Option<StartedAhead>>>>);

impl Drop for Ahead {
    fn drop(&mut self) {
        // The process no test ran in ends before the command does.
        if let Some(started) = self.0.get_mut().unwrap_or_else(PoisonError::into_inner).take() {
            drop(started.join());
        }
    }
}

struct StartedAhead {
    process: Started,
    folder: RunFolder,
    /// The extensions it loaded as it started.
    extensions: ObjectId,
}

impl Ahead {
    /// Starts the process on a thread of its own. A project that was never built has none, since a process loads the
    /// extensions of the last build. A process that can't start is started again with the run, which says why.
    pub(crate) fn start(&self, install: Install, root: PathBuf, detailed: bool) {
        let mut started = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if started.is_some() {
            return;
        }
        *started = std::thread::Builder::new()
            .name("tests ahead".to_owned())
            .spawn(move || {
                let extensions = extensions(&root)?;
                write_runner(&root).ok()?;
                let folder = RunFolder::new(&root).ok()?;
                let process = Started::new(&install, &root, &folder.0, 0, detailed).ok()?;

                Some(StartedAhead { process, folder, extensions })
            })
            .ok();
    }

    /// The process that started, unless the build since changed the extensions the engine loads.
    fn take(&self, root: &Path) -> Option<StartedAhead> {
        let started = self.0.lock().unwrap_or_else(PoisonError::into_inner).take()?;

        started.join().ok().flatten().filter(|ahead| extensions(root) == Some(ahead.extensions))
    }
}

impl TestRun<'_> {
    /// Runs each test of `tests` that `skipped` does not name, on a fresh object for each case, in at most `threads`
    /// processes of the install's engine host, the one that started `ahead` first. Each runs the cases it is dealt in
    /// turn. It prints each failed test as it fails and how the run ended, records in `passed` what each test of `tests`
    /// did, and succeeds when every case did. The processes may still be ending then, which [`Ran::end`] waits for.
    pub(crate) fn methods(
        &self,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &BTreeMap<String, usize>,
        passed: &mut Passed,
        ahead: &Ahead,
        clock: &impl Clock,
    ) -> Ran {
        let Self { root, threads, .. } = *self;
        let cases: usize = skipped.values().sum();
        // With every test skipped, no test runs.
        if !tests.is_empty() && skipped.len() == tests.len() {
            println!("No test to run. Skipped {} this edit can't reach.", count_of(cases, "test"));

            return Ran::from(ExitCode::SUCCESS);
        }
        let listed: Vec<&TestHash> = tests
            .iter()
            .filter(|test| !skipped.contains_key(&test.name))
            .filter(|test| filter.is_none_or(|filter| test.name.contains(filter)))
            .collect();
        // Only a test with arguments has more than one case.
        let most = if listed.iter().any(|test| test.takes_arguments) { threads } else { threads.min(listed.len()) };
        if let Err(error) = write_runner(root) {
            eprintln!("error: sharp can't write {}: {error}.", root.join(COMPILED_FOLDER).join(RUNNER).display());

            return Ran::from(ExitCode::FAILURE);
        }
        let (first, folder) = match ahead.take(root) {
            Some(StartedAhead { process, folder, .. }) => ((most > 0).then_some(process), Ok(folder)),
            None => (None, RunFolder::new(root)),
        };
        let listing = folder.and_then(|folder| {
            let list = folder.0.join(LIST);
            let names: Vec<&str> = listed.iter().map(|test| test.name.as_str()).collect();
            std::fs::write(&list, serde_json::Value::from(names).to_string())?;

            Ok((folder, list))
        });
        let (folder, list) = match listing {
            Ok(listing) => listing,
            Err(error) => {
                let folder = own_folder(&root.join(COMPILED_FOLDER));
                eprintln!("error: sharp can't write {}: {error}.", folder.display());

                return Ran::from(ExitCode::FAILURE);
            }
        };

        let started = clock.now();
        let mut run = Run {
            run: self,
            folder: &folder.0,
            list,
            most,
            workers: Vec::new(),
            cases: None,
            naming: None,
            undealt: VecDeque::new(),
            tests: BTreeMap::new(),
            with_arguments: listed.iter().map(|test| (test.name.as_str(), test.takes_arguments)).collect(),
            failed: 0,
            passed: 0,
            unnamed: 0,
        };
        let (sender, receiver) = mpsc::channel();
        let listen = |place: usize, reader: PipeReader| {
            let sender = sender.clone();
            std::thread::spawn(move || send_lines(reader, |sent| sender.send((place, sent)).is_ok()));
        };
        // The others start once the one that started ahead had a moment to run every case alone.
        let mut alone_until = first.is_some().then(|| started + ALONE);
        if let Some(process) = first {
            let (place, reader) = run.add(process);
            listen(place, reader);
        } else {
            run.start_more(&listen);
        }
        while run.goes_on() && !run.stops() {
            let now = clock.now();
            let mut wait = run.overdue(now);
            match alone_until {
                Some(end) if now >= end || run.undealt.len() > FEW_CASES => {
                    alone_until = None;
                    run.start_more(&listen);
                }
                Some(end) => wait = wait.min(end - now),
                None => {}
            }
            match clock.recv_timeout(&receiver, wait) {
                Ok((place, Sent::Lines(lines))) => {
                    let now = clock.now();
                    for line in lines {
                        if run.stops() {
                            break;
                        }
                        run.read(place, &line, now);
                    }
                }
                Ok((place, Sent::End)) => {
                    run.ended(place, clock.now());
                    if run.cases.is_some() && !run.undealt.is_empty() {
                        run.start_more(&listen);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        let ending = run.end_processes();

        Ran { exit_code: run.finish(tests, passed, clock.now().duration_since(started), cases), ending }
    }
}

/// How a run of the tests ended, and its processes that may still be ending.
pub(crate) struct Ran {
    exit_code: ExitCode,
    ending: Vec<ProcessGroup>,
}

impl From<ExitCode> for Ran {
    fn from(exit_code: ExitCode) -> Self {
        Self { exit_code, ending: Vec::new() }
    }
}

impl Ran {
    /// How the run ended, once each of its processes has.
    pub(crate) fn end(self) -> ExitCode {
        #[cfg(target_os = "linux")]
        if !self.ending.is_empty() {
            give_back_file_pages();
        }
        for mut group in self.ending {
            // One that can't be waited for has ended.
            let _ = group.leader().wait();
        }

        self.exit_code
    }
}

/// The least a file's mapping holds to be worth giving back, since each costs a call.
#[cfg(target_os = "linux")]
const LARGE_MAPPING: usize = 1 << 19;

/// Gives back the pages of the large files this process maps and only reads, its own code among them, which the kernel
/// otherwise frees one by one as the process ends. One that is read again comes back from the file.
#[cfg(target_os = "linux")]
fn give_back_file_pages() {
    let address = |text: &str| usize::from_str_radix(text, 16).ok();
    let Ok(mappings) = std::fs::read_to_string("/proc/self/maps") else {
        return;
    };
    for mapping in mappings.lines() {
        let mut fields = mapping.split_ascii_whitespace();
        let (Some(range), Some(access), Some(offset)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        // The pages the loader wrote its pointers to are read-only too, and lie past the start of their file.
        let only_read = matches!(access, "r-xp" | "r--s") || (access == "r--p" && address(offset) == Some(0));
        let Some((start, end)) = range.split_once('-').and_then(|(start, end)| Some((address(start)?, address(end)?)))
        else {
            continue;
        };
        if only_read && mapping.contains('/') && end - start >= LARGE_MAPPING {
            // SAFETY: nothing wrote the pages, so each holds its file's bytes when it is read again. A call that fails
            // leaves them mapped.
            unsafe { libc::madvise(start as *mut libc::c_void, end - start, libc::MADV_DONTNEED) };
        }
    }
}

/// One run as it goes.
struct Run<'run> {
    run: &'run TestRun<'run>,
    folder: &'run Path,
    /// The file that lists the tests to run, as the processes read it.
    list: PathBuf,
    /// The most processes that run at once.
    most: usize,
    /// Each process the run started, by its place.
    workers: Vec<Worker>,
    /// Every case by its place among them, once a process named them.
    cases: Option<BTreeMap<usize, Case>>,
    /// The process that was asked to name the cases.
    naming: Option<usize>,
    /// The cases no process was dealt yet, in the order they are dealt.
    undealt: VecDeque<usize>,
    /// Each test by its `Class::method`.
    tests: BTreeMap<String, Outcome>,
    /// Whether each listed test takes arguments.
    with_arguments: BTreeMap<&'run str, bool>,
    failed: usize,
    passed: usize,
    /// The processes that ended before the cases were known, or before they could run one.
    unnamed: usize,
}

impl Run<'_> {
    /// Takes a process that started, and tells it which tests to read. Gives its place and the pipe it writes to.
    fn add(&mut self, Started { group, deals, reader }: Started) -> (usize, PipeReader) {
        let place = self.workers.len();
        self.workers.push(Worker { group: Some(group), deals: Some(deals), ..Worker::default() });
        let list = self.list.display().to_string();
        self.tell(place, &list);

        (place, reader)
    }

    /// Starts as many processes as may still run at once and have a case to run, each of which `listen` reads.
    fn start_more(&mut self, listen: &impl Fn(usize, PipeReader)) {
        let running = self.workers.iter().filter(|worker| worker.group.is_some()).count();
        let wanted = if self.cases.is_some() { self.undealt.len() } else { self.most };
        for _ in 0..wanted.min(self.most.saturating_sub(running)) {
            let TestRun { install, root, detailed, .. } = *self.run;
            match Started::new(install, root, self.folder, self.workers.len(), detailed) {
                Ok(started) => {
                    let (place, reader) = self.add(started);
                    listen(place, reader);
                }
                Err(error) => {
                    println!("✘ A test process could not start: {error}");
                    self.unnamed += 1;
                    self.workers.push(Worker::default());
                }
            }
        }
    }

    /// Whether a process runs, and a case may still run.
    fn goes_on(&self) -> bool {
        let ran_all =
            self.cases.is_some() && self.undealt.is_empty() && self.workers.iter().all(|worker| worker.left.is_empty());

        !ran_all && self.workers.iter().any(|worker| worker.group.is_some())
    }

    /// The processes of a run that is over. One that ran its last case ends by itself, unless the run stopped before
    /// every case ran, and one that still starts has nothing to run.
    fn end_processes(&mut self) -> Vec<ProcessGroup> {
        let stopped = self.stops();

        self.workers
            .iter_mut()
            .filter_map(|worker| {
                let mut group = worker.group.take()?;
                if stopped || !worker.ready {
                    // One that already ended is waited for either way.
                    let _ = group.end();
                }

                Some(group)
            })
            .collect()
    }

    /// Writes `line` to the process at `place`.
    fn tell(&mut self, place: usize, line: &str) {
        if let Some(deals) = &mut self.workers[place].deals {
            // A process that can't be told is read to its end, which says how it ended.
            let _ = deals.write_all(format!("{line}\n").as_bytes());
        }
    }

    /// Deals the process at `place`, which has nothing to run, its next cases, or ends it when none is left. The first
    /// ready process names the cases before any is dealt.
    fn deal(&mut self, place: usize, now: Instant) {
        let worker = &self.workers[place];
        if !worker.ready || !worker.left.is_empty() {
            return;
        }
        if self.cases.is_none() {
            if self.naming.is_none() {
                self.naming = Some(place);
                self.tell(place, NAME);
            }

            return;
        }
        let dealt = dealt_at_once(self.undealt.len(), self.most);
        let cases: VecDeque<usize> = self.undealt.drain(..dealt).collect();
        let line: Vec<String> = cases.iter().map(ToString::to_string).collect();
        self.tell(place, &line.join(" "));
        self.workers[place].left = cases;
        self.run_next(place, now);
    }

    /// Ends what ran past its limit, and returns how long until the next limit.
    fn overdue(&mut self, now: Instant) -> Duration {
        let mut wait = IDLE;
        for worker in &mut self.workers {
            let (Some(group), Some((_, limit))) = (worker.group.as_mut(), worker.running.as_mut()) else {
                continue;
            };
            match limit.due(self.run.limit, now) {
                Due::Wait(left) => wait = wait.min(left),
                Due::Ask => {
                    limit.asked = Some(now);
                    // A process that already ended is read to its end either way.
                    let _ = group.ask();
                    wait = wait.min(SILENCE);
                }
                Due::Kill => {
                    // A process that already ended is read to its end either way.
                    let _ = group.end();
                    limit.heard = now;
                    wait = wait.min(SILENCE);
                }
            }
        }

        wait
    }

    /// Takes a line the process at `place` wrote.
    fn read(&mut self, place: usize, line: &str, now: Instant) {
        let detailed = self.run.detailed;
        let worker = &mut self.workers[place];
        if let Some((_, limit)) = worker.running.as_mut() {
            limit.heard = now;
        }
        let Some((before, report)) = line.split_once(REPORT) else {
            worker.printed.push(line.to_owned(), detailed);

            return;
        };
        if !before.is_empty() {
            worker.printed.push(before.to_owned(), detailed);
        }
        match serde_json::from_str::<Reported>(report) {
            Ok(Reported { ready: Some(true), .. }) => {
                worker.printed.take();
                worker.ready = true;
                self.deal(place, now);
            }
            Ok(Reported { cases: Some(cases), .. }) => {
                worker.printed.take();
                for case in &cases {
                    self.tests.entry(case.test.clone()).or_default().cases += 1;
                }
                self.undealt = in_dealing_order(&cases, self.most);
                self.cases = Some(cases.into_iter().map(|case| (case.at, case)).collect());
                self.print_complete();
                for place in 0..self.workers.len() {
                    self.deal(place, now);
                }
            }
            // The process that says where it was is ending, so no case of its own runs next.
            Ok(Reported { at: Some(at), stuck: Some(stuck), .. }) => {
                let detail = match stuck.first() {
                    Some(line) => format!("{line}: {}", self.ran_past()),
                    None => self.ran_past(),
                };
                self.case_ran(place, at, Some(&detail), now);
            }
            Ok(Reported { at: Some(at), failure, .. }) => {
                self.case_ran(place, at, failure.as_deref(), now);
                self.run_next(place, now);
                self.deal(place, now);
            }
            _ => worker.printed.push(report.to_owned(), detailed),
        }
    }

    /// Starts the limit of the case the process at `place` runs next.
    fn run_next(&mut self, place: usize, now: Instant) {
        let worker = &mut self.workers[place];
        worker.running = worker.left.front().map(|at| (*at, Limit::new(now)));
    }

    fn ran_past(&self) -> String {
        let seconds = usize::try_from(self.run.limit.as_secs()).unwrap_or(usize::MAX);

        format!("it ran past {} and was ended.", count_of(seconds, "second"))
    }

    /// Records that the case at `at`, which the process at `place` ran, passed, or failed as `failure` says.
    fn case_ran(&mut self, place: usize, at: usize, failure: Option<&str>, now: Instant) {
        let worker = &mut self.workers[place];
        if worker.left.front() != Some(&at) {
            return;
        }
        worker.left.pop_front();
        let time = worker.running.take().map_or(Duration::ZERO, |(_, limit)| now.duration_since(limit.started));
        let printed = worker.printed.take();
        let Some(case) = self.cases.as_ref().and_then(|cases| cases.get(&at)) else {
            return;
        };
        let name = case.test.clone();
        // Its test was entered when the case was named.
        let Some(outcome) = self.tests.get_mut(&name) else {
            return;
        };
        if let Some(failure) = failure {
            outcome.failed += 1;
            self.failed += 1;
            if outcome.first.as_ref().is_none_or(|first| at < first.at) {
                let takes_arguments = self.with_arguments.get(name.as_str()).copied().unwrap_or(false);
                let arguments = match case.label.find('(') {
                    Some(open) if takes_arguments => case.label[open..].to_owned(),
                    _ => String::new(),
                };
                let lines = block_lines(self.run.root, failure, &printed);
                outcome.first = Some(Failed { at, arguments, time, lines });
            }
        } else {
            outcome.passed += 1;
            self.passed += 1;
        }
        // A test with no failed case has no block to print.
        if outcome.failed > 0 {
            self.print_complete_test(&name);
        }
    }

    /// Takes a process that ended. The cases it was dealt and didn't run are dealt again.
    fn ended(&mut self, place: usize, now: Instant) {
        let worker = &mut self.workers[place];
        worker.deals = None;
        let status = worker.group.take().and_then(|mut group| group.leader().wait().ok());
        let was_ready = std::mem::take(&mut worker.ready);
        let was_naming = self.cases.is_none() && self.naming == Some(place);
        if !was_ready || was_naming {
            self.unnamed += 1;
            let printed = worker.printed.take().join("\n");
            println!("✘ A test process ended before it named its tests. {printed}");
            if was_naming {
                self.naming = None;
                for other in 0..self.workers.len() {
                    self.deal(other, now);
                }
            }

            return;
        }
        if let Some((at, limit)) = worker.running {
            let failure = if limit.asked.is_some() {
                self.ran_past()
            } else {
                format!("it ended its process, {}.", how_it_ended(status))
            };
            self.case_ran(place, at, Some(&failure), now);
        }
        for at in std::mem::take(&mut self.workers[place].left).into_iter().rev() {
            self.undealt.push_front(at);
        }
    }

    /// Whether as many cases failed as the run allows. It waits for the cases to be named, so the last line can count
    /// those that didn't run.
    fn stops(&self) -> bool {
        self.failed >= self.run.maximum_failed && self.cases.is_some()
    }

    /// Prints the block of the test `name` once it can be: at once for a test without arguments, and once its last
    /// case ran for one with them.
    fn print_complete_test(&mut self, name: &str) {
        let waits = self.with_arguments.get(name).copied().unwrap_or(false);
        let named = self.cases.is_some();
        let Some(outcome) = self.tests.get_mut(name) else {
            return;
        };
        if !waits || (named && outcome.passed + outcome.failed == outcome.cases) {
            print_block(name, outcome);
        }
    }

    /// Prints each block that waited for the cases to be named.
    fn print_complete(&mut self) {
        for (name, outcome) in &mut self.tests {
            if outcome.passed + outcome.failed == outcome.cases {
                print_block(name, outcome);
            }
        }
    }

    fn finish(mut self, tests: &[TestHash], passed: &mut Passed, took: Duration, skipped: usize) -> ExitCode {
        for (name, outcome) in &mut self.tests {
            print_block(name, outcome);
        }
        // Which tests an unnamed process held is unknown, so no test is known to have passed every one of its cases.
        let ran: BTreeMap<String, Option<usize>> = if self.unnamed > 0 {
            self.with_arguments.keys().map(|name| ((*name).to_owned(), None)).collect()
        } else {
            self.tests
                .iter()
                .map(|(name, outcome)| (name.clone(), (outcome.passed == outcome.cases).then_some(outcome.cases)))
                .collect()
        };
        passed.record(tests, &ran);

        let dealt: usize = self.tests.values().map(|outcome| outcome.cases).sum();
        let count = count_of(dealt + self.unnamed, "test");
        let failed = self.failed + self.unnamed;
        let unreached = if skipped == 0 {
            String::new()
        } else {
            format!(" Skipped {} this edit can't reach.", count_of(skipped, "test"))
        };
        if failed == 0 {
            println!("✔ Test run with {count} passed after {:.3} seconds.{unreached}", took.as_secs_f64());

            return ExitCode::SUCCESS;
        }
        let not_run = dealt - self.passed - self.failed;
        let not_run = if not_run == 0 { String::new() } else { format!(", {} didn't run", grouped(not_run)) };
        println!(
            "✘ Test run with {count} failed after {:.1} seconds: {} failed, {} passed{not_run}.{unreached}",
            took.as_secs_f64(),
            grouped(failed),
            grouped(self.passed),
        );

        ExitCode::FAILURE
    }
}

/// How many of the `undealt` cases one process is dealt at once in a run of at most `most` processes: fewer as fewer are
/// left, so the processes end together, as OpenMP's guided schedule deals a loop.
fn dealt_at_once(undealt: usize, most: usize) -> usize {
    (undealt / (2 * most.max(1))).clamp(1, DEALT_AT_ONCE).min(undealt)
}

/// The places of `cases` in the order they are dealt, `apart` of them between two that are dealt one after the other, so
/// a slow class spreads over the processes.
fn in_dealing_order(cases: &[Case], apart: usize) -> VecDeque<usize> {
    let apart = apart.max(1);

    (0..apart).flat_map(|first| cases.iter().skip(first).step_by(apart)).map(|case| case.at).collect()
}

/// Reads `pipe` to its end and hands `send` every whole line each read held at once, so a run of passed cases wakes the
/// run once. What a process writes once the run is over is read to nowhere, so the process never waits to write it.
fn send_lines(pipe: PipeReader, send: impl Fn(Sent) -> bool) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    let mut lines = Vec::new();
    while reader.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        if line.last() == Some(&b'\n') {
            line.pop();
        }
        lines.push(String::from_utf8_lossy(&line).into_owned());
        line.clear();
        if !reader.buffer().contains(&b'\n') && !send(Sent::Lines(std::mem::take(&mut lines))) {
            let _ = std::io::copy(&mut reader, &mut std::io::sink());

            return;
        }
    }
    if !lines.is_empty() {
        send(Sent::Lines(lines));
    }
    send(Sent::End);
}

/// Prints the block of the test `name`, `Class::method`, once, when a case of it failed.
fn print_block(name: &str, outcome: &mut Outcome) {
    let Some(Failed { arguments, time, lines, .. }) = outcome.first.as_ref().filter(|_| !outcome.printed) else {
        return;
    };
    let (class, method) = name.split_once("::").unwrap_or(("", name));
    let class = class.rsplit('\\').next().unwrap_or(class);
    let others = match outcome.failed - 1 {
        0 => String::new(),
        others => format!(", and {} more of its {} cases", grouped(others), grouped(outcome.cases)),
    };
    let time = match time.as_secs() {
        0 => format!("{} ms", time.as_millis()),
        seconds => format!("{seconds} s"),
    };
    println!("failed {class}.{method}{arguments}{others} ({time})");
    for line in lines {
        println!("{line}");
    }
    outcome.printed = true;
}

/// The lines under a failed test's header: how it failed, with each file named from `root`, then what it printed.
fn block_lines(root: &Path, failure: &str, printed: &[String]) -> Vec<String> {
    let mut failure = failure.to_owned();
    for root in [root.canonicalize().ok(), Some(root.to_path_buf())].into_iter().flatten() {
        failure = failure.replace(&format!("{}{}", root.display(), std::path::MAIN_SEPARATOR), "");
    }
    let mut lines: Vec<String> = failure.lines().map(|line| format!("  {line}")).collect();
    for (at, line) in printed.iter().enumerate() {
        lines.push(if at == 0 { format!("  Printed: {line}") } else { format!("    {line}") });
    }

    lines
}

fn how_it_ended(status: Option<ExitStatus>) -> String {
    if let Some(code) = status.and_then(|status| status.code()) {
        return format!("with exit code {code}");
    }
    #[cfg(unix)]
    match status.and_then(|status| std::os::unix::process::ExitStatusExt::signal(&status)) {
        Some(libc::SIGTERM) => return "by SIGTERM".to_owned(),
        Some(signal) => return format!("by signal {signal}"),
        None => {}
    }

    "by a signal".to_owned()
}

/// `number` with its thousands apart, as `9,998`.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }

    grouped
}

/// `count` of `noun`, as `1 test` and `9,998 tests`.
fn count_of(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };

    format!("{} {noun}{plural}", grouped(count))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_groups_its_thousands() {
        assert_eq!(count_of(1, "test"), "1 test");
        assert_eq!(count_of(998, "test"), "998 tests");
        assert_eq!(count_of(10_001, "test"), "10,001 tests");
    }

    #[test]
    fn a_case_is_asked_where_it_is_at_its_limit_and_killed_after_a_second_of_silence() {
        let start = Instant::now();
        let limit = Duration::from_secs(60);
        let millisecond = Duration::from_millis(1);
        let mut case = Limit::new(start);

        assert_eq!(case.due(limit, start + limit - millisecond), Due::Wait(millisecond));
        assert_eq!(case.due(limit, start + limit), Due::Ask);
        case.asked = Some(start + limit);
        assert_eq!(case.due(limit, start + limit + SILENCE - millisecond), Due::Wait(millisecond));
        assert_eq!(case.due(limit, start + limit + SILENCE), Due::Kill);
        case.heard = start + limit + millisecond;
        assert_eq!(case.due(limit, start + limit + SILENCE), Due::Wait(millisecond));
    }

    #[test]
    fn every_case_is_dealt_once_and_the_cases_dealt_together_lie_apart() {
        let cases: Vec<Case> = (0..10).map(|at| Case { at, label: String::new(), test: String::new() }).collect();

        assert_eq!(in_dealing_order(&cases, 4), [0, 4, 8, 1, 5, 9, 2, 6, 3, 7]);
        assert_eq!(in_dealing_order(&cases[..2], 4), [0, 1]);
    }

    #[test]
    fn fewer_cases_are_dealt_as_fewer_are_left() {
        assert_eq!(dealt_at_once(400, 4), 50);
        assert_eq!(dealt_at_once(5, 4), 1);
        assert_eq!(dealt_at_once(0, 4), 0);
        assert_eq!(dealt_at_once(1_000_000, 4), DEALT_AT_ONCE);
    }

    #[test]
    fn what_a_test_printed_is_cut_to_its_last_ten_lines_unless_detailed() {
        let print = |detailed| {
            let mut printed = Printed::default();
            for line in 1..=12 {
                printed.push(line.to_string(), detailed);
            }

            printed.take()
        };

        assert_eq!(print(false), (3..=12).map(|line| line.to_string()).collect::<Vec<_>>());
        assert_eq!(print(true).len(), 12);
    }
}
