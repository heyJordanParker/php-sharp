//! PROTOTYPE, never for master: asks the written questions of one job.

use std::time::Instant;

use super::build;
use super::term;
use super::term::Term;

fn depth(name: &str, otherwise: usize) -> usize {
    std::env::var(name).ok().and_then(|depth| depth.parse().ok()).unwrap_or(otherwise)
}

/// Prints one check's steps and processor seconds, where a measure asks for them.
fn checked(round: &str, steps: u64, seconds: f64) {
    if std::env::var_os("SHARP_Z3_CHECKS").is_some() {
        eprintln!("Z3 check {round} {steps} {seconds:.4}");
    }
}

/// The processor seconds this thread spent, so far.
pub(crate) fn spent() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock writes one `timespec`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };

    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
}

pub(crate) fn setting(name: &str, otherwise: u32) -> u32 {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(otherwise)
}

#[derive(Default, Clone, Copy)]
pub(crate) struct Parts {
    pub(crate) assemble: f64,
    pub(crate) unfold: f64,
    pub(crate) context: f64,
    pub(crate) build: f64,
    pub(crate) solve: f64,
    pub(crate) confirm: f64,
}

/// The processor seconds one case took: its first check, the short lists, the full check, and confirming its values.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Took {
    pub(crate) first: f64,
    pub(crate) short: f64,
    pub(crate) full: f64,
    pub(crate) confirm: f64,
}

impl Took {
    pub(crate) fn all(self) -> f64 {
        self.first + self.short + self.full + self.confirm
    }
}

/// How one law ended.
#[derive(Debug, Clone)]
pub(crate) enum Ended {
    Proven,
    /// The values of a case's names that break it, where they are confirmed.
    Broken(Option<String>),
    Unknown(String),
}

pub(crate) struct Solved {
    pub(crate) parts: Parts,
    pub(crate) laws: Vec<Ended>,
    /// The first case of each law that is not proven, counted among the law's own.
    pub(crate) failing: Vec<Option<usize>>,
    /// What is still to show of that case, in PHP#.
    pub(crate) goals: Vec<Option<String>>,
    pub(crate) slowest: Took,
    pub(crate) wall: f64,
    pub(crate) processor: f64,
    pub(crate) cases: usize,
    /// Whether each law took more steps than a save's first check gets.
    pub(crate) long: Vec<bool>,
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

/// The steps of the first check on a first build.
pub(crate) const BUILD_STEPS: u32 = 600_000;
/// The steps of the last check: what 3 processor seconds at the slowest rate leave after the earlier rounds.
pub(crate) const LAST_STEPS: u32 = 1_800_000;
/// The steps of the second check of a proven case, which asks whether its facts contradict each other.
const SECOND_STEPS: u32 = 25_000;
/// The steps of the first check on a save.
pub(crate) const SAVE_STEPS: u32 = 25_000;

/// Asks the commands of one job, whose laws have `counts` cases each, of one solver of `context`. `firsts` holds the
/// steps the first check of each law's cases gets.
pub(crate) fn ask(
    mut written: Vec<Term>,
    counts: &[usize],
    firsts: &[u32],
    shared: Option<&build::Context>,
) -> Result<Solved, String> {
    let (wall, started) = (Instant::now(), spent());
    let mut parts = Parts::default();
    if std::env::var_os("SHARP_Z3_TURNED").is_some() {
        turn(&mut written);
    }

    let before = spent();
    let commands = term::unfold(written.clone(), depth("SHARP_Z3_DEPTH", term::DEPTH));
    let last = term::unfold(written.clone(), depth("SHARP_Z3_LAST_DEPTH", term::LAST_DEPTH));
    let asked: Vec<usize> = (0..last.len()).filter(|at| last[*at].head() == Some("check-sat")).collect();
    let definitions: Vec<Term> = written
        .iter()
        .filter(|command| matches!(command.head(), Some("define-fun" | "define-fun-rec")))
        .cloned()
        .collect();
    let written_cases = cases_of(&written);
    let printer = super::shown::Shown::new(&written);
    // A value found where a method is written out only a few calls deep is checked against the whole method.
    let shallow = commands.iter().any(|command| command.declares().is_some_and(|name| name.ends_with("!step")));
    parts.unfold += spent() - before;

    let before = spent();
    let mut own = shared.is_none().then(build::Context::new);
    let context = shared.or(own.as_ref()).ok_or("no context")?;
    let mut builder = build::Builder::new(context);
    // Few steps first; then the short lists, where a false law over lists shows; then as many steps as a proof takes.
    let over = std::env::var("SHARP_Z3_EVERY_FIRST").ok().and_then(|value| value.parse::<u32>().ok());
    let save = u64::from(setting("SHARP_Z3_FIRST", SAVE_STEPS));
    let firsts: Vec<u32> = counts.iter().zip(firsts).flat_map(|(count, first)| vec![*first; *count]).collect();
    let mut long = Vec::new();
    let short = setting("SHARP_Z3_SHORT", 1_500_000);
    let most = setting("SHARP_Z3_RLIMIT", LAST_STEPS);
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
            builder.limit(over.or_else(|| firsts.get(answers.len()).copied()).unwrap_or(BUILD_STEPS));
            let counted = builder.steps();
            let mut answer = builder.check();
            checked("first", builder.steps() - counted, spent() - clock);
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
                    let (at_start, counted) = (spent(), builder.steps());
                    let within = builder.check_within(case, length)?;
                    checked("short", builder.steps() - counted, spent() - at_start);
                    if let build::Answer::Broken(values) = within {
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
                    for command in open_at(&last[..asked[answers.len()]]) {
                        builder.command(command)?;
                    }
                    builder.limit(most);
                    let counted = builder.steps();
                    let again = spent();
                    answer = builder.check();
                    checked("full", builder.steps() - counted, spent() - again);
                    took.full = spent() - clock;
                }
            }
            if matches!(answer, build::Answer::Proven) {
                let (asking, end) =
                    if took.full > 0.0 { (&last, asked[answers.len()]) } else { (&commands, at) };
                let open = open_at(&asking[..end]);
                // Only a fact, or a method that calls itself and so states one for each call, can contradict another.
                let stated = open.len().checked_sub(1).is_some_and(|goal| {
                    open[..goal]
                        .iter()
                        .any(|command| matches!(command.head(), Some("assert" | "define-fun-rec" | "declare-fun-rec")))
                });
                if stated {
                    let start = asking[..end].iter().rposition(|command| command.head() == Some("push"));
                    let case = &asking[start.map_or(0, |start| start + 1)..end];
                    let clock = spent();
                    if builder.contradicts(case, SECOND_STEPS)? {
                        answer = build::Answer::Unknown("the facts of its question contradict each other".to_owned());
                    }
                    checked("second", 0, spent() - clock);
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
                let lines = values.split('\n').filter_map(|line| line.split_once(" = "));
                let lines: Vec<String> =
                    lines.map(|(name, value)| format!("{name} = {}", printer.value(value))).collect();
                shown = confirmed.then(|| lines.join(", "));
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
    let mut from = answers.iter();
    let failing = counts
        .iter()
        .map(|count| {
            let mine: Vec<_> = from.by_ref().take(*count).collect();
            mine.iter().position(|(answer, ..)| !matches!(answer, build::Answer::Proven))
        })
        .collect();
    let mut first = 0;
    let goals = counts
        .iter()
        .zip(&failing)
        .map(|(count, failing): (&usize, &Option<usize>)| {
            let case = failing.and_then(|at| written_cases.get(first + at));
            first += count;
            case.and_then(|case| printer.goal(&case.iter().cloned().collect::<Vec<_>>()))
        })
        .collect();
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
        failing,
        goals,
        slowest,
        wall: wall.elapsed().as_secs_f64(),
        processor: spent() - started,
        cases,
    })
}
