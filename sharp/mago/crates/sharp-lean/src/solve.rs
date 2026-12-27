//! PROTOTYPE, never for master: proves each law with Z3 through its API, spec section 28. Each file that states a law
//! gets one solver, on one of the compile's threads.

#![allow(unsafe_code)]

mod ask;
mod build;
mod shown;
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
use crate::translate::TestClaim;
use crate::translate::Translation;
use ask::BUILD_STEPS;
use ask::Ended;
use ask::Failing;
use ask::Parts;
use ask::SAVE_STEPS;
use ask::Solved;
use ask::Took;
use ask::setting;
use ask::spent;
use term::Term;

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
        hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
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
    /// For each law asked whole, the questions of its cases, asked where the whole is not proven.
    split: Vec<Option<String>>,
    /// The declarations they reach, in order, and the names no declaration has.
    order: Vec<String>,
    missing: Vec<String>,
    cases: usize,
    /// The steps the first check of each law's cases gets.
    firsts: Vec<u32>,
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
fn assemble(declarations: &Declarations<'_>, job: &Job) -> Result<Vec<Term>, String> {
    let cases: String = job.questions.iter().map(|(_, text)| text.as_str()).collect();
    // A job whose text the reader refuses is written too, as it was before it was read.
    if let Some(folder) = std::env::var_os("SHARP_Z3_DUMP") {
        let texts: Vec<&str> = job.order.iter().map(|key| declarations.made[key].text.as_str()).collect();
        let name = format!("{:03}-{:03}.text", job.file, job.laws.first().copied().unwrap_or_default());
        let _ = std::fs::write(Path::new(&folder).join(name), format!("{}\n{cases}", texts.join("\n")));
    }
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
fn broken_by(declarations: &Declarations<'_>, traces: Option<&Job>, law: &Law) -> Result<Option<String>, String> {
    let Some(job) = traces else {
        return Ok(None);
    };
    let solved = solve(declarations, job, None)?;
    let Some(Ended::Broken(Some(values))) = solved.failing.into_iter().flatten().map(|failing| failing.ended).next()
    else {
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

/// Asks a job's laws, each with its cases, of one solver of `context`.
fn solve(declarations: &Declarations<'_>, job: &Job, shared: Option<&build::Context>) -> Result<Solved, String> {
    let started = spent();
    let written = assemble(declarations, job)?;
    let counts: Vec<usize> = job.questions.iter().map(|(_, text)| text.matches("(check-sat)").count()).collect();
    if let Some(folder) = std::env::var_os("SHARP_Z3_DUMP") {
        let again_of = if job.split.is_empty() { "-again" } else { "" };
        let name = format!("{:03}-{:03}{again_of}.smt2", job.file, job.laws.first().copied().unwrap_or_default());
        let list = |of: &[String]| of.join(",");
        let mut text = format!(
            "; {} {}\n",
            list(&counts.iter().map(ToString::to_string).collect::<Vec<_>>()),
            list(&job.firsts.iter().map(ToString::to_string).collect::<Vec<_>>())
        );
        for command in &written {
            text.push_str(&format!("{command}\n"));
        }
        std::fs::write(std::path::Path::new(&folder).join(name), text).map_err(|why| why.to_string())?;
    }
    let assembled = spent() - started;
    // Writes the case of each law proven both as written and with its claim turned false, for a run whose harness a
    // turned claim would stop.
    let both = std::env::var_os("SHARP_Z3_BOTH");
    let turned = both.as_ref().map(|_| written.clone());
    let mut solved = ask::ask(written, &counts, &job.firsts, shared)?;
    if let (Some(names), Some(mut turned)) = (both, turned) {
        ask::turn(&mut turned);
        let other = ask::ask(turned, &counts, &job.firsts, None)?;
        for ((written, turned), (_, question)) in solved.laws.iter().zip(&other.laws).zip(&job.questions) {
            let file = std::fs::OpenOptions::new().create(true).append(true).open(&names);
            let mut file = file.map_err(|why| why.to_string())?;
            let line = match (written, turned) {
                (ask::Ended::Proven, ask::Ended::Proven) => format!("both {}", question.replace('\n', " ")),
                _ => "one".to_owned(),
            };
            io::Write::write_all(&mut file, format!("{line}\n").as_bytes()).map_err(|why| why.to_string())?;
        }
    }
    solved.parts.assemble += assembled;
    solved.processor += assembled;

    // A law not proven whole is asked case by case, which names each case that fails.
    let again: Vec<usize> = (0..solved.laws.len())
        .filter(|&at| job.split.get(at).is_some_and(Option::is_some) && !matches!(solved.laws[at], ask::Ended::Proven))
        .collect();
    if !again.is_empty() {
        let rest = Job {
            file: job.file,
            laws: again.iter().map(|&at| job.laws[at]).collect(),
            questions: again
                .iter()
                .filter_map(|&at| Some((job.questions[at].0.clone(), job.split.get(at)?.clone()?)))
                .collect(),
            split: Vec::new(),
            order: job.order.clone(),
            missing: job.missing.clone(),
            cases: job.cases,
            firsts: again.iter().map(|&at| job.firsts[at]).collect(),
        };
        let cases = solve(declarations, &rest, shared)?;
        for (((at, ended), failing), long) in again.into_iter().zip(cases.laws).zip(cases.failing).zip(cases.long) {
            solved.laws[at] = ended;
            solved.failing[at] = failing;
            solved.long[at] = long;
        }
        solved.processor += cases.processor;
        solved.wall += cases.wall;
    }

    Ok(solved)
}

/// What the solver found of the laws it was asked.
pub(crate) struct Found<'translation> {
    /// The issue of each written law that is not proven.
    pub(crate) issues: Vec<(&'translation Translation, Issue)>,
    /// The claim of each test's law that is proven.
    pub(crate) tests: Vec<&'translation TestClaim>,
    /// Whether every law ended as it ends again: none was given up on, and no question failed.
    pub(crate) kept: bool,
}

/// Proves each law of `asked`. A law whose question is the one `record` holds as proven is not asked again, unless its proof
/// calls a law that changed.
pub(crate) fn check<'translation>(
    translations: &'translation [std::sync::Arc<Translation>],
    asked: &[(&'translation Translation, Vec<&'translation Law>)],
    library: &'translation Path,
    record: &Path,
    threads: usize,
) -> io::Result<Found<'translation>> {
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
    let mut tests = Vec::new();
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
                tests.extend(law.test.as_ref());
                continue;
            }
            digests.insert(law.statement.clone(), digest);
            let whole = law.proof.whole.as_ref().map(|whole| crate::smt::asked(std::slice::from_ref(whole)));
            let cases = if whole.is_some() { 1 } else { law.proof.closes.len() };
            // A job unfolds each recursive method its laws call on a value they do not know, which changes how a law
            // that calls one with literals is proved, so such a law has a solver of its own.
            let alone = declarations.recurses(&question);
            if job.as_ref().is_some_and(|job| alone || job.cases + cases > most) {
                jobs.extend(job.take());
            }
            let job = job.get_or_insert_with(|| Job {
                file,
                laws: Vec::new(),
                questions: Vec::new(),
                split: Vec::new(),
                order: Vec::new(),
                missing: Vec::new(),
                cases: 0,
                firsts: Vec::new(),
            });
            job.laws.push(index);
            let (uses, cases_asked) = question;
            let split = whole.is_some().then(|| cases_asked.clone());
            job.questions.push((uses, whole.unwrap_or(cases_asked)));
            job.split.push(split);
            job.cases += cases;
            job.firsts.push(started(&law.statement));
            if alone {
                job.cases = most;
            }
        }
        jobs.extend(job);
    }
    for job in &mut jobs {
        let uses: Vec<String> = job.questions.iter().flat_map(|(uses, _)| uses.iter().cloned()).collect();
        let cases = job.questions.iter().map(|(_, text)| text).chain(job.split.iter().flatten());
        let cases: String = cases.map(String::as_str).collect();
        (job.order, job.missing) = declarations.reached(&uses, &cases);
    }
    // The job with the most cases starts first, so none is left to run alone at the end.
    jobs.sort_by_key(|job| std::cmp::Reverse(job.cases));
    let asking = jobs.iter().map(|job| job.laws.len()).sum::<usize>();
    let total = asked.iter().map(|(_, laws)| laws.len()).sum::<usize>();
    tracing::debug!("{} laws keep the outcome of their proof, and {asking} laws are proved.", total - asking);
    let serial = wall.elapsed().as_secs_f64();

    let next = AtomicUsize::new(0);
    let solved = Mutex::new(Vec::new());
    let solving = Instant::now();
    let traces: HashMap<&str, Job> = asked
        .iter()
        .flat_map(|(_, laws)| laws.iter())
        .filter(|law| !law.proof.traces.is_empty())
        .map(|law| {
            let question = crate::smt::traces(law);
            let (order, missing) = declarations.reached(&question.0, &question.1);
            let cases = law.proof.traces.len();
            let firsts = vec![ask::LAST_STEPS];
            let (laws, questions, split) = (vec![0], vec![question], vec![None]);
            let job = Job { file: 0, laws, questions, split, order, missing, cases, firsts };

            (law.statement.as_str(), job)
        })
        .collect();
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
                for &law in job.laws.iter().filter(|&&law| laws[law].test.is_none()) {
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
        for (((&law, ended), long), failing) in job.laws.iter().zip(outcome.laws).zip(outcome.long).zip(outcome.failing)
        {
            let law = laws[law];
            match &ended {
                Ended::Proven => {
                    proven += 1;
                    tests.extend(law.test.as_ref());
                    // A law proven both as written and with its claim turned false is proven from facts that contradict
                    // each other, or has a `when` nothing meets, so a run names each to compare.
                    if let Some(names) = std::env::var_os("SHARP_Z3_NAMES") {
                        let digest = digests.get(&law.statement).map_or("", String::as_str);
                        let mut names = std::fs::OpenOptions::new().create(true).append(true).open(names)?;
                        io::Write::write_all(&mut names, format!("{digest} {}\n", law.statement).as_bytes())?;
                    }
                    if let Some(digest) = digests.remove(&law.statement) {
                        proofs.insert(law.statement.clone(), (digest, long));
                    }
                    continue;
                }
                Ended::Broken(values) => {
                    broken += 1;
                    match values {
                        Some(values) if values.is_empty() => bare += 1,
                        Some(_) => shown += 1,
                        None => unshown += 1,
                    }
                }
                Ended::Unknown(why) => {
                    unknown += 1;
                    eprintln!("Z3 open: {why}");
                }
            }
            // A test's law that is not proven says nothing: its test runs.
            if law.test.is_some() {
                continue;
            }
            let trace = broken_by(declarations, traces.get(law.statement.as_str()), law).map_err(io::Error::other)?;
            if let Some(trace) = trace {
                issues.push((*translation, crate::issues::broken_invariant(law, &trace)));
                continue;
            }
            // A law with no case to ask fails as a whole.
            if failing.is_empty() {
                issues.push((*translation, unproven(law, "no case of it was asked")));
            }
            let is_call = |place: usize| law.proof.asked_calls.iter().any(|(case, _)| *case == place);
            let failed: HashSet<usize> = failing.iter().map(|failing| failing.at).collect();
            for Failing { at, ended, goal } in failing {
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
                let note = match &ended {
                    Ended::Broken(Some(values)) if values.is_empty() => "it takes no value".to_owned(),
                    Ended::Broken(Some(values)) => format!("fails for: {values}"),
                    Ended::Broken(None) => "no value of it is confirmed".to_owned(),
                    Ended::Proven | Ended::Unknown(_) => {
                        let needs = match law.proof.opening {
                            Some(_) => "write a proof body that shows it",
                            None => "its proof body has to show this case",
                        };
                        format!("no small value breaks it, so it may be true: {needs}")
                    }
                };
                let after = law.proof.after.get(at);
                let issue = match (call, case, after) {
                    (Some(call), ..) => crate::issues::unshown_condition(law, call, goal.as_deref()),
                    (None, Some(case), _) => {
                        // What the claim's methods give says what to fix, until writing them out buries the claim:
                        // then the claim as written is what a developer reads.
                        // A case out of time has nothing decided to write out.
                        let timed_out = matches!(&ended, Ended::Unknown(why) if why == "canceled");
                        let written_out = goal.as_deref().filter(|goal| {
                            !timed_out
                                && !["App.", "lambda.", "$", " is ", "[", "\""]
                                    .iter()
                                    .any(|buried| goal.contains(buried))
                        });
                        crate::issues::unproven_case(law, case, &[], written_out)
                    }
                    (None, None, Some(after)) => {
                        let split = law.proof.splits.get(at).map_or(&[][..], Vec::as_slice);
                        // The claim as written says what the call's value no longer keeps.
                        crate::issues::unproven_invariant(law, after, split, None)
                    }
                    (None, None, None) => unproven(law, &format!("still to show: {}", goal.unwrap_or_default())),
                };
                let issue = match ended {
                    Ended::Unknown(why) if why == "canceled" => crate::issues::out_of_time(issue),
                    _ => issue,
                };
                issues.push((*translation, issue.with_note(note)));
            }
        }
    }
    // A named build has no .sharp/ yet.
    if let Some(folder) = record.parent() {
        std::fs::create_dir_all(folder)?;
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

    Ok(Found { issues, tests, kept: unknown == 0 && failed == 0 })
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
