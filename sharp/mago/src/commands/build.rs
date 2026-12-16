use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_reporting::ReportingFormat;

use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::baseline_reporting::BaselineReportingArgs;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::args::reporting::default_reporting_format;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::enum_variants;
use crate::error::Error;

/// Checks and compiles the project: the analyzer, which compiles a whole project into `.sharp` from its one analysis,
/// then the linter and the guard, stopping at the first stage that reports an error.
#[derive(Parser, Debug, Default)]
#[command(name = "build", about = "Check and compile the project")]
pub struct BuildCommand {
    /// Check the files staged in git, for a pre-commit hook.
    #[arg(long, conflicts_with_all = ["stdin_input", "watch"])]
    pub staged: bool,

    /// Check the unsaved content of a file read from standard input, as the file at this path, for an editor.
    #[arg(long, value_name = "PATH", conflicts_with = "watch")]
    pub stdin_input: Option<PathBuf>,

    /// Check and compile again each time a file changes, and keep the compile server running.
    #[arg(long)]
    pub watch: bool,

    /// Move the project's `mago.toml` into its `composer.json` and delete it, then build.
    #[arg(long, conflicts_with_all = ["stdin_input", "watch", "staged"])]
    pub fix: bool,

    /// Choose the output format for issue reports.
    #[arg(
        long,
        default_value_t = default_reporting_format(),
        ignore_case = true,
        value_parser = enum_variants!(ReportingFormat)
    )]
    pub reporting_format: ReportingFormat,
}

impl BuildCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let baseline_reporting = BaselineReportingArgs {
            reporting: ReportingArgs { reporting_format: self.reporting_format, ..ReportingArgs::default() },
            ..BaselineReportingArgs::default()
        };
        let path: Vec<PathBuf> = self.stdin_input.clone().into_iter().collect();
        let stdin_input = self.stdin_input.is_some();
        let whole_project = !self.staged && !stdin_input;

        let analyze = AnalyzeCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            watch: self.watch,
            keeps_hosts_run: true,
            baseline_reporting: baseline_reporting.clone(),
            ..AnalyzeCommand::default()
        };
        let mut outcome = analyze.execute(configuration.clone(), color_choice)?;
        let summary = outcome.summary.take();
        let files = outcome.carries.files.take().filter(|_| whole_project);
        if self.watch || outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome);
        }

        let lint = LintCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            baseline_reporting: baseline_reporting.clone(),
            hosts_compiled: whole_project,
            files: files.clone(),
            ..LintCommand::default()
        };
        let outcome = lint.execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome);
        }

        let guard = GuardCommand {
            path,
            stdin_input,
            baseline_reporting,
            ends_without_rules: true,
            files,
            ..GuardCommand::default()
        };
        let outcome = guard.execute(configuration, color_choice)?;
        if let Some(summary) = summary.filter(|_| outcome.exit_code == ExitCode::SUCCESS) {
            tracing::info!("{summary}");
        }

        Ok(outcome)
    }
}
