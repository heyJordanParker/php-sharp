//! PROTOTYPE, never for master: asks the written questions of one job.

use std::time::Instant;

use super::build;
use super::term;
use super::term::Term;

thread_local! {
    static LABELS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static CHECKS: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub(crate) fn label(labels: Vec<String>) {
    LABELS.with(|held| *held.borrow_mut() = labels);
}

/// Logs one check's steps and processor seconds.
fn checked(round: &str, steps: u64, seconds: f64) {
    CHECKS.with(|held| held.borrow_mut().push_str(&format!(" {round}={steps}")));
    tracing::debug!("Z3 check {round} {steps} {seconds:.4}");
}

/// The processor seconds this thread spent, so far.
pub(crate) fn spent() -> f64 {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: the clock writes one `timespec`.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };

    time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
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

/// A case of a law that is not proven.
pub(crate) struct Failing {
    /// Its place among the law's cases.
    pub(crate) at: usize,
    pub(crate) ended: Ended,
    /// What is still to show of it, in PHP#.
    pub(crate) goal: Option<String>,
}

pub(crate) struct Solved {
    pub(crate) parts: Parts,
    pub(crate) laws: Vec<Ended>,
    /// Each case of each law that is not proven, in their order.
    pub(crate) failing: Vec<Vec<Failing>>,
    pub(crate) slowest: Took,
    pub(crate) wall: f64,
    pub(crate) processor: f64,
    pub(crate) cases: usize,
    /// Whether each law took more steps than a save's first check gets.
    pub(crate) long: Vec<bool>,
}

fn plain(term: &Term) -> bool {
    match term {
        Term::Atom(name) => name.parse::<f64>().is_ok(),
        Term::List(items) => matches!(items.as_slice(), [Term::Atom(head), one] if &**head == "-" && plain(one)),
    }
}

fn mentions(term: &Term, bound: &[&str]) -> bool {
    match term {
        Term::Atom(name) => bound.contains(&&**name),
        Term::List(items) => items.iter().any(|item| mentions(item, bound)),
    }
}

/// Why a quantifier is outside the array property fragment: it is a `forall` of one guard over its places and a value
/// that reads the list only at a place, with no place compared with another, no arithmetic on a place, no nesting.
fn outside(term: &Term) -> Option<String> {
    if term.head() != Some("forall") {
        return Some("exists".to_owned());
    }
    let items = term.items()?;
    let bound: Vec<&str> = items.get(1)?.items()?.iter().filter_map(|row| row.items()?.first()?.name()).collect();
    let mut body = items.get(2)?;
    if body.head() == Some("!") {
        body = body.items()?.get(1)?;
    }
    let (Some("=>"), Some([_, guard, value])) = (body.head(), body.items()) else {
        return Some("no guard".to_owned());
    };
    let mut atoms = vec![guard];
    while let Some(atom) = atoms.pop() {
        match atom.head() {
            Some("and") => atoms.extend(atom.items()?[1..].iter()),
            Some("<=" | "<" | ">=" | ">" | "=") => {
                let sides = &atom.items()?[1..];
                if sides.iter().filter(|side| mentions(side, &bound)).count() > 1 {
                    return Some("two places compared".to_owned());
                }
                if sides.iter().any(|side| mentions(side, &bound) && side.name().is_none()) {
                    return Some("arithmetic on a place".to_owned());
                }
            }
            _ if mentions(atom, &bound) => return Some("other guard".to_owned()),
            _ => {}
        }
    }
    let mut work = vec![value];
    while let Some(term) = work.pop() {
        match term {
            Term::Atom(name) if bound.contains(&&**name) => return Some("place used as a value".to_owned()),
            Term::Atom(_) => {}
            Term::List(items) => match term.head() {
                Some("forall" | "exists") => return Some("nested quantifier".to_owned()),
                Some("seq.nth" | "select") if items.len() == 3 && !mentions(&items[1], &bound) && items[2].name().is_some() => {}
                _ => work.extend(items.iter()),
            },
        }
    }
    None
}

fn shaped(term: &Term) -> String {
    let known = ["+", "-", "*", "div", "mod", "ite", "seq.nth", "seq.len", "str.len", "int.quot", "int.mod", "got", "val"];
    let part = |one: &Term| match one {
        Term::Atom(name) if name.parse::<f64>().is_ok() => "lit".to_owned(),
        Term::Atom(_) => "var".to_owned(),
        Term::List(items) => match items.first().and_then(Term::name) {
            Some(head) if known.contains(&head) => format!("{head}(..)"),
            _ => "f(..)".to_owned(),
        },
    };
    let items = term.items().unwrap_or_default();
    format!("{}({})", term.head().unwrap_or(""), items.iter().skip(1).map(part).collect::<Vec<_>>().join(","))
}

/// The kind of a question: whether it holds a quantifier, a product of two unknowns, a method that calls itself,
/// and a list or text, and which definitions of the standard library, or of the project, bring each.
fn kind(open: &[&Term]) -> String {
    use std::collections::{BTreeSet, HashMap, HashSet};
    let mut defined: HashMap<&str, &Term> = HashMap::new();
    for command in open {
        if matches!(command.head(), Some("define-fun" | "define-fun-rec" | "declare-fun-rec")) {
            if let Some(name) = command.items().and_then(|items| items.get(1)).and_then(Term::name) {
                defined.insert(name, command);
            }
        }
    }
    let (mut quantified, mut product, mut recursive, mut texts) = (false, false, false, false);
    let mut unknown_product = false;
    let mut text_ops: BTreeSet<String> = BTreeSet::new();
    let mut why: BTreeSet<String> = BTreeSet::new();
    let mut beyond: BTreeSet<String> = BTreeSet::new();
    let mut shapes: BTreeSet<String> = BTreeSet::new();
    let mut seen: HashSet<Term> = HashSet::new();
    let mut reached: HashSet<&str> = HashSet::new();
    let label = |name: &str| {
        let own = std::env::var_os("SHARP_Z3_NAMES").is_some();
        let made = ["int.", "map.", "list.", "seq.", "str.", "lambda.", "trace", "max", "min", "Sharp."];
        if own || made.iter().any(|prefix| name.starts_with(prefix)) { name.to_owned() } else { "project".to_owned() }
    };
    let mut work: Vec<(&Term, String)> = Vec::new();
    for command in open {
        if matches!(command.head(), Some("assert" | "lemma" | "filter-lemma")) {
            work.push((command, command.head().unwrap_or("").to_owned()));
        }
    }
    while let Some((term, from)) = work.pop() {
        match term {
            Term::Atom(name) => {
                if name.starts_with("seq.") || name.starts_with("str.") {
                    texts = true;
                }
                if name.starts_with("str.") || name.starts_with("int.text") || name.starts_with("Sharp.join") {
                    text_ops.insert(name.to_string());
                }
                if name.starts_with('"') {
                    text_ops.insert("literal".to_owned());
                }
                if let Some(definition) = defined.get(&**name) {
                    if reached.insert(&**name) {
                        if definition.head() != Some("define-fun") {
                            recursive = true;
                            why.insert(format!("rec:{}", label(name)));
                        }
                        work.push((definition, label(name)));
                    }
                }
            }
            Term::List(items) => {
                if !seen.insert(term.clone()) {
                    continue;
                }
                match term.head() {
                    Some("forall" | "exists") => {
                        quantified = true;
                        if let Some(reason) = outside(term) {
                            beyond.insert(reason);
                        }
                        why.insert(format!("quant:{from}"));
                        if std::env::var_os("SHARP_Z3_SHAPES").is_some() {
                            let shown = term.to_string();
                            why.insert(format!("shape:{}", shown.chars().take(170).collect::<String>().replace(' ', "_")));
                        }
                    }
                    Some("seq.++") if items.iter().skip(2).any(|one| one.head() != Some("seq.unit")) => {
                        why.insert(format!("lambda:join:{from}"));
                    }
                    Some("seq.extract") => {
                        why.insert(format!("lambda:extract:{from}"));
                    }
                    Some("Map.merge") => {
                        why.insert(format!("lambda:merge:{from}"));
                    }
                    Some("Map.values") => {
                        why.insert(format!("lambda:values:{from}"));
                    }
                    Some("=") if items.iter().skip(1).any(|one| one.name().is_some_and(|name| name.starts_with('"'))) => {
                        text_ops.insert("equals".to_owned());
                    }
                    Some("*") if items.iter().skip(1).filter(|one| !plain(one)).count() >= 2 => {
                        unknown_product = true;
                        product = true;
                        shapes.insert(shaped(term));
                        why.insert(format!("product:{from}"));
                    }
                    Some("div" | "mod" | "/") if items.get(2).is_some_and(|one| !plain(one)) => {
                        product = true;
                        shapes.insert(shaped(term));
                        why.insert(format!("divides:{from}"));
                    }
                    _ => {}
                }
                items.iter().for_each(|item| work.push((item, from.clone())));
            }
        }
    }
    let class = if product || recursive || !beyond.is_empty() {
        "C"
    } else if quantified {
        "B"
    } else {
        "A"
    };
    format!("Q={} N={} P={} R={} S={} K={class} text={} beyond={} shapes={} why={}", u8::from(quantified),
        u8::from(product), u8::from(unknown_product), u8::from(recursive), u8::from(texts),
        text_ops.into_iter().collect::<Vec<_>>().join("+"), beyond.into_iter().collect::<Vec<_>>().join(","),
        shapes.into_iter().collect::<Vec<_>>().join(","), why.into_iter().collect::<Vec<_>>().join(","))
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
/// The steps of the last check: what 1 processor second at the slowest rate leaves after the earlier rounds.
pub(crate) const LAST_STEPS: u32 = 1_250_000;
/// The steps of the first check on a save.
pub(crate) const SAVE_STEPS: u32 = 25_000;
/// The steps of each check over short lists, and of one that confirms values.
const SHORT_STEPS: u32 = 250_000;
/// The steps of the second check of a proven case, which asks whether its facts contradict each other.
const SECOND_STEPS: u32 = 25_000;
/// The steps of the whole search for smaller values, so that a false law ends within a processor second on a save.
const SMALLER_STEPS: u64 = 400_000;

/// Asks the commands of one job, whose laws have `counts` cases each, of one solver of `context`. `firsts` holds the
/// steps the first check of each law's cases gets.
pub(crate) fn ask(written: &[Term], counts: &[usize], firsts: &[u32], proofs: bool) -> Result<Solved, String> {
    let (wall, started) = (Instant::now(), spent());
    let mut parts = Parts::default();
    let before = spent();
    let commands = term::unfold(written.to_vec(), term::DEPTH);
    let last = term::unfold(written.to_vec(), term::LAST_DEPTH);
    let asked: Vec<usize> = (0..last.len()).filter(|at| last[*at].head() == Some("check-sat")).collect();
    let definitions: Vec<Term> = written
        .iter()
        .filter(|command| matches!(command.head(), Some("define-fun" | "define-fun-rec" | "declare-fun-rec")))
        .cloned()
        .collect();
    let written_cases = cases_of(written);
    let printer = super::shown::Shown::new(written);
    // A value found where a method is written out only a few calls deep is checked against the whole method.
    let shallow = commands.iter().any(|command| command.declares().is_some_and(|name| name.ends_with("!step")));
    parts.unfold += spent() - before;

    let before = spent();
    let mut context = build::Context::new();
    let mut builder = build::Builder::new(&context);
    // Few steps first; then the short lists, where a false law over lists shows; then as many steps as a proof takes.
    let firsts: Vec<u32> = counts.iter().zip(firsts).flat_map(|(count, first)| vec![*first; *count]).collect();
    let mut long = Vec::new();
    let fresh = std::env::var_os("SHARP_Z3_FRESH").is_some();
    let unasked = std::env::var_os("SHARP_Z3_NOASK").is_some();
    let labels = LABELS.with(|held| held.borrow().clone());
    let names: Vec<String> = counts
        .iter()
        .zip(&labels)
        .flat_map(|(count, name)| (0..*count).map(move |case| format!("{name} {case}")))
        .collect();
    parts.context += spent() - before;

    let mut answers: Vec<(build::Answer, Option<String>, Took)> = Vec::new();
    let mut opened = 0;
    let mut rounds = Took::default();
    let mut steps = Vec::new();
    let mut second = 0;
    let mut refused: Option<String> = None;
    let mut in_case = false;
    let probe = std::env::var_os("SHARP_Z3_PROBE").is_some();
    for (at, command) in commands.iter().enumerate() {
        let before = spent();
        if command.head() == Some("push") {
            opened = at;
            in_case = true;
        }
        if command.head() == Some("check-sat") {
            in_case = false;
            if let Some(why) = refused.take() {
                let name = names.get(answers.len()).cloned().unwrap_or_default();
                if probe {
                    let sort = kind(&open_at(&commands[..at]));
                    eprintln!("Z3S {name} {sort}");
                    eprintln!("Z3K {name} refused steps=0 secs=0.0000 why={} {sort}", why.replace(' ', "_"));
                }
                answers.push((build::Answer::Unknown(format!("refused: {why}")), None, Took::default()));
                steps.push(0);
                long.push(true);
                continue;
            }
            if fresh {
                if !answers.is_empty() {
                    drop(builder);
                    context = build::Context::new();
                    builder = build::Builder::new(&context);
                }
                for command in open_at(&commands[..at]) {
                    builder.command(command)?;
                }
            }
            let mut took = Took::default();
            let clock = spent();
            let unlimited = std::env::var_os("SHARP_Z3_UNLIMITED").is_some();
            builder.limit(if unlimited { 0 } else { firsts.get(answers.len()).copied().unwrap_or(BUILD_STEPS) });
            let name = names.get(answers.len()).cloned().unwrap_or_default();
            let sort = if probe { format!("{} {}", kind(&open_at(&commands[..at])), builder.shape()) } else { String::new() };
            if probe {
                eprintln!("Z3S {name} {sort}");
            }
            if std::env::var_os("SHARP_Z3_DUMP").is_some() {
                for command in &commands[..=at.min(commands.len() - 1)] {
                    eprintln!("Z3D {command}");
                }
            }
            let began = spent();
            let mut answer = builder.check();
            let used = builder.used();
            let mut used = used;
            if !matches!(answer, build::Answer::Proven) && !builder.is_exact_text() {
                // A question that reads the digits of an int is asked again with them.
                let text = |command: &&Term| {
                    command.items().and_then(|items| items.get(1)).and_then(Term::name) != Some("int.text")
                        && command.to_string().contains("(int.text ")
                };
                let open = open_at(&commands[..at]);
                if open.iter().any(text) {
                    drop(builder);
                    context = build::Context::new();
                    builder = build::Builder::new(&context);
                    builder.exact_text();
                    for command in &open {
                        builder.command(command)?;
                    }
                    builder.limit(if unlimited { 0 } else { firsts.get(answers.len()).copied().unwrap_or(BUILD_STEPS) });
                    answer = builder.check();
                    used += builder.used();
                }
            }
            if probe {
                let verdict = match &answer {
                    build::Answer::Proven => "proven".to_owned(),
                    build::Answer::Broken(_) => "broken".to_owned(),
                    build::Answer::Unknown(why) => format!("open[{}]", why.replace(' ', "_")),
                };
                eprintln!("Z3K {name} {verdict} steps={used} secs={:.4} {sort}", spent() - began);
            }
            checked("first", used, spent() - clock);
            steps.push(used);
            long.push(used > u64::from(SAVE_STEPS) || matches!(answer, build::Answer::Unknown(_)));
            took.first = spent() - clock;
            if matches!(answer, build::Answer::Unknown(_)) {
                let case = &commands[opened + 1..at];
                let clock = spent();
                second += 1;
                builder.limit(SHORT_STEPS);
                for length in [1, 2, 3] {
                    let at_start = spent();
                    let Some(within) = builder.check_within(case, length)? else {
                        break;
                    };
                    checked("short", builder.used(), spent() - at_start);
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
                    context = build::Context::new();
                    builder = build::Builder::new(&context);
                    for command in open_at(&last[..asked[answers.len()]]) {
                        builder.command(command)?;
                    }
                    builder.limit(LAST_STEPS);
                    let again = spent();
                    answer = builder.check();
                    checked("full", builder.used(), spent() - again);
                    took.full = spent() - clock;
                }
            }
            if !unasked && proofs && matches!(answer, build::Answer::Proven) {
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
                    checked("second", builder.used(), spent() - clock);
                }
            }
            parts.solve += spent() - before;
            let checks = CHECKS.with(|held| std::mem::take(&mut *held.borrow_mut()));
            if proofs && std::env::var_os("SHARP_Z3_LOG").is_some() {
                let verdict = match &answer {
                    build::Answer::Proven => "proven",
                    build::Answer::Broken(_) => "broken",
                    build::Answer::Unknown(_) => "open",
                };
                let name = names.get(answers.len()).map_or("?", String::as_str);
                eprintln!("Z3C {name} {verdict}{checks}");
            }
            let mut shown = None;
            if matches!(&answer, build::Answer::Broken(values) if !values.is_empty()) && !shallow {
                // A list the solver finds is any length, so the value shown is the shortest it finds up to three.
                let case = &commands[opened + 1..at];
                builder.limit(SHORT_STEPS);
                for length in [1, 2, 3] {
                    match builder.check_within(case, length)? {
                        Some(build::Answer::Broken(values)) => {
                            answer = build::Answer::Broken(values);
                            break;
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
                let before = spent();
                let smaller = builder.smaller(&commands[opened + 1..at], SMALLER_STEPS);
                if let (Err(why), true) = (&smaller, std::env::var_os("SHARP_Z3_DUMP").is_some()) {
                    eprintln!("Z3Q error {why}");
                }
                if let Some(smaller) = smaller? {
                    answer = smaller;
                }
                parts.confirm += spent() - before;
            }
            if let build::Answer::Broken(values) = &answer {
                let before = spent();
                let confirmed = match written_cases.get(answers.len()) {
                    Some(case) if shallow && !values.is_empty() => {
                        builder.limit(SHORT_STEPS);
                        builder.confirm(&definitions, case)?
                    }
                    _ => true,
                };
                let lines = values.split('\n').filter_map(|line| line.split_once(" = "));
                let lines: Vec<String> = lines
                    .map(|(name, value)| {
                        let value =
                            if name.starts_with("trace!state") { printer.state(value) } else { printer.value(value) };
                        format!("{name} = {value}")
                    })
                    .collect();
                shown = confirmed.then(|| lines.join(", "));
                took.confirm = spent() - before;
                parts.confirm += spent() - before;
            }
            rounds.first += took.first;
            rounds.short += took.short;
            rounds.full += took.full;
            rounds.confirm += took.confirm;
            answers.push((answer, shown, took));
        } else if !fresh {
            if refused.is_some() && !matches!(command.head(), Some("push" | "pop")) {
                continue;
            }
            let started = spent();
            let told = builder.command(command);
            if std::env::var_os("SHARP_Z3_PROFILE").is_some() {
                let head = command.head().unwrap_or("?");
                let what = if matches!(head, "define-fun" | "declare-fun" | "declare-datatypes" | "assert") {
                    let name = command.items().and_then(|items| items.get(1)).and_then(Term::name).unwrap_or("");
                    let name = if name.starts_with("Sharp.") || name.starts_with("App.") { "(code)" } else { name };
                    format!("cmd:{head}:{}", name.chars().take(14).collect::<String>())
                } else {
                    format!("cmd:{head}")
                };
                build::profiled(&what, spent() - started);
            }
            if let Err(why) = told {
                if in_case {
                    refused = Some(why);
                } else if probe {
                    eprintln!("Z3G {}", why.replace(' ', "_"));
                }
            }
            parts.build += spent() - before;
        }
    }

    let mut slowest = Took::default();
    for (_, _, took) in &answers {
        if took.all() > slowest.all() {
            slowest = *took;
        }
    }
    let mut first = 0;
    let failing = counts
        .iter()
        .map(|&count| {
            let mine = first..first + count;
            first += count;
            mine.enumerate()
                .filter_map(|(at, place)| {
                    let (answer, shown, _) = answers.get(place)?;
                    let ended = match answer {
                        build::Answer::Proven => return None,
                        build::Answer::Broken(_) => Ended::Broken(shown.clone()),
                        build::Answer::Unknown(why) => Ended::Unknown(why.clone()),
                    };
                    let case = written_cases.get(place);
                    let goal = case.and_then(|case| printer.goal(&case.iter().cloned().collect::<Vec<_>>()));

                    Some(Failing { at, ended, goal })
                })
                .collect()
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
    drop(context);
    term::forget();
    parts.context += spent() - before;

    let cases = counts.iter().sum();
    Ok(Solved {
        parts,
        long,
        laws: ended,
        failing,
        slowest,
        wall: wall.elapsed().as_secs_f64(),
        processor: spent() - started,
        cases,
    })
}
