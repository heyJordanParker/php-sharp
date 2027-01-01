use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::ColorChoice;
use clap::Parser;

#[cfg(not(feature = "native"))]
use mago_database::DatabaseReader;
#[cfg(not(feature = "native"))]
use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;

use crate::commands::analyze::AnalyzeCommand;
use crate::commands::args::reporting::ReportingArgs;
use crate::commands::args::reporting::default_reporting_format;
use crate::commands::changes::Changes;
#[cfg(not(feature = "native"))]
use crate::commands::compile::report;
use crate::commands::guard::GuardCommand;
use crate::commands::lint::LintCommand;
use crate::commands::outcome::CommandOutcome;
#[cfg(feature = "native")]
use crate::commands::restore::Install;
use crate::commands::views::has_pages;
#[cfg(not(feature = "native"))]
use crate::commands::views::is_page;
#[cfg(not(feature = "native"))]
use crate::commands::views::unheard;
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

    /// Writes the project's one executable under `bin/` when the project has one: a console app, and a web app
    /// with a page that runs in the browser.
    #[arg(skip = true)]
    #[cfg_attr(not(feature = "native"), allow(dead_code))]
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
            writes_executable: false,
        }
    }
}

impl BuildCommand {
    pub fn execute(
        self,
        #[cfg_attr(not(feature = "native"), allow(unused_mut))] mut configuration: Configuration,
        color_choice: ColorChoice,
    ) -> Result<CommandOutcome, Error> {
        if self.watch {
            return watch(&configuration, |_| {}, without_watch());
        }
        let reporting = ReportingArgs { reporting_format: self.reporting_format, ..ReportingArgs::default() };
        let stdin_input = self.stdin_input.is_some();
        let whole_project = !self.staged && !stdin_input && self.path.is_empty();
        let path: Vec<PathBuf> = self.stdin_input.clone().into_iter().chain(self.path).collect();

        #[cfg(feature = "native")]
        let writes = self.writes_executable
            && whole_project
            && crate::commands::native::project_program(&configuration.source.workspace).is_some();
        #[cfg(not(feature = "native"))]
        let writes = false;
        let pages = whole_project && !self.hashes_tests && has_pages(&configuration.source.workspace);
        #[cfg(feature = "native")]
        if whole_project && let Err(message) = crate::commands::browser::declare(&configuration.source.workspace) {
            eprintln!("error: {message}");

            return Ok(ExitCode::FAILURE.into());
        }
        // The settings were read before the packages had a folder.
        #[cfg(feature = "native")]
        if !configuration.source.includes.iter().any(|folder| folder == "vendor")
            && configuration.source.workspace.join("vendor/npm").is_dir()
        {
            configuration.source.includes.insert(0, "vendor".to_owned());
        }
        let analyze = AnalyzeCommand {
            path: path.clone(),
            staged: self.staged,
            stdin_input,
            keeps_hosts_run: true,
            hashes_tests: self.hashes_tests,
            keeps_server: self.keeps_server || writes || pages,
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
        #[cfg(feature = "native")]
        if outcome.exit_code == ExitCode::SUCCESS && pages {
            // This machine serves each file as it is, which saves the time it takes to pack it.
            let packs = configuration.publishing;
            let server = server.map(|kept| kept.0);
            outcome.exit_code = crate::commands::browser::write(server, packs, configuration.clone(), color_choice)?;
            if outcome.exit_code == ExitCode::SUCCESS && writes {
                outcome.exit_code = write_executable(None, configuration, color_choice)?;
            }

            return Ok(outcome);
        }
        // The compiler for the browser finds these itself, and this `sharp` has none.
        #[cfg(not(feature = "native"))]
        if outcome.exit_code == ExitCode::SUCCESS
            && pages
            && let Some(kept) = &server
        {
            let app: Vec<_> = kept.0.database().files().filter(|file| file.name.starts_with(b"app/")).collect();
            let hears = app.iter().any(|view| is_page(view));
            let mistakes = IssueCollection::from(unheard(&app, |_| hears));
            if !mistakes.is_empty() {
                report(mistakes, kept.0.database().read_only(), &configuration, color_choice)?;
                outcome.exit_code = ExitCode::FAILURE;

                return Ok(outcome);
            }
        }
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

/// Compiles the project into its one executable, from the analysis this build holds.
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
