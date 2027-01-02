//! `sharp test`'s run of the built tests, spec section 35: it reads its test processes while they run, so each failed
//! test is printed when it fails, a test past its limit is ended, and the cases after it run in a new process.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::io::BufRead;
use std::io::BufReader;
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

use crate::commands::activity;
use crate::commands::activity::Counted;
use crate::commands::activity::processes;
use crate::commands::restore::Install;
use crate::commands::test_store::Passed;

/// The script that runs the listed `[Test]` methods, written to the project's compiled folder, from where the engine
/// finds the project's extensions.
const TEST_RUNNER: &str = include_str!("tests.php");

/// The environment variable that hands the runner the path of the file listing the tests to run, each as
/// `Class::method`, in JSON. A large project's list is longer than the system lets one variable be.
const TEST_LIST: &str = "SHARP_TEST_LIST";

/// The environment variable that names the first case a process runs of those it is dealt, so a process started after
/// one that was ended runs the rest.
const TEST_FROM: &str = "SHARP_TEST_FROM";

/// The environment variable that gives a test process its cases' limit, in nanoseconds.
const TEST_LIMIT: &str = "SHARP_TEST_LIMIT";

/// The shortest time between two questions to a case that said it runs on.
const ASKED_AGAIN: Duration = Duration::from_millis(100);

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

/// What a process reports, one line each: the `cases` it was dealt, before it runs the first, then how the case `at`
/// ran, in turn, or, when asked, where it was `stuck`. So the case it runs is the first it has not reported, and it
/// prints no line for a case's start. One struct reads each of them, since an untagged enum buffers every line before
/// it reads it.
#[derive(serde::Deserialize)]
struct Reported {
    cases: Option<Vec<Case>>,
    at: Option<usize>,
    stuck: Option<Vec<String>>,
    failure: Option<String>,
    /// The case's work, and what it takes on an idle computer, in nanoseconds.
    work: Option<u64>,
    time: Option<u64>,
    /// Each database server that doesn't tell its work, and what ends that, so the case counts it by the clock.
    #[serde(default)]
    unseen: Vec<String>,
    /// The case was asked where it was and runs on, since its database servers stood in line this long.
    #[serde(default)]
    still: bool,
    #[serde(default)]
    stood: u64,
}

/// The count of a case that did `work` and takes `time`. What its threads did side by side counts once in its time.
fn counted(work: Duration, time: Duration) -> Counted {
    let slowest_core = work.min(time);

    Counted { all_cores: work, slowest_core, waits: time - slowest_core }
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
    /// What its process had used when it started.
    used: processes::Used,
    /// What it had used when it was asked where it was.
    taken: Counted,
    /// When the process was asked where it was.
    asked: Option<Instant>,
    /// When the process last said anything.
    heard: Instant,
    /// The time its database servers stood in line, which its limit counts nowhere.
    stood: Duration,
    /// When it may be asked again, once it said it runs on.
    again: Instant,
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
    fn new(now: Instant, used: processes::Used) -> Self {
        Self {
            started: now,
            used,
            taken: Counted::default(),
            asked: None,
            heard: now,
            stood: Duration::ZERO,
            again: now,
        }
    }

    /// What the case has used so far, of a process that has used `used`.
    fn taken(&self, now: Instant, used: processes::Used) -> Counted {
        let in_line = used.in_line.saturating_sub(self.used.in_line);
        let time = now.duration_since(self.started).saturating_sub(in_line + self.stood);

        counted(used.work.saturating_sub(self.used.work), time)
    }

    /// What is due at `now`, of a case that has stood `in_line` for a processor, which its limit counts nowhere.
    fn due(&self, limit: Duration, now: Instant, in_line: Duration) -> Due {
        let (end, past) = match self.asked {
            None => ((self.started + limit + in_line + self.stood).max(self.again), Due::Ask),
            Some(asked) => (asked.max(self.heard) + SILENCE, Due::Kill),
        };
        if now >= end { past } else { Due::Wait(end - now) }
    }
}

/// One of the processes of a run, which runs its share of the cases in turn.
#[derive(Default)]
struct Worker {
    group: Option<ProcessGroup>,
    /// The cases it was dealt and has not run, or `None` until it names them.
    left: Option<BTreeMap<usize, Case>>,
    /// The case it is running, and its limit.
    running: Option<(usize, Limit)>,
    /// Whether it ran a case since it started.
    ran_one: bool,
    /// What it printed since its last case ran.
    printed: Printed,
    /// The first case the process started after it runs.
    from: usize,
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
    took: Counted,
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
    /// What its cases took, one after another.
    took: Counted,
}

/// What a process's reader sends.
enum Sent {
    /// Every whole line one read of its pipe held.
    Lines(Vec<String>),
    End,
}

/// Where and how one `sharp test` runs its tests.
pub(crate) struct TestRun<'run> {
    /// The variables the tests run with, beside the shell's.
    pub(crate) environment: &'run [(String, String)],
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
    /// processes of the install's engine host, each running its share of the cases in turn. It prints each failed test
    /// as it fails and how the run ended, records in `passed` what each test of `tests` did, and succeeds when every
    /// case did. It returns what the tests took too.
    pub(crate) fn methods(
        &self,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &BTreeMap<String, usize>,
        passed: &mut Passed,
        clock: &impl Clock,
    ) -> (ExitCode, Counted) {
        let Self { root, threads, .. } = *self;
        let cases: usize = skipped.values().sum();
        // With every test skipped, no engine process starts.
        if !tests.is_empty() && skipped.len() == tests.len() {
            println!("No test to run. Skipped {} this edit can't reach.", count_of(cases, "test"));

            return (ExitCode::SUCCESS, Counted::default());
        }
        let listed: Vec<&TestHash> = tests
            .iter()
            .filter(|test| !skipped.contains_key(&test.name))
            .filter(|test| filter.is_none_or(|filter| test.name.contains(filter)))
            .collect();
        // Only a test with arguments has more than one case.
        let workers = if listed.iter().any(|test| test.takes_arguments) { threads } else { threads.min(listed.len()) };
        let runner = root.join(".sharp/tests.php");
        if !std::fs::read_to_string(&runner).is_ok_and(|current| current == TEST_RUNNER)
            && let Err(error) = std::fs::write(&runner, TEST_RUNNER)
        {
            eprintln!("error: sharp can't write {}: {error}.", runner.display());

            return (ExitCode::FAILURE, Counted::default());
        }
        // Each run has its own file, so two runs of one project don't read each other's.
        let list = ListFile(root.join(format!(".sharp/tests-{}.json", std::process::id())));
        let names: Vec<&str> = listed.iter().map(|test| test.name.as_str()).collect();
        if let Err(error) = std::fs::write(&list.0, serde_json::Value::from(names).to_string()) {
            eprintln!("error: sharp can't write {}: {error}.", list.0.display());

            return (ExitCode::FAILURE, Counted::default());
        }

        let mut run = Run {
            run: self,
            runner,
            list: list.0.clone(),
            workers: (0..workers).map(|_| Worker::default()).collect(),
            tests: BTreeMap::new(),
            with_arguments: listed.iter().map(|test| (test.name.as_str(), test.takes_arguments)).collect(),
            failed: 0,
            passed: 0,
            unnamed: 0,
            by_the_clock: BTreeSet::new(),
        };
        std::thread::scope(|scope| {
            let (sender, receiver) = mpsc::channel();
            let start = |run: &mut Run, share: usize| {
                let reader = match run.start(share) {
                    Ok(reader) => reader,
                    Err(error) => {
                        println!("✘ A test process could not start: {error}");
                        run.unnamed += 1;

                        return;
                    }
                };
                let sender = sender.clone();
                scope.spawn(move || send_lines(reader, |sent| sender.send((share, sent)).is_ok()));
            };
            for share in 0..workers {
                start(&mut run, share);
            }
            while run.workers.iter().any(|worker| worker.group.is_some()) && !run.stops() {
                let wait = run.overdue(clock.now());
                match clock.recv_timeout(&receiver, wait) {
                    Ok((share, Sent::Lines(lines))) => {
                        let now = clock.now();
                        for line in lines {
                            if run.stops() {
                                break;
                            }
                            run.read(share, &line, now);
                        }
                    }
                    Ok((share, Sent::End)) => {
                        if run.ended(share, clock.now()) {
                            start(&mut run, share);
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

        run.finish(tests, passed, cases)
    }
}

/// One run as it goes.
struct Run<'run> {
    run: &'run TestRun<'run>,
    runner: PathBuf,
    list: PathBuf,
    workers: Vec<Worker>,
    /// Each test by its `Class::method`.
    tests: BTreeMap<String, Outcome>,
    /// Whether each listed test takes arguments.
    with_arguments: BTreeMap<&'run str, bool>,
    failed: usize,
    passed: usize,
    /// The processes that ended without saying which cases they held.
    unnamed: usize,
    /// What the cases reported of servers that are counted by the clock.
    by_the_clock: BTreeSet<String>,
}

impl Run<'_> {
    /// Starts the process of `share`, in a group of its own, so stopping `sharp` ends it and every process it started
    /// in the group, and returns the one pipe it writes both its outputs to.
    fn start(&mut self, share: usize) -> std::io::Result<std::io::PipeReader> {
        let (reader, writer) = std::io::pipe()?;
        let of = self.workers.len();
        let mut command = self.run.install.program();
        command
            .current_dir(self.run.root)
            .envs(self.run.environment.iter().map(|(name, value)| (name, value)))
            .env(TEST_LIST, &self.list)
            .env(TEST_FROM, self.workers[share].from.to_string())
            .env(TEST_LIMIT, self.run.limit.as_nanos().to_string())
            .arg(&self.runner)
            .args(["run", &share.to_string(), &of.to_string()])
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if self.run.detailed {
            command.env(TEST_DETAILED, "1");
        }
        self.workers[share].group = Some(ProcessGroup::spawn(&mut command)?);
        self.workers[share].ran_one = false;

        Ok(reader)
    }

    /// Ends what ran past its limit, and returns how long until the next limit.
    fn overdue(&mut self, now: Instant) -> Duration {
        let mut wait = IDLE;
        for worker in &mut self.workers {
            let (Some(group), Some((_, limit))) = (worker.group.as_mut(), worker.running.as_mut()) else {
                continue;
            };
            // The system is asked only about a case past its limit by the clock, since the line it stood in is what
            // may keep it under.
            let used = (limit.asked.is_none() && now >= limit.started + self.run.limit)
                .then(|| processes::used(group.leader().id()));
            let in_line = used.map_or(Duration::ZERO, |used| used.in_line.saturating_sub(limit.used.in_line));
            match limit.due(self.run.limit, now, in_line) {
                Due::Wait(left) => wait = wait.min(left),
                Due::Ask => {
                    limit.asked = Some(now);
                    limit.taken = used.map_or_else(Counted::default, |used| limit.taken(now, used));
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

    /// Takes a line the process of `share` wrote.
    fn read(&mut self, share: usize, line: &str, now: Instant) {
        let detailed = self.run.detailed;
        let worker = &mut self.workers[share];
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
            Ok(Reported { cases: Some(cases), .. }) => {
                worker.printed.take();
                // A process started again names the cases that were left, which are counted already.
                if worker.left.is_none() {
                    for case in &cases {
                        self.tests.entry(case.test.clone()).or_default().cases += 1;
                    }
                    worker.left = Some(cases.into_iter().map(|case| (case.at, case)).collect());
                    self.print_complete();
                }
                self.run_next(share, now);
            }
            Ok(Reported { still: true, stood, .. }) => {
                if let Some((_, limit)) = worker.running.as_mut() {
                    limit.asked = None;
                    limit.stood = Duration::from_nanos(stood);
                    limit.again = now + ASKED_AGAIN;
                }
            }
            // The process that says where it was is ending, so no case of its own runs next.
            Ok(Reported { at: Some(at), stuck: Some(stuck), work, time, unseen, .. }) => {
                self.by_the_clock.extend(unseen);
                let took = counted(nanoseconds(work), nanoseconds(time));
                let detail = match stuck.first() {
                    Some(place) => format!("{place}: {}", self.ran_past(took)),
                    None => self.ran_past(took),
                };
                self.case_ran(share, at, Some(&detail), took);
            }
            Ok(Reported { at: Some(at), failure, work, time, unseen, .. }) => {
                self.by_the_clock.extend(unseen);
                self.case_ran(share, at, failure.as_deref(), counted(nanoseconds(work), nanoseconds(time)));
                self.run_next(share, now);
            }
            _ => worker.printed.push(report.to_owned(), detailed),
        }
    }

    /// Starts the limit of the case the process of `share` runs next.
    fn run_next(&mut self, share: usize, now: Instant) {
        let worker = &mut self.workers[share];
        let used = worker.group.as_mut().map(|group| processes::used(group.leader().id())).unwrap_or_default();
        worker.running =
            worker.left.as_ref().and_then(|left| left.keys().next()).map(|at| (*at, Limit::new(now, used)));
    }

    fn ran_past(&self, took: Counted) -> String {
        format!(
            "it was ended after {} s ({} of work, {} waiting).",
            self.run.limit.as_secs(),
            span(took.all_cores),
            span(took.waits)
        )
    }

    /// Records that the case at `at` of `share` ran, and failed when `failure` says how.
    fn case_ran(&mut self, share: usize, at: usize, failure: Option<&str>, took: Counted) {
        let worker = &mut self.workers[share];
        let Some(case) = worker.left.as_mut().and_then(|left| left.remove(&at)) else {
            return;
        };
        worker.running = None;
        let printed = worker.printed.take();
        worker.ran_one = true;
        worker.from = at + 1;
        // Its test was entered when the process named it.
        let Some(outcome) = self.tests.get_mut(&case.test) else {
            return;
        };
        outcome.took.all_cores += took.all_cores;
        outcome.took.slowest_core += took.slowest_core;
        outcome.took.waits += took.waits;
        if let Some(failure) = failure {
            outcome.failed += 1;
            self.failed += 1;
            if outcome.first.as_ref().is_none_or(|first| at < first.at) {
                let takes_arguments = self.with_arguments.get(case.test.as_str()).copied().unwrap_or(false);
                let arguments = match case.label.find('(') {
                    Some(open) if takes_arguments => case.label[open..].to_owned(),
                    _ => String::new(),
                };
                let lines = block_lines(self.run.root, failure, &printed);
                outcome.first = Some(Failed { at, arguments, took, lines });
            }
        } else {
            outcome.passed += 1;
            self.passed += 1;
        }
        // A test with no failed case has no block to print.
        if outcome.failed > 0 {
            self.print_complete_test(&case.test);
        }
    }

    /// Takes a process that ended, and returns whether another is to run the cases it left.
    fn ended(&mut self, share: usize, now: Instant) -> bool {
        let worker = &mut self.workers[share];
        let status = worker.group.take().and_then(|mut group| group.leader().wait().ok());
        let Some(left) = worker.left.as_ref() else {
            self.unnamed += 1;
            let printed = worker.printed.take().join("\n");
            println!("✘ A test process ended before it named its tests. {printed}");
            self.print_complete();

            return false;
        };
        if let Some((at, limit)) = worker.running {
            // A process that ended on its own leaves nothing to ask what it used, so the clock counts.
            let (failure, took) = if limit.asked.is_some() {
                (self.ran_past(limit.taken), limit.taken)
            } else {
                let took = counted(Duration::ZERO, now.duration_since(limit.started));
                (format!("it ended its process, {}.", how_it_ended(status)), took)
            };
            self.case_ran(share, at, Some(&failure), took);
        } else if !worker.ran_one
            && let Some(at) = left.keys().next().copied()
        {
            // It ended with cases left and none running, and ran none, so starting it again alone would not end.
            let failure = format!("its process ended before it ran, {}.", how_it_ended(status));
            self.case_ran(share, at, Some(&failure), Counted::default());
        }

        self.workers[share].left.as_ref().is_some_and(|left| !left.is_empty())
    }

    /// Whether as many cases failed as the run allows. It waits for every process to name its cases, so the last line
    /// can count those that didn't run.
    fn stops(&self) -> bool {
        self.failed >= self.run.maximum_failed && self.all_named()
    }

    /// Whether every process has said which cases it holds, so each test's number of cases is known.
    fn all_named(&self) -> bool {
        self.workers.iter().all(|worker| worker.left.is_some() || worker.group.is_none())
    }

    /// Prints the block of the test `name` once it can be: at once for a test without arguments, and once its last
    /// case ran for one with them.
    fn print_complete_test(&mut self, name: &str) {
        let waits = self.with_arguments.get(name).copied().unwrap_or(false);
        let named = self.all_named();
        let Some(outcome) = self.tests.get_mut(name) else {
            return;
        };
        if !waits || (named && outcome.passed + outcome.failed == outcome.cases) {
            print_block(name, outcome);
        }
    }

    /// Prints each block that waited for the last process to name its cases.
    fn print_complete(&mut self) {
        if !self.all_named() {
            return;
        }
        for (name, outcome) in &mut self.tests {
            if outcome.passed + outcome.failed == outcome.cases {
                print_block(name, outcome);
            }
        }
    }

    fn finish(mut self, tests: &[TestHash], passed: &mut Passed, skipped: usize) -> (ExitCode, Counted) {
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
        for why in &self.by_the_clock {
            eprintln!("by the clock: {why}");
        }
        let took = dealt_over_cores(self.tests.values().map(|outcome| outcome.took));

        let dealt: usize = self.tests.values().map(|outcome| outcome.cases).sum();
        let count = count_of(dealt + self.unnamed, "test");
        let failed = self.failed + self.unnamed;
        let unreached = if skipped == 0 {
            String::new()
        } else {
            format!(" Skipped {} this edit can't reach.", count_of(skipped, "test"))
        };
        if failed == 0 {
            println!("✔ {count} passed.{unreached}");

            return (ExitCode::SUCCESS, took);
        }
        let not_run = dealt - self.passed - self.failed;
        let not_run = if not_run == 0 { String::new() } else { format!(", {} didn't run", grouped(not_run)) };
        println!("✘ {count}: {} failed, {} passed{not_run}.{unreached}", grouped(failed), grouped(self.passed));

        (ExitCode::FAILURE, took)
    }
}

/// Reads `pipe` to its end and hands `send` every whole line each read held at once, so a run of passed cases wakes the
/// run once.
fn send_lines(pipe: std::io::PipeReader, send: impl Fn(Sent) -> bool) {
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
    let Some(Failed { arguments, took, lines, .. }) = outcome.first.as_ref().filter(|_| !outcome.printed) else {
        return;
    };
    let (class, method) = name.split_once("::").unwrap_or(("", name));
    let class = class.rsplit('\\').next().unwrap_or(class);
    let others = match outcome.failed - 1 {
        0 => String::new(),
        others => format!(", and {} more of its {} cases", grouped(others), grouped(outcome.cases)),
    };
    let waiting =
        if took.waits < Duration::from_micros(50) { String::new() } else { format!(", {} waiting", span(took.waits)) };
    println!("failed {class}.{method}{arguments}{others} ({} of work{waiting})", span(took.all_cores));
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

fn nanoseconds(given: Option<u64>) -> Duration {
    Duration::from_nanos(given.unwrap_or_default())
}

/// A test's work or wait, as `20.0 ms` and `5.1 s`.
fn span(duration: Duration) -> String {
    let tenths = (duration.as_micros() + 50) / 100;
    if tenths < 10_000 {
        format!("{}.{} ms", tenths / 10, tenths % 10)
    } else {
        format!("{:.1} s", duration.as_secs_f64())
    }
}

/// What the tests took on an idle computer, given what each took in the order of their names: they are dealt in turn
/// over the cores `sharp test` is meant for, and the slowest core is the one with the most work plus waits.
fn dealt_over_cores(tests: impl Iterator<Item = Counted>) -> Counted {
    let mut cores = [Counted::default(); activity::CORES.get() as usize];
    let mut all_cores = Duration::ZERO;
    let count = cores.len();
    for (at, test) in tests.enumerate() {
        all_cores += test.all_cores;
        let core = &mut cores[at % count];
        core.slowest_core += test.slowest_core;
        core.waits += test.waits;
    }
    let slowest = cores.into_iter().max_by_key(Counted::time).unwrap_or_default();

    Counted { all_cores, ..slowest }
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
        let mut case = Limit::new(start, processes::Used::default());
        let none = Duration::ZERO;

        assert_eq!(case.due(limit, start + limit - millisecond, none), Due::Wait(millisecond));
        assert_eq!(case.due(limit, start + limit, none), Due::Ask);
        assert_eq!(case.due(limit, start + limit, millisecond), Due::Wait(millisecond));
        case.asked = Some(start + limit);
        assert_eq!(case.due(limit, start + limit + SILENCE - millisecond, none), Due::Wait(millisecond));
        assert_eq!(case.due(limit, start + limit + SILENCE, none), Due::Kill);
        case.heard = start + limit + millisecond;
        assert_eq!(case.due(limit, start + limit + SILENCE, none), Due::Wait(millisecond));
    }

    #[test]
    fn tests_are_dealt_over_8_cores_in_turn_and_the_slowest_core_gives_the_time() {
        let ms = Duration::from_millis;
        // The ninth test joins the first on its core, and the second waits longest alone.
        let mut tests = vec![counted(ms(10), ms(10)); 9];
        tests[1] = counted(ms(1), ms(500));

        assert_eq!(
            dealt_over_cores(tests.into_iter()),
            Counted { all_cores: ms(81), slowest_core: ms(1), waits: ms(499) }
        );
    }

    #[test]
    fn a_test_says_its_work_and_waits_to_a_tenth_of_a_millisecond_under_one_second() {
        assert_eq!(span(Duration::from_micros(3_040)), "3.0 ms");
        assert_eq!(span(Duration::from_micros(999_900)), "999.9 ms");
        assert_eq!(span(Duration::from_micros(999_960)), "1.0 s");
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
