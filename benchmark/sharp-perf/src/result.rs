//! What a suite counts, as the JSON file `collect` writes, `history` keeps and `compare` reads.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use clap::ValueEnum;
use serde::Deserialize;
use serde::Serialize;

/// A group of counts that one run measures together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Suite {
    /// What a server request costs php-http, in instructions.
    Request,
    /// What each command-line program costs beside its Rust twin.
    Cli,
    /// What proving and compiling cost: each law's heartbeats, and the instructions of an edit.
    Compiler,
}

impl Suite {
    pub fn name(self) -> &'static str {
        match self {
            Suite::Request => "request",
            Suite::Cli => "cli",
            Suite::Compiler => "compiler",
        }
    }
}

/// One number a suite counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Metric {
    pub value: f64,
    /// The range of the runs that made `value`, over `value`, in percent.
    pub spread: f64,
    /// How many times `value` the next commit's may be before it is a rise, none for a number that is only shown.
    pub bar: Option<f64>,
    /// Whether 0 is a healthy count, as a law's thousand heartbeats and the laws no longer proved are, and no refusal.
    #[serde(default)]
    pub zero_ok: bool,
    /// How far above the median `value` must be, besides the bar, to be a rise: the noise of a count as small as a law's.
    #[serde(default)]
    pub floor: f64,
}

/// What one run of a suite counted on one commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Counted {
    pub suite: Suite,
    pub commit: String,
    pub platform: String,
    pub metrics: BTreeMap<String, Metric>,
    /// The costliest functions of the run, each with its own instructions, which a diff of two commits compares.
    pub functions: BTreeMap<String, u64>,
}

/// The commit a run counts: the one named, else the one CI runs on.
pub fn commit(named: Option<String>) -> Result<String> {
    match named.or_else(|| std::env::var("GITHUB_SHA").ok()) {
        Some(commit) if !commit.is_empty() => Ok(commit),
        _ => bail!("no commit to count: pass --commit <sha>, or run where GITHUB_SHA is set"),
    }
}

/// The processor the counts ran on, as the kernel names it.
pub fn platform() -> String {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    cpuinfo
        .lines()
        .find_map(|line| line.strip_prefix("model name"))
        .and_then(|rest| rest.split_once(':'))
        .map_or_else(|| std::env::consts::ARCH.to_owned(), |(_, model)| model.trim().to_owned())
}

pub fn write(path: &Path, counted: &Counted) -> Result<()> {
    let json = serde_json::to_string_pretty(counted)?;
    std::fs::write(path, json + "\n").with_context(|| format!("sharp-perf can't write {}", path.display()))
}

pub fn read(path: &Path) -> Result<Counted> {
    let json = std::fs::read_to_string(path).with_context(|| format!("sharp-perf can't read {}", path.display()))?;
    serde_json::from_str(&json).with_context(|| format!("{} is no result sharp-perf wrote", path.display()))
}

/// A number with its thousands separated, as the commit messages and the output write counts.
pub fn grouped(value: f64) -> String {
    let digits = format!("{:.0}", value.abs());
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if value < 0.0 { format!("-{grouped}") } else { grouped }
}
