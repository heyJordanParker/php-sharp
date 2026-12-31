//! What a PHP# command-line program costs beside the same program in Rust, so every command-line speed change has one
//! number to chase. The programs are benchmark/cli/<name>: `hello` is start-up, `fib` is fib(30), calls and arithmetic, and
//! `words` counts the 2.4M words of a file generated from a fixed seed: files, strings, lists and maps. Each is a PHP#
//! console project beside its Rust twin in rust/. The PHP# project is built once, and php-http runs it, so a count holds
//! start-up and the work and no compile. A program whose output differs from its twin's stops the run.
//!
//! The compared count is the instructions a run retires, which no load moves: the median of three callgrind runs. CPU
//! time is the best of five runs and peak memory is GNU time's maximum resident set, which are shown and never compared.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use anyhow::bail;
use clap::Args;

use super::Tool;
use super::median_of_three;
use super::read_profile;
use super::valgrind;
use crate::result::Counted;
use crate::result::Metric;
use crate::result::Suite;
use crate::result::platform;

const PROGRAMS: [&str; 3] = ["hello", "fib", "words"];

#[derive(Debug, Args)]
pub struct Cli {
    /// The engine's install folder, whose bin/php-http runs the programs.
    #[arg(long)]
    install: PathBuf,
    /// The sharp that compiles the programs, which requires this checkout's sharp/composer.
    #[arg(long)]
    sharp: PathBuf,
    /// The folder that holds the twins' release binaries, one named for each program.
    #[arg(long)]
    twins: PathBuf,
    /// Count only this program, as many times as it is named, else every one.
    #[arg(long = "program", value_parser = clap::builder::PossibleValuesParser::new(PROGRAMS))]
    programs: Vec<String>,
}

/// Counts each program on the repository in the current folder, which is its root.
pub fn collect(cli: &Cli, commit: &str) -> Result<Counted> {
    let work = tempfile::tempdir()?;
    let words = work.path().join("words.txt");
    std::fs::write(&words, words_file())?;
    let engine = cli.install.join("bin/php-http");
    let mut metrics = BTreeMap::new();
    for program in PROGRAMS
        .into_iter()
        .filter(|program| cli.programs.is_empty() || cli.programs.iter().any(|named| named == program))
    {
        let project = build(cli, work.path(), program)?;
        let arguments: Vec<OsString> = if program == "words" { vec![words.clone().into()] } else { Vec::new() };
        let twin = cli.twins.join(program);
        metrics.extend(measure(program, &engine, &project, &twin, &arguments)?);
    }
    Ok(Counted {
        suite: Suite::Cli,
        commit: commit.to_owned(),
        platform: platform(),
        metrics,
        functions: BTreeMap::new(),
    })
}

/// The 200,000 lines of 12 words from 20,000 that Park-Miller's generator draws, the same bytes on every machine.
fn words_file() -> String {
    let mut seed: u64 = 1;
    let mut file = String::with_capacity(12 * 1024 * 1024);
    for _ in 0..200_000 {
        for word in 0..12 {
            seed = seed * 16807 % 2_147_483_647;
            if word > 0 {
                file.push(' ');
            }
            file.push_str(&format!("w{}", seed % 20_000));
        }
        file.push('\n');
    }
    file
}

/// The program's project copied into `work` and compiled, without its Rust twin.
fn build(cli: &Cli, work: &Path, program: &str) -> Result<PathBuf> {
    let source =
        Path::new("benchmark/cli").join(program).canonicalize().context("run sharp-perf in the repository's root")?;
    let library = Path::new("sharp/composer").canonicalize().context("run sharp-perf in the repository's root")?;
    let project = work.join(program);
    copy_tree(&source, &project)?;
    super::run(
        Command::new("composer")
            .args([
                "config",
                "--json",
                "repositories.library",
                &format!(r#"{{"type":"path","url":"{}","options":{{"symlink":false}}}}"#, library.display()),
            ])
            .current_dir(&project),
    )?;
    super::run(
        Command::new("composer")
            .args(["require", "--quiet", "--no-interaction", "heyjordanparker/php-sharp-composer:@dev"])
            .current_dir(&project),
    )?;
    super::run(Command::new(&cli.sharp).args(["--no-version-check", "build"]).current_dir(&project))?;
    std::fs::remove_dir_all(project.join("rust"))?;
    Ok(project)
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The numbers of one program and of its twin, each named `<program>_<what>`.
fn measure(
    program: &str,
    engine: &Path,
    project: &Path,
    twin: &Path,
    arguments: &[OsString],
) -> Result<BTreeMap<String, Metric>> {
    let mut php = vec![OsString::from(engine), OsString::from("run"), project.join("app/Commands.sharp").into()];
    php.extend_from_slice(arguments);
    let mut rust = vec![OsString::from(twin)];
    rust.extend_from_slice(arguments);
    let printed = output(&php, project)?;
    let expected = output(&rust, project)?;
    if printed.trim_end() != expected.trim_end() {
        bail!("The PHP# program {program} printed:\n{printed}\nIts Rust twin printed:\n{expected}");
    }
    let mut metrics = BTreeMap::new();
    for (prefix, command) in [("", &php), ("rust_", &rust)] {
        let (instructions, spread) = instructions(command, project)?;
        let (cpu_ms, peak_rss_bytes) = resources(command, project)?;
        let metric = if prefix.is_empty() {
            instruction_metric(instructions, spread)
        } else {
            Metric { value: instructions, spread, bar: None, zero_ok: false, floor: 0.0 }
        };
        metrics.insert(format!("{program}_{prefix}instructions"), metric);
        metrics.insert(format!("{program}_{prefix}cpu_ms"), shown(cpu_ms));
        metrics.insert(format!("{program}_{prefix}peak_rss_bytes"), shown(peak_rss_bytes));
    }
    let engine_bytes = std::fs::metadata(engine)?.len();
    metrics.insert(format!("{program}_install_bytes"), shown((tree_bytes(project)? + engine_bytes) as f64));
    metrics.insert(format!("{program}_rust_binary_bytes"), shown(std::fs::metadata(twin)?.len() as f64));
    Ok(metrics)
}

/// What a change may add to a program's instructions: 0.05% and 10,000 of them. One build of one commit retires up to 9,060
/// more or fewer on some runs, since libxml2 seeds its hash tables from the clock, so a stricter bar fails changes that
/// touch nothing the program runs.
const INSTRUCTION_BAR: f64 = 1.0005;
const INSTRUCTION_FLOOR: f64 = 10_000.0;

/// A PHP# program's instruction count, with the noise a change may add to it.
pub fn instruction_metric(value: f64, spread: f64) -> Metric {
    Metric { value, spread, bar: Some(INSTRUCTION_BAR), zero_ok: false, floor: INSTRUCTION_FLOOR }
}

fn shown(value: f64) -> Metric {
    Metric { value, spread: 0.0, bar: None, zero_ok: false, floor: 0.0 }
}

fn output(command: &[OsString], folder: &Path) -> Result<String> {
    let output = mago_database::process::output(Command::new(&command[0]).args(&command[1..]).current_dir(folder))?;
    if !output.status.success() {
        bail!("{:?} failed: {}", command[0], String::from_utf8_lossy(&output.stderr));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The instructions `command` retires, the median of three callgrind runs, and their spread.
fn instructions(command: &[OsString], folder: &Path) -> Result<(f64, f64)> {
    let mut counts = [0.0; 3];
    for count in &mut counts {
        let profile = tempfile::tempdir()?;
        let mut run = valgrind(profile.path(), Tool::Cachegrind);
        run.args(command).current_dir(folder).stdout(std::process::Stdio::null());
        super::run(&mut run)?;
        *count = read_profile(profile.path())?.total() as f64;
    }
    Ok(median_of_three(&mut counts))
}

/// The best of five runs' CPU milliseconds, user and system, and the first run's peak resident bytes, from GNU time.
fn resources(command: &[OsString], folder: &Path) -> Result<(f64, f64)> {
    let mut best = f64::MAX;
    let mut peak = 0.0;
    for run in 0..5 {
        let report = tempfile::NamedTempFile::new()?;
        let mut timed = Command::new("/usr/bin/time");
        timed.arg("-o").arg(report.path()).args(["-f", "%U %S %M"]).args(command).current_dir(folder);
        timed.stdout(std::process::Stdio::null());
        super::run(&mut timed)?;
        let report = std::fs::read_to_string(report.path())?;
        let fields: Vec<f64> = report.split_whitespace().filter_map(|field| field.parse().ok()).collect();
        let [user, system, kilobytes] = fields[..] else {
            bail!("GNU time printed {report:?}, not `user system peak`")
        };
        best = best.min((user + system) * 1000.0);
        if run == 0 {
            peak = kilobytes * 1024.0;
        }
    }
    Ok((best, peak))
}

/// The bytes of every file under `folder`, which the links in it count as their targets.
fn tree_bytes(folder: &Path) -> Result<u64> {
    let mut bytes = 0;
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let metadata = std::fs::metadata(&path)?;
        bytes += if metadata.is_dir() { tree_bytes(&path)? } else { metadata.len() };
    }
    Ok(bytes)
}
