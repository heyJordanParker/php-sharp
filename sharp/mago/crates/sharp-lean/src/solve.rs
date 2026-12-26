//! PROTOTYPE, never for master: proves each law with Z3 through its API, spec section 28. Each file that states a law
//! gets one solver, on one of the compile's threads.

#![allow(unsafe_code)]

mod build;
mod term;

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Instant;

use mago_analyzer::code::IssueCode;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use sha2::Digest;
use sha2::Sha256;

use crate::smt;
use crate::translate::Law;
use crate::translate::Translation;
use term::Term;

/// The processor seconds this thread spent, so far.
fn spent() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock writes one `timespec`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };

    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}

fn setting(name: &str, otherwise: u32) -> u32 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(otherwise)
}

#[derive(Default, Clone, Copy)]
struct Parts {
    assemble: f64,
    unfold: f64,
    context: f64,
    build: f64,
    solve: f64,
    confirm: f64,
}

/// The processor seconds one case took: its first check, the short lists, the full check, and confirming its values.
#[derive(Debug, Default, Clone, Copy)]
struct Took {
    first: f64,
    short: f64,
    full: f64,
    confirm: f64,
}

impl Took {
    fn all(self) -> f64 {
        self.first + self.short + self.full + self.confirm
    }
}

/// How one law ended.
#[derive(Debug, Clone)]
enum Ended {
    Proven,
    /// The values of a case's names that break it, where they are confirmed.
    Broken(Option<String>),
    Unknown(String),
}

struct Solved {
    parts: Parts,
    laws: Vec<Ended>,
    slowest: Took,
    wall: f64,
    processor: f64,
    cases: usize,
    /// Whether each law took more steps than a save's first check gets.
    long: Vec<bool>,
}

/// A declaration: the names it uses, its commands, and the digest of them.
struct Held {
    uses: Vec<String>,
    text: String,
    digest: [u8; 32],
}

/// The declarations of the project and of the standard library's folder, each made when a law first reaches it.
struct Declarations<'translation> {
    project: HashMap<String, &'translation crate::translate::Declaration>,
    library: &'translation Path,
    made: HashMap<String, Held>,
    absent: HashSet<String>,
}

impl<'translation> Declarations<'translation> {
    fn new(translations: &'translation [std::sync::Arc<Translation>], library: &'translation Path) -> Self {
        let project = translations
            .iter()
            .flat_map(|translation| &translation.declarations)
            .map(|held| (smt::plain(&held.key), held))
            .collect();

        Declarations { project, library, made: HashMap::new(), absent: HashSet::new() }
    }

    fn make(&mut self, key: &str) {
        if self.made.contains_key(key) || self.absent.contains(key) {
            return;
        }
        let found = match self.project.get(key) {
            Some(declaration) => {
                let (_, uses, text) = smt::declaration(declaration);
                Some((uses, text))
            }
            None => std::fs::read_to_string(self.library.join(format!("{key}.decl"))).ok().map(|held| {
                let (uses, text) = held.split_once('\n').unwrap_or((&held, ""));
                let uses = uses.split('\t').filter(|used| !used.is_empty()).map(|used| used.replace('|', "")).collect();
                (uses, text.to_owned())
            }),
        };
        let Some((mut uses, text)) = found else {
            self.absent.insert(key.to_owned());
            return;
        };
        uses.extend(barred(&text).into_iter().filter(|used| used != key));
        let digest = Sha256::digest(text.as_bytes()).into();
        self.made.insert(key.to_owned(), Held { uses, text, digest });
    }

    /// The names `uses` and `cases` reach, each declaration after those it uses, and the names no declaration has.
    fn reached(&mut self, uses: &[String], cases: &str) -> (Vec<String>, Vec<String>) {
        let mut used = uses.to_vec();
        used.extend(barred(cases));
        let mut seen: HashSet<String> = HashSet::new();
        let (mut order, mut missing) = (Vec::new(), Vec::new());
        let mut stack: Vec<(String, bool)> = used.into_iter().rev().map(|key| (key, false)).collect();
        while let Some((key, ready)) = stack.pop() {
            if ready {
                order.push(key);
                continue;
            }
            if !seen.insert(key.clone()) {
                continue;
            }
            self.make(&key);
            let Some(held) = self.made.get(&key) else {
                missing.push(key);
                continue;
            };
            let next: Vec<(String, bool)> = held.uses.iter().rev().map(|used| (used.clone(), false)).collect();
            stack.push((key, true));
            stack.extend(next);
        }

        (order, missing)
    }

    /// The digest of what a law's question is made of.
    fn digest(&mut self, question: &(Vec<String>, String)) -> String {
        let (order, missing) = self.reached(&question.0, &question.1);
        let mut hasher = Sha256::new();
        hasher.update(smt::prelude().as_bytes());
        for key in &order {
            hasher.update(self.made[key].digest);
        }
        for key in &missing {
            hasher.update(key.as_bytes());
        }
        hasher.update(question.1.as_bytes());

        hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// Some laws of one file, asked of one solver.
struct Job {
    file: usize,
    laws: Vec<usize>,
    questions: Vec<(Vec<String>, String)>,
    /// The declarations they reach, in order, and the names no declaration has.
    order: Vec<String>,
    missing: Vec<String>,
    cases: usize,
    /// The steps the first check of each law's cases gets.
    firsts: Vec<u32>,
}

/// The commands that ask the questions of a job: the prelude, each declaration they reach after those it uses, and
/// each law's cases.
fn assemble(declarations: &Declarations<'_>, job: &Job) -> Result<Vec<Term>, String> {
    let cases: String = job.questions.iter().map(|(_, text)| text.as_str()).collect();
    let mut commands = term::parse(smt::prelude())?;
    let mut declared = Vec::new();
    for key in &job.order {
        declared.extend(term::parse(&declarations.made[key].text)?);
    }
    let cases = term::parse(&cases)?;

    let mut defined: HashSet<&str> = HashSet::new();
    let mut named: HashSet<&str> = HashSet::new();
    for command in commands.iter().chain(&declared) {
        if let Some(name) = command.declares() {
            defined.insert(name);
        }
        if command.head() == Some("declare-datatype") {
            command.atoms(&mut defined);
        }
    }
    for command in declared.iter().chain(&cases) {
        command.atoms(&mut named);
    }
    let unknown: Vec<Term> = job
        .missing
        .iter()
        .filter(|key| !defined.contains(key.as_str()) && named.contains(key.as_str()))
        .map(|key| Term::list(vec![Term::atom("declare-sort"), Term::atom(key), Term::atom("0")]))
        .collect();

    let mut lambdas: HashSet<Term> = HashSet::new();
    commands.extend(unknown);
    for command in declared {
        let lambda = matches!(command.head(), Some("define-fun-rec" | "declare-fun"))
            && command.declares().is_some_and(|name| name.starts_with("t.lambda."));
        if !lambda || lambdas.insert(command.clone()) {
            commands.push(command);
        }
    }
    commands.extend(cases);

    Ok(commands)
}

/// Each name `text` writes between bars.
fn barred(text: &str) -> Vec<String> {
    text.split('|').skip(1).step_by(2).map(str::to_owned).collect()
}

/// Puts each claim in the place of its denial, so a law proven then is one the solver takes though it is false.
fn turn(commands: &mut [Term]) {
    for at in 0..commands.len() {
        if commands[at].head() != Some("check-sat") {
            continue;
        }
        for back in (0..at).rev() {
            if commands[back].head() == Some("push") {
                break;
            }
            let claim = match commands[back].items() {
                Some([assert, denial]) if assert.name() == Some("assert") => match denial.items() {
                    Some([not, claim]) if not.name() == Some("not") => claim.clone(),
                    _ => continue,
                },
                _ => continue,
            };
            commands[back] = Term::list(vec![Term::atom("assert"), claim]);
            break;
        }
    }
}

/// The commands of each case of `commands`, between its `push` and its `check-sat`.
fn cases_of(commands: &[Term]) -> Vec<&[Term]> {
    let mut opened = 0;
    let mut found = Vec::new();
    for (at, command) in commands.iter().enumerate() {
        match command.head() {
            Some("push") => opened = at,
            Some("check-sat") => found.push(&commands[opened + 1..at]),
            _ => {}
        }
    }

    found
}

/// The commands of `commands` but those of the scopes it closed again.
fn open_at(commands: &[Term]) -> Vec<&Term> {
    let mut kept = Vec::new();
    let mut opened = Vec::new();
    for command in commands {
        match command.head() {
            Some("push") => opened.push(kept.len()),
            Some("pop") => {
                kept.truncate(opened.pop().unwrap_or(0));
                continue;
            }
            Some("check-sat") => continue,
            _ => {}
        }
        kept.push(command);
    }

    kept
}

/// The steps of the first check on a first build, and of the last check.
const BUILD_STEPS: u32 = 600_000;
/// The steps of the first check on a save.
const SAVE_STEPS: u32 = 25_000;

/// Asks a job's laws, each with its cases, of one solver of `context`.
fn solve(declarations: &Declarations<'_>, job: &Job, shared: Option<&build::Context>) -> Result<Solved, String> {
    let (wall, started) = (Instant::now(), spent());
    let mut parts = Parts::default();
    let mut written = assemble(declarations, job)?;
    let counts: Vec<usize> = job.questions.iter().map(|(_, text)| text.matches("(check-sat)").count()).collect();
    if std::env::var_os("SHARP_Z3_TURNED").is_some() {
        turn(&mut written);
    }
    parts.assemble += spent() - started;

    let before = spent();
    let commands = term::unfold(written.clone());
    let definitions: Vec<Term> = written
        .iter()
        .filter(|command| matches!(command.head(), Some("define-fun" | "define-fun-rec")))
        .cloned()
        .collect();
    let written_cases = cases_of(&written);
    // A value found where a method is written out only a few calls deep is checked against the whole method.
    let shallow = commands.iter().any(|command| command.declares().is_some_and(|name| name.ends_with("!step")));
    parts.unfold += spent() - before;

    let before = spent();
    let mut own = shared.is_none().then(build::Context::new);
    let context = shared.or(own.as_ref()).ok_or("no context")?;
    let mut builder = build::Builder::new(context);
    // Few steps first; then the short lists, where a false law over lists shows; then as many steps as a proof takes.
    let save = u64::from(setting("SHARP_Z3_FIRST", SAVE_STEPS));
    let firsts: Vec<u32> = counts.iter().zip(&job.firsts).flat_map(|(count, first)| vec![*first; *count]).collect();
    let mut long = Vec::new();
    let short = setting("SHARP_Z3_SHORT", 2_000_000);
    let most = setting("SHARP_Z3_RLIMIT", BUILD_STEPS);
    parts.context += spent() - before;

    let mut answers: Vec<(build::Answer, Option<String>, Took)> = Vec::new();
    let mut opened = 0;
    let mut rounds = Took::default();
    let mut steps = Vec::new();
    let mut second = 0;
    for (at, command) in commands.iter().enumerate() {
        let before = spent();
        if command.head() == Some("push") {
            opened = at;
        }
        if command.head() == Some("check-sat") {
            let mut took = Took::default();
            let clock = spent();
            builder.limit(firsts.get(answers.len()).copied().unwrap_or(BUILD_STEPS));
            let counted = builder.steps();
            let mut answer = builder.check();
            let used = builder.steps() - counted;
            steps.push(used);
            long.push(used > save || matches!(answer, build::Answer::Unknown(_)));
            took.first = spent() - clock;
            if matches!(answer, build::Answer::Unknown(_)) {
                let case = &commands[opened + 1..at];
                let clock = spent();
                second += 1;
                builder.limit(short);
                for length in [1, 2, 3] {
                    if let build::Answer::Broken(values) = builder.check_within(case, length)? {
                        answer = build::Answer::Broken(values);
                        break;
                    }
                }
                took.short = spent() - clock;
                if matches!(answer, build::Answer::Unknown(_)) {
                    let clock = spent();
                    // A solver that has seen the short lists counts other steps, so the last round asks a new one.
                    drop(builder);
                    if shared.is_none() {
                        own = Some(build::Context::new());
                    }
                    builder = build::Builder::new(shared.or(own.as_ref()).ok_or("no context")?);
                    for command in open_at(&commands[..at]) {
                        builder.command(command)?;
                    }
                    builder.limit(most);
                    answer = builder.check();
                    took.full = spent() - clock;
                }
            }
            parts.solve += spent() - before;
            let mut shown = None;
            if let build::Answer::Broken(values) = &answer {
                let before = spent();
                let confirmed = match written_cases.get(answers.len()) {
                    Some(case) if shallow && !values.is_empty() => {
                        builder.limit(short);
                        builder.confirm(&definitions, case)?
                    }
                    _ => true,
                };
                shown = confirmed.then(|| values.clone());
                took.confirm = spent() - before;
                parts.confirm += spent() - before;
            }
            rounds.first += took.first;
            rounds.short += took.short;
            rounds.full += took.full;
            rounds.confirm += took.confirm;
            answers.push((answer, shown, took));
        } else {
            builder.command(command)?;
            parts.build += spent() - before;
        }
    }

    let mut slowest = Took::default();
    for (_, _, took) in &answers {
        if took.all() > slowest.all() {
            slowest = *took;
        }
    }
    let mut next = answers.into_iter();
    let ended: Vec<Ended> = counts
        .iter()
        .map(|count| {
            if *count == 0 {
                return Ended::Unknown("no case to ask".to_owned());
            }
            let mut ended = Ended::Proven;
            for (answer, shown, _) in next.by_ref().take(*count) {
                ended = match (ended, answer) {
                    (ended, build::Answer::Proven) => ended,
                    (Ended::Broken(Some(values)), _) => Ended::Broken(Some(values)),
                    (_, build::Answer::Broken(_)) => Ended::Broken(shown),
                    (ended @ Ended::Broken(_), _) => ended,
                    (_, build::Answer::Unknown(why)) => Ended::Unknown(why),
                };
            }
            ended
        })
        .collect();
    let mut took_long = long.into_iter();
    let long = counts.iter().map(|count| took_long.by_ref().take(*count).fold(false, |any, one| any | one)).collect();

    let before = spent();
    drop(builder);
    drop(own);
    term::forget();
    parts.context += spent() - before;

    let cases = counts.iter().sum();
    if std::env::var_os("SHARP_Z3_JOBS").is_some() {
        let broken = ended.iter().filter(|ended| matches!(ended, Ended::Broken(_))).count();
        let proven = ended.iter().filter(|ended| matches!(ended, Ended::Proven)).count();
        eprintln!(
            "Z3 job processor {:.4} first {:.4} short {:.4} full {:.4} confirm {:.4} second {second} proven {proven} \
             broken {broken} steps {}",
            spent() - started,
            rounds.first,
            rounds.short,
            rounds.full,
            rounds.confirm,
            steps.iter().map(ToString::to_string).collect::<Vec<_>>().join(","),
        );
    }

    Ok(Solved {
        parts,
        long,
        laws: ended,
        slowest,
        wall: wall.elapsed().as_secs_f64(),
        processor: spent() - started,
        cases,
    })
}

/// Proves each law of `asked`, and returns the issue of each one that is not proven. A law whose question is the one
/// `record` holds as proven is not asked again, unless its proof calls a law that changed.
pub(crate) fn check<'translation>(
    translations: &'translation [std::sync::Arc<Translation>],
    asked: &[(&'translation Translation, Vec<&'translation Law>)],
    library: &'translation Path,
    record: &Path,
    threads: usize,
) -> io::Result<Vec<(&'translation Translation, Issue)>> {
    let wall = Instant::now();
    let process = processor();
    let mut declarations = Declarations::new(translations, library);

    // Each proven law's question, and whether its proof took more steps than a save's first check gets.
    let held: BTreeMap<String, (String, bool)> =
        std::fs::read(record).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let mut keys = Vec::new();
    let mut changed: HashSet<&str> = HashSet::new();
    for (_, laws) in asked {
        for law in laws {
            let question = smt::questions(law);
            let digest = declarations.digest(&question);
            if held.get(&law.statement).map(|(asked, _)| asked) != Some(&digest) {
                changed.insert(&law.statement);
            }
            keys.push((digest, question));
        }
    }
    let keying = wall.elapsed().as_secs_f64();
    // A first build finds no record, and nearly all its laws are true, so each starts with the long first check.
    let save = setting("SHARP_Z3_FIRST", SAVE_STEPS);
    let started = |statement: &str| match held.get(statement) {
        Some((_, false)) => save,
        None if !held.is_empty() => save,
        _ => BUILD_STEPS,
    };

    let most = setting("SHARP_Z3_CHUNK", 16) as usize;
    let mut proofs = BTreeMap::new();
    let mut jobs: Vec<Job> = Vec::new();
    let mut keys = keys.into_iter();
    let mut digests = HashMap::new();
    for (file, (_, laws)) in asked.iter().enumerate() {
        let mut job: Option<Job> = None;
        for (index, law) in laws.iter().enumerate() {
            let Some((digest, question)) = keys.next() else {
                break;
            };
            let calls = law.proof.laws.iter().any(|(called, ..)| changed.contains(called.as_str()));
            if !changed.contains(law.statement.as_str()) && !calls {
                let long = held.get(&law.statement).is_some_and(|(_, long)| *long);
                proofs.insert(law.statement.clone(), (digest, long));
                continue;
            }
            digests.insert(law.statement.clone(), digest);
            let cases = law.proof.closes.len();
            if job.as_ref().is_some_and(|job| job.cases + cases > most) {
                jobs.extend(job.take());
            }
            let job = job.get_or_insert_with(|| Job {
                file,
                laws: Vec::new(),
                questions: Vec::new(),
                order: Vec::new(),
                missing: Vec::new(),
                cases: 0,
                firsts: Vec::new(),
            });
            job.laws.push(index);
            job.questions.push(question);
            job.cases += cases;
            job.firsts.push(started(&law.statement));
        }
        jobs.extend(job);
    }
    for job in &mut jobs {
        let uses: Vec<String> = job.questions.iter().flat_map(|(uses, _)| uses.iter().cloned()).collect();
        let cases: String = job.questions.iter().map(|(_, text)| text.as_str()).collect();
        (job.order, job.missing) = declarations.reached(&uses, &cases);
    }
    // The job with the most cases starts first, so none is left to run alone at the end.
    jobs.sort_by_key(|job| std::cmp::Reverse(job.cases));
    let asking = jobs.iter().map(|job| job.laws.len()).sum::<usize>();
    let serial = wall.elapsed().as_secs_f64();

    let next = AtomicUsize::new(0);
    let solved = Mutex::new(Vec::new());
    let solving = Instant::now();
    let declarations = &declarations;
    let shared = setting("SHARP_Z3_SHARED", 0) == 1;
    let workers = threads.max(1).min(jobs.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let context = shared.then(build::Context::new);
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = solve(declarations, job, context.as_ref());
                    let ended = solving.elapsed().as_secs_f64();
                    if let Ok(mut solved) = solved.lock() {
                        solved.push((job, ended, outcome));
                    }
                }
            });
        }
    });
    let solving = solving.elapsed().as_secs_f64();

    let mut solved = solved.into_inner().unwrap_or_default();
    solved.sort_by_key(|(job, ..)| (job.file, job.laws.first().copied()));
    let mut total = Parts::default();
    let (mut proven, mut broken, mut unknown, mut failed) = (0, 0, 0, 0);
    let (mut shown, mut bare, mut unshown) = (0, 0, 0);
    let (mut slowest, mut longest, mut work, mut last) = (Took::default(), (0.0_f64, 0.0_f64, 0), 0.0, 0.0_f64);
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut issues = Vec::new();
    for (job, ended, outcome) in solved {
        let (translation, laws) = &asked[job.file];
        last = last.max(ended);
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(why) => {
                failed += job.laws.len();
                *reasons.entry(why.chars().take(90).collect()).or_default() += 1;
                for &law in &job.laws {
                    issues.push((*translation, unproven(laws[law], &why)));
                }
                continue;
            }
        };
        total.assemble += outcome.parts.assemble;
        total.unfold += outcome.parts.unfold;
        total.context += outcome.parts.context;
        total.build += outcome.parts.build;
        total.solve += outcome.parts.solve;
        total.confirm += outcome.parts.confirm;
        work += outcome.wall;
        if outcome.wall > longest.0 {
            longest = (outcome.wall, outcome.processor, outcome.cases);
        }
        if outcome.slowest.all() > slowest.all() {
            slowest = outcome.slowest;
        }
        for ((&law, ended), long) in job.laws.iter().zip(outcome.laws).zip(outcome.long) {
            let law = laws[law];
            match ended {
                Ended::Proven => {
                    proven += 1;
                    if let Some(digest) = digests.remove(&law.statement) {
                        proofs.insert(law.statement.clone(), (digest, long));
                    }
                }
                Ended::Broken(values) => {
                    broken += 1;
                    let why = match values {
                        Some(values) if values.is_empty() => {
                            bare += 1;
                            "it takes no value".to_owned()
                        }
                        Some(values) => {
                            shown += 1;
                            format!("fails for: {values}")
                        }
                        None => {
                            unshown += 1;
                            "no value of it is confirmed".to_owned()
                        }
                    };
                    issues.push((*translation, unproven(law, &why)));
                }
                Ended::Unknown(why) => {
                    unknown += 1;
                    eprintln!("Z3 open: {why}");
                    issues.push((*translation, unproven(law, &why)));
                }
            }
        }
    }
    std::fs::write(record, serde_json::to_vec(&proofs).map_err(io::Error::other)?)?;

    for (why, count) in reasons {
        eprintln!("Z3 failed {count} jobs: {why}");
    }
    eprintln!(
        "Z3 laws: proven {proven}, broken {broken}, open {unknown}, failed {failed} | asked {asking} laws in {} jobs of \
         {} files | wall {:.3} s (keys {keying:.3}, before solving {serial:.3}, solving {solving:.3}) | processor {:.3} s",
        jobs.len(),
        asked.len(),
        wall.elapsed().as_secs_f64(),
        processor() - process,
    );
    eprintln!(
        "Z3 threads {workers}: jobs' seconds in all {work:.3}, the last ended at {last:.3}, the longest job {:.3} s wall \
         and {:.3} s processor for {} cases",
        longest.0, longest.1, longest.2,
    );
    eprintln!(
        "Z3 solver threads' processor seconds: assemble {:.3}, unfold {:.3}, build {:.3}, check {:.3}, confirm {:.3}, \
         context {:.3}",
        total.assemble, total.unfold, total.build, total.solve, total.confirm, total.context,
    );
    eprintln!(
        "Z3 values: shown {shown}, none to show {bare}, not confirmed {unshown} | slowest case {:.3} s (first {:.3}, short \
         lists {:.3}, full {:.3}, confirm {:.3})",
        slowest.all(),
        slowest.first,
        slowest.short,
        slowest.full,
        slowest.confirm,
    );

    Ok(issues)
}

fn unproven(law: &Law, why: &str) -> Issue {
    Issue::error(format!("law {} is not proven", law.name))
        .with_code(IssueCode::LawUnproven.as_str())
        .with_annotation(Annotation::primary(law.span))
        .with_note(why.to_owned())
}

/// The processor seconds this process spent, on every thread.
fn processor() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock writes one `timespec`.
    unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &raw mut time) };

    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}
