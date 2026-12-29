//! Runs a suite's target under valgrind and reads what it counted. Every suite starts valgrind through [`valgrind`], with
//! `--trace-children=yes` so a server that forks workers is counted in all of them, and reads its output through [`parse`],
//! which takes callgrind's files and cachegrind's alike.

pub mod cli;
pub mod compiler;
pub mod request;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;

/// How many of a run's costliest functions the history keeps for [`crate::diff`].
const KEPT_FUNCTIONS: usize = 500;

/// What one valgrind run counted: each function's own instructions, from every process it started.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Profile {
    pub functions: BTreeMap<String, u64>,
}

impl Profile {
    pub fn total(&self) -> u64 {
        self.functions.values().sum()
    }

    /// The costliest functions, which are what a diff of two commits compares.
    pub fn costliest(&self) -> BTreeMap<String, u64> {
        let mut ranked: Vec<(&String, &u64)> = self.functions.iter().collect();
        ranked.sort_by(|left, right| right.1.cmp(left.1).then_with(|| left.0.cmp(right.0)));
        ranked.into_iter().take(KEPT_FUNCTIONS).map(|(name, cost)| (name.clone(), *cost)).collect()
    }

    fn add(&mut self, name: &str, cost: u64) {
        *self.functions.entry(name.to_owned()).or_default() += cost;
    }
}

/// Runs `command` to its end, and stops with its output when it fails.
pub fn run(command: &mut Command) -> Result<()> {
    let output = mago_database::process::output(command)
        .with_context(|| format!("sharp-perf can't start {:?}", command.get_program()))?;
    if !output.status.success() {
        bail!(
            "{:?} failed:\n{}{}",
            command.get_program(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

/// The valgrind tools a suite counts with.
#[derive(Debug, Clone, Copy)]
pub enum Tool {
    /// callgrind, which keeps each function's own count, collecting nothing until the target switches it on when `window`.
    Callgrind { window: bool },
    /// cachegrind with no cache simulation, which counts the instructions of a target that runs for a while in half
    /// the time, and keeps each function's own count too.
    Cachegrind,
}

/// A valgrind command that counts the instructions of every process its target starts: `--trace-children=yes` follows
/// them, `--fair-sched=yes` runs the target's threads in turn, and each process writes its `.out` file into `folder`.
pub fn valgrind(folder: &Path, tool: Tool) -> Command {
    let mut command = Command::new("valgrind");
    command.args(["-q", "--trace-children=yes", "--fair-sched=yes"]);
    match tool {
        Tool::Callgrind { window } => {
            command
                .arg("--tool=callgrind")
                .arg(format!("--collect-atstart={}", if window { "no" } else { "yes" }))
                .arg(format!("--callgrind-out-file={}/callgrind.%p.out", folder.display()));
        }
        Tool::Cachegrind => {
            command
                .args(["--tool=cachegrind", "--cache-sim=no"])
                .arg(format!("--cachegrind-out-file={}/cachegrind.%p.out", folder.display()));
        }
    }
    command
}

/// The profile of every process valgrind counted into `folder`.
pub fn read_profile(folder: &Path) -> Result<Profile> {
    let mut profile = Profile::default();
    let entries = std::fs::read_dir(folder).with_context(|| format!("sharp-perf can't read {}", folder.display()))?;
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "out") {
            let text =
                std::fs::read_to_string(&path).with_context(|| format!("sharp-perf can't read {}", path.display()))?;
            for (name, cost) in parse(&text).functions {
                profile.add(&name, cost);
            }
        }
    }
    Ok(profile)
}

/// The own cost of each function in callgrind's or cachegrind's output. The first event of a cost line is counted. A line
/// that follows `calls=` is the callee's inclusive cost, which its own function counts, so it is skipped.
pub fn parse(text: &str) -> Profile {
    let mut profile = Profile::default();
    let mut names: BTreeMap<&str, &str> = BTreeMap::new();
    let mut current = "";
    let mut call = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("fn=") {
            current = resolve(rest, &mut names);
        } else if let Some(rest) = line.strip_prefix("cfn=") {
            resolve(rest, &mut names);
        } else if line.starts_with("calls=") {
            call = true;
        } else if line.starts_with(|first: char| first.is_ascii_digit() || matches!(first, '+' | '-' | '*')) {
            if std::mem::take(&mut call) {
                continue;
            }
            if let Some(cost) = line.split_whitespace().nth(1).and_then(|cost| cost.parse::<u64>().ok()) {
                profile.add(current, cost);
            }
        }
    }
    profile
}

/// The name `fn=` or `cfn=` gives: callgrind writes `(id) name` once and `(id)` after it, cachegrind just the name.
fn resolve<'text>(rest: &'text str, names: &mut BTreeMap<&'text str, &'text str>) -> &'text str {
    let Some((id, name)) = rest.strip_prefix('(').and_then(|rest| rest.split_once(')')) else { return rest };
    let name = name.trim();
    if name.is_empty() {
        return names.get(id).copied().unwrap_or(id);
    }
    names.insert(id, name);
    name
}

/// The median of three counts and their range over it, in percent.
pub fn median_of_three(counts: &mut [f64; 3]) -> (f64, f64) {
    counts.sort_by(f64::total_cmp);
    (counts[1], (counts[2] - counts[0]) * 100.0 / counts[1])
}

/// The bytes of `.text` in the ELF64 file at `path`, which `size` prints and a binary's code costs the processor's caches.
pub fn text_bytes(path: &Path) -> Result<u64> {
    let bytes = std::fs::read(path).with_context(|| format!("sharp-perf can't read {}", path.display()))?;
    let word = |at: usize, length: usize| -> Result<u64> {
        let slice = bytes.get(at..at + length).with_context(|| format!("{} is no ELF64 file", path.display()))?;
        Ok(slice.iter().rev().fold(0, |value, byte| value << 8 | u64::from(*byte)))
    };
    if bytes.get(..5) != Some(&[0x7f, b'E', b'L', b'F', 2]) {
        bail!("{} is no ELF64 file", path.display());
    }
    let table = word(0x28, 8)? as usize;
    let size = word(0x3a, 2)? as usize;
    let count = word(0x3c, 2)? as usize;
    let names = word(0x3e, 2)? as usize;
    let strings = word(table + names * size + 0x18, 8)? as usize;
    for index in 0..count {
        let header = table + index * size;
        let name = strings + word(header, 4)? as usize;
        if bytes.get(name..name + 6) == Some(b".text\0") {
            return word(header + 0x20, 8);
        }
    }
    bail!("{} has no .text section", path.display())
}
