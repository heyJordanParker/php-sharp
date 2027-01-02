//! Asks the questions of one job, and reads how each of its laws ended.

#![allow(clippy::float_arithmetic)]

use std::sync::Mutex;
use std::sync::PoisonError;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_hash::HashSetExt as _;
use serde::Deserialize;
use serde::Serialize;

use super::build;
use super::build::Answer;
use super::build::Asked;
use super::shown::Shown;
use super::small::Small;
use super::term;
use super::term::Term;

/// How many steps of the solver a case of a law may take to prove it, and as many to find the values that break it. A
/// law that multiplies unknowns can ask for a proof that no procedure finds, so a build that waited for each answer could
/// wait forever: Dafny stops a proof by the same count, its resource limit. It counts steps and never time, so a law ends
/// the same way on every machine.
const CASE_STEPS: u64 = 1_282_000;

/// The steps a case may take to be proven from what its own calls give, before the calls those make are told too.
const NEAR_STEPS: u64 = 25_000;

/// The steps of the check whether the facts of a proven case contradict each other, beside as many as its proof took: a
/// proof that rests on a contradiction met it within those.
const CONTRADICTION_STEPS: u64 = 1_000;
/// The most steps that check takes.
const MOST_CONTRADICTION_STEPS: u64 = 25_000;

/// How one case of a law ended that is not proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Ended {
    /// The values of the case's names that break it, where they are confirmed.
    Broken(Option<String>),
    /// Neither a proof nor a value that breaks it was found, and why.
    Unknown(String),
}

/// A case of a law that is not proven.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Failing {
    /// Its place among the law's cases.
    pub(crate) at: usize,
    pub(crate) ended: Ended,
    /// What is still to show of it, in PHP#.
    pub(crate) goal: Option<String>,
}

/// How one law ended.
pub(crate) struct Solved {
    /// Each case that is not proven, in their order.
    pub(crate) failing: Vec<Failing>,
    pub(crate) cases: usize,
    /// The steps and the processor seconds the solver took for it.
    pub(crate) steps: u64,
    pub(crate) seconds: f64,
}

impl Solved {
    /// Whether the solver proved each of its cases, of which it has one at least.
    pub(crate) fn is_proven(&self) -> bool {
        self.cases > 0 && self.failing.is_empty()
    }
}

/// Whether the solver gave up for `why` because it took all the steps it had.
pub(crate) fn is_out_of_steps(why: &str) -> bool {
    why == "canceled" || why.contains("resource limit")
}

/// The processor seconds this thread spent, so far.
fn spent() -> f64 {
    #[cfg(unix)]
    {
        let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: the clock writes one `timespec`.
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };

        time.tv_sec as f64 + time.tv_nsec as f64 / 1e9
    }
    #[cfg(not(unix))]
    {
        0.0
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

/// The commands before each `push` of `commands` outside every scope: what each case can use.
fn shared(commands: &[Term]) -> Vec<&Term> {
    let mut depth = 0usize;
    commands
        .iter()
        .filter(|command| match command.head() {
            Some("push") => {
                depth += 1;
                false
            }
            Some("pop") => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

fn is_definition(command: &Term) -> bool {
    matches!(command.head(), Some("define-fun" | "define-fun-rec" | "declare-fun-rec"))
}

/// The solver of a job, with what every case of it can use.
struct Asker<'job> {
    shared: Vec<&'job Term>,
    builder: build::Builder,
    /// Keeps the builder's terms until it is gone.
    _context: build::Context,
}

impl<'job> Asker<'job> {
    /// A solver told `shared`. With `exact`, the text of an int is its digits.
    fn new(shared: Vec<&'job Term>, exact: bool) -> Result<Self, String> {
        let context = build::Context::new();
        let mut builder = build::Builder::new(&context, exact);
        for command in &shared {
            builder.command(command)?;
        }

        Ok(Asker { shared, builder, _context: context })
    }

    /// Opens the scope of `case` and asks it, within `left` steps, which its own come out of.
    fn ask(&mut self, case: &[Term], left: &mut u64) -> Result<Answer, String> {
        self.builder.open(case)?;

        Ok(self.builder.check(Asked::Proof, left))
    }
}

/// Whether `case`, or a definition of `shared`, writes the text of an int.
fn writes_int(shared: &[&Term], case: &[Term]) -> bool {
    shared.iter().copied().filter(|command| command.declares() != Some("int.text")).chain(case).any(|command| {
        let mut named = HashSet::new();
        command.atoms(&mut named);
        named.contains("int.text")
    })
}

/// Each function of `written` that gives a value the solver knows no more of than that equal arguments give equal ones,
/// with each definition that calls one.
fn unknown_functions(written: &[Term]) -> HashSet<&str> {
    let mut unknown = HashSet::new();
    for command in written {
        let (Some(name), Some(items)) = (command.declares(), command.items()) else {
            continue;
        };
        let rests = match (command.head(), items) {
            (Some("declare-fun"), [_, _, _, gives]) => matches!(gives.name(), Some("Int" | "Bool" | "String")),
            (Some("define-fun" | "define-fun-rec"), [.., body]) => names_one(body, &unknown),
            _ => false,
        };
        if rests {
            unknown.insert(name);
        }
    }

    unknown
}

fn names_one(term: &Term, of: &HashSet<&str>) -> bool {
    let mut named = HashSet::new();
    term.atoms(&mut named);

    !named.is_disjoint(of)
}

/// Which types have no value, as a class whose constructor always throws, by what the facts of a constant of each say.
/// Every law over a type states the same of it, so each type is asked once.
#[derive(Default)]
pub(crate) struct Empty(Mutex<HashMap<String, bool>>);

impl Empty {
    /// Whether no value is as `facts` say of the constant `name`.
    fn is(&self, builder: &mut build::Builder, name: &str, facts: &[&Term]) -> Result<bool, String> {
        let of: String = facts.iter().map(|fact| fact.named_as(name, "_").to_string()).collect();
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(&of).copied();
        if let Some(known) = known {
            return Ok(known);
        }
        let facts: Vec<Term> = facts.iter().copied().cloned().collect();
        let empty = builder.refuses(&facts, &mut MOST_CONTRADICTION_STEPS.clone())?;
        self.0.lock().unwrap_or_else(PoisonError::into_inner).insert(of, empty);

        Ok(empty)
    }
}

/// Asks the commands of one job, whose laws have `counts` cases each, and gives how each law ended, in their order.
/// Where the job `proofs` laws, a proof from facts that contradict each other is none.
pub(crate) fn ask(written: &[Term], counts: &[usize], proofs: bool, empty: &Empty) -> Result<Vec<Solved>, String> {
    let unfolded = term::unfold(written.to_vec());
    let definitions: Vec<Term> = written.iter().filter(|command| is_definition(command)).cloned().collect();
    let printer = Shown::new(written);
    let small = Small::new(written);
    // A value found where a method is written out only a few calls deep, or a fold is told by what it holds, is checked
    // against the whole method.
    let shallow = unfolded.iter().any(|command| {
        command.head() == Some("define-over") || command.declares().is_some_and(|name| name.ends_with("!step"))
    });

    let unknown = unknown_functions(written);

    let mut asker = Asker::new(shared(&unfolded), false)?;
    let mut exact: Option<Asker<'_>> = None;
    let mut cases = cases_of(&unfolded).into_iter().zip(cases_of(written));
    let mut solved = Vec::with_capacity(counts.len());
    for &count in counts {
        let began = spent();
        let mut steps = 0;
        let mut failing = Vec::new();
        for (at, (case, as_written)) in cases.by_ref().take(count).enumerate() {
            let mut left = CASE_STEPS;
            let mut asking = &mut asker;
            // Most proofs need a method unfolded only at the calls the case names, and take the fewest steps among those
            // facts alone.
            let near: Vec<Term> = case.iter().filter(|command| command.head() != Some(term::DEEPER)).cloned().collect();
            let mut answer = None;
            let mut case = case;
            if near.len() < case.len() {
                let mut few = NEAR_STEPS;
                let found = asking.ask(&near, &mut few)?;
                left -= NEAR_STEPS - few;
                if matches!(found, Answer::Proven) {
                    case = &near;
                    answer = Some(found);
                }
            }
            let mut answer = match answer {
                Some(answer) => answer,
                None => asking.ask(case, &mut left)?,
            };
            // The text of an int is a function of it that nothing more is known of, until a question is not proven so.
            if !matches!(answer, Answer::Proven) && writes_int(&asking.shared, case) {
                if exact.is_none() {
                    exact = Some(Asker::new(shared(&unfolded), true)?);
                }
                if let Some(exact) = &mut exact {
                    asking = exact;
                    answer = asking.ask(case, &mut left)?;
                }
            }
            let taken = CASE_STEPS - left;
            steps += taken;
            if proofs
                && !matches!(answer, Answer::Proven)
                && let Some(values) = small.breaking(as_written)
            {
                let values = values.iter().map(|(name, value)| (name.as_str(), value.as_str()));
                let ended = Ended::Broken(Some(written_out(&printer, values)));
                failing.push(Failing { at, ended, goal: printer.goal(as_written) });
                continue;
            }
            // Values that break the case are another question, so a case that took each step to prove still gets them.
            let mut left = CASE_STEPS;
            let builder = &mut asking.builder;
            // Values found where the solver knew less than the case says are checked against all of it.
            let unsure = shallow || !matches!(answer, Answer::Broken(_));
            let mut short = None;
            if matches!(answer, Answer::Unknown(_)) {
                // A false law over lists of any length often shows on short ones.
                for length in 1..=3 {
                    let Some(within) = builder.check_within(case, length, &mut left)? else {
                        break;
                    };
                    if matches!(within, Answer::Broken(_)) {
                        answer = within;
                        short = Some(length);
                        break;
                    }
                }
            }
            if proofs && matches!(answer, Answer::Proven) && states(&asking.shared, case) {
                let contradicts = match builder.types_alone(case) {
                    // Each constant has values of its own, so only a type with none contradicts.
                    Some(types) => types
                        .iter()
                        .try_fold(false, |no_value, (name, facts)| Ok(no_value || empty.is(builder, name, facts)?)),
                    None => {
                        let mut left = MOST_CONTRADICTION_STEPS.min(CONTRADICTION_STEPS + taken);
                        builder.contradicts(case, &mut left)
                    }
                };
                if contradicts? {
                    answer = Answer::Unknown("the facts of its question contradict each other".to_owned());
                }
            }
            let ended = match answer {
                Answer::Proven => continue,
                Answer::Unknown(why) => Ended::Unknown(why),
                // The solver picks what a function it does not know gives, so its values can break no law of the code.
                Answer::Broken(_) if as_written.iter().any(|command| names_one(command, &unknown)) => {
                    Ended::Broken(None)
                }
                Answer::Broken(values) => {
                    let smallest = if values.is_empty() { None } else { builder.smallest(case, short, &mut left)? };
                    let mut broken = None;
                    for values in smallest.iter().chain([&values]) {
                        let mut left = CASE_STEPS;
                        // The smallest were looked for where equal arrays can be two, so each is checked.
                        let confirmed = (!unsure && smallest.is_none())
                            || values.is_empty()
                            || builder.confirm(&definitions, as_written, values, &mut left)?;
                        // A value deeper than any the solver was told of can be one that no program makes.
                        let text = written_out(
                            &printer,
                            values.iter().map(|value| (value.name.as_str(), value.text.as_str())),
                        );
                        if confirmed && !text.contains(build::BASE) {
                            broken = Some(text);
                            break;
                        }
                    }
                    Ended::Broken(broken)
                }
            };
            steps += CASE_STEPS - left;
            failing.push(Failing { at, ended, goal: printer.goal(as_written) });
        }
        solved.push(Solved { failing, cases: count, steps, seconds: spent() - began });
    }
    term::forget();

    Ok(solved)
}

/// Whether what `case` and `shared` hold beside the claim states a fact, or defines a method that calls itself and so
/// states one for each call: only those can contradict each other.
fn states(shared: &[&Term], case: &[Term]) -> bool {
    let facts = case.split_last().map_or(&[][..], |(_, facts)| facts);

    shared
        .iter()
        .copied()
        .chain(facts)
        .any(|command| matches!(command.head(), Some("assert" | "define-over" | "define-fun-rec" | "declare-fun-rec")))
}

/// Each of `values`, a name and what the solver prints for it, as PHP# writes it.
fn written_out<'value>(printer: &Shown, values: impl Iterator<Item = (&'value str, &'value str)>) -> String {
    let lines: Vec<String> = values
        .map(|(name, value)| {
            let written = if name.starts_with("trace!state") { printer.state(value) } else { printer.value(value) };
            format!("{name} = {written}")
        })
        .collect();

    lines.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How a law ended whose one case is `claim`, over the int `name` for which `facts` hold.
    fn ends(name: &str, facts: &str, claim: &str, empty: &Empty) -> Result<bool, String> {
        let case = format!("(push 1) (declare-const {name} Int) {facts} (assert (not {claim})) (check-sat) (pop 1)");
        let solved = ask(&term::parse(&case)?, &[1], true, empty)?;

        Ok(solved[0].is_proven())
    }

    #[test]
    fn each_type_is_asked_once_whether_it_has_a_value() {
        let empty = Empty::default();
        let asked = || empty.0.lock().unwrap_or_else(PoisonError::into_inner).clone();

        assert_eq!(ends("a", "(assert (<= 0 a)) (assert (<= a 9))", "(< a 10)", &empty), Ok(true));
        assert_eq!(asked().len(), 1);
        assert_eq!(ends("b", "(assert (<= 0 b)) (assert (<= b 9))", "(> b (- 1))", &empty), Ok(true));
        assert_eq!(asked().len(), 1);

        // Each fact alone has a value, and the two together have none.
        assert_eq!(ends("c", "(assert (<= 9 c)) (assert (<= c 0))", "(= c 5)", &empty), Ok(false));
        assert_eq!(ends("d", "(assert (<= 9 d)) (assert (<= d 0))", "(= d 6)", &empty), Ok(false));
        assert_eq!(asked().into_values().filter(|empty| *empty).count(), 1);
        assert_eq!(asked().len(), 2);
    }
}
