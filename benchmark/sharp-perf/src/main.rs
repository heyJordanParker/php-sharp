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
    /// Compares a result with the last master commits' counts, and prints each rise.
    Compare {
        #[arg(long)]
        suite: Suite,
        #[arg(long)]
        database: PathBuf,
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
}

fn main() -> Result<ExitCode> {
    match Cli::parse().command {
        Command::Collect { out, commit, suite } => {
            let commit = result::commit(commit)?;
            let counted = match suite {
                Collected::Request(request) => collector::request::collect(&request, &commit)?,
                Collected::Cli(cli) => collector::cli::collect(&cli, &commit)?,
            };
            result::write(&out, &counted)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::History { database, results } => {
            history::add(&database, &results)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Compare { suite, database, result, messages } => {
            compare::run(suite, &database, &result, messages.as_deref())
        }
        Command::Diff { suite, database, before, after } => {
            diff::run(suite, &database, &before, &after)?;
            Ok(ExitCode::SUCCESS)
        }
    }
}
