//! Asks the solver whether any values break each law, spec section 28: the laws of a compile in jobs of a few, each job
//! on one of the compile's threads, and gives each law's issues.

#![allow(unsafe_code)]

mod ask;
mod build;
mod shown;
mod small;
mod term;

use mago_hash::HashMap;
use mago_hash::HashMapExt as _;
use mago_hash::HashSet;
use mago_hash::HashSetExt as _;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Instant;

use mago_reporting::Issue;
use serde::Deserialize;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

use crate::check::Laws;
use crate::issues;
use crate::program::write_by_rename;
use crate::smt;
use crate::translate::Law;
use crate::translate::TestClaim;
use crate::translate::Translation;
use ask::Empty;
use ask::Ended;
use ask::Failing;
use ask::Solved;
use term::Term;

/// [`PROOFS`](crate::check::PROOFS): how each law ended, by its statement, with the digest of what its question is made
/// of. A law whose digest holds is never asked again, whichever build of Mago with these sources asked it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Record {
    laws: BTreeMap<String, Recorded>,
    /// The bytes [`Record::read`] found, or none when no file was there.
    #[serde(skip)]
    found: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Recorded {
    question: String,
    outcome: Outcome,
}

/// How a law ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Outcome {
    Proven,
    /// Each case of it that is not proven, and for a machine's invariant the moves that break it.
    Open {
        cases: Vec<Failing>,
        trace: Option<String>,
    },
}

impl Record {
    /// The record at `path`, or an empty one when none is there or it does not decode.
    pub(crate) fn read(path: &Path) -> Self {
        let found = fs::read(path).ok();
        let laws = found
            .as_deref()
            .and_then(|bytes| serde_json::from_slice::<Record>(bytes).ok())
            .map(|record| record.laws)
            .unwrap_or_default();

        Record { laws, found }
    }

    /// Writes the record to `path`, unless its bytes are the ones [`Record::read`] found there.
    pub(crate) fn write(self, path: &Path) -> io::Result<()> {
        let bytes = serde_json::to_vec(&self).map_err(io::Error::other)?;
        if self.found.is_none_or(|found| found != bytes) {
            write_by_rename(path, &bytes)?;
        }

        Ok(())
    }

    /// How the law `statement` ended, when its question is still the one of this digest.
    fn held(&self, statement: &str, question: &str) -> Option<&Outcome> {
        self.laws.get(statement).filter(|recorded| recorded.question == question).map(|recorded| &recorded.outcome)
    }
}

/// A declaration: the names it uses, its commands, and the digest of them.
struct Held {
    uses: Vec<String>,
    text: String,
    digest: [u8; 32],
}

/// The declarations of the translations, each written for the solver when a law first reaches it.
struct Declarations<'translation> {
    translated: HashMap<String, &'translation crate::translate::Declaration>,
    made: HashMap<String, Held>,
    absent: HashSet<String>,
    empty: Empty,
}

impl<'translation> Declarations<'translation> {
    fn new(translations: &'translation [std::sync::Arc<Translation>]) -> Self {
        let translated = translations
            .iter()
            .flat_map(|translation| &translation.declarations)
            .map(|held| (smt::plain(&held.key), held))
            .collect();

        Declarations { translated, made: HashMap::new(), absent: HashSet::new(), empty: Empty::default() }
    }

    fn make(&mut self, key: &str) {
        if self.made.contains_key(key) || self.absent.contains(key) {
            return;
        }
        let Some(declaration) = self.translated.get(key) else {
            self.absent.insert(key.to_owned());
            return;
        };
        let (_, mut uses, text) = smt::declaration(declaration);
        uses.extend(barred(&text).into_iter().filter(|used| used != key));
        let digest = Sha256::digest(text.as_bytes()).into();
        self.made.insert(key.to_owned(), Held { uses, text, digest });
    }

    /// The names `uses` and `cases` reach, each declaration after those it uses, and the names no declaration has.
    fn reached(&mut self, uses: &[String], cases: &str) -> (Vec<String>, Vec<String>) {
        in_order(uses, cases, |key| {
            self.make(key);
            self.uses(key)
        })
    }

    /// What [`Declarations::reached`] gives, of names it was asked for before.
    fn reached_again(&self, uses: &[String], cases: &str) -> (Vec<String>, Vec<String>) {
        in_order(uses, cases, |key| self.uses(key))
    }

    /// The names the declaration of `key` uses, and none where there is no such declaration.
    fn uses(&self, key: &str) -> Option<Vec<String>> {
        self.made.get(key).map(|held| held.uses.clone())
    }

    /// Whether the question calls a method that calls itself, directly or through another.
    fn recurses(&mut self, question: &(Vec<String>, String)) -> bool {
        let (order, _) = self.reached(&question.0, &question.1);
        let listed = ["Sharp.join", "max.over", "min.over"];
        let calls_back = |key: &String| {
            let mut seen: HashSet<&str> = HashSet::new();
            let mut pending: Vec<&str> = self.made[key].uses.iter().map(String::as_str).collect();
            while let Some(used) = pending.pop() {
                if used == key {
                    return true;
                }
                if seen.insert(used) {
                    // Only a method calls: a type names its members, which is no call.
                    let method = self.made.get(used).filter(|held| held.text.starts_with("(define-fun"));
                    pending.extend(method.into_iter().flat_map(|held| &held.uses).map(String::as_str));
                }
            }
            false
        };

        order.iter().any(|key| {
            let text = &self.made[key].text;
            text.starts_with("(define-fun-rec")
                || listed.iter().any(|name| text.contains(name))
                || (text.starts_with("(define-fun ") && calls_back(key))
        }) || listed.iter().any(|name| question.1.contains(name))
    }

    /// The digest of what a law's question is made of.
    fn digest(&mut self, question: &(Vec<String>, String)) -> String {
        let (order, missing) = self.reached(&question.0, &question.1);
        let mut hasher = Sha256::new();
        hasher.update(env!("SHARP_LAWS_SOURCES").as_bytes());
        for key in &order {
            hasher.update(self.made[key].digest);
        }
        for key in &missing {
            hasher.update(key.as_bytes());
        }
        hasher.update(question.1.as_bytes());

        hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat()
    }
}

/// The names `uses` and `cases` reach, each after the names `read_by` gives of it, and the names it gives none of.
fn in_order(
    uses: &[String],
    cases: &str,
    mut read_by: impl FnMut(&str) -> Option<Vec<String>>,
) -> (Vec<String>, Vec<String>) {
    let mut first = uses.to_vec();
    first.extend(barred(cases));
    let mut seen: HashSet<String> = HashSet::new();
    let (mut order, mut missing) = (Vec::new(), Vec::new());
    let mut stack: Vec<(String, bool)> = first.into_iter().rev().map(|key| (key, false)).collect();
    while let Some((key, ready)) = stack.pop() {
        if ready {
            order.push(key);
            continue;
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some(next) = read_by(&key) else {
            missing.push(key);
            continue;
        };
        stack.push((key, true));
        stack.extend(next.into_iter().rev().map(|used| (used, false)));
    }

    (order, missing)
}

/// Some laws of one file, asked of one solver.
struct Job<'asked> {
    laws: Vec<Asking<'asked>>,
    /// The declarations they reach, in order, and the names no declaration has.
    order: Vec<String>,
    missing: Vec<String>,
    cases: usize,
    /// Whether its one law calls a method that calls itself, which takes the solver longest.
    recurses: bool,
    /// Whether a refusal of a question proves a law, so its facts are checked too. A trace's question only looks for a
    /// run, and is refused where no run of its length exists.
    proofs: bool,
}

/// One law of a [`Job`].
#[derive(Clone)]
struct Asking<'asked> {
    law: &'asked Law,
    /// The digest of what its question is made of.
    digest: String,
    /// Its questions, each in a scope of its own.
    question: String,
    /// For a law asked whole, the questions of its cases, asked where the whole is not proven.
    split: Option<String>,
}

/// The constructors and fields a data type's declaration makes. The sorts of its fields are names it only uses.
fn made_by<'command>(datatype: &'command Term, made: &mut HashSet<&'command str>) {
    for constructor in datatype.items().and_then(|items| items.get(2)?.items()).into_iter().flatten() {
        let Some([name, rows @ ..]) = constructor.items() else {
            made.extend(constructor.name());
            continue;
        };
        made.extend(name.name());
        made.extend(rows.iter().filter_map(|row| row.items()?.first()?.name()));
    }
}

/// The commands that ask the questions of a job: the prelude, each declaration they reach after those it uses, and
/// each law's cases.
fn assemble(declarations: &Declarations<'_>, job: &Job<'_>) -> Result<Vec<Term>, String> {
    let cases: String = job.laws.iter().map(|asking| asking.question.as_str()).collect();
    let mut commands = term::parse(smt::prelude())?;
    let mut declared = Vec::new();
    for key in &job.order {
        declared.extend(term::parse(&declarations.made[key].text)?);
    }
    let cases = term::parse(&cases)?;
    let declared = types_first(tied(declared));

    let mut defined: HashSet<&str> = HashSet::new();
    let mut named: HashSet<&str> = HashSet::new();
    for command in commands.iter().chain(&declared) {
        if let Some(name) = command.declares() {
            defined.insert(name);
        }
        if command.head() == Some("declare-datatype") {
            made_by(command, &mut defined);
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
    // A check no file states holds only the ranges of values the question never reads, so it says nothing.
    let mut unstated = Vec::new();
    for key in job.missing.iter().filter(|key| named.contains(key.as_str()) && !defined.contains(key.as_str())) {
        if let Some(class) = key.strip_suffix(".$valid") {
            unstated.extend(term::parse(&format!("(define-fun {key} ((value {class})) Bool true)"))?);
        }
    }
    let mut lambdas: HashSet<Term> = HashSet::new();
    commands.extend(unknown);
    commands.extend(unstated);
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

/// `declared` with each cycle of methods that call each other as Z3 takes one: every method of it declared first, then
/// each defined, where the last of them stood.
fn tied(declared: Vec<Term>) -> Vec<Term> {
    let methods: HashMap<&str, usize> = declared
        .iter()
        .enumerate()
        .filter(|(_, command)| matches!(command.head(), Some("define-fun" | "define-fun-rec")))
        .filter_map(|(at, command)| Some((command.declares()?, at)))
        .collect();
    let calls: HashMap<usize, Vec<usize>> = methods
        .values()
        .map(|&at| {
            let mut named = HashSet::new();
            declared[at].atoms(&mut named);
            (at, named.iter().filter_map(|name| methods.get(name)).copied().filter(|&called| called != at).collect())
        })
        .collect();
    let reaches = |from: usize, to: usize| {
        let (mut seen, mut stack) = (HashSet::new(), calls[&from].clone());
        while let Some(next) = stack.pop() {
            if next == to {
                return true;
            }
            if seen.insert(next) {
                stack.extend(&calls[&next]);
            }
        }
        false
    };
    let mut at: Vec<usize> = methods.values().copied().collect();
    at.sort_unstable();
    let mut cycles: Vec<Vec<usize>> = Vec::new();
    for &method in &at {
        if cycles.iter().any(|cycle| cycle.contains(&method)) {
            continue;
        }
        let cycle: Vec<usize> = at
            .iter()
            .copied()
            .filter(|&other| other != method && reaches(method, other) && reaches(other, method))
            .collect();
        if !cycle.is_empty() {
            cycles.push(std::iter::once(method).chain(cycle).collect());
        }
    }
    if cycles.is_empty() {
        return declared;
    }

    let held: HashSet<usize> = cycles.iter().flatten().copied().collect();
    let mut tied = Vec::with_capacity(declared.len() + held.len());
    for (at, command) in declared.iter().enumerate() {
        if let Some(cycle) = cycles.iter().find(|cycle| cycle.iter().max() == Some(&at)) {
            let items = cycle.iter().filter_map(|&method| declared[method].items());
            for items in items.clone() {
                let mut declare = items[1..4].to_vec();
                declare.insert(0, Term::atom("declare-fun-rec"));
                tied.push(Term::list(declare));
            }
            for items in items {
                let mut define = items.to_vec();
                define[0] = Term::atom("define-fun-rec");
                tied.push(Term::list(define));
            }
        }
        if !held.contains(&at) {
            tied.push(command.clone());
        }
    }

    tied
}

/// `declared` with its types first, each after the types its declaration names, since a type and the sealed family it
/// is in use each other, and only one of the two declarations names the other.
fn types_first(declared: Vec<Term>) -> Vec<Term> {
    let is_type = |command: &Term| matches!(command.head(), Some("declare-sort" | "define-sort" | "declare-datatype"));
    let (mut pending, rest): (Vec<Term>, Vec<Term>) = declared.into_iter().partition(is_type);
    let mut ordered = Vec::with_capacity(pending.len() + rest.len());
    while !pending.is_empty() {
        let waiting: HashSet<&str> = pending.iter().filter_map(Term::declares).collect();
        let ready = pending.iter().position(|command| {
            let mut named = HashSet::new();
            command.atoms(&mut named);
            named.iter().all(|name| Some(*name) == command.declares() || !waiting.contains(name))
        });
        ordered.push(pending.remove(ready.unwrap_or(0)));
    }
    ordered.extend(rest);

    ordered
}

/// Each name `text` writes between bars.
fn barred(text: &str) -> Vec<String> {
    text.split('|').skip(1).step_by(2).map(str::to_owned).collect()
}

/// The shortest run of entry points and moves that breaks the invariant `law`, as its error writes it:
/// `` `open() → Draft`, `pay(cents: 0) → Paid(cents: 0)` ``. None for another law, and where no short run breaks it.
fn broken_by(declarations: &Declarations<'_>, trace: &Job<'_>, law: &Law) -> Result<Option<String>, String> {
    let solved = solve(declarations, trace)?;
    let values = solved.into_iter().flat_map(|solved| solved.failing).find_map(|failing| match failing.ended {
        Ended::Broken(values) => values,
        Ended::Unknown(_) => None,
    });
    let Some(values) = values else {
        return Ok(None);
    };
    // Each constant by its name after `trace!`, the values holding commas of their own.
    let values = values.strip_prefix("trace!").unwrap_or(&values);
    let values: HashMap<&str, &str> = values.split(", trace!").filter_map(|value| value.split_once(" = ")).collect();
    let value = |name: String| values.get(name.as_str()).copied();
    let mut taken = Vec::new();
    for at in 1.. {
        let Some(state) = value(format!("state{at}")) else {
            break;
        };
        let picked = value(format!("pick{at}")).and_then(|step| step.parse::<usize>().ok());
        let Some((method, parameters)) = picked.and_then(|step| law.proof.steps.get(step)) else {
            return Ok(None);
        };
        let step = picked.unwrap_or_default();
        let arguments: Vec<String> = parameters
            .iter()
            .filter_map(|name| Some(format!("{name}: {}", value(format!("{at}!{step}!{name}"))?)))
            .collect();
        taken.push(format!("`{method}({}) → {state}`", arguments.join(", ")));
    }

    Ok((!taken.is_empty()).then(|| taken.join(", ")))
}

/// How many cases the laws of one job have at most.
const JOB_CASES: usize = 16;

/// Asks a job's laws, each with its cases, of one solver, and gives how each ended.
fn solve(declarations: &Declarations<'_>, job: &Job<'_>) -> Result<Vec<Solved>, String> {
    let written = assemble(declarations, job)?;
    let counts: Vec<usize> = job.laws.iter().map(|asking| asking.question.matches("(check-sat)").count()).collect();
    let mut solved = ask::ask(&written, &counts, job.proofs, &declarations.empty)?;

    // A law not proven whole is asked case by case, which names each case that fails.
    let again: Vec<usize> =
        (0..solved.len()).filter(|&at| job.laws[at].split.is_some() && !solved[at].is_proven()).collect();
    if !again.is_empty() {
        let split = |at: usize| {
            let asking = &job.laws[at];
            Some(Asking { question: asking.split.clone()?, split: None, ..asking.clone() })
        };
        let cases = Job {
            laws: again.iter().filter_map(|&at| split(at)).collect(),
            order: job.order.clone(),
            missing: job.missing.clone(),
            cases: job.cases,
            recurses: job.recurses,
            proofs: job.proofs,
        };
        for (at, mut ended) in again.into_iter().zip(solve(declarations, &cases)?) {
            ended.steps += solved[at].steps;
            solved[at] = ended;
        }
    }

    Ok(solved)
}

/// What the solver found of the laws it was asked.
pub(crate) struct Found<'asked> {
    /// The issue of each written law that is not proven.
    pub(crate) issues: Vec<(&'asked Translation, Issue)>,
    /// The claim of each test's law that is proven.
    pub(crate) tests: Vec<&'asked TestClaim>,
    /// Whether the record keeps how every law ended: no question of one was refused.
    pub(crate) kept: bool,
}

/// How each law of `asked` ends, in their order: as `record` holds it where its question is as it was, and else as the
/// solver answers on `threads` threads, which `record` then holds. `unproven` holds each law refused before any question.
/// A law that calls one that is not proven, itself or through another, is not proven either.
pub(crate) fn check<'asked>(
    translations: &'asked [std::sync::Arc<Translation>],
    asked: &[(&'asked Translation, Vec<&'asked Law>)],
    laws: &Laws<'asked>,
    mut unproven: HashSetOf<'asked>,
    record: &mut Record,
    threads: usize,
) -> Found<'asked> {
    let began = Instant::now();
    let mut declarations = Declarations::new(translations);
    let mut kept: BTreeMap<String, Recorded> = BTreeMap::new();
    let mut jobs: Vec<Job<'_>> = Vec::new();
    for (_, laws) in asked {
        let mut open: Option<Job<'_>> = None;
        for law in laws {
            let question = smt::questions(law);
            let digest = declarations.digest(&question);
            if let Some(outcome) = record.held(&law.statement, &digest) {
                kept.insert(law.statement.clone(), Recorded { question: digest, outcome: outcome.clone() });
                continue;
            }
            // A job unfolds each recursive method its laws call on a value they do not know, which changes how a law
            // that calls one with literals is proved, so such a law has a solver of its own.
            let alone = declarations.recurses(&question);
            let (_, cases) = question;
            let whole = law.proof.whole.as_ref().map(|whole| smt::asked(std::slice::from_ref(whole)));
            let count = if whole.is_some() { 1 } else { law.proof.closes.len() };
            if open.as_ref().is_some_and(|job| alone || job.cases + count > JOB_CASES) {
                jobs.extend(open.take());
            }
            let job = open.get_or_insert_with(|| Job {
                laws: Vec::new(),
                order: Vec::new(),
                missing: Vec::new(),
                cases: 0,
                recurses: alone,
                proofs: true,
            });
            let split = whole.is_some().then(|| cases.clone());
            job.laws.push(Asking { law, digest, question: whole.unwrap_or(cases), split });
            job.cases += count;
            if alone {
                jobs.extend(open.take());
            }
        }
        jobs.extend(open);
    }
    for job in &mut jobs {
        let uses: Vec<String> = job.laws.iter().flat_map(|asking| smt::used(asking.law)).collect();
        let cases = job.laws.iter().flat_map(|asking| std::iter::once(&asking.question).chain(&asking.split));
        let cases: String = cases.map(String::as_str).collect();
        (job.order, job.missing) = declarations.reached(&uses, &cases);
    }
    let asking: usize = jobs.iter().map(|job| job.laws.len()).sum();
    tracing::debug!("{} laws keep the outcome of their proof, and {asking} laws are proved.", kept.len());
    let traces: HashMap<&str, Job<'_>> = jobs
        .iter()
        .flat_map(|job| &job.laws)
        .filter(|asking| !asking.law.proof.traces.is_empty())
        .map(|asking| {
            let (uses, question) = smt::traces(asking.law);
            let (order, missing) = declarations.reached(&uses, &question);
            let cases = asking.law.proof.traces.len();
            let laws = vec![Asking { question, split: None, ..asking.clone() }];

            (asking.law.statement.as_str(), Job { laws, order, missing, cases, recurses: false, proofs: false })
        })
        .collect();
    // The job that takes longest starts first, so none is left to run alone at the end.
    jobs.sort_by_key(|job| std::cmp::Reverse((job.recurses, job.cases)));

    let mut refused: HashMap<&str, String> = HashMap::new();
    for (job, outcomes) in outcomes(&declarations, &jobs, &traces, threads) {
        for (asking, outcome) in job.laws.iter().zip(outcomes) {
            match outcome {
                Ok(outcome) => {
                    let recorded = Recorded { question: asking.digest.clone(), outcome };
                    kept.insert(asking.law.statement.clone(), recorded);
                }
                Err(why) => {
                    refused.insert(asking.law.statement.as_str(), why);
                }
            }
        }
    }
    tracing::debug!("The solver ended {asking} laws in {:.3} s.", began.elapsed().as_secs_f64());

    let (mut issues, mut tests) = (Vec::new(), Vec::new());
    let all = || asked.iter().flat_map(|(translation, laws)| laws.iter().map(move |law| (*translation, *law)));
    let outcome = |law: &Law| kept.get(&law.statement).map(|recorded| &recorded.outcome);
    unproven
        .extend(all().filter(|(_, law)| outcome(law) != Some(&Outcome::Proven)).map(|(_, law)| law.statement.as_str()));
    for (translation, law) in all() {
        let called = laws.unproven_call(law, &unproven);
        // A test's law that is not proven says nothing: its test runs.
        if let Some(claim) = &law.test {
            if called.is_none() && outcome(law) == Some(&Outcome::Proven) {
                tests.push(claim);
            }
            continue;
        }
        match outcome(law) {
            Some(Outcome::Proven) => {
                issues.extend(called.map(|called| (translation, issues::through(law, called))));
            }
            Some(Outcome::Open { cases, trace }) => {
                issues.extend(open_cases(law, cases, trace.as_deref()).into_iter().map(|issue| (translation, issue)));
            }
            None => {
                let why = refused.get(law.statement.as_str()).map_or("its job ended early", String::as_str);
                issues.push((translation, issues::refused_question(law, why)));
            }
        }
    }
    record.laws = kept;

    Found { issues, tests, kept: refused.is_empty() }
}

/// The names of laws.
type HashSetOf<'laws> = mago_hash::HashSet<&'laws str>;

/// How each law of each of `jobs` ended, asked on `threads` threads, or why the solver refused a question of it.
fn outcomes<'job, 'asked>(
    declarations: &Declarations<'_>,
    jobs: &'job [Job<'asked>],
    traces: &HashMap<&str, Job<'asked>>,
    threads: usize,
) -> Vec<(&'job Job<'asked>, Vec<Result<Outcome, String>>)> {
    let next = AtomicUsize::new(0);
    let ended = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1).min(jobs.len()) {
            scope.spawn(|| {
                while let Some(job) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcomes = outcomes_of(declarations, job, traces);
                    ended.lock().unwrap_or_else(PoisonError::into_inner).push((job, outcomes));
                }
            });
        }
    });

    ended.into_inner().unwrap_or_else(PoisonError::into_inner)
}

/// How each law of `job` ended. Where the solver refuses a question of the job, each of its laws is asked alone, so only
/// the one it refuses is not proven for it.
fn outcomes_of<'asked>(
    declarations: &Declarations<'_>,
    job: &Job<'asked>,
    traces: &HashMap<&str, Job<'asked>>,
) -> Vec<Result<Outcome, String>> {
    let solved = match solve(declarations, job) {
        Ok(solved) => solved,
        Err(why) if job.laws.len() == 1 => return vec![Err(why)],
        Err(_) => return job.laws.iter().flat_map(|asking| alone(declarations, job, asking, traces)).collect(),
    };

    job.laws
        .iter()
        .zip(solved)
        .map(|(asking, solved)| {
            let statement = asking.law.statement.as_str();
            let proven = solved.is_proven();
            tracing::debug!(
                "The law {} ended {} after {} steps and {:.4} s of the solver's time, with {} cases.",
                smt::plain(statement),
                if proven { "proved" } else { "unproven" },
                solved.steps,
                solved.seconds,
                solved.cases,
            );
            if proven {
                return Ok(Outcome::Proven);
            }
            let trace = traces.get(statement).map(|trace| broken_by(declarations, trace, asking.law)).transpose()?;

            Ok(Outcome::Open { cases: solved.failing, trace: trace.flatten() })
        })
        .collect()
}

/// How the law `asking` asks for ended, one of `job`, asked with no other law of it.
fn alone<'asked>(
    declarations: &Declarations<'_>,
    job: &Job<'asked>,
    asking: &Asking<'asked>,
    traces: &HashMap<&str, Job<'asked>>,
) -> Vec<Result<Outcome, String>> {
    let questions: String = std::iter::once(&asking.question).chain(&asking.split).map(String::as_str).collect();
    let (order, missing) = declarations.reached_again(&smt::used(asking.law), &questions);
    let alone = Job {
        laws: vec![asking.clone()],
        order,
        missing,
        cases: job.cases,
        recurses: job.recurses,
        proofs: job.proofs,
    };

    outcomes_of(declarations, &alone, traces)
}

/// The issues of `law`, whose `cases` are not proven: the moves `trace` that break a machine's invariant, or each case
/// with what is still to show and the values that break it.
fn open_cases(law: &Law, cases: &[Failing], trace: Option<&str>) -> Vec<Issue> {
    if let Some(trace) = trace {
        return vec![issues::broken_invariant(law, trace)];
    }
    if cases.is_empty() {
        return vec![issues::refused_question(law, "it has no case to ask")];
    }

    let is_call = |place: usize| law.proof.asked_calls.iter().any(|(case, _)| *case == place);
    let failed: HashSet<usize> = cases.iter().map(|failing| failing.at).collect();
    let mut issues = Vec::new();
    for Failing { at, ended, goal } in cases {
        let at = *at;
        // A case that stands on a call whose condition is not shown says nothing more than that call does.
        let mut before = (0..at).rev().take_while(|&place| is_call(place));
        if !is_call(at) && before.any(|place| failed.contains(&place)) {
            continue;
        }
        // A case's place among the law's questions is a call's condition or a case of its body.
        let call = law.proof.asked_calls.iter().find(|(case, _)| *case == at);
        let call = call.and_then(|(_, call)| law.proof.calls.get(*call));
        let calls = law.proof.asked_calls.iter().filter(|(case, _)| *case < at).count();
        let case = law.proof.cases.get(at - calls);
        let out_of_steps = matches!(ended, Ended::Unknown(why) if ask::is_out_of_steps(why));
        let issue = match (call, case, law.proof.after.get(at)) {
            (Some(call), ..) => issues::unshown_condition(law, call, goal.as_deref()),
            (None, Some(case), _) => {
                // What the claim's methods give says what to fix, until writing them out buries the claim: then the
                // claim as written is what a developer reads. A case out of steps has nothing decided to write out.
                let written_out = goal.as_deref().filter(|goal| {
                    !out_of_steps
                        && !["App.", "lambda.", "$", " is ", "[", "\""].iter().any(|buried| goal.contains(buried))
                });
                issues::unproven_case(law, case, written_out)
            }
            (None, None, Some(after)) => {
                let split = law.proof.splits.get(at).map_or(&[][..], Vec::as_slice);
                // The claim as written says what the call's value no longer keeps.
                issues::unproven_invariant(law, after, split)
            }
            (None, None, None) => issues::unproven_goal(law, goal.as_deref().unwrap_or(&law.proof.claim)),
        };
        let issue = if out_of_steps { issues::out_of_time(issue) } else { issue };
        issues.push(match ended {
            Ended::Broken(values) => issues::broken(issue, values.as_deref()),
            Ended::Unknown(_) => issues::unbroken(law, issue),
        });
    }

    issues
}
