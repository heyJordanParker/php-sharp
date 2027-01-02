//! `sharp test`'s run of the built tests, spec section 35: it reads its test processes while they run, so each failed
//! test is printed when it fails, a test past its limit is ended, and the cases after it run in a new process.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::VecDeque;
use std::io::BufRead;
use std::io::BufReader;
use std::io::PipeReader;
use std::io::Write;
use std::ops::Range;
use std::path::Path;
use std::path::PathBuf;
use std::process::ChildStdin;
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

use crate::commands::restore::Install;
use crate::commands::test_store::Passed;

/// The script that runs the listed `[Test]` methods, written to the project's compiled folder, from where the engine
/// finds the project's extensions.
const TEST_RUNNER: &str = include_str!("tests.php");

/// The environment variable that hands the runner the path of the file listing the tests to run, each as
/// `Class::method`, in JSON. A large project's list is longer than the system lets one variable be.
const TEST_LIST: &str = "SHARP_TEST_LIST";

/// The environment variable that hands each process the path of the file they take their cases by: it holds the position
/// of the first case none has taken, and nothing until one of them named the cases.
const TEST_NEXT: &str = "SHARP_TEST_NEXT";

/// The environment variable that asks the runner for each value of a failed check in full.
const TEST_DETAILED: &str = "SHARP_TEST_DETAILED";

/// How long a process that was asked what it was doing may stay silent before it is killed.
const SILENCE: Duration = Duration::from_secs(1);

/// How long the cases that are left wait before twice as many processes run them, about what the start of one takes.
const WORTH_A_PROCESS: Duration = Duration::from_millis(30);

/// The lines of what a test printed that its block holds, without `--output detailed`.
const PRINTED_LINES: usize = 10;

/// The longest the run waits for a line while no case is running.
const IDLE: Duration = Duration::from_secs(60);

/// What starts a report on a line, as it starts a record of an RFC 7464 JSON text sequence. What a test printed before
/// it with no line break stays apart, and a passed test still writes one line.
const REPORT: char = '\u{1e}';

/// What a process reports, one line each: the `cases` of the run when it is the first to take one, then how the case `at`
/// ran, or, when asked, where it was `stuck`. Each names the `next` case it took, which it runs at once, so it prints no
/// line for a case's start. One struct reads each of them, since an untagged enum buffers every line before it reads it.
#[derive(serde::Deserialize)]
struct Reported {
    cases: Option<Vec<Case>>,
    at: Option<usize>,
    next: Option<usize>,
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

/// One of the processes of a run, each of which takes a case and runs it until none is left.
#[derive(Default)]
struct Worker {
    group: Option<ProcessGroup>,
    /// Whether it took a case since it started.
    took_one: bool,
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

/// A file of one run, removed when the run ends.
struct RunFile(PathBuf);

impl Drop for RunFile {
    fn drop(&mut self) {
        // A file that stays behind is one the next build removes.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// A test process that starts its engine, and waits to be told that the tests are there.
pub(crate) struct Waiting {
    group: ProcessGroup,
    /// What it prints.
    reader: PipeReader,
    /// Where it is told. It ends when this closes before.
    told: ChildStdin,
}

/// The first process of a run, which starts while the project builds. It ends by itself when the run tells it nothing.
pub(crate) struct Ahead(Option<Waiting>);

impl Drop for Ahead {
    fn drop(&mut self) {
        if let Some(Waiting { mut group, told, .. }) = self.0.take() {
            drop(told);
            std::thread::spawn(move || group.leader().wait());
        }
    }
}

impl TestRun<'_> {
    /// Starts the engine of a run's first process, which takes as long as the tests most edits reach. None starts when
    /// the project has no build yet, and the run starts one of its own where it can't.
    pub(crate) fn ahead(&self) -> Ahead {
        Ahead(self.root.join(".sharp/autoload.php").is_file().then(|| self.process().ok()).flatten())
    }

    /// The script each process runs.
    fn runner(&self) -> PathBuf {
        self.root.join(".sharp/tests.php")
    }

    /// The file that lists the tests to run, and the one the processes take their cases by. Each run has its own, so two
    /// runs of one project don't read each other's.
    fn files(&self) -> [PathBuf; 2] {
        ["json", "next"].map(|kind| self.root.join(format!(".sharp/tests-{}.{kind}", std::process::id())))
    }

    /// Starts a process of the run, in a group of its own, so stopping `sharp` ends it and every process it started in
    /// the group. It writes both its outputs to one pipe.
    fn process(&self) -> std::io::Result<Waiting> {
        let (reader, writer) = std::io::pipe()?;
        let [list, next] = self.files();
        let mut command = self.install.program();
        command
            .arg("--when-told")
            .arg(self.runner())
            .arg("run")
            .current_dir(self.root)
            .env(TEST_LIST, list)
            .env(TEST_NEXT, next)
            .stdin(Stdio::piped())
            .stdout(writer.try_clone()?)
            .stderr(writer);
        if self.detailed {
            command.env(TEST_DETAILED, "1");
        }
        let mut group = ProcessGroup::spawn(&mut command)?;
        let told = group.leader().stdin.take().ok_or(std::io::ErrorKind::BrokenPipe)?;

        Ok(Waiting { group, reader, told })
    }

    /// Runs each test of `tests` that `skipped` does not name, on a fresh object for each case, in processes of the
    /// install's engine host: one, and twice as many each time cases are left for [`WORTH_A_PROCESS`], up to `threads`.
    /// The first is `ahead`, when one waits. It prints each failed test as it fails and how the run ended, records in
    /// `passed` what each test of `tests` did, and succeeds when every case did.
    pub(crate) fn methods(
        &self,
        ahead: Ahead,
        filter: Option<&str>,
        tests: &[TestHash],
        skipped: &BTreeMap<String, usize>,
        passed: &mut Passed,
        clock: &impl Clock,
    ) -> ExitCode {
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
        let runner = self.runner();
        if !std::fs::read_to_string(&runner).is_ok_and(|current| current == TEST_RUNNER)
            && let Err(error) = std::fs::write(&runner, TEST_RUNNER)
        {
            eprintln!("error: sharp can't write {}: {error}.", runner.display());

            return ExitCode::FAILURE;
        }
        let [list, next] = self.files().map(RunFile);
        let names: Vec<&str> = listed.iter().map(|test| test.name.as_str()).collect();
        for (file, text) in [(&list, serde_json::Value::from(names).to_string()), (&next, String::new())] {
            if let Err(error) = std::fs::write(&file.0, text) {
                eprintln!("error: sharp can't write {}: {error}.", file.0.display());

                return ExitCode::FAILURE;
            }
        }

        let started = clock.now();
        let mut run = Run {
            run: self,
            ahead,
            next: next.0.clone(),
            workers: Vec::new(),
            cases: None,
            taken: 0,
            early: Vec::new(),
            tests: BTreeMap::new(),
            with_arguments: listed.iter().map(|test| (test.name.as_str(), test.takes_arguments)).collect(),
            failed: 0,
            passed: 0,
            unnamed: 0,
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
            if !listed.is_empty() {
                start(&mut run, 0);
            }
            let mut grows = clock.now() + WORTH_A_PROCESS;
            while run.is_running() && !run.stops() {
                let now = clock.now();
                let wait = run.overdue(now);
                if now >= grows {
                    for share in run.more() {
                        start(&mut run, share);
                    }
                    grows = now + WORTH_A_PROCESS;
                }
                match clock.recv_timeout(&receiver, wait.min(grows - now)) {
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
            if !run.stops() {
                run.fail_untold();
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
    ahead: Ahead,
    next: PathBuf,
    workers: Vec<Worker>,
    /// Each case that has not run, by its position among all of them. None until a process named them.
    cases: Option<BTreeMap<usize, Case>>,
    /// The position after the last case a process said it took.
    taken: usize,
    /// What other processes reported before the cases had names, each with its process.
    early: Vec<(usize, String)>,
    /// Each test by its `Class::method`.
    tests: BTreeMap<String, Outcome>,
    /// Whether each listed test takes arguments.
    with_arguments: BTreeMap<&'run str, bool>,
    failed: usize,
    passed: usize,
    /// The processes that could not start, or ended without naming the cases they were to name.
    unnamed: usize,
}

impl Run<'_> {
    /// Has a process run the cases of `share`, and returns the pipe it writes to.
    fn start(&mut self, share: usize) -> std::io::Result<PipeReader> {
        if share == self.workers.len() {
            self.workers.push(Worker::default());
        }
        let ahead = self.ahead.0.take().and_then(|mut ahead| ahead.told.write_all(b"\n").is_ok().then_some(ahead));
        let Waiting { group, reader, .. } = match ahead {
            Some(ahead) => ahead,
            None => {
                let mut process = self.run.process()?;
                // One that ended before it read this is read to its end, which says why.
                let _ = process.told.write_all(b"\n");

                process
            }
        };
        self.workers[share] = Worker { group: Some(group), ..Worker::default() };

        Ok(reader)
    }

    /// Whether the run waits for a process. Once every case ran, it waits for none that took no case.
    fn is_running(&self) -> bool {
        let is_done = self.cases.as_ref().is_some_and(BTreeMap::is_empty);

        self.workers.iter().any(|worker| worker.group.is_some() && (worker.took_one || !is_done))
    }

    fn running(&self) -> usize {
        self.workers.iter().filter(|worker| worker.group.is_some()).count()
    }

    /// The shares to start a process for: as many as run, while there are cases none has taken.
    fn more(&self) -> Range<usize> {
        let running = self.running();
        let left = match &self.cases {
            Some(cases) => cases.range(self.taken..).count(),
            None if self.with_arguments.values().any(|takes_arguments| *takes_arguments) => usize::MAX,
            None => self.with_arguments.len().saturating_sub(running),
        };
        let next = self.workers.len();

        next..next + running.min(left).min(self.run.threads.saturating_sub(running))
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
        let Ok(reported) = serde_json::from_str::<Reported>(report) else {
            worker.printed.push(report.to_owned(), detailed);

            return;
        };
        let Reported { cases, at, next, stuck, failure } = reported;
        if let Some(cases) = cases {
            for case in &cases {
                self.tests.entry(case.test.clone()).or_default().cases += 1;
            }
            self.cases = Some(cases.into_iter().map(|case| (case.at, case)).collect());
            self.print_complete();
        } else if self.cases.is_none() {
            self.early.push((share, format!("{REPORT}{report}")));

            return;
        }
        if let Some(at) = at {
            let failure = match stuck {
                Some(stuck) => Some(match stuck.first() {
                    Some(place) => format!("{place}: {}", self.ran_past()),
                    None => self.ran_past(),
                }),
                None => failure,
            };
            self.case_ran(share, at, failure.as_deref(), now);
        }
        let worker = &mut self.workers[share];
        // What an engine prints as it starts is no test's.
        if !worker.took_one {
            worker.printed.take();
        }
        if let Some(next) = next {
            worker.took_one = true;
            worker.running = Some((next, Limit::new(now)));
            self.taken = self.taken.max(next + 1);
        }
        for (share, line) in std::mem::take(&mut self.early) {
            self.read(share, &line, now);
        }
    }

    fn ran_past(&self) -> String {
        let seconds = usize::try_from(self.run.limit.as_secs()).unwrap_or(usize::MAX);

        format!("it ran past {} and was ended.", count_of(seconds, "second"))
    }

    /// Records that the case at `at`, which the process of `share` took, ran, and failed when `failure` says how.
    fn case_ran(&mut self, share: usize, at: usize, failure: Option<&str>, now: Instant) {
        let worker = &mut self.workers[share];
        let Some(case) = self.cases.as_mut().and_then(|cases| cases.remove(&at)) else {
            return;
        };
        let time = worker.running.take().map_or(Duration::ZERO, |(_, limit)| now.duration_since(limit.started));
        let printed = worker.printed.take();
        // Its test was entered when a process named it.
        let Some(outcome) = self.tests.get_mut(&case.test) else {
            return;
        };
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
                outcome.first = Some(Failed { at, arguments, time, lines });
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

    /// Takes a process that ended, and returns whether another is to take its place, since no other runs and cases are
    /// left.
    fn ended(&mut self, share: usize, now: Instant) -> bool {
        let worker = &mut self.workers[share];
        let took_one = worker.took_one;
        let mut group = worker.group.take();
        let status = if took_one && worker.running.is_none() {
            // It ran what it took, so nothing waits until the engine freed what it held.
            std::thread::spawn(move || group.as_mut().map(|group| group.leader().wait()));

            None
        } else {
            group.as_mut().and_then(|group| group.leader().wait().ok())
        };
        if let Some((at, limit)) = worker.running {
            let failure = if limit.asked.is_some() {
                self.ran_past()
            } else {
                format!("it ended its process, {}.", how_it_ended(status))
            };
            self.case_ran(share, at, Some(&failure), now);
        }
        if self.running() > 0 {
            return false;
        }
        let Some(cases) = &self.cases else {
            self.unnamed += 1;
            let printed = self.workers[share].printed.take().join("\n");
            println!("✘ A test process ended before it named its tests. {printed}");

            return false;
        };
        let left = cases.range(self.taken..).next().map(|(at, _)| *at);
        if let Some(at) = left.filter(|_| !took_one) {
            // It ended before it took any, so starting it again alone would not end.
            self.taken = at + 1;
            let failure = format!("its process ended before it ran, {}.", how_it_ended(status));
            self.case_ran(share, at, Some(&failure), now);
            // The next process then takes a case after it. One that can't read which fails the next.
            let _ = std::fs::write(&self.next, self.taken.to_string());
        }

        self.cases.as_ref().is_some_and(|cases| cases.range(self.taken..).next().is_some())
    }

    /// Fails each case a process took and ended before it said so.
    fn fail_untold(&mut self) {
        let untold: BTreeSet<usize> = self.cases.iter().flat_map(BTreeMap::keys).copied().collect();
        for at in untold {
            self.case_ran(0, at, Some("its process ended before it ran."), Instant::now());
        }
    }

    /// Whether as many cases failed as the run allows. It waits for the cases' names, so the last line can count those
    /// that didn't run.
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

    /// Prints each block that waited for the cases' names.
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
        // Which cases a test has is unknown when no process named them.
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
