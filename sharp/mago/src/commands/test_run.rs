//! `sharp test`'s run of the built tests, spec section 35: it reads its test processes while they run, so each failed
//! test is printed when it fails, a test past its limit is ended, and the cases after it run in a new process.
//!
//! The processes are copies of one that holds a running engine. They take their work from one pipe, as the programs GNU
//! make starts take their turns from its jobserver, so a free process never waits while another holds work. The run
//! starts with one copy, or a few for many tests, and adds others once the tests left take longer than a copy takes to
//! start.

use std::collections::BTreeMap;
use std::collections::VecDeque;
use std::io::PipeReader;
use std::io::PipeWriter;
use std::io::Write;
use std::os::fd::RawFd;
use std::path::Path;
use std::process::ExitCode;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;

use mago_analyzer::reach::TestHash;
use mago_database::clock::Clock;
use mago_extension_api::CopiedGroup;
use mago_hash::HashMap;

use crate::commands::restore::Install;
use crate::commands::test_processes::FirstProcess;
use crate::commands::test_processes::Output;
use crate::commands::test_processes::Told;
use crate::commands::test_processes::readable;
use crate::commands::test_store::Passed;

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
/// never waits: Linux gives one page to a user who holds many.
const WRITTEN_JOBS: usize = 256;

/// The least a process may take to start, to name the cases of a test, or to end, however short a test's limit is.
const OWN_LIMIT: Duration = Duration::from_secs(60);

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
    /// Run `count` tests without arguments, each after the one before it, which most often are of one class or of its
    /// neighbors, so few processes load the same code. One that is slow gives the rest back.
    Tests { first: usize, count: usize },
    /// Run `count` cases of one test.
    Cases { first: Case, count: usize },
}

impl Job {
    /// The job as the processes read it and say it back: a test, a case, a count, and how many tests
    /// each case is after the one before it.
    fn words(self) -> [usize; 4] {
        match self {
            Self::Name(test) => [test, 0, 0, 0],
            Self::Tests { first, count } => [first, 0, count, 1],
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
            Self::Tests { first, count } => (first..first + count).map(|test| Case { test, case: 0 }).collect(),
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
        let most = tests.len().div_ceil(processes.max(1) * JOBS_PER_PROCESS).max(1);
        let class = |test: &TestHash| test.name.split_once("::").map_or("", |(class, _)| class).to_owned();
        let mut first = 0;
        for run in tests.chunk_by(|left, right| left.takes_arguments == right.takes_arguments) {
            if !run[0].takes_arguments {
                let mut count = 0;
                for (at, test) in run.iter().enumerate() {
                    count += 1;
                    // A job ends between two classes once it holds about its share, and inside one that is far larger.
                    let ends = run.get(at + 1).is_none_or(|next| class(next) != class(test));
                    if at + 1 == run.len() || count >= 2 * most || (ends && 2 * count > most) {
                        jobs.push_back(Self::Tests { first: first + at + 1 - count, count });
                        count = 0;
                    }
                }
            }
            first += run.len();
        }

        jobs
    }
}

/// The jobs no process took yet, and the pipe the processes take them from.
struct Jobs {
    /// The end each process reads, which the run keeps for the first process to hand on.
    reader: PipeReader,
    /// `None` once every case ran, so a process that reads on ends.
    writer: Option<PipeWriter>,
    /// The jobs the pipe has no room for yet.
    waiting: VecDeque<Job>,
    /// The jobs written to the pipe that no process said it took.
    written: VecDeque<Job>,
}

impl Jobs {
    fn new(waiting: VecDeque<Job>) -> std::io::Result<Self> {
        let (reader, writer) = std::io::pipe()?;
        let mut jobs = Self { reader, writer: Some(writer), waiting, written: VecDeque::new() };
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
    /// The last count that found a case ended, and when the run next counts.
    counted: Option<Instant>,
    next: Option<Instant>,
    /// How many cases warm processes ended since then.
    ended: usize,
}

impl Pace {
    /// How many times as many processes one count may ask for.
    const GROWTH: usize = 16;

    /// How many times as long as a process takes to start its tests have to take for it to be worth starting: a new one
    /// also loads the code the others loaded, and takes its processor from them on a busy computer.
    const WORTH: u32 = 2;

    /// How many of the quickest tests a process runs in the time another one takes to start and to load their code.
    const QUICKEST: usize = 128;

    /// The most processes a run starts before it knows how long its tests take. More of them make the quickest tests no
    /// faster, since they then wait for the processor and for memory.
    const FIRST: usize = 8;

    /// How many of `threads` processes a run of `tests` starts with. Each has more tests to run than it takes to start,
    /// were they the quickest there are.
    fn first(tests: usize, threads: usize) -> usize {
        (tests / Self::QUICKEST).clamp(1, Self::FIRST).min(threads.max(1))
    }

    /// Takes the first job of a process `start` after it started.
    fn took(&mut self, start: Duration, now: Instant) {
        if self.start.is_none() {
            self.start = Some(start);
            self.counted = Some(now);
            self.next = Some(now + start);
        }
    }

    /// How many of the run's `held` processes it should have, counted each time as long as a start passed, or none
    /// between two counts. `warm` holds since when each process that runs a case is warm, as [`Worker::warm`] says. At
    /// the pace of those since the last count, the `left` cases take some time in one process, and the run is worth a
    /// process for each [`Self::WORTH`] starts in it.
    fn processes(&mut self, warm: &[Instant], left: usize, held: usize, now: Instant) -> Option<usize> {
        let (start, counted) = (self.start?, self.counted?);
        if self.next.is_none_or(|next| now < next) {
            return None;
        }
        self.next = Some(now + start);
        let ended = std::mem::take(&mut self.ended);
        // While no case ends, those that run may be as slow as they have been since the last one did.
        if ended > 0 {
            self.counted = Some(now);
        }
        let took: Duration = warm.iter().map(|warm| now.saturating_duration_since(counted.max(*warm))).sum();
        let worth = took.as_nanos() * left as u128 / (ended.max(1) as u128 * (start * Self::WORTH).as_nanos().max(1));

        Some(usize::try_from(worth).unwrap_or(usize::MAX).min(held * Self::GROWTH))
    }
}

/// One of the processes of a run, which takes job after job.
#[derive(Default)]
struct Worker {
    /// Its group, until it ended and the run read all it printed.
    group: Option<CopiedGroup>,
    /// Its id, once it started.
    id: Option<i32>,
    output: Output,
    /// When the run heard that it ended, and how.
    end: Option<(Instant, ExitStatus)>,
    /// Whether it took a job since it started.
    took: bool,
    /// Since when its pace is that of its tests: since its first case ended, or has run for as long as a start takes. That
    /// case also loads the code it runs.
    warm: Option<Instant>,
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

/// What a run prints. It keeps its lines while the build beside it goes on, which prints first.
#[derive(Clone, Default)]
pub(crate) struct Screen(Arc<Mutex<Option<Vec<String>>>>);

impl Screen {
    /// One that keeps each line until [`Self::open`].
    pub(crate) fn closed() -> Self {
        Self(Arc::new(Mutex::new(Some(Vec::new()))))
    }

    /// Prints the lines it kept, and each later one at once.
    pub(crate) fn open(&self) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for line in kept.take().into_iter().flatten() {
            println!("{line}");
        }
    }

    fn print(&self, line: String) {
        match &mut *self.0.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(kept) => kept.push(line),
            None => println!("{line}"),
        }
    }
}

/// Where and how one `sharp test` runs its tests.
pub(crate) struct TestRun<'run> {
    pub(crate) install: &'run Install,
    pub(crate) root: &'run Path,
    pub(crate) threads: usize,
    pub(crate) limit: Duration,
    pub(crate) maximum_failed: usize,
    pub(crate) detailed: bool,
    pub(crate) screen: Screen,
}

impl TestRun<'_> {
    /// Runs each test of `tests` that `skipped` does not name, on a fresh object for each case, in at most `threads`
    /// copies of `first`, or of a process it starts when there is none yet. It gets ready, and starts once `built`
    /// returns, or gives none when that says there is nothing to run. It prints each failed test as it fails and how the
    /// run ended, records in `passed` what each test of `tests` did, and succeeds when every case did.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn methods(
        &self,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &HashMap<&str, usize>,
        passed: &mut Passed,
        built: impl FnOnce() -> bool,
        first: impl FnOnce() -> Option<FirstProcess>,
        clock: &impl Clock,
    ) -> Option<ExitCode> {
        let Self { root, .. } = *self;
        let cases: usize = skipped.values().sum();
        // With every test skipped, no engine process starts.
        if !tests.is_empty() && skipped.len() == tests.len() {
            if !built() {
                return None;
            }
            self.screen.print(format!("No test to run. Skipped {} this edit can't reach.", count_of(cases, "test")));

            return Some(ExitCode::SUCCESS);
        }
        let listed: Vec<&TestHash> = tests
            .iter()
            .filter(|test| !skipped.contains_key(test.name.as_str()))
            .filter(|test| filter.is_none_or(|filter| test.name.contains(filter)))
            .collect();
        let jobs = match Jobs::new(Job::of(&listed, self.threads)) {
            Ok(jobs) => jobs,
            Err(error) => {
                return built().then(|| {
                    eprintln!("error: sharp can't hand its test processes their tests: {error}.");

                    ExitCode::FAILURE
                });
            }
        };
        if !built() {
            return None;
        }
        let first = match first().map_or_else(|| FirstProcess::start(self.install, root, self.detailed), Ok) {
            Ok(first) => first,
            Err(error) => {
                self.screen.print(format!("✘ A test process could not start: {error}"));

                return Some(ExitCode::FAILURE);
            }
        };

        let started = clock.now();
        let outcome = |test: &&TestHash| Outcome { cases: (!test.takes_arguments).then_some(1), ..Outcome::default() };
        let mut run = Run {
            run: self,
            copied: Copied::default(),
            first,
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
        if !run.is_done() {
            for at in 0..Pace::first(run.cases + run.unnamed_tests, self.threads) {
                run.start(at, clock.now());
            }
        }
        while run.runs() && !run.stops() {
            let now = clock.now();
            let wait = run.overdue(now);
            for at in run.added(now) {
                run.start(at, now);
            }
            run.hear(wait, clock);
        }
        tracing::debug!("The tests ran in {} processes, each started in {:?}.", run.workers.len(), run.pace.start);
        // Dropping a group ends it.
        for worker in &mut run.workers {
            worker.group = None;
        }

        Some(run.finish(tests, passed, clock.now().duration_since(started), cases))
    }
}

/// What the run knows of its first process.
#[derive(Default)]
struct Copied {
    /// Whether it heard that the project is built.
    goes_on: bool,
    /// The places of the copies it was asked for and told nothing of yet, in turn.
    asked: VecDeque<usize>,
    /// What it printed.
    printed: Printed,
}

/// What a descriptor the run waits for belongs to.
#[derive(Clone, Copy)]
enum Heard {
    First,
    FirstPrinted,
    Worker(usize),
}

/// One run as it goes.
struct Run<'run> {
    run: &'run TestRun<'run>,
    first: FirstProcess,
    copied: Copied,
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

    /// Starts the process at `at`. One that can't start is said only when no other process is there to take its tests.
    fn start(&mut self, at: usize, now: Instant) {
        if let Err(error) = self.copy(at, now)
            && !self.runs()
        {
            self.could_not_start(&error);
        }
    }

    fn could_not_start(&mut self, error: &std::io::Error) {
        self.run.screen.print(format!("✘ A test process could not start: {error}"));
        self.unstarted += 1;
    }

    /// Asks the first process for a copy of itself, and starts another one when that ended.
    fn copy(&mut self, at: usize, now: Instant) -> std::io::Result<()> {
        if !self.first.runs() {
            self.first = FirstProcess::start(self.run.install, self.run.root, self.run.detailed)?;
            self.copied = Copied::default();
        }
        if !self.copied.goes_on {
            let tests: Vec<&str> = self.listed.iter().map(|test| test.name.as_str()).collect();
            self.first.go_on(&tests, &self.jobs.reader)?;
            self.copied.goes_on = true;
        }
        let (group, output) = self.first.copy()?;
        self.copied.asked.push_back(at);
        if self.workers.len() <= at {
            self.workers.resize_with(at + 1, Worker::default);
        }
        self.workers[at] = Worker { group: Some(group), output, limit: Some(Limit::new(now)), ..Worker::default() };

        Ok(())
    }

    /// Waits at most `wait` for a word of any process, and takes each that is there.
    fn hear(&mut self, wait: Duration, clock: &impl Clock) {
        let (descriptors, heard): (Vec<RawFd>, Vec<Heard>) =
            [(self.first.socket(), Heard::First), (self.first.output.pipe(), Heard::FirstPrinted)]
                .into_iter()
                .chain(self.workers.iter().enumerate().map(|(at, worker)| (worker.output.pipe(), Heard::Worker(at))))
                .filter_map(|(descriptor, heard)| Some((descriptor?, heard)))
                .unzip();
        let ready = readable(&descriptors, wait);
        let now = clock.now();
        for (_, heard) in ready.into_iter().zip(heard).filter(|(ready, _)| *ready) {
            match heard {
                Heard::First => {
                    for told in self.first.hear() {
                        self.told(told, now);
                    }
                }
                Heard::FirstPrinted => self.read_first(),
                Heard::Worker(at) => {
                    for line in self.workers[at].output.lines() {
                        if self.stops() {
                            return;
                        }
                        self.read(at, &line, now);
                    }
                }
            }
        }
        for at in 0..self.workers.len() {
            if self.is_over(at, now) && self.ended(at, now) {
                self.start(at, now);
            }
        }
    }

    fn read_first(&mut self) {
        for line in self.first.output.lines() {
            self.copied.printed.push(line, self.run.detailed);
        }
    }

    /// Takes what the first process told of a copy.
    fn told(&mut self, told: Told, now: Instant) {
        match told {
            Told::Started(id) => {
                let Some(worker) = self.copied.asked.pop_front().and_then(|at| self.workers.get_mut(at)) else {
                    return;
                };
                worker.id = Some(id);
                if let Some(group) = worker.group.as_mut() {
                    group.started(id);
                }
            }
            Told::Failed(error) => {
                if let Some(worker) = self.copied.asked.pop_front().and_then(|at| self.workers.get_mut(at)) {
                    *worker = Worker::default();
                }
                if !self.runs() {
                    self.could_not_start(&std::io::Error::from_raw_os_error(error));
                }
            }
            Told::Ended(id, status) => {
                let Some(worker) = self.workers.iter_mut().find(|worker| worker.id == Some(id)) else {
                    return;
                };
                worker.id = None;
                worker.end = Some((now, status));
                if let Some(group) = worker.group.as_mut() {
                    group.ended();
                }
            }
        }
    }

    /// Whether the process at `at` ended and the run read all it printed. A program it started in a group of its own
    /// can hold its output open for as long as that runs, and the run waits for no more than [`SILENCE`] on it.
    fn is_over(&self, at: usize, now: Instant) -> bool {
        let worker = &self.workers[at];

        worker.group.is_some()
            && match worker.end {
                Some((end, _)) => worker.output.pipe().is_none() || now.duration_since(end) >= SILENCE,
                None => worker.output.pipe().is_none() && !self.first.runs(),
            }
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
        let warm: Vec<Instant> =
            self.workers.iter().filter(|worker| !worker.left.is_empty()).filter_map(|worker| worker.warm).collect();
        let wanted = self.pace.processes(&warm, left, held, now).unwrap_or(0);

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
            if worker.group.is_some() && worker.end.is_some() {
                wait = wait.min(SILENCE);
                continue;
            }
            let (Some(group), Some(limit)) = (worker.group.as_mut(), worker.limit.as_mut()) else {
                continue;
            };
            // `--test-timeout` bounds a test. A process that starts, names cases or ends gets a minute at least.
            let bound = if worker.left.is_empty() { self.run.limit.max(OWN_LIMIT) } else { self.run.limit };
            match limit.due(bound, now) {
                Due::Wait(left) => wait = wait.min(left),
                Due::Ask => {
                    limit.asked = Some(now);
                    group.ask();
                    wait = wait.min(SILENCE);
                }
                Due::Kill => {
                    // The first process hangs, when it did not even start the copy.
                    if worker.id.is_none() {
                        self.first.end();
                    }
                    group.end();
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
            worker.warm = self.pace.start.map(|start| now + start);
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
            self.run.screen.print(format!("✘ A test could not be handed to its process: {error}"));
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
        // Its first case, when it was quick, leaves it warm.
        if worker.warm.is_some_and(|warm| warm > now) {
            worker.warm = Some(now);
        } else {
            self.pace.ended += 1;
        }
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
            print_block(&self.listed[test].name, outcome, &self.run.screen);
        }
        self.end_when_done(now);
    }

    /// Takes a process that ended, and returns whether another is to run in its place.
    fn ended(&mut self, at: usize, now: Instant) -> bool {
        let worker = &mut self.workers[at];
        worker.group = None;
        let status = worker.end.map(|(_, status)| status);
        // Every case ran, so it ended as it was told to.
        if self.jobs.writer.is_none() {
            return false;
        }
        if !worker.took {
            self.unstarted += 1;
            let mut printed = worker.printed.take();
            while !self.first.runs() && self.first.output.pipe().is_some_and(|pipe| readable(&[pipe], SILENCE)[0]) {
                self.read_first();
            }
            printed.extend(self.copied.printed.take());
            let printed = printed.join("\n");
            self.run.screen.print(format!("✘ A test process ended before it took a test. {printed}"));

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
            print_block(&test.name, outcome, &self.run.screen);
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
            let seconds = took.as_secs_f64();
            self.run.screen.print(format!("✔ Test run with {count} passed after {seconds:.3} seconds.{unreached}"));

            return ExitCode::SUCCESS;
        }
        let not_run = if not_run == 0 { String::new() } else { format!(", {} didn't run", grouped(not_run)) };
        self.run.screen.print(format!(
            "✘ Test run with {count} failed after {:.1} seconds: {} failed, {} passed{not_run}.{unreached}",
            took.as_secs_f64(),
            grouped(self.failed),
            grouped(self.passed),
        ));

        ExitCode::FAILURE
    }
}

/// Prints the block of the test `name`, `Class::method`, once, when a case of it failed.
fn print_block(name: &str, outcome: &mut Outcome, screen: &Screen) {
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
    let header = format!("failed {class}.{method}{arguments}{others} ({time})");
    let block: Vec<&str> = std::iter::once(&header).chain(lines).map(String::as_str).collect();
    screen.print(block.join("\n"));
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
    fn the_jobs_of_a_run_hold_each_test_once_and_keep_a_class_together() {
        for (classes, each, processes) in [(1, 1, 1), (1, 2, 1), (7, 1, 2), (10, 10, 4), (100, 20, 32), (1, 2_003, 32)]
        {
            let mut tests = tests(&vec![false; classes * each]);
            for (at, test) in tests.iter_mut().enumerate() {
                test.name = format!("Class{}::test{at}", at / each);
            }
            let jobs = Job::of(&tests.iter().collect::<Vec<_>>(), processes);

            let ran: Vec<usize> = jobs.iter().flat_map(|job| job.cases()).map(|case| case.test).collect();
            assert_eq!(ran, (0..classes * each).collect::<Vec<_>>());
            let share = (classes * each).div_ceil(processes * JOBS_PER_PROCESS);
            for job in &jobs {
                let cases = job.cases();
                assert!(cases.len() <= 2 * share, "{} tests in a job of {share}", cases.len());
                let starts_inside = cases[0].test % each != 0;
                assert!(!starts_inside || each >= share, "a job starts inside a small class");
            }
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
        std::io::Read::read_exact(&mut jobs.reader, &mut written).unwrap();
        assert_eq!(written[..16], written[16..]);
        assert_eq!(jobs.took([3, 4, 5, 0]), Some(job));
        assert_eq!(jobs.took([3, 4, 5, 0]), None);
        assert!(jobs.is_empty());
    }

    #[test]
    fn a_run_starts_with_a_process_for_each_share_of_its_tests() {
        assert_eq!(Pace::first(0, 32), 1);
        assert_eq!(Pace::first(200, 32), 1);
        assert_eq!(Pace::first(300, 32), 2);
        assert_eq!(Pace::first(100_000, 32), 8);
        assert_eq!(Pace::first(100_000, 4), 4);
        assert_eq!(Pace::first(100_000, 0), 1);
    }

    #[test]
    fn a_run_adds_processes_once_the_tests_left_take_longer_than_a_process_takes_to_start() {
        let begun = Instant::now();
        let start = Duration::from_millis(40);
        let mut pace = Pace::default();
        pace.took(start, begun);

        // The first count waits as long as a start took.
        assert_eq!(pace.processes(&[begun], 1_500, 1, begun + start / 2), None);
        // 1,000 tests ended in one start, so the 500 left end long before another process would be worth its start.
        pace.ended = 1_000;
        assert_eq!(pace.processes(&[begun], 500, 1, begun + start), Some(0));
        // The next count is a start later, and counts the tests that ended since.
        pace.ended = 10;
        assert_eq!(pace.processes(&[begun], 100, 1, begun + start), None);
        assert_eq!(pace.processes(&[begun], 100, 1, begun + start * 2), Some(5));
        // No test ended since, however quick those before it were, so each one left may be as slow.
        assert_eq!(pace.processes(&[begun; 4], 400, 4, begun + start * 3), Some(4 * Pace::GROWTH));
        // A process that still loads its code says nothing of its tests.
        assert_eq!(pace.processes(&[begun + start * 5], 400, 1, begun + start * 4), Some(0));
        // Nor since, so even the two left are worth a process each.
        assert_eq!(pace.processes(&[begun], 2, 1, begun + start * 4), None);
        assert_eq!(pace.processes(&[begun], 2, 1, begun + start * 5), Some(3));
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
