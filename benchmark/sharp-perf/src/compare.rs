//! Whether a commit's counts rose past their noise, as rustc-perf's `compare` decides it: each count against the median of
//! the last master commits' counts, with a bar of its own, and the larger of that and the spread of the runs.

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

/// How many master commits the baseline is the median of.
const BASELINE: usize = 10;

/// One count that passed its bar.
pub struct Rise {
    pub row: String,
    pub line: String,
}

pub fn run(suite: Suite, database: &Path, result: &Path, messages: Option<&Path>) -> Result<ExitCode> {
    let now = read(result)?;
    if now.suite != suite {
        anyhow::bail!("{} holds a {} result, not a {} one", result.display(), now.suite.name(), suite.name());
    }
    let past = history::last(database, suite, &now.commit, BASELINE)?;
    let mut out = std::io::stdout().lock();
    if past.is_empty() {
        writeln!(out, "{}: no master commit counted yet, so there is nothing to compare with", suite.name())?;
        return Ok(ExitCode::SUCCESS);
    }
    let rises = rises(&now, &past, &mut out)?;
    let accepted = messages.map(std::fs::read_to_string).transpose()?.unwrap_or_default();
    let mut refused = false;
    for rise in &rises {
        let wanted = accepted.lines().any(|line| line.starts_with(&format!("Speed rise: {},", rise.row)));
        writeln!(out, "{}{}", if wanted { "wanted: " } else { "Speed rise: " }, rise.line)?;
        refused |= !wanted;
    }
    if refused {
        if let Some(functions) = history::functions(database, suite, &past[0].commit)? {
            writeln!(out, "Functions that gained instructions since {}:", past[0].commit)?;
            for line in diff::lines(&functions, &now.functions) {
                writeln!(out, "  {line}")?;
            }
        }
        writeln!(out, "If the rise is wanted, a commit message says why on a line `Speed rise: <row>, <why>`.")?;
    }
    summarize(&rises)?;
    Ok(if refused { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

/// Prints each count beside the median of the past commits', and gives the ones past their bar.
pub fn rises(now: &Counted, past: &[Past], out: &mut impl Write) -> Result<Vec<Rise>> {
    let suite = now.suite.name();
    let mut rises = Vec::new();
    for (name, metric) in &now.metrics {
        let before: Vec<f64> = past.iter().filter_map(|run| run.metrics.get(name)).map(|metric| metric.value).collect();
        if before.is_empty() {
            writeln!(out, "{suite}  {} {name}  no master commit counted it yet", grouped(metric.value))?;
            continue;
        }
        let base = median(before);
        let spreads: Vec<f64> =
            past.iter().filter_map(|run| run.metrics.get(name)).map(|metric| metric.spread).collect();
        let noise = 1.0 + median(spreads).max(metric.spread) / 100.0;
        let growth = metric.value / base;
        let verdict = match metric.bar {
            Some(bar) if growth > bar.max(noise) => "rise",
            Some(_) => "within noise",
            None => "shown",
        };
        writeln!(
            out,
            "{suite}  {} {name}  master {} (median of {})  {:+.1}%  {verdict}",
            grouped(metric.value),
            grouped(base),
            past.len(),
            (growth - 1.0) * 100.0
        )?;
        if verdict == "rise" {
            let row = format!("{suite}.{name}");
            let line = format!(
                "{row}: {} is {:.4} times the {} the last {} master commits counted.",
                grouped(metric.value),
                growth,
                grouped(base),
                past.len()
            );
            rises.push(Rise { row, line });
        }
    }
    Ok(rises)
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len() % 2 == 1 { values[middle] } else { (values[middle - 1] + values[middle]) / 2.0 }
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
