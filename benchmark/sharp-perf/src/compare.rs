//! Whether a commit's counts rose past their noise, as rustc-perf's `compare` decides it: each count against the counts
//! of the commit it builds on, with a bar of its own, and the larger of that and the spread of the runs. On master a
//! run is also compared with the last release's counts, so rises that each stay under the bar can't add up unseen.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use anyhow::Result;

use crate::diff;
use crate::history;
use crate::history::Past;
use crate::result::Counted;
use crate::result::Suite;
use crate::result::grouped;
use crate::result::read;

/// One count that passed its bar.
pub struct Rise {
    pub row: String,
    pub line: String,
}

/// What a result is compared with.
pub enum Baseline<'path> {
    /// The counts the history file keeps for the master commit a change builds on, and for the last release when given.
    History { database: &'path Path, base: &'path str, release: Option<Release<'path>> },
    /// One earlier result, as a builder compares a change with its base on one project.
    Result(&'path Path),
}

/// The last release, whose counts a master run is compared with too.
pub struct Release<'path> {
    pub commit: &'path str,
    /// The messages of the commits since it, whose `Speed rise:` lines say a rise is wanted.
    pub messages: Option<&'path Path>,
}

pub fn run(suite: Suite, baseline: &Baseline<'_>, result: &Path, messages: Option<&Path>) -> Result<ExitCode> {
    let now = read(result)?;
    if now.suite != suite {
        anyhow::bail!("{} holds a {} result, not a {} one", result.display(), now.suite.name(), suite.name());
    }
    let (past, functions) = match baseline {
        Baseline::History { database, base, .. } => {
            let past = history::at(database, suite, base)?;
            let functions = match &past {
                Some(base) => history::functions(database, suite, &base.commit)?,
                None => None,
            };
            (past, functions)
        }
        Baseline::Result(path) => {
            let before = read(path)?;
            if before.suite != suite {
                anyhow::bail!("{} holds a {} result, not a {} one", path.display(), before.suite.name(), suite.name());
            }
            let functions = Some(before.functions.clone());
            (Some(Past { commit: before.commit, metrics: before.metrics }), functions)
        }
    };
    let mut out = std::io::stdout().lock();
    let Some(past) = past else {
        writeln!(
            out,
            "{}: master has not counted the commit this builds on yet, so there is nothing to compare with",
            suite.name()
        )?;
        return Ok(ExitCode::SUCCESS);
    };
    let rises = rises(&now, &past, matches!(baseline, Baseline::History { .. }), &mut out)?;
    let mut refused = report(&rises, messages, &past.commit, functions.as_ref(), &now, &mut out)?;
    let mut all = rises;
    if let Baseline::History { database, release: Some(release), .. } = baseline {
        match history::at(database, suite, release.commit)? {
            Some(last) => {
                let drift = rises_since(&now, &last, "the last release", &mut out)?;
                let functions = history::functions(database, suite, &last.commit)?;
                refused |= report(&drift, release.messages, &last.commit, functions.as_ref(), &now, &mut out)?;
                all.extend(drift);
            }
            None => writeln!(
                out,
                "{}: master has not counted the last release yet, so there is nothing to compare with",
                suite.name()
            )?,
        }
    }
    summarize(&all)?;
    Ok(if refused { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Prints each rise as wanted or refused, and for a refused one the functions that gained instructions since `since`.
/// Whether one was refused.
fn report(
    rises: &[Rise],
    messages: Option<&Path>,
    since: &str,
    functions: Option<&std::collections::BTreeMap<String, u64>>,
    now: &Counted,
    out: &mut impl Write,
) -> Result<bool> {
    let accepted = messages.map(std::fs::read_to_string).transpose()?.unwrap_or_default();
    let mut refused = false;
    for rise in rises {
        let wanted = accepted.lines().any(|line| line.starts_with(&format!("Speed rise: {},", rise.row)));
        writeln!(out, "{}{}", if wanted { "wanted: " } else { "Speed rise: " }, rise.line)?;
        refused |= !wanted;
    }
    if refused {
        if let Some(functions) = functions {
            writeln!(out, "Functions that gained instructions since {since}:")?;
            for line in diff::lines(functions, &now.functions) {
                writeln!(out, "  {line}")?;
            }
        }
        writeln!(out, "If the rise is wanted, a commit message says why on a line `Speed rise: <row>, <why>`.")?;
    }
    Ok(refused)
}

/// Prints each count beside the one `past` counted, and gives the ones past their bar.
/// With `lost`, a count that every one of the last commits kept and this one lacks is a rise too, as a law that is no
/// longer judged.
pub fn rises(now: &Counted, past: &Past, lost: bool, out: &mut impl Write) -> Result<Vec<Rise>> {
    rises_of(now, past, lost, "the commit it builds on", out)
}

/// Prints each count beside the one `past` counted, which `what` names, and gives the ones past their bar.
pub fn rises_since(now: &Counted, past: &Past, what: &str, out: &mut impl Write) -> Result<Vec<Rise>> {
    rises_of(now, past, false, what, out)
}

fn rises_of(now: &Counted, past: &Past, lost: bool, what: &str, out: &mut impl Write) -> Result<Vec<Rise>> {
    let suite = now.suite.name();
    let mut rises = Vec::new();
    for (name, metric) in &now.metrics {
        let Some(before) = past.metrics.get(name) else {
            writeln!(out, "{suite}  {} {name}  {what} did not count it", grouped(metric.value))?;
            continue;
        };
        let base = before.value;
        let noise = 1.0 + before.spread.max(metric.spread) / 100.0;
        let growth = metric.value / base;
        let verdict = match metric.bar {
            Some(bar) if growth > bar.max(noise) && metric.value - base > metric.floor => "rise",
            Some(_) => "within noise",
            None => "shown",
        };
        writeln!(
            out,
            "{suite}  {} {name}  base {}  {:+.1}%  {verdict}",
            grouped(metric.value),
            grouped(base),
            (growth - 1.0) * 100.0
        )?;
        if verdict == "rise" {
            let row = format!("{suite}.{name}");
            let line = format!(
                "{row}: {} is {:.4} times the {} {what} counted.",
                grouped(metric.value),
                growth,
                grouped(base)
            );
            rises.push(Rise { row, line });
        }
    }
    if lost {
        for (name, metric) in &past.metrics {
            if metric.bar.is_some() && !now.metrics.contains_key(name) {
                let row = format!("{suite}.{name}");
                let line = format!("{row}: no longer counted, though {what} counted it.");
                writeln!(out, "{suite}  {name}  the base counted it, this run did not  rise")?;
                rises.push(Rise { row, line });
            }
        }
    }
    Ok(rises)
}

/// Writes each rise into the run's step summary, when CI gives one.
fn summarize(rises: &[Rise]) -> Result<()> {
    let Some(path) = std::env::var_os("GITHUB_STEP_SUMMARY") else { return Ok(()) };
    let mut summary = std::fs::OpenOptions::new().append(true).create(true).open(path)?;
    for rise in rises {
        writeln!(summary, "- Speed rise: {}", rise.line)?;
    }
    Ok(())
}
