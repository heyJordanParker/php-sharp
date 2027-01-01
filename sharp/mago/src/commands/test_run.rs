//! `sharp test`'s run of the built tests, spec section 35: it reads its test processes while they run, so each failed
//! test is printed when it fails, a test past its limit is ended, and the cases after it run in a new process.
//!
//! The processes take their work from one pipe, as the programs GNU make starts take their turns from its jobserver, so
//! a free process never waits while another holds work. The run starts one process, and adds others once the tests left
//! take longer than the processes take to start.

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::io::BufRead;
use std::io::BufReader;
use std::io::PipeReader;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::mpsc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;
use std::time::Instant;

use mago_analyzer::reach::TestHash;
use mago_database::clock::Clock;
use mago_extension_api::ProcessGroup;
use tempfile::TempDir;

use crate::commands::restore::Install;
use crate::commands::test_store::Passed;

/// The script that runs the listed `[Test]` methods, written to the project's compiled folder, from where the engine
/// finds the project's extensions.
const TEST_RUNNER: &str = include_str!("tests.php");

/// The environment variable that hands the runner the path of the file listing the tests to run, each as
/// `Class::method`, in JSON. A large project's list is longer than the system lets one variable be.
const TEST_LIST: &str = "SHARP_TEST_LIST";

/// The environment variable that names the pipe each process takes its jobs from.
const TEST_JOBS: &str = "SHARP_TEST_JOBS";

/// The environment variable that asks the runner for each value of a failed check in full.
const TEST_DETAILED: &str = "SHARP_TEST_DETAILED";

/// How long a process that was asked what it was doing may stay silent before it is killed.
const SILENCE: Duration = Duration::from_secs(1);

/// The lines of what a test printed that its block holds, without `--output detailed`.
const PRINTED_LINES: usize = 10;

/// The longest the run waits for a line while no case is running.
const IDLE: Duration = Duration::from_secs(60);

/// What starts a report on a line, as it starts a record of an RFC 7464 JSON text sequence. What a test printed before
/// it with no line break stays apart, and a passed test still writes one line.
const REPORT: char = '\u{1e}';

/// How many jobs the tests without arguments are dealt in for each process the run may start, so the last process
/// ends about when the others do.
const JOBS_PER_PROCESS: usize = 4;

/// The most jobs the pipe holds at once. The smallest pipe a system makes has room for their 4,096 bytes, so a write
/// never waits: macOS gives one with a name 8,192, and Linux one page to a user who holds many.
const WRITTEN_JOBS: usize = 256;

/// The least a process may take to start, to name the cases of a test, or to end, however short a test's limit is.
const OWN_LIMIT: Duration = Duration::from_secs(60);

/// The name of the pipe of jobs in its folder.
const PIPE: &str = "jobs";

/// What a process reports, one line each: the job it `took`, before it runs the job's first case, then how each case
/// ran, in turn, or, when asked, where it was `stuck`. So the case it runs is the first it has not reported, and it
/// prints no line for a case's start. One struct reads each of them, since an untagged enum buffers every line before
/// it reads it.
#[derive(serde::Deserialize)]
struct Reported {
    took: Option<[usize; 4]>,
    /// The arguments of each case of the test it was asked to name, as its failed block writes them.
    named: Option<Vec<String>>,
    /// How many cases of its job it leaves to the other processes.
    gives: Option<usize>,
    stuck: Option<Vec<String>>,
    failure: Option<String>,
}

/// One case of a test: the test's place in the list, and the case's among those of the test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Case {
    test: usize,
    case: usize,
}

/// What one process runs before it takes more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Job {
    /// Name the cases of a test with arguments.
    Name(usize),
    /// Run `count` tests without arguments, each `stride` after the one before it, so the tests of a slow class spread
    /// over the processes.
    Tests { first: usize, count: usize, stride: usize },
    /// Run `count` cases of one test.
    Cases { first: Case, count: usize },
}

impl Job {
    /// The job as the processes read it and say it back: a test, a case, a count and a stride.
    fn words(self) -> [usize; 4] {
        match self {
            Self::Name(test) => [test, 0, 0, 0],
            Self::Tests { first, count, stride } => [first, 0, count, stride],
            Self::Cases { first, count } => [first.test, first.case, count, 0],
        }
    }

    #[allow(clippy::little_endian_bytes)]
    fn encoded(self) -> Option<[u8; 16]> {
        let mut bytes = [0; 16];
        for (place, word) in bytes.chunks_exact_mut(4).zip(self.words()) {
            place.copy_from_slice(&u32::try_from(word).ok()?.to_le_bytes());
        }

        Some(bytes)
    }

    fn cases(self) -> VecDeque<Case> {
        match self {
            Self::Name(_) => VecDeque::new(),
            Self::Tests { first, count, stride } => {
                (0..count).map(|at| Case { test: first + at * stride, case: 0 }).collect()
            }
            Self::Cases { first, count } => {
                (0..count).map(|at| Case { test: first.test, case: first.case + at }).collect()
            }
        }
    }

    /// The jobs that run the `tests`, each with whether it takes arguments, in at most `processes` processes. The tests
    /// with arguments are named first, so the run soon knows how many cases it has.
    fn of(tests: &[&TestHash], processes: usize) -> VecDeque<Self> {
        let mut jobs: VecDeque<Self> =
            tests.iter().enumerate().filter(|(_, test)| test.takes_arguments).map(|(at, _)| Self::Name(at)).collect();
        // A run of tests without arguments between two with them is dealt apart, since a stride passes over none.
        let mut first = 0;
        for run in tests.chunk_by(|left, right| left.takes_arguments == right.takes_arguments) {
            if !run[0].takes_arguments {
                let share = (run.len() * processes * JOBS_PER_PROCESS).div_ceil(tests.len());
                let stride = share.clamp(1, run.len());
                jobs.extend((0..stride).map(|at| Self::Tests {
                    first: first + at,
                    count: (run.len() - at).div_ceil(stride),
                    stride,
                }));
            }
            first += run.len();
        }

        jobs
    }
}

/// The jobs no process took yet, and the pipe the processes take them from.
struct Jobs {
    /// The folder that holds the pipe, in the computer's temporary one, since a project can lie on a disk that holds no
    /// pipe, as a container's view of its host's does.
    folder: TempDir,
    /// `None` once every case ran, so a process that reads on ends.
    writer: Option<std::fs::File>,
    /// The jobs the pipe has no room for yet.
    waiting: VecDeque<Job>,
    /// The jobs written to the pipe that no process said it took.
    written: VecDeque<Job>,
}

impl Jobs {
    fn new(waiting: VecDeque<Job>) -> std::io::Result<Self> {
        let folder = tempfile::Builder::new().prefix("sharp-tests-").tempdir()?;
        let path = folder.path().join(PIPE);
        make_pipe(&path)?;
        // Opened to read too, so the open waits for no process.
        let writer = std::fs::File::options().read(true).write(true).open(path)?;
        let mut jobs = Self { folder, writer: Some(writer), waiting, written: VecDeque::new() };
        jobs.write()?;

        Ok(jobs)
    }

    /// Writes each waiting job the pipe has room for.
    fn write(&mut self) -> std::io::Result<()> {
        let Some(writer) = self.writer.as_mut() else {
            return Ok(());
        };
        let room = WRITTEN_JOBS.saturating_sub(self.written.len()).min(self.waiting.len());
        if room == 0 {
            return Ok(());
        }
        let bytes: Option<Vec<[u8; 16]>> = self.waiting.iter().take(room).map(|job| job.encoded()).collect();
        let bytes = bytes.ok_or_else(|| std::io::Error::other("the run has too many tests"))?;
        self.written.extend(self.waiting.drain(..room));

        writer.write_all(bytes.as_flattened())
    }

    fn add(&mut self, jobs: impl IntoIterator<Item = Job>) -> std::io::Result<()> {
        self.waiting.extend(jobs);

        self.write()
    }

    /// The job whose `words` a process said it took, or none when another process took it, as it can once
    /// [`Self::write_again`] wrote it twice.
    fn took(&mut self, words: [usize; 4]) -> Option<Job> {
        let at = self.written.iter().position(|job| job.words() == words)?;

        self.written.remove(at)
    }

    /// Writes the jobs no process said it took again. A process that was killed between its read of a job and its word
    /// of it, as the system kills one that is out of memory, took that job with it.
    fn write_again(&mut self) -> std::io::Result<()> {
        self.waiting.extend(self.written.drain(..));

        self.write()
    }

    fn is_empty(&self) -> bool {
        self.written.is_empty() && self.waiting.is_empty()
    }

    /// The path by which each process opens the pipe: the engine opens no pipe by its number.
    fn path(&self) -> PathBuf {
        self.folder.path().join(PIPE)
    }
}

#[cfg(unix)]
fn make_pipe(path: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    let name = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `name` ends with a null byte and outlives the call.
    if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}

#[cfg(not(unix))]
fn make_pipe(_: &Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The limit of what a process does: its start, the case it runs or names, or its end.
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

/// How many processes the tests left are worth.
#[derive(Debug, Default)]
struct Pace {
    /// How long the first process took from its start to its first job.
    start: Option<Duration>,
    /// When the run next counts.
    next: Option<Instant>,
    /// How many cases had ended when it last counted.
    ended: usize,
}

impl Pace {
    /// How many times as many processes one count may ask for. The first test of a process also loads the code it runs,
    /// so a run sees the pace of its tests only after a few.
    const GROWTH: usize = 4;

    /// Takes the first job of a process `start` after it started.
    fn took(&mut self, start: Duration, now: Instant) {
        if self.start.is_none() {
            self.start = Some(start);
            self.next = Some(now + start);
        }
    }

    /// How many of the run's `held` processes it should have, counted each time as long as a start passed, or none
    /// between two counts. At the pace since the last count, the `left` cases take `busy` processes `left / ended` more
    /// counts. Each new process costs one, so the run is worth as many processes as that is counts of one process.
    /// `ended` is how many cases ended in the whole run.
    fn processes(&mut self, ended: usize, left: usize, busy: usize, held: usize, now: Instant) -> Option<usize> {
        let start = self.start?;
        if self.next.is_none_or(|next| now < next) {
            return None;
        }
        self.next = Some(now + start);
        let since = ended - std::mem::replace(&mut self.ended, ended);

        Some((busy.max(1) * left / since.max(1)).min(held * Self::GROWTH))
    }
}

/// One of the processes of a run, which takes job after job.
#[derive(Default)]
struct Worker {
    group: Option<ProcessGroup>,
    /// Whether it took a job since it started.
    took: bool,
    /// Whether it ran a case since it started.
    ran: bool,
    /// The test it was asked to name the cases of.
    names: Option<usize>,
    /// The cases of its job it has not run, the one it runs first.
    left: VecDeque<Case>,
    /// The limit of what it does, or none while it waits for a job.
    limit: Option<Limit>,
    /// What it printed since its last case ran.
    printed: Printed,
}

impl Worker {
    /// Whether it took every job it was given and waits for the next one.
    fn waits(&self) -> bool {
        self.took && self.left.is_empty() && self.names.is_none()
    }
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

/// The first case of a test that failed, by its place among those of the test: its time and the lines under its
/// header.
struct Failed {
    case: usize,
    time: Duration,
    lines: Vec<String>,
}

/// How the cases of one test ran.
#[derive(Default)]
struct Outcome {
    /// How many it has, or `None` until a process named those of a test with arguments.
    cases: Option<usize>,
    /// The arguments of each case, as its block's header writes them.
    arguments: Vec<String>,
    passed: usize,
    failed: usize,
    first: Option<Failed>,
    printed: bool,
}

impl Outcome {
    fn ran(&self) -> usize {
        self.passed + self.failed
    }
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

/// The file of one run's list, removed when the run ends.
struct ListFile(PathBuf);

impl Drop for ListFile {
    fn drop(&mut self) {
        // A file that stays behind is one the next build removes.
        let _ = std::fs::remove_file(&self.0);
    }
}

impl TestRun<'_> {
    /// Runs each test of `tests` that `skipped` does not name, on a fresh object for each case, in at most `threads`
    /// processes of the install's engine host. It prints each failed test as it fails and how the run ended, records in
    /// `passed` what each test of `tests` did, and succeeds when every case did.
    pub(crate) fn methods(
        &self,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &BTreeMap<String, usize>,
        passed: &mut Passed,
        clock: &impl Clock,
    ) -> ExitCode {
        let Self { root, .. } = *self;
        let cases: usize = skipped.values().sum();
        // With every test skipped, no engine process starts.
        if !tests.is_empty() && skipped.len() == tests.len() {
            println!("No test to run. Skipped {} this edit can't reach.", count_of(cases, "test"));

            return ExitCode::SUCCESS;
        }
        let listed: Vec<&TestHash> = tests
            .iter()
            .filter(|test| !skipped.contains_key(&test.name))
            .filter(|test| filter.is_none_or(|filter| test.name.contains(filter)))
            .collect();
        let runner = root.join(".sharp/tests.php");
        if !std::fs::read_to_string(&runner).is_ok_and(|current| current == TEST_RUNNER)
            && let Err(error) = std::fs::write(&runner, TEST_RUNNER)
        {
            eprintln!("error: sharp can't write {}: {error}.", runner.display());

            return ExitCode::FAILURE;
        }
        // Each run has its own file, so two runs of one project don't read each other's.
        let list = ListFile(root.join(format!(".sharp/tests-{}.json", std::process::id())));
        let names: Vec<&str> = listed.iter().map(|test| test.name.as_str()).collect();
        if let Err(error) = std::fs::write(&list.0, serde_json::Value::from(names).to_string()) {
            eprintln!("error: sharp can't write {}: {error}.", list.0.display());

            return ExitCode::FAILURE;
        }
        let jobs = match Jobs::new(Job::of(&listed, self.threads)) {
            Ok(jobs) => jobs,
            Err(error) => {
                eprintln!("error: sharp can't hand its test processes their tests: {error}.");

                return ExitCode::FAILURE;
            }
        };

        let started = clock.now();
        let outcome = |test: &&TestHash| Outcome { cases: (!test.takes_arguments).then_some(1), ..Outcome::default() };
        let mut run = Run {
            run: self,
            runner,
            list: list.0.clone(),
            jobs,
            workers: Vec::new(),
            pace: Pace::default(),
            outcomes: listed.iter().map(outcome).collect(),
            unnamed_tests: listed.iter().filter(|test| test.takes_arguments).count(),
            cases: listed.iter().filter(|test| !test.takes_arguments).count(),
            listed,
            failed: 0,
            passed: 0,
            unstarted: 0,
            waiting: None,
        };
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::channel();
            let start = |run: &mut Run, at: usize| {
                let reader = match run.start(at, clock.now()) {
                    Ok(reader) => reader,
                    // The processes that run take its tests.
                    Err(_) if run.runs() => return,
                    Err(error) => {
                        println!("✘ A test process could not start: {error}");
                        run.unstarted += 1;

                        return;
                    }
                };
                let sender = sender.clone();
                scope.spawn(move || send_lines(reader, |sent| sender.send((at, sent)).is_ok()));
            };
            if run.is_done() {
                return;
            }
            start(&mut run, 0);
            while run.runs() && !run.stops() {
                let now = clock.now();
                let wait = run.overdue(now);
                for at in run.added(now) {
                    start(&mut run, at);
                }
                match clock.recv_timeout(&receiver, wait) {
                    Ok((at, Sent::Lines(lines))) => {
                        let now = clock.now();
                        for line in lines {
                            if run.stops() {
                                break;
                            }
                            run.read(at, &line, now);
                        }
                    }
                    Ok((at, Sent::End)) => {
                        if run.ended(at, clock.now()) {
                            start(&mut run, at);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            // Dropping a group ends it, which closes its reader's pipe.
            for worker in &mut run.workers {
                worker.group = None;
            }
        });

        run.finish(tests, passed, clock.now().duration_since(started), cases)
    }
}

/// One run as it goes.
struct Run<'run> {
    run: &'run TestRun<'run>,
    runner: PathBuf,
    list: PathBuf,
    jobs: Jobs,
    workers: Vec<Worker>,
    pace: Pace,
    /// Each test the run was asked for, and how it ran, in the same order.
    listed: Vec<&'run TestHash>,
    outcomes: Vec<Outcome>,
    /// The tests with arguments whose cases no process named yet.
    unnamed_tests: usize,
    /// The cases named so far.
    cases: usize,
    failed: usize,
    passed: usize,
    /// The processes that ended, or never started, before they took a test.
    unstarted: usize,
    /// Since when every process waits for a job while one is written.
    waiting: Option<Instant>,
}

impl Run<'_> {
    /// Whether a process runs.
    fn runs(&self) -> bool {
        self.workers.iter().any(|worker| worker.group.is_some())
    }

    /// Starts the process at `at`, in a group of its own, so stopping `sharp` ends it and every process it started in
    /// the group, and returns the one pipe it writes both its outputs to.
    fn start(&mut self, at: usize, now: Instant) -> std::io::Result<PipeReader> {
        let (reader, writer) = std::io::pipe()?;
        let mut command = self.run.install.program();
        command
            .current_dir(self.run.root)
            .env(TEST_LIST, &self.list)
            .env(TEST_JOBS, self.jobs.path())
            .arg(&self.runner)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if self.run.detailed {
            command.env(TEST_DETAILED, "1");
        }
        if self.workers.len() <= at {
            self.workers.resize_with(at + 1, Worker::default);
        }
        let group = Some(ProcessGroup::spawn(&mut command)?);
        self.workers[at] = Worker { group, limit: Some(Limit::new(now)), ..Worker::default() };

        Ok(reader)
    }

    /// The most processes the cases left can use.
    fn most(&self) -> usize {
        self.run.threads.min(self.cases + self.unnamed_tests - self.passed - self.failed)
    }

    /// The processes to start beside those that run, by their places.
    fn added(&mut self, now: Instant) -> std::ops::Range<usize> {
        let held = self.workers.len();
        let most = self.most();
        if held >= most {
            return held..held;
        }
        let left = self.cases - self.passed - self.failed;
        let busy = self.workers.iter().filter(|worker| worker.ran && !worker.left.is_empty()).count();
        let wanted = self.pace.processes(self.passed + self.failed, left, busy, held, now).unwrap_or(0);

        held..wanted.clamp(held, most)
    }

    /// Ends what ran past its limit, and returns how long until the next limit, or until the run counts its processes.
    fn overdue(&mut self, now: Instant) -> Duration {
        let idle = self.workers.iter().all(|worker| worker.group.is_none() || worker.waits());
        if !idle || self.jobs.is_empty() {
            self.waiting = None;
        } else if now.duration_since(*self.waiting.get_or_insert(now)) >= SILENCE {
            self.waiting = None;
            let written = self.jobs.write_again();
            self.wrote(written);
        }
        let mut wait = match self.pace.next {
            Some(next) if self.workers.len() < self.most() => next.saturating_duration_since(now),
            _ => IDLE,
        };
        if self.waiting.is_some() {
            wait = wait.min(SILENCE);
        }
        for worker in &mut self.workers {
            let (Some(group), Some(limit)) = (worker.group.as_mut(), worker.limit.as_mut()) else {
                continue;
            };
            // `--test-timeout` bounds a test. A process that starts, names cases or ends gets a minute at least.
            let bound = if worker.left.is_empty() { self.run.limit.max(OWN_LIMIT) } else { self.run.limit };
            match limit.due(bound, now) {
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

    /// Takes a line the process at `at` wrote.
    fn read(&mut self, at: usize, line: &str, now: Instant) {
        let detailed = self.run.detailed;
        let worker = &mut self.workers[at];
        if let Some(limit) = worker.limit.as_mut() {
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
            Ok(Reported { took: Some(job), .. }) => self.took(at, job, now),
            Ok(Reported { named: Some(arguments), .. }) => {
                self.named(at, arguments, now);
                self.run_next(at, now);
            }
            Ok(Reported { gives: Some(count), .. }) => {
                let kept = worker.left.len().saturating_sub(count);
                worker.limit = None;
                let given = worker.left.split_off(kept);
                self.hand_out(given);
            }
            // The process that says where it was is ending, so no case of its own runs next.
            Ok(Reported { stuck: Some(stuck), .. }) => {
                let detail = match stuck.first() {
                    Some(place) => format!("{place}: {}", self.ran_past()),
                    None => self.ran_past(),
                };
                self.case_ran(at, Some(&detail), now);
            }
            Ok(Reported { failure, .. }) => {
                self.case_ran(at, failure.as_deref(), now);
                self.run_next(at, now);
            }
            Err(_) => worker.printed.push(report.to_owned(), detailed),
        }
    }

    /// Takes the word of the process at `at` that it took the job of `words`.
    fn took(&mut self, at: usize, words: [usize; 4], now: Instant) {
        let job = self.jobs.took(words);
        let worker = &mut self.workers[at];
        if !worker.took {
            worker.took = true;
            worker.printed.take();
            self.pace.took(worker.limit.map_or(Duration::ZERO, |limit| now.duration_since(limit.started)), now);
        }
        worker.left = job.map(Job::cases).unwrap_or_default();
        worker.names = match job {
            Some(Job::Name(test)) => Some(test),
            _ => None,
        };
        self.run_next(at, now);
        let written = self.jobs.write();
        self.wrote(written);
    }

    /// Takes the arguments of each case of the test the process at `at` was asked to name, and hands its cases out.
    fn named(&mut self, at: usize, arguments: Vec<String>, now: Instant) {
        let Some(test) = self.workers[at].names.take() else {
            return;
        };
        let outcome = &mut self.outcomes[test];
        if outcome.cases.is_some() {
            return;
        }
        let cases = arguments.len();
        outcome.cases = Some(cases);
        outcome.arguments = arguments;
        self.unnamed_tests -= 1;
        self.cases += cases;
        let count = cases.div_ceil(self.run.threads * JOBS_PER_PROCESS).max(1);
        let job = |case| Job::Cases { first: Case { test, case }, count: count.min(cases - case) };
        let written = self.jobs.add((0..cases).step_by(count).map(job));
        self.wrote(written);
        self.end_when_done(now);
    }

    /// Hands `cases` to whichever process is free, each on its own.
    fn hand_out(&mut self, cases: VecDeque<Case>) {
        let written = self.jobs.add(cases.into_iter().map(|first| Job::Cases { first, count: 1 }));
        self.wrote(written);
    }

    /// Ends the run when a job could not be written, since no process would run it.
    fn wrote(&mut self, written: std::io::Result<()>) {
        if let Err(error) = written {
            println!("✘ A test could not be handed to its process: {error}");
            self.unstarted += 1;
            self.jobs.writer = None;
        }
    }

    fn is_done(&self) -> bool {
        self.unnamed_tests == 0 && self.passed + self.failed == self.cases
    }

    /// Closes the pipe of jobs once every case ran, so each process ends, within the limit of a test. One that took no
    /// job yet has nothing to end, and would wait at a pipe no one writes.
    fn end_when_done(&mut self, now: Instant) {
        if self.is_done() && self.jobs.writer.take().is_some() {
            for worker in &mut self.workers {
                worker.limit = Some(Limit::new(now));
                if !worker.took {
                    worker.group = None;
                }
            }
        }
    }

    /// Starts the limit of what the process at `at` does next.
    fn run_next(&mut self, at: usize, now: Instant) {
        if self.jobs.writer.is_some() {
            let worker = &mut self.workers[at];
            worker.limit = (!worker.waits()).then(|| Limit::new(now));
        }
    }

    fn ran_past(&self) -> String {
        let seconds = usize::try_from(self.run.limit.as_secs()).unwrap_or(usize::MAX);

        format!("it ran past {} and was ended.", count_of(seconds, "second"))
    }

    /// Records that the case the process at `at` runs ended, and failed when `failure` says how.
    fn case_ran(&mut self, at: usize, failure: Option<&str>, now: Instant) {
        let worker = &mut self.workers[at];
        let Some(Case { test, case }) = worker.left.pop_front() else {
            return;
        };
        let time = worker.limit.take().map_or(Duration::ZERO, |limit| now.duration_since(limit.started));
        let printed = worker.printed.take();
        worker.ran = true;
        let outcome = &mut self.outcomes[test];
        if let Some(failure) = failure {
            outcome.failed += 1;
            self.failed += 1;
            if outcome.first.as_ref().is_none_or(|first| case < first.case) {
                outcome.first = Some(Failed { case, time, lines: block_lines(self.run.root, failure, &printed) });
            }
        } else {
            outcome.passed += 1;
            self.passed += 1;
        }
        // The block of a test with arguments counts its failed cases, so it waits for the last one.
        if outcome.failed > 0 && outcome.cases == Some(outcome.ran()) {
            print_block(&self.listed[test].name, outcome);
        }
        self.end_when_done(now);
    }

    /// Takes a process that ended, and returns whether another is to run in its place.
    fn ended(&mut self, at: usize, now: Instant) -> bool {
        let worker = &mut self.workers[at];
        let status = worker.group.take().and_then(|mut group| group.leader().wait().ok());
        // Every case ran, so it ended as it was told to.
        if self.jobs.writer.is_none() {
            return false;
        }
        if !worker.took {
            self.unstarted += 1;
            let printed = worker.printed.take().join("\n");
            println!("✘ A test process ended before it took a test. {printed}");

            return false;
        }
        let asked = worker.limit.is_some_and(|limit| limit.asked.is_some());
        if let Some(test) = worker.names {
            // Nothing says how many cases it has, so it counts as one.
            let outcome = &mut self.outcomes[test];
            outcome.cases = Some(1);
            self.unnamed_tests -= 1;
            self.cases += 1;
            worker.names = None;
            worker.left = VecDeque::from([Case { test, case: 0 }]);
        }
        let failure = if asked { self.ran_past() } else { format!("it ended its process, {}.", how_it_ended(status)) };
        self.case_ran(at, Some(&failure), now);
        let left = std::mem::take(&mut self.workers[at].left);
        self.hand_out(left);

        self.jobs.writer.is_some() && !self.jobs.is_empty()
    }

    /// Whether as many cases failed as the run allows. It waits for every test's cases to be named, so the last line can
    /// count those that didn't run.
    fn stops(&self) -> bool {
        self.failed >= self.run.maximum_failed && self.unnamed_tests == 0
    }

    fn finish(mut self, tests: &[TestHash], passed: &mut Passed, took: Duration, skipped: usize) -> ExitCode {
        for (test, outcome) in self.listed.iter().zip(&mut self.outcomes) {
            print_block(&test.name, outcome);
        }
        // A process that took no test says nothing of any, so each test passed by its own cases alone.
        let ran: BTreeMap<String, Option<usize>> = self
            .listed
            .iter()
            .zip(&self.outcomes)
            .map(|(test, outcome)| (test.name.clone(), outcome.cases.filter(|cases| outcome.passed == *cases)))
            .collect();
        passed.record(tests, &ran);

        let count = count_of(self.cases + self.unnamed_tests, "test");
        let unreached = if skipped == 0 {
            String::new()
        } else {
            format!(" Skipped {} this edit can't reach.", count_of(skipped, "test"))
        };
        let not_run = self.cases + self.unnamed_tests - self.passed - self.failed;
        if self.failed + self.unstarted + not_run == 0 {
            println!("✔ Test run with {count} passed after {:.3} seconds.{unreached}", took.as_secs_f64());

            return ExitCode::SUCCESS;
        }
        let not_run = if not_run == 0 { String::new() } else { format!(", {} didn't run", grouped(not_run)) };
        println!(
            "✘ Test run with {count} failed after {:.1} seconds: {} failed, {} passed{not_run}.{unreached}",
            took.as_secs_f64(),
            grouped(self.failed),
            grouped(self.passed),
        );

        ExitCode::FAILURE
    }
}

/// Reads `pipe` to its end and hands `send` every whole line each read held at once, so a run of passed cases wakes the
/// run once.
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
        // The run no longer listens once it stopped.
        if !reader.buffer().contains(&b'\n') && !send(Sent::Lines(std::mem::take(&mut lines))) {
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
    let Some(Failed { case, time, lines }) = outcome.first.as_ref().filter(|_| !outcome.printed) else {
        return;
    };
    let arguments = outcome.arguments.get(*case).map_or("", String::as_str);
    let (class, method) = name.split_once("::").unwrap_or(("", name));
    let class = class.rsplit('\\').next().unwrap_or(class);
    let others = match outcome.failed - 1 {
        0 => String::new(),
        others => format!(", and {} more of its {} cases", grouped(others), grouped(outcome.cases.unwrap_or_default())),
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

    fn tests(arguments: &[bool]) -> Vec<TestHash> {
        let test = |takes_arguments: &bool| TestHash {
            name: String::new(),
            hash: None,
            file: mago_database::file::FileId::zero(),
            takes_arguments: *takes_arguments,
        };

        arguments.iter().map(test).collect()
    }

    #[test]
    fn the_jobs_of_a_run_hold_each_test_once_and_spread_the_tests_of_a_class() {
        for (count, processes) in [(1, 1), (2, 1), (7, 2), (100, 4), (2_003, 32)] {
            let tests = tests(&vec![false; count]);
            let jobs = Job::of(&tests.iter().collect::<Vec<_>>(), processes);

            let mut ran: Vec<usize> = jobs.iter().flat_map(|job| job.cases()).map(|case| case.test).collect();
            ran.sort_unstable();
            assert_eq!(ran, (0..count).collect::<Vec<_>>());
            assert_eq!(jobs.len(), count.min(processes * JOBS_PER_PROCESS));
            let neighbors =
                jobs.iter().any(|job| job.cases().iter().any(|case| case.test == 1) && job.cases()[0].test == 0);
            assert!(!neighbors, "{count} tests in {processes} processes");
        }
    }

    #[test]
    fn a_test_with_arguments_is_named_before_any_test_runs() {
        let tests = tests(&[false, true, false, false, true]);

        let jobs = Job::of(&tests.iter().collect::<Vec<_>>(), 1);

        assert_eq!(jobs.iter().take(2).copied().collect::<Vec<_>>(), [Job::Name(1), Job::Name(4)]);
        let mut ran: Vec<usize> = jobs.iter().flat_map(|job| job.cases()).map(|case| case.test).collect();
        ran.sort_unstable();
        assert_eq!(ran, [0, 2, 3]);
    }

    #[test]
    fn a_job_a_killed_process_took_without_a_word_is_written_again_and_runs_once() {
        let job = Job::Cases { first: Case { test: 3, case: 4 }, count: 5 };
        let mut jobs = Jobs::new(VecDeque::from([job])).unwrap();

        jobs.write_again().unwrap();

        let mut written = [0; 32];
        std::io::Read::read_exact(jobs.writer.as_mut().unwrap(), &mut written).unwrap();
        assert_eq!(written[..16], written[16..]);
        assert_eq!(jobs.took([3, 4, 5, 0]), Some(job));
        assert_eq!(jobs.took([3, 4, 5, 0]), None);
        assert!(jobs.is_empty());
    }

    #[test]
    fn a_run_adds_processes_once_the_tests_left_take_longer_than_a_process_takes_to_start() {
        let begun = Instant::now();
        let start = Duration::from_millis(40);
        let mut pace = Pace::default();
        pace.took(start, begun);

        // The first count waits as long as a start took.
        assert_eq!(pace.processes(0, 1_500, 1, 1, begun + start / 2), None);
        // 1,000 tests ended in one start, so the 500 left end before another process would run its first.
        assert_eq!(pace.processes(1_000, 500, 1, 1, begun + start), Some(0));
        // The next count is a start later, and counts the tests that ended since.
        assert_eq!(pace.processes(1_100, 400, 1, 1, begun + start), None);
        assert_eq!(pace.processes(1_100, 400, 1, 1, begun + start * 2), Some(4));
        // No test ended since, however quick those before it were, so each one left may be as slow.
        assert_eq!(pace.processes(1_100, 400, 4, 4, begun + start * 3), Some(16));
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
