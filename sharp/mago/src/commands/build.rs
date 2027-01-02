use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

use mago_reporting::ReportingFormat;

use crate::commands::activity;
use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::args::reporting::default_reporting_format;
use crate::commands::changes::Changes;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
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

    /// Hands each test's hash to the `sharp test` that runs after.
    #[arg(skip)]
    pub hashes_tests: bool,

    /// Hands the analysis to the native compile that follows.
    #[arg(skip)]
    pub keeps_server: bool,

    /// Writes the project's one executable under `bin/` when the project has one, as
    /// [`crate::commands::native::executable_entry`] says.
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
            hashes_tests: false,
            keeps_server: false,
            #[cfg(feature = "native")]
            writes_executable: false,
        }
    }
}

impl BuildCommand {
    /// Runs the build, then prints how long it takes on an idle computer. A watch's builds each print their own.
    pub(crate) fn execute_and_say_how_long(
        self,
        configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<ExitCode, Error> {
        if self.watch {
            return self.execute(configuration, color_choice).map(|outcome| outcome.exit_code);
        }
        let (outcome, counted) = activity::of(activity::CORES, || self.execute(configuration, color_choice));
        // The table ends the build's output, so what stopped it prints first, as `sharp` prints it.
        let exit_code = outcome.map(|outcome| outcome.exit_code).unwrap_or_else(|error| {
            tracing::error!("{error}");

            ExitCode::from(crate::EXIT_CODE_ERROR)
        });
        let name = "sharp build";
        let step = activity::Step { name: name.to_owned(), cores: activity::CORES, counted, limit: None, ended: false };
        if let Some(table) = activity::table(name, &[step]) {
            eprint!("{table}");
        }

        Ok(exit_code)
    }

    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        if self.watch {
            return watch(&configuration, |_| {}, without_watch());
        }
        let reporting = ReportingArgs { reporting_format: self.reporting_format, ..ReportingArgs::default() };
        let stdin_input = self.stdin_input.is_some();
        let whole_project = !self.staged && !stdin_input && self.path.is_empty();
        let path: Vec<PathBuf> = self.stdin_input.clone().into_iter().chain(self.path).collect();

        #[cfg(feature = "native")]
        let entry = (self.writes_executable && whole_project)
            .then(|| crate::commands::native::executable_entry(&configuration.source.workspace))
            .flatten();
        #[cfg(not(feature = "native"))]
        let entry: Option<&str> = None;
        #[cfg(feature = "native")]
        let _hosts = crate::extensions::Build::start();
        let writes = entry.is_some();
        let analyze = AnalyzeCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            keeps_hosts_run: true,
            hashes_tests: self.hashes_tests,
            keeps_server: self.keeps_server || writes,
            reporting: reporting.clone(),
            ..AnalyzeCommand::default()
        };
        let mut outcome = analyze.execute(configuration.clone(), color_choice)?;
        let summary = outcome.summary.take();
        let files = outcome.carries.files.take().filter(|_| whole_project);
        let tests = outcome.carries.tests.take();
        let server = outcome.carries.server.take();
        if outcome.exit_code != ExitCode::SUCCESS {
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
        let outcome = lint.execute(configuration.clone(), color_choice)?;
        if outcome.exit_code != ExitCode::SUCCESS {
            server.into_iter().for_each(|kept| kept.0.leak());

            return Ok(outcome);
        }

        let guard =
            GuardCommand { path, stdin_input, reporting, ends_without_rules: true, files, ..GuardCommand::default() };
        let mut outcome = guard.execute(configuration.clone(), color_choice)?;
        outcome.carries.tests = tests;
        if outcome.exit_code == ExitCode::SUCCESS && !writes {
            outcome.carries.server = server;
        } else if outcome.exit_code == ExitCode::SUCCESS {
            #[cfg(feature = "native")]
            if let Some(entry) = entry {
                outcome.exit_code = write_executable(entry, server.map(|kept| kept.0), configuration, color_choice)?;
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

/// Compiles the project's program `entry` into its one executable, from the analysis this build holds.
#[cfg(feature = "native")]
fn write_executable(
    entry: &str,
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

    crate::commands::native::write_project_executable(&install, &root, entry, server, configuration, color_choice)
}
