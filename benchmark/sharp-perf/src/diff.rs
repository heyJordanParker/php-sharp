//! The functions that gained instructions between two commits' profiles, as rustc-perf's `profile_local` compares two
//! builds, from the costliest functions the history kept for each.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::Result;
use anyhow::bail;

use crate::history;
use crate::result::Suite;
use crate::result::grouped;

/// How many functions a diff prints.
const SHOWN: usize = 20;

/// Each function whose own instructions changed, the largest gain first, with its change.
pub fn changes(before: &BTreeMap<String, u64>, after: &BTreeMap<String, u64>) -> Vec<(i64, String)> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort();
    names.dedup();
    let mut changes: Vec<(i64, String)> = names
        .into_iter()
        .map(|name| {
            let now = after.get(name).copied().unwrap_or(0) as i64;
            let then = before.get(name).copied().unwrap_or(0) as i64;
            (now - then, name.clone())
        })
        .filter(|(change, _)| *change != 0)
        .collect();
    changes.sort_by(|left, right| right.0.cmp(&left.0).then_with(|| left.1.cmp(&right.1)));
    changes
}

/// The lines of a diff: the functions that gained, then the ones that lost the most, each as `+1,812  function`.
pub fn lines(before: &BTreeMap<String, u64>, after: &BTreeMap<String, u64>) -> Vec<String> {
    let changes = changes(before, after);
    let gained = changes.iter().filter(|(change, _)| *change > 0).take(SHOWN);
    let lost = changes.iter().rev().filter(|(change, _)| *change < 0).take(SHOWN / 4);
    gained
        .chain(lost)
        .map(|(change, name)| format!("{}{}  {name}", if *change > 0 { "+" } else { "" }, grouped(*change as f64)))
        .collect()
}

pub fn run(suite: Suite, database: &Path, before: &str, after: &str) -> Result<()> {
    let mut found = Vec::new();
    for commit in [before, after] {
        match history::functions(database, suite, commit)? {
            Some(functions) => found.push(functions),
            None => bail!("the history holds no {} run of {commit}, so there is no profile to diff", suite.name()),
        }
    }
    let mut stdout = std::io::stdout().lock();
    for line in lines(&found[0], &found[1]) {
        writeln!(stdout, "{line}")?;
    }
    Ok(())
}
