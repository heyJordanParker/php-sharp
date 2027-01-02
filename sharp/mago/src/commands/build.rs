use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_orchestrator::threads;
use mago_reporting::ReportingFormat;
use mago_syntax::dialect::Dialect;

use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::args::reporting::default_reporting_format;
use crate::commands::changes::Changes;
use crate::commands::compile::Built;
use crate::commands::compile::Storing;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
use crate::commands::outcome::OnChange;
#[cfg(feature = "native")]
use crate::commands::restore::Install;
use crate::config::Configuration;
use crate::enum_variants;
use crate::error::Error;

/// Checks and compiles the project: the analyzer, which compiles a whole project into `.sharp` from its one analysis,
/// then the linter and the guard, stopping at the first stage that reports an error. Named paths are checked by the
/// same stages, inside the project's sources or outside them, and compile nothing.
#[derive(Parser, Debug)]
#[command(name = "build", about = "Check and compile the project")]
pub struct BuildCommand {
    /// Check these files or folders, even outside the project's sources, and compile nothing.
    #[arg(conflicts_with_all = ["staged", "stdin_input", "watch"])]
    pub path: Vec<PathBuf>,

    /// Check the files staged in git, for a pre-commit hook.
    #[arg(long, conflicts_with_all = ["stdin_input", "watch"])]
    pub staged: bool,

    /// Check the unsaved content of a file read from standard input, as the file at this path, for an editor.
    #[arg(long, value_name = "PATH", conflicts_with = "watch")]
    pub stdin_input: Option<PathBuf>,

    /// Check and compile again each time a file changes.
    #[arg(long)]
    pub watch: bool,

    /// Choose the output format for issue reports.
    #[arg(
        long,
        default_value_t = default_reporting_format(),
        ignore_case = true,
        value_parser = enum_variants!(ReportingFormat)
    )]
    pub reporting_format: ReportingFormat,

    /// Hands the analysis to the native compile that follows.
    #[arg(skip)]
    pub keeps_server: bool,

    /// What starts once the build finds that something changed.
    #[arg(skip)]
    pub on_change: Option<OnChange>,

    /// Writes the project's one executable under `bin/` when the project is a console app.
    #[cfg(feature = "native")]
    #[arg(skip = true)]
    pub writes_executable: bool,
}

/// The build `sharp run`, `sharp test` and `sharp watch` start: the whole project, in the format `sharp build` reports
/// in, `MAGO_REPORTING_FORMAT`'s included.
impl Default for BuildCommand {
    fn default() -> Self {
        Self {
            path: Vec::new(),
            staged: false,
            stdin_input: None,
            watch: false,
            reporting_format: default_reporting_format(),
            keeps_server: false,
            on_change: None,
            #[cfg(feature = "native")]
            writes_executable: false,
        }
    }
}

impl BuildCommand {
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        if self.watch {
            return watch(&configuration, |_| {}, without_watch());
        }
        // An extension host keeps an interpreter for the thread the command is on.
        if configuration.extension_hosts.values().any(|host| host.enabled) {
            return self.build(configuration, color_choice);
        }

        threads::inside(|| self.build(configuration, color_choice))
    }

    fn build(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        let reporting = ReportingArgs { reporting_format: self.reporting_format, ..ReportingArgs::default() };
        let stdin_input = self.stdin_input.is_some();
        let whole_project = !self.staged && !stdin_input && self.path.is_empty();
        let path: Vec<PathBuf> = self.stdin_input.clone().into_iter().chain(self.path).collect();

        #[cfg(feature = "native")]
        let writes = self.writes_executable
            && whole_project
            && crate::commands::native::is_console_project(&configuration.source.workspace);
        #[cfg(not(feature = "native"))]
        let writes = false;
        // A build whose analysis goes on to a native compile needs the analysis itself, and one that prints in a format
        // for a program prints a report with no issue in it too.
        let hosts = configuration.extension_hosts.values().any(|host| host.enabled);
        let prints_issues_alone = matches!(
            self.reporting_format,
            ReportingFormat::Rich | ReportingFormat::Medium | ReportingFormat::Short | ReportingFormat::Ariadne
        );
        let goes_on = self.on_change.is_some();
        let keeps_build = whole_project && !self.keeps_server && !writes && !hosts && prints_issues_alone;
        let analyze = AnalyzeCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            keeps_hosts_run: true,
            stands_for_last: keeps_build,
            on_change: self.on_change,
            keeps_server: self.keeps_server || writes,
            reporting: reporting.clone(),
            ..AnalyzeCommand::default()
        };
        let mut outcome = analyze.execute(configuration.clone(), color_choice)?;
        let summary = outcome.summary.take();
        let files = outcome.carries.files.take().filter(|_| whole_project);
        let tests = outcome.carries.tests.take();
        let server = outcome.carries.server.take();
        if let Some(built) = outcome.carries.built.take() {
            for line in built.lines.iter().chain(&summary) {
                tracing::info!("{line}");
            }
            outcome.carries.tests = Some(built.tests);

            return Ok(outcome);
        }
        let mut storing = outcome.carries.storing.take();
        let record = outcome.carries.record.filter(|_| keeps_build);
        let analyzed = outcome.carries.found_none.take();
        if outcome.exit_code != ExitCode::SUCCESS {
            storing.map(Storing::end).transpose()?;

            return Ok(outcome);
        }

        let lint = LintCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            reporting: reporting.clone(),
            hosts_compiled: whole_project,
            files: files.clone(),
            ..LintCommand::default()
        };
        let plain = files.iter().flat_map(|files| files.iter()).filter(|file| !Dialect::of(file).is_sharp()).count();
        let mut outcome = threads::spread(plain, || lint.execute(configuration.clone(), color_choice))?;
        if outcome.exit_code != ExitCode::SUCCESS {
            server.into_iter().for_each(|kept| kept.0.leak());
            storing.map(Storing::end).transpose()?;

            return Ok(outcome);
        }

        let linted = outcome.carries.found_none.take();

        let guard =
            GuardCommand { path, stdin_input, reporting, ends_without_rules: true, files, ..GuardCommand::default() };
        let mut outcome = guard.execute(configuration.clone(), color_choice)?;
        if let (Some(analyzed), Some(linted)) = (analyzed, linted)
            && outcome.exit_code == ExitCode::SUCCESS
        {
            let tests = tests.clone().unwrap_or_default();
            let keep = |configuration: &Configuration, record| {
                Built::of(configuration, record, vec![analyzed, linted], tests).keep(configuration);
            };
            match (&mut storing, record) {
                (Some(storing), _) => {
                    let configuration = configuration.clone();
                    storing.then(move |record| keep(&configuration, record));
                }
                (None, Some(record)) => keep(&configuration, record),
                (None, None) => {}
            }
        }
        // A command that goes on after the build ends the store itself.
        if goes_on && outcome.exit_code == ExitCode::SUCCESS {
            outcome.carries.storing = storing;
        } else {
            storing.map(Storing::end).transpose()?;
        }
        outcome.carries.tests = tests;
        if outcome.exit_code == ExitCode::SUCCESS && !writes {
            outcome.carries.server = server;
        } else if outcome.exit_code == ExitCode::SUCCESS {
            #[cfg(feature = "native")]
            {
                outcome.exit_code = write_executable(server.map(|kept| kept.0), configuration, color_choice)?;
            }
        } else {
            server.into_iter().for_each(|kept| kept.0.leak());
        }
        if let Some(summary) = summary.filter(|_| outcome.exit_code == ExitCode::SUCCESS && !writes) {
            tracing::info!("{summary}");
        }

        Ok(outcome)
    }
}

/// Runs `command` again each time what it read changes, under the settings `set_up` leaves, until it is stopped.
pub(crate) fn watch(
    configuration: &Configuration,
    set_up: fn(&mut Configuration),
    command: Vec<OsString>,
) -> Result<CommandOutcome, Error> {
    let mut changes = Changes::of(configuration, set_up, command, &[])?;
    loop {
        changes.build()?;
        changes.follow_the_last_build();
        tracing::info!("Watching for changes. Press Ctrl+C to stop.");
        let changed = changes.wait()?;
        tracing::info!("{} changed.", changed.display());
    }
}

/// This command line without its `--watch`, which each save runs.
pub(crate) fn without_watch() -> Vec<OsString> {
    std::env::args_os().skip(1).filter(|argument| argument != "--watch").collect()
}

/// Compiles the console project into its one executable, from the analysis this build holds.
#[cfg(feature = "native")]
fn write_executable(
    server: Option<mago_server::Server>,
    configuration: Configuration,
    color_choice: ColorChoice,
) -> Result<ExitCode, Error> {
    let install = match Install::find() {
        Ok(install) => install,
        Err(message) => {
            eprintln!("{message}");

            return Ok(ExitCode::FAILURE);
        }
    };
    let root = configuration.source.workspace.clone();

    crate::commands::native::write_project_executable(&install, &root, server, configuration, color_choice)
}
