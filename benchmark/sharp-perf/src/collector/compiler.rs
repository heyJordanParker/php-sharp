//! Suite `compiler`: what proving and compiling cost, in counts no load changes. Each law's Lean heartbeats, which Lean
//! counts within a few thousand on every run of one input, and the instructions sharp's own process retires for a
//! one-file edit on one worker thread, so no scheduling changes its work. valgrind's cachegrind counts them on Linux,
//! whose hosted runners expose no hardware counter, and `/usr/bin/time -l` on macOS.
//!
//! With no `--project` it counts the projects `benchmark/c2k.php` writes: c2ks and c2kf, whose edit of
//! `app/M66/Score.sharp` is counted, and the law corpus. With `--project` it counts a real project in place of them, in
//! the copies [`project`] keeps.

pub mod project;

use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;
use std::time::Instant;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use clap::Args;
use regex::Regex;

use super::Profile;
use super::parse;
use super::run;
use crate::result::Counted;
use crate::result::Metric;
use crate::result::Suite;
use crate::result::grouped;
use crate::result::platform;

/// The most a law's heartbeats may move, in thousands, before the move counts: twice the largest move CI counted between
/// 70 consecutive master commits that changed no Rust, C, header or Lean file.
const LAW_HEARTBEAT_NOISE: f64 = 6.0;
/// How many times the last commits' heartbeats of one law the next one may be before it is a rise.
const LAW_GROWTH: f64 = 1.1;
/// The same for the corpus's heartbeats, and for the instructions of an edit.
const GROWTH: f64 = 1.01;
/// The same for the peak resident set, twice the larger move between two binaries of one source.
const MEMORY_GROWTH: f64 = 1.029;

/// What the edit's counted run sets: mimalloc prints its statistics at exit, and purges nothing, so no timer decides when
/// pages go back.
const HEAP_STATS: [(&str, &str); 2] = [("MIMALLOC_SHOW_STATS", "1"), ("MIMALLOC_PURGE_DELAY", "-1")];
/// The PHP# standard library's Composer package, which each measured project installs under `vendor/`.
const STANDARD_LIBRARY: &str = "heyjordanparker/php-sharp-composer";
/// The scenarios `--project` measures after its cold compile, in order.
const SCENARIOS: [&str; 5] = ["no-change", "edit", "method", "constructor", "feedback"];

#[derive(Debug, Args)]
pub struct Compiler {
    /// The release sharp users run.
    #[arg(long)]
    pub sharp: PathBuf,
    /// Count this project in place of c2ks and the law corpus, in a working copy kept beside it.
    #[arg(long, requires = "edit")]
    pub project: Option<PathBuf>,
    /// The file of the project, by its path in it, each round edits.
    #[arg(long, requires = "project")]
    pub edit: Option<String>,
    /// Which scenarios the project run measures, comma-separated from no-change, edit, method, constructor and feedback.
    #[arg(long, requires = "project", value_delimiter = ',')]
    pub scenarios: Vec<String>,
    /// How many PHP# files the project's own cold compile refuses.
    #[arg(long, requires = "project", default_value_t = 0)]
    pub refused: u32,
}

/// What a counted run of sharp gave.
pub struct Run {
    pub instructions: u64,
    pub cpu_s: Option<f64>,
    pub peak_mib: Option<f64>,
    pub peak_rss_bytes: Option<u64>,
    pub profile: Profile,
}

/// A law the compile's log judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Law {
    pub proved: bool,
    pub heartbeats: u64,
}

pub fn collect(compiler: &Compiler, commit: &str) -> Result<Counted> {
    let sharp = std::fs::canonicalize(&compiler.sharp)
        .with_context(|| format!("{} is no sharp to count", compiler.sharp.display()))?;
    if let Some(unknown) = compiler.scenarios.iter().find(|name| !SCENARIOS.contains(&name.as_str())) {
        bail!("{unknown} is no scenario: choose from {}", SCENARIOS.join(", "));
    }
    let root = tempfile::tempdir()?;
    let mut counted = Counted {
        suite: Suite::Compiler,
        commit: commit.to_owned(),
        platform: platform(),
        metrics: std::collections::BTreeMap::new(),
        functions: std::collections::BTreeMap::new(),
    };
    match (&compiler.project, &compiler.edit) {
        (Some(folder), Some(edit)) => {
            let scenarios = if compiler.scenarios.is_empty() {
                SCENARIOS.iter().map(|name| (*name).to_owned()).collect()
            } else {
                compiler.scenarios.clone()
            };
            project::measure(&sharp, folder, edit, root.path(), &scenarios, compiler.refused, &mut counted)?;
        }
        _ => measure_generated(&sharp, root.path(), &mut counted)?,
    }
    Ok(counted)
}

fn say(text: impl std::fmt::Display) -> Result<()> {
    writeln!(std::io::stderr(), "{text}")?;
    Ok(())
}

/// Counts c2ks, c2kf and the law corpus, which `benchmark/c2k.php` writes, as the header explains.
fn measure_generated(sharp: &Path, root: &Path, counted: &mut Counted) -> Result<()> {
    // Each run's own cache, so no round reads the extension hosts' compiled folders an earlier round left in the user's
    // cache: a shared folder held every earlier round's object packs, and the edit's count rose with each round.
    let cache = root.join("cache");
    let environment = [("XDG_CACHE_HOME", cache.as_os_str().to_owned())];
    let mut laws = std::collections::BTreeMap::new();
    let mut corpus = 0;
    let mut edits = std::collections::BTreeMap::new();
    for kind in ["c2ks", "c2kf", "laws"] {
        let started = Instant::now();
        let project = root.join(kind);
        run(Command::new("php").args(["benchmark/c2k.php", kind]).arg(&project))?;
        let library = project.join("vendor").join(STANDARD_LIBRARY);
        log_of(sharp, &["build"], &library, &environment)?;
        let log = log_of(sharp, &["build"], &project, &environment)?;
        let found = laws_of(&log);
        if found.is_empty() {
            bail!("The cold compile of {kind} logged no law:\n{log}");
        }
        if kind == "laws" {
            corpus = found.values().map(|law| law.heartbeats).sum();
        } else {
            log_of(sharp, &["build"], &project, &environment)?;
            let score = project.join("app/M66/Score.sharp");
            let code = std::fs::read_to_string(&score)?;
            std::fs::write(&score, code.replace("line.doubled() * tier.weight()", "tier.weight() * line.doubled()"))?;
            let edit = counted_run(sharp, &["--threads", "1", "build"], &project, &with_heap_stats(&environment))?;
            edits.insert(kind, edit);
        }
        say(format!("{kind}: {} laws, {:.1} s", found.len(), started.elapsed().as_secs_f64()))?;
        laws.extend(found);
    }
    let plain = edits.remove("c2ks").context("c2ks counted no edit")?;
    let refused = edits.remove("c2kf").context("c2kf counted no edit")?;
    say(format!(
        "edit {} instructions, refused edit {}, {} peak RSS bytes, corpus {} thousand heartbeats",
        grouped(plain.instructions as f64),
        grouped(refused.instructions as f64),
        grouped(plain.peak_rss_bytes.unwrap_or(0) as f64),
        grouped(corpus as f64)
    ))?;
    add_laws(counted, &laws, corpus);
    count(counted, "edit_instructions", plain.instructions as f64, GROWTH);
    count(counted, "refused_edit_instructions", refused.instructions as f64, GROWTH);
    if let Some(bytes) = plain.peak_rss_bytes {
        count(counted, "peak_rss_bytes", bytes as f64, MEMORY_GROWTH);
    }
    counted.functions = plain.profile.costliest();
    Ok(())
}

/// The environment of the edit's counted run: `environment` and the heap statistics.
pub fn with_heap_stats(environment: &[(&'static str, std::ffi::OsString)]) -> Vec<(&'static str, std::ffi::OsString)> {
    let mut stats: Vec<(&'static str, std::ffi::OsString)> =
        HEAP_STATS.iter().map(|(name, value)| (*name, std::ffi::OsString::from(*value))).collect();
    stats.extend(environment.iter().cloned());
    stats
}

/// Adds each law's heartbeats, the corpus's, and the count of laws no longer proved to what a run counted. A law is a
/// rise once it passes [`LAW_GROWTH`] times the last commits' count and 6 thousand heartbeats above it.
pub fn add_laws(counted: &mut Counted, laws: &std::collections::BTreeMap<String, Law>, corpus: u64) {
    for (name, law) in laws {
        let value = law.heartbeats as f64;
        counted.metrics.insert(
            format!("law.{name}"),
            Metric { value, spread: 0.0, bar: Some(LAW_GROWTH), zero_ok: true, floor: LAW_HEARTBEAT_NOISE },
        );
    }
    counted.metrics.insert(
        "corpus_heartbeats".to_owned(),
        Metric { value: corpus as f64, spread: 0.0, bar: Some(GROWTH), zero_ok: false, floor: 0.0 },
    );
    // Any law no longer proved is a rise, as the median of the last commits' count of them is 0.
    let unproved = laws.values().filter(|law| !law.proved).count();
    counted.metrics.insert(
        "unproved_laws".to_owned(),
        Metric { value: unproved as f64, spread: 0.0, bar: Some(1.0), zero_ok: true, floor: 0.0 },
    );
}

/// Adds a count that is a rise once it passes `bar` times the last commits'.
pub fn count(counted: &mut Counted, name: &str, value: f64, bar: f64) {
    counted.metrics.insert(name.to_owned(), Metric { value, spread: 0.0, bar: Some(bar), zero_ok: false, floor: 0.0 });
}

/// Adds a number that is only shown beside the others.
pub fn shown(counted: &mut Counted, name: &str, value: f64) {
    counted.metrics.insert(name.to_owned(), Metric { value, spread: 0.0, bar: None, zero_ok: false, floor: 0.0 });
}

/// Runs `sharp <arguments>` in `folder` at MAGO_LOG=debug after `counter`, and gives its standard output and its log.
/// sharp exits 1 when it reports issues, as a refused law, so only another status stops the run.
fn sharp_output(
    counter: &[std::ffi::OsString],
    sharp: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(&str, std::ffi::OsString)],
) -> Result<(String, String)> {
    let mut command = match counter.split_first() {
        Some((program, rest)) => {
            let mut command = Command::new(program);
            command.args(rest).arg(sharp);
            command
        }
        None => Command::new(sharp),
    };
    command.args(["--no-version-check", "--colors", "never"]).args(arguments).current_dir(folder);
    command.env("MAGO_LOG", "debug");
    for (name, value) in environment {
        command.env(name, value);
    }
    let output = mago_database::process::output(&mut command)
        .with_context(|| format!("sharp-perf can't start {}", sharp.display()))?;
    let (stdout, log) =
        (String::from_utf8_lossy(&output.stdout).into_owned(), String::from_utf8_lossy(&output.stderr).into_owned());
    match output.status.code() {
        Some(0 | 1) => Ok((stdout, log)),
        status => bail!("{} in {} exited {status:?}:\n{stdout}{log}", arguments.join(" "), folder.display()),
    }
}

/// The debug log of `sharp <arguments>` in `folder`.
pub fn log_of(
    sharp: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(&str, std::ffi::OsString)],
) -> Result<String> {
    Ok(sharp_output(&[], sharp, arguments, folder, environment)?.1)
}

/// Runs `sharp <arguments>` in `folder` under the platform's instruction counter, and gives the instructions sharp's own
/// process retired: cachegrind's "I refs" on Linux, and `/usr/bin/time -l`'s "instructions retired" on macOS. On macOS
/// the same report gives the run's user plus system CPU-seconds and its peak memory footprint in MiB. Cachegrind's
/// emulation would distort both, so on Linux both are none. When the environment holds the heap statistics, the
/// `peak rss` of mimalloc's `process:` line is the run's peak resident set.
pub fn counted_run(
    sharp: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(&str, std::ffi::OsString)],
) -> Result<Run> {
    let linux = cfg!(target_os = "linux");
    let profile = tempfile::tempdir()?;
    let out = profile.path().join("cachegrind.out");
    let counter: Vec<std::ffi::OsString> = if linux {
        vec![
            "valgrind".into(),
            "--tool=cachegrind".into(),
            "--cache-sim=no".into(),
            format!("--cachegrind-out-file={}", out.display()).into(),
        ]
    } else {
        vec!["/usr/bin/time".into(), "-l".into()]
    };
    let log = sharp_output(&counter, sharp, arguments, folder, environment)?.1;
    let pattern = if linux { r"I\s+refs:\s+([\d,]+)" } else { r"(?m)^\s*(\d+)\s+instructions retired" };
    let instructions = Regex::new(pattern)?
        .captures(&log)
        .map(|found| found[1].replace(',', ""))
        .with_context(|| format!("No instruction count in:\n{log}"))?
        .parse::<u64>()?;
    let mut run = Run { instructions, cpu_s: None, peak_mib: None, peak_rss_bytes: None, profile: Profile::default() };
    if let Some(found) = Regex::new(r"peak rss: ([\d.]+) (B|KiB|MiB|GiB|TiB),")?.captures(&log) {
        let power = ["B", "KiB", "MiB", "GiB", "TiB"].iter().position(|unit| *unit == &found[2]).unwrap_or(0);
        run.peak_rss_bytes = Some((found[1].parse::<f64>()? * 1024f64.powi(power as i32)).round() as u64);
    }
    if !linux {
        let times = Regex::new(r"([\d.]+)\s+user\s+([\d.]+)\s+sys")?.captures(&log);
        let footprint = Regex::new(r"(?m)^\s*(\d+)\s+peak memory footprint")?.captures(&log);
        if let (Some(times), Some(footprint)) = (times, footprint) {
            run.cpu_s = Some(((times[1].parse::<f64>()? + times[2].parse::<f64>()?) * 100.0).round() / 100.0);
            run.peak_mib = Some((footprint[1].parse::<f64>()? / 1_048_576.0 * 10.0).round() / 10.0);
        }
    } else if out.exists() {
        run.profile = parse(&std::fs::read_to_string(&out)?);
    }
    Ok(run)
}

/// Runs `sharp <arguments>` in `folder` as a user does, with no debug log and no counter, and gives the seconds from its
/// start to its exit. A status other than 0 or 1 stops the run with its output, as `sharp` does.
pub fn timed(
    sharp: &Path,
    arguments: &[&str],
    folder: &Path,
    environment: &[(&str, std::ffi::OsString)],
) -> Result<f64> {
    let mut command = Command::new(sharp);
    command.args(["--no-version-check", "--colors", "never"]).args(arguments).current_dir(folder);
    for (name, value) in environment {
        command.env(name, value);
    }
    command.stdin(Stdio::null());
    let started = Instant::now();
    let output = mago_database::process::output(&mut command)?;
    let seconds = started.elapsed().as_secs_f64();
    match output.status.code() {
        Some(0 | 1) => Ok(seconds),
        status => bail!(
            "{} in {} exited {status:?}:\n{}{}",
            arguments.join(" "),
            folder.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    }
}

/// Each law the compile's log judged, by name, with whether its proof ended proved and the thousands of heartbeats Lean
/// counted for it.
pub fn laws_of(log: &str) -> std::collections::BTreeMap<String, Law> {
    let Ok(pattern) =
        Regex::new(r"The law (\S+) ended (.+?) after [\d.]+ s and (\d+) thousand heartbeats of the provers' time\.")
    else {
        return std::collections::BTreeMap::new();
    };
    pattern
        .captures_iter(log)
        .filter_map(|found| {
            let heartbeats = found[3].parse().ok()?;
            Some((found[1].to_owned(), Law { proved: &found[2] == "proved", heartbeats }))
        })
        .collect()
}

/// `code` with the edit `kind` made once more, its `round`th time, or none when it has no place for it: `method` adds a
/// statement at the start of the first method body, and `constructor` adds a parameter with a default at the end of the
/// constructor's parameters, so no caller changes.
pub fn edited_code(code: &str, kind: &str, round: u32) -> Option<String> {
    let class = Regex::new(r"(?m)^[^\n/*]*\bclass\s+(\w+)").ok()?.captures(code)?[1].to_owned();
    let member = Regex::new(r"(?m)^[ \t]*(?:public|protected|internal|private)\b[^\n;=(]*?\b(\w+)\s*\(").ok()?;
    let body = Regex::new(r"^\)\s*\{").ok()?;
    for found in member.captures_iter(code) {
        if (found[1] == class) != (kind == "constructor") {
            continue;
        }
        let start = found.get(0)?.end();
        let mut depth = 1;
        let mut close = start;
        for (offset, byte) in code.as_bytes()[start..].iter().enumerate() {
            depth += i32::from(*byte == b'(') - i32::from(*byte == b')');
            if depth == 0 {
                close = start + offset;
                break;
            }
            close = start + offset + 1;
        }
        if kind == "constructor" {
            let before = code[..close].trim_end();
            let comma = if before.ends_with('(') || before.ends_with(',') { "" } else { "," };
            return Some(format!("{before}{comma} int speedProbe{round} = {round}{}", &code[close..]));
        }
        if let Some(opening) = body.find(&code[close..]) {
            let at = close + opening.end();
            return Some(format!("{}\n        const speedProbe{round} = {round};{}", &code[..at], &code[at..]));
        }
    }
    None
}
