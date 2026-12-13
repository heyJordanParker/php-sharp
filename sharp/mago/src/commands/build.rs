use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::baseline_reporting::BaselineReportingArgs;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::compile::CompileCommand;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
use crate::config::Configuration;
use crate::error::Error;

/// Checks and compiles the project: the analyzer, the linter and the guard, then the compile into `.sharp`, stopping at
/// the first one that reports an error.
#[derive(Parser, Debug, Default)]
#[command(name = "build", about = "Check and compile the project")]
pub struct BuildCommand {
    /// Check and compile again each time a file changes.
    #[arg(long, default_value_t = false)]
    pub watch: bool,

    #[clap(flatten)]
    pub reporting: ReportingArgs,
}

impl BuildCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let baseline_reporting =
            BaselineReportingArgs { reporting: self.reporting, ..BaselineReportingArgs::default() };

        let analyze = AnalyzeCommand {
            watch: self.watch,
            baseline_reporting: baseline_reporting.clone(),
            ..AnalyzeCommand::default()
        };
        let outcome = analyze.execute(configuration.clone(), color_choice)?;
        if self.watch || outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome);
        }

        let outcome = LintCommand { baseline_reporting: baseline_reporting.clone(), ..LintCommand::default() }
            .execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome);
        }

        let outcome = GuardCommand { baseline_reporting, ..GuardCommand::default() }
            .execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            return Ok(outcome);
        }

        CompileCommand::default().execute(configuration, color_choice)
    }
}
