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

/// A declaration: the names it uses, and its commands.
type Declarations = HashMap<String, (Vec<String>, String)>;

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
}

/// How one law ended.
#[derive(Debug, Clone)]
enum Ended {
    Proven,
    /// The values of a case's names that break it, and the seconds that case took.
    Broken(String, f64),
    Unknown(String, f64),
}

struct Solved {
    parts: Parts,
    laws: Vec<Ended>,
    slowest: f64,
}

/// The commands that ask the questions of `laws`: the prelude, each declaration they reach after those it uses, and
/// each law's cases.
fn assemble(declarations: &Declarations, laws: &[(Vec<String>, String)]) -> Result<Vec<Term>, String> {
    let mut used: Vec<String> = Vec::new();
    let mut cases = String::new();
    for (uses, text) in laws {
        used.extend(uses.iter().cloned());
        cases.push_str(text);
    }
    used.extend(barred(&cases));

    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<&str> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut stack: Vec<(String, bool)> = used.into_iter().rev().map(|key| (key, false)).collect();
    while let Some((key, ready)) = stack.pop() {
        if ready {
            if let Some((_, text)) = declarations.get(&key) {
                order.push(text);
            }
            continue;
        }
        if !seen.insert(key.clone()) {
            continue;
        }
        let Some((uses, text)) = declarations.get(&key) else {
            missing.push(key);
            continue;
        };
        let mut next = uses.clone();
        next.extend(barred(text).into_iter().filter(|used| *used != key));
        stack.push((key, true));
        stack.extend(next.into_iter().rev().map(|used| (used, false)));
    }

    let mut commands = term::parse(smt::prelude())?;
    let mut declared = Vec::new();
    for text in order {
        declared.extend(term::parse(text)?);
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
    let unknown: Vec<Term> = missing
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

/// Asks one file's `laws`, each with its cases, of one solver.
fn solve(
    declarations: &Declarations,
    laws: &[(Vec<String>, String)],
    mut parts: Parts,
    started: f64,
) -> Result<Solved, String> {
    let mut commands = assemble(declarations, laws)?;
    let cases: Vec<usize> = laws.iter().map(|(_, text)| text.matches("(check-sat)").count()).collect();
    parts.assemble += spent() - started;

    let before = spent();
    commands = term::unfold(commands);
    if std::env::var_os("SHARP_Z3_TURNED").is_some() {
        turn(&mut commands);
    }
    parts.unfold += spent() - before;

    let before = spent();
    let mut builder = build::Builder::new();
    // Few steps first; then the short lists, where a false law over lists shows; then as many steps as a proof takes.
    let first = setting("SHARP_Z3_FIRST", 300_000);
    let most = setting("SHARP_Z3_RLIMIT", 20_000_000);
    parts.context += spent() - before;

    let mut answers = Vec::new();
    let mut slowest = 0.0_f64;
    let mut opened = 0;
    for (at, command) in commands.iter().enumerate() {
        let before = spent();
        if command.head() == Some("push") {
            opened = at;
        }
        if command.head() == Some("check-sat") {
            let wall = Instant::now();
            builder.limit(first);
            let mut answer = builder.check();
            if matches!(answer, build::Answer::Unknown(_)) {
                let case = &commands[opened + 1..at];
                builder.limit(setting("SHARP_Z3_SHORT", 2_000_000));
                for length in [1, 2, 3] {
                    if let build::Answer::Broken(values) = builder.check_within(case, length)? {
                        answer = build::Answer::Broken(values);
                        break;
                    }
                }
                if matches!(answer, build::Answer::Unknown(_)) {
                    builder.limit(most);
                    answer = builder.check_again(case)?;
                }
            }
            let took = wall.elapsed().as_secs_f64();
            slowest = slowest.max(took);
            answers.push((answer, took));
            parts.solve += spent() - before;
        } else {
            builder.command(command)?;
            parts.build += spent() - before;
        }
    }

    let mut next = answers.into_iter();
    let ended = cases
        .iter()
        .map(|count| {
            if *count == 0 {
                return Ended::Unknown("no case to ask".to_owned(), 0.0);
            }
            let mut ended = Ended::Proven;
            for (answer, took) in next.by_ref().take(*count) {
                ended = match (ended, answer) {
                    (ended, build::Answer::Proven) => ended,
                    (Ended::Broken(values, took), _) => Ended::Broken(values, took),
                    (_, build::Answer::Broken(values)) => Ended::Broken(values, took),
                    (_, build::Answer::Unknown(why)) => Ended::Unknown(why, took),
                };
            }
            ended
        })
        .collect();

    let before = spent();
    term::forget();
    drop(builder);
    parts.context += spent() - before;

    Ok(Solved { parts, laws: ended, slowest })
}

/// The declarations `translations` and the standard library's folder `library` hold.
fn declarations(translations: &[std::sync::Arc<Translation>], library: &Path) -> io::Result<Declarations> {
    let mut declarations = Declarations::new();
    for translation in translations {
        for held in &translation.declarations {
            let (key, uses, text) = smt::declaration(held);
            declarations.insert(key, (uses, text));
        }
    }
    for entry in std::fs::read_dir(library)? {
        let path = entry?.path();
        let Some(key) = path.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_suffix(".decl"))
        else {
            continue;
        };
        if declarations.contains_key(key) {
            continue;
        }
        let held = std::fs::read_to_string(&path)?;
        let (uses, text) = held.split_once('\n').unwrap_or((&held, ""));
        let uses = uses.split('\t').filter(|used| !used.is_empty()).map(|used| used.replace('|', "")).collect();
        declarations.insert(key.to_owned(), (uses, text.to_owned()));
    }

    Ok(declarations)
}

/// Proves each file's laws of `asked`, and returns the issue of each law that is not proven. A file whose questions are
/// the ones `record` holds as proven is not asked again.
pub(crate) fn check<'translation>(
    translations: &[std::sync::Arc<Translation>],
    asked: &[(&'translation Translation, Vec<&'translation Law>)],
    library: &Path,
    record: &Path,
    threads: usize,
) -> io::Result<Vec<(&'translation Translation, Issue)>> {
    let wall = Instant::now();
    let process = processor();
    let declarations = declarations(translations, library)?;
    let read = wall.elapsed().as_secs_f64();

    let held: BTreeMap<String, String> =
        std::fs::read(record).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let keyed = Instant::now();
    let mut proofs = BTreeMap::new();
    let mut work = Vec::new();
    for (index, (translation, laws)) in asked.iter().enumerate() {
        let started = spent();
        let questions: Vec<(Vec<String>, String)> = laws.iter().map(|law| smt::questions(law)).collect();
        let commands = assemble(&declarations, &questions).map_err(io::Error::other)?;
        let mut hasher = Sha256::new();
        for command in &commands {
            hasher.update(command.to_string().as_bytes());
        }
        let key: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        term::forget();
        let name = String::from_utf8_lossy(&translation.name).into_owned();
        if held.get(&name) == Some(&key) {
            proofs.insert(name, key);
            continue;
        }
        work.push((index, name, key, questions, spent() - started));
    }
    let keying = keyed.elapsed().as_secs_f64();

    let next = AtomicUsize::new(0);
    let solved = Mutex::new(Vec::new());
    let solving = Instant::now();
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1).min(work.len()) {
            scope.spawn(|| {
                while let Some((index, name, key, questions, _)) = work.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let outcome = solve(&declarations, questions, Parts::default(), spent());
                    if let Ok(mut solved) = solved.lock() {
                        solved.push((*index, name.clone(), key.clone(), outcome));
                    }
                }
            });
        }
    });
    let solving = solving.elapsed().as_secs_f64();

    let mut solved = solved.into_inner().unwrap_or_default();
    solved.sort_by_key(|(index, ..)| *index);
    let mut total = Parts::default();
    let (mut proven, mut broken, mut unknown, mut failed, mut slowest) = (0, 0, 0, 0, 0.0_f64);
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut issues = Vec::new();
    for (index, name, key, outcome) in solved {
        let (translation, laws) = &asked[index];
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(why) => {
                failed += laws.len();
                *reasons.entry(why.chars().take(90).collect()).or_default() += 1;
                for law in laws {
                    issues.push((*translation, unproven(law, &why)));
                }
                continue;
            }
        };
        total.assemble += outcome.parts.assemble;
        total.unfold += outcome.parts.unfold;
        total.context += outcome.parts.context;
        total.build += outcome.parts.build;
        total.solve += outcome.parts.solve;
        slowest = slowest.max(outcome.slowest);
        let mut all = true;
        for (law, ended) in laws.iter().zip(outcome.laws) {
            match ended {
                Ended::Proven => proven += 1,
                Ended::Broken(values, took) => {
                    broken += 1;
                    all = false;
                    eprintln!("Z3 broken in {took:.3} s with {} values", values.lines().count());
                    issues.push((*translation, unproven(law, &format!("fails for: {values}"))));
                }
                Ended::Unknown(why, took) => {
                    unknown += 1;
                    all = false;
                    eprintln!("Z3 open after {took:.3} s: {why}");
                    issues.push((*translation, unproven(law, &why)));
                }
            }
        }
        if all {
            proofs.insert(name, key);
        }
    }
    std::fs::write(record, serde_json::to_vec(&proofs).map_err(io::Error::other)?)?;

    for (why, count) in reasons {
        eprintln!("Z3 failed {count} files: {why}");
    }
    eprintln!(
        "Z3 laws: proven {proven}, broken {broken}, open {unknown}, failed {failed} | files asked {} of {} | wall {:.3} s \
         (declarations {read:.3}, keys {keying:.3}, solving {solving:.3}) | processor {:.3} s | slowest case {slowest:.3} s",
        work.len(),
        asked.len(),
        wall.elapsed().as_secs_f64(),
        processor() - process,
    );
    eprintln!(
        "Z3 solver threads' processor seconds: assemble {:.3}, unfold {:.3}, build {:.3}, check {:.3}, context {:.3}",
        total.assemble, total.unfold, total.build, total.solve, total.context,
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
