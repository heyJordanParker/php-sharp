//! The command line of sharp-perf, see the library for what it counts.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Result;
use clap::Parser;
use clap::Subcommand;

use sharp_perf::collector;
use sharp_perf::compare;
use sharp_perf::diff;
use sharp_perf::history;
use sharp_perf::result;
use sharp_perf::result::Suite;

#[derive(Debug, Parser)]
#[command(name = "sharp-perf", about = "Counts PHP#'s speed on every master commit")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Counts one suite and writes its result.
    Collect {
        /// Where the result goes.
        #[arg(long)]
        out: PathBuf,
        /// The commit the counted build is of, else GITHUB_SHA.
        #[arg(long)]
        commit: Option<String>,
        #[command(subcommand)]
        suite: Collected,
    },
    /// Adds results to the history, which one file keeps for every master commit.
    History {
        /// The history file, made when it is missing.
        #[arg(long)]
        database: PathBuf,
        results: Vec<PathBuf>,
    },
    /// Compares a result with the counts of the master commit it builds on, and prints each rise.
    Compare {
        #[arg(long)]
        suite: Suite,
        /// The history file that keeps the counts of the master commit `--base` names.
        #[arg(long, conflicts_with = "against", required_unless_present = "against", requires = "base")]
        database: Option<PathBuf>,
        /// The master commit the result builds on.
        #[arg(long, conflicts_with = "against")]
        base: Option<String>,
        /// The last release's commit, whose counts a master run is compared with too, so rises that each stay under
        /// the bar can't add up unseen.
        #[arg(long, requires = "database")]
        release_base: Option<String>,
        /// The messages of the commits since the last release, whose `Speed rise:` lines say a rise is wanted.
        #[arg(long, requires = "release_base")]
        release_messages: Option<PathBuf>,
        /// One earlier result of the same suite to compare with instead, as a change with its base on one project.
        #[arg(long)]
        against: Option<PathBuf>,
        result: PathBuf,
        /// The commit messages whose `Speed rise:` lines say a rise is wanted, as `git log` prints them.
        #[arg(long)]
        messages: Option<PathBuf>,
    },
    /// Prints the functions that gained instructions between two commits' profiles, which the history keeps.
    Diff {
        #[arg(long)]
        suite: Suite,
        #[arg(long)]
        database: PathBuf,
        before: String,
        after: String,
    },
}

/// The suites `collect` counts, each with what it counts on.
#[derive(Debug, Subcommand)]
enum Collected {
    /// What a request costs php-http, in instructions.
    Request(collector::request::Request),
    /// What each command-line program costs beside its Rust twin.
    Cli(collector::cli::Cli),
    /// What proving and compiling cost, in the projects c2k.php writes or in a project of its own.
    Compiler(collector::compiler::Compiler),
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        Command::Collect { out, commit, suite } => {
            let commit = result::commit(commit)?;
            let counted = match suite {
                Collected::Request(request) => collector::request::collect(&request, &commit)?,
                Collected::Cli(cli) => collector::cli::collect(&cli, &commit)?,
                Collected::Compiler(compiler) => collector::compiler::collect(&compiler, &commit)?,
            };
            result::write(&out, &counted)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::History { database, results } => {
            history::add(&database, &results)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Compare { suite, database, base, release_base, release_messages, against, result, messages } => {
            let baseline = match (&database, &base, &against) {
                (Some(database), Some(base), _) => compare::Baseline::History {
                    database,
                    base,
                    release: release_base
                        .as_deref()
                        .map(|commit| compare::Release { commit, messages: release_messages.as_deref() }),
                },
                (_, _, Some(against)) => compare::Baseline::Result(against),
                _ => anyhow::bail!("compare needs --database or --against"),
            };
            compare::run(suite, &baseline, &result, messages.as_deref())
        }
        Command::Diff { suite, database, before, after } => {
            diff::run(suite, &database, &before, &after)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}
