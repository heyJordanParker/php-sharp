//! Every master commit's counts, in one SQLite file, which CI keeps as an artifact. A run is one suite counted on one
//! commit: its metrics, and the costliest functions it profiled.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::result::Counted;
use crate::result::Metric;
use crate::result::Suite;
use crate::result::read;

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS runs (
        id INTEGER PRIMARY KEY,
        commit_sha TEXT NOT NULL,
        suite TEXT NOT NULL,
        platform TEXT NOT NULL,
        UNIQUE (commit_sha, suite)
    );
    CREATE TABLE IF NOT EXISTS metrics (
        run INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        value REAL NOT NULL,
        spread REAL NOT NULL,
        bar REAL,
        PRIMARY KEY (run, name)
    );
    CREATE TABLE IF NOT EXISTS functions (
        run INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        instructions INTEGER NOT NULL,
        PRIMARY KEY (run, name)
    );
";

/// What one earlier commit counted.
pub struct Past {
    pub commit: String,
    pub metrics: BTreeMap<String, Metric>,
}

fn open(database: &Path) -> Result<Connection> {
    let connection =
        Connection::open(database).with_context(|| format!("sharp-perf can't open {}", database.display()))?;
    connection.pragma_update(None, "foreign_keys", true)?;
    connection.execute_batch(SCHEMA)?;
    Ok(connection)
}

/// Adds each result as its commit's run of its suite, in place of the run the commit already has. A result whose compared
/// count is nothing is refused before anything is written, so one broken count never becomes a baseline.
pub fn add(database: &Path, results: &[std::path::PathBuf]) -> Result<()> {
    let results = results.iter().map(|path| read(path)).collect::<Result<Vec<Counted>>>()?;
    for counted in &results {
        for (name, metric) in &counted.metrics {
            if metric.bar.is_some() && !metric.zero_ok && metric.value <= 0.0 {
                bail!(
                    "{} counted {} {} on {}; the run measured nothing, so the history keeps none of it",
                    counted.suite.name(),
                    name,
                    metric.value,
                    counted.commit
                );
            }
        }
    }
    let mut connection = open(database)?;
    let transaction = connection.transaction()?;
    for counted in &results {
        let suite = counted.suite.name();
        transaction.execute("DELETE FROM runs WHERE commit_sha = ?1 AND suite = ?2", params![counted.commit, suite])?;
        transaction.execute(
            "INSERT INTO runs (commit_sha, suite, platform) VALUES (?1, ?2, ?3)",
            params![counted.commit, suite, counted.platform],
        )?;
        let run = transaction.last_insert_rowid();
        for (name, metric) in &counted.metrics {
            transaction.execute(
                "INSERT INTO metrics (run, name, value, spread, bar) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![run, name, metric.value, metric.spread, metric.bar],
            )?;
        }
        for (name, instructions) in &counted.functions {
            transaction.execute(
                "INSERT INTO functions (run, name, instructions) VALUES (?1, ?2, ?3)",
                params![run, name, i64::try_from(*instructions)?],
            )?;
        }
    }
    transaction.commit()?;
    Ok(())
}

/// The newest `count` runs of `suite` that are not `commit`'s, newest first. A history that doesn't exist yet has none.
pub fn last(database: &Path, suite: Suite, commit: &str, count: usize) -> Result<Vec<Past>> {
    if !database.exists() {
        return Ok(Vec::new());
    }
    let connection = open(database)?;
    let mut runs = connection
        .prepare("SELECT id, commit_sha FROM runs WHERE suite = ?1 AND commit_sha != ?2 ORDER BY id DESC LIMIT ?3")?;
    let runs = runs
        .query_map(params![suite.name(), commit, i64::try_from(count)?], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut past = Vec::new();
    for (run, commit) in runs {
        let mut statement = connection.prepare("SELECT name, value, spread, bar FROM metrics WHERE run = ?1")?;
        let metrics = statement
            .query_map(params![run], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Metric { value: row.get(1)?, spread: row.get(2)?, bar: row.get(3)?, zero_ok: false, floor: 0.0 },
                ))
            })?
            .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
        past.push(Past { commit, metrics });
    }
    Ok(past)
}

/// The functions `commit` profiled for `suite`, none when the history holds no run of it.
pub fn functions(database: &Path, suite: Suite, commit: &str) -> Result<Option<BTreeMap<String, u64>>> {
    if !database.exists() {
        return Ok(None);
    }
    let connection = open(database)?;
    let run: Option<i64> = connection
        .query_row("SELECT id FROM runs WHERE suite = ?1 AND commit_sha = ?2", params![suite.name(), commit], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(run) = run else { return Ok(None) };
    let mut statement = connection.prepare("SELECT name, instructions FROM functions WHERE run = ?1")?;
    let functions = statement
        .query_map(params![run], |row| {
            Ok((row.get::<_, String>(0)?, u64::try_from(row.get::<_, i64>(1)?).unwrap_or(0)))
        })?
        .collect::<rusqlite::Result<BTreeMap<_, _>>>()?;
    Ok(Some(functions))
}
