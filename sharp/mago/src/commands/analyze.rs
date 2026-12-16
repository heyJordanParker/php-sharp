//! Static analysis command implementation.
//!
//! This module implements the `mago analyze` command, which performs comprehensive
//! static type analysis on PHP codebases to identify type errors, unused code,
//! null safety violations, and other logical issues.
//!
//! # Analysis Process
//!
//! The analyzer follows a multi-phase approach:
//!
//! 1. **Prelude Loading**: Load embedded stubs for PHP built-ins and popular libraries
//! 2. **Database Loading**: Scan and load source files from the workspace
//! 3. **Codebase Model Building**: Construct a complete symbol table and type graph
//! 4. **Analysis**: Perform type checking, control flow analysis, and issue detection
//! 5. **Filtering**: Apply ignore rules and baseline comparisons
//! 6. **Reporting**: Output issues in the configured format
//!
//! # Type Analysis
//!
//! The analyzer performs deep type analysis including:
//!
//! - Type inference and propagation
//! - Type mismatch detection
//! - Null safety checking
//! - Return type validation
//! - Parameter type checking
//! - Property access validation
//!
//! # Stub Support
//!
//! The analyzer includes embedded stubs (`prelude`) containing type information
//! for PHP built-in functions and popular libraries. This enables accurate type
//! checking even for external symbols. Stubs can be disabled with `--no-stubs`
//! for debugging or testing purposes.

use std::borrow::Cow;
use std::hash::DefaultHasher;
use std::hash::Hasher;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;

use clap::ColorChoice;
use clap::Parser;
use notify::EventKind;
use notify::RecursiveMode;

use mago_analyzer::code::IssueCode;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferenceKind;
use mago_codex::reference::SymbolReferences;
use mago_composer::autoload::MAPS;
use mago_composer::autoload::vendor_folder;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::DatabaseReader;
use mago_database::change::ChangeLog;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::membership::CanonicalFolders;
use mago_database::membership::WorkspaceMatcher;
use mago_database::watcher::DatabaseWatcher;
use mago_database::watcher::WatchOptions;
use mago_database::watcher::start_watcher;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_orchestrator::Orchestrator;
use mago_orchestrator::service::incremental_analysis::Scans;
use mago_orchestrator::service::phase::Phase;
use mago_prelude::Prelude;
use mago_reporting::CompiledIgnoreSet;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::baseline::BaselineVariant;
use mago_server::Server;
use mago_server::Settings as ServerSettings;
use mago_word::Word;
use mago_word::ascii_lowercase_word;
use mago_word::word;

use crate::commands::args::baseline_reporting::BaselineReportingArgs;
use crate::commands::args::substitution::Substitution;
use crate::commands::args::substitution::SubstitutionArgs;
use crate::commands::args::substitution::substitute;
use crate::commands::compile::HostsChange;
use crate::commands::compile::HostsCompile;
use crate::commands::compile::Loaded;
use crate::commands::compile::Recompiled;
use crate::commands::compile::compile_for_hosts;
use crate::commands::compile::compile_with_hosts;
use crate::commands::compile::hosts_key;
use crate::commands::compile::is_package_file;
use crate::commands::compile::release_hosts_folders;
use crate::commands::compile::restored_server;
use crate::commands::compile::restored_unchanged;
use crate::commands::outcome::CommandOutcome;
use crate::commands::stdin_input;
use crate::config::Configuration;
use crate::error::Error;
use crate::extensions::host_code_folder;
use crate::extensions::host_source_files;
use crate::extensions::initialize_external_analyzer;
use crate::extensions::is_code_file;
use crate::extensions::start_external_analyzer;
use crate::service::BaselineIssueProcessor;
use crate::utils::create_orchestrator;
use crate::utils::git;

/// The outcome of a watch mode session.
enum WatchOutcome {
    /// A restart was requested due to a configuration, baseline, or dependency file change.
    Restart(String),
}

/// Command for performing static type analysis on PHP code.
///
/// This command runs comprehensive static analysis to detect type errors,
/// unused code, unreachable code paths, and other logical issues that can
/// be found without executing the code.
///
/// # Analysis Features
///
/// The analyzer provides:
///
/// - **Type Checking**: Validates type compatibility across assignments, calls, and returns
/// - **Unused Detection**: Finds unused variables, functions, classes, and expressions
/// - **Dead Code Analysis**: Identifies unreachable code paths
/// - **Null Safety**: Detects potential null pointer dereferences
/// - **Exception Tracking**: Validates thrown exceptions are handled or declared
/// - **Type Inference**: Infers types where not explicitly annotated
///
/// # Stubs and Context
///
/// By default, the analyzer loads embedded stubs for PHP built-ins and popular
/// libraries, providing accurate type information for external symbols. This can
/// be disabled with `--no-stubs` for testing or debugging.
#[derive(Parser, Debug, Default)]
#[command(
    name = "analyze",
    // Alias for the British
    alias = "analyse",
)]
pub struct AnalyzeCommand {
    /// Specific files or directories to read beside the source paths.
    ///
    /// The analyzer analyzes every source file in mago.toml, plus these paths,
    /// and reports the whole project's issues, so an edit that breaks a file
    /// reading a named file fails the check. `--fix` fixes only these paths.
    ///
    /// This is useful for targeted analysis, testing changes, or integrating
    /// with development workflows and CI systems.
    #[arg()]
    pub path: Vec<PathBuf>,

    /// Disable built-in PHP and library stubs for analysis.
    ///
    /// By default, the analyzer uses stubs for built-in PHP functions and popular
    /// libraries to provide accurate type information. Disabling this may result
    /// in more reported issues when external symbols can't be resolved.
    #[arg(long, default_value_t = false)]
    pub no_stubs: bool,

    /// Ignore the `ignore` list from the analyzer configuration.
    ///
    /// Reports every issue the analyzer finds, including codes suppressed by the
    /// configured `ignore` entries. Useful for one-off runs that audit what is
    /// currently being hidden. The baseline is unaffected.
    #[arg(long, default_value_t = false)]
    pub skip_ignores: bool,

    /// Enable watch mode for continuous analysis (experimental).
    ///
    /// When enabled, the analyzer watches the workspace for file changes and
    /// automatically re-runs analysis whenever PHP files are modified,
    /// created, or deleted. This provides instant feedback during development.
    ///
    /// The analyzer also watches configuration files (`mago.toml`), baseline
    /// files, and Composer files (`composer.json`, `composer.lock`) for changes.
    /// When any of these files change, the analyzer automatically restarts
    /// with the updated configuration.
    ///
    /// Press Ctrl+C to stop watching.
    #[arg(long, default_value_t = false, conflicts_with = "substitutions")]
    pub watch: bool,

    /// Keep the extension hosts' run in the `.sharp` folder, as `compile` does, which `build` sets.
    #[arg(skip)]
    pub keeps_hosts_run: bool,

    /// List all available analyzer issue codes in JSON format.
    ///
    /// Outputs a JSON array of all issue code strings that the analyzer
    /// can report. Useful for tooling integration and documentation.
    #[arg(long, conflicts_with_all = ["path", "no_stubs", "skip_ignores", "watch", "reporting_target", "reporting_format"])]
    pub list_codes: bool,

    /// Only analyze files that are staged in git.
    ///
    /// This flag is designed for git pre-commit hooks. It will find all PHP files
    /// currently staged for commit and analyze only those files.
    ///
    /// Fails if not in a git repository.
    #[arg(long, conflicts_with_all = ["path", "list_codes", "watch", "substitutions"])]
    pub staged: bool,

    /// Read the file content from stdin and use the given path for baseline and reporting.
    ///
    /// Intended for editor integrations: pipe unsaved buffer content and pass the real file path
    /// so baseline entries and issue locations use the correct path.
    #[arg(long, conflicts_with_all = ["list_codes", "watch", "staged"])]
    pub stdin_input: bool,

    /// Build the codebase and run the extensions' before-analysis hooks, then analyze no file.
    ///
    /// Reports only the issues those hooks raise and each file's parse errors, without the baseline. Useful for extensions
    /// that write what they read from the codebase, such as a discovery manifest.
    #[arg(long, conflicts_with_all = ["list_codes", "watch", "staged", "stdin_input"])]
    pub scan_only: bool,

    /// Hidden flag to catch `--only` usage and show a helpful error.
    #[arg(long, hide = true, num_args = 1..)]
    pub only: Vec<String>,

    /// Arguments related to reporting issues with baseline support.
    #[clap(flatten)]
    pub baseline_reporting: BaselineReportingArgs,

    /// File-content substitutions (`--substitute ORIG=TEMP`).
    #[clap(flatten)]
    pub substitution: SubstitutionArgs,
}

impl AnalyzeCommand {
    /// Executes the static analysis process.
    ///
    /// This method orchestrates the complete analysis workflow:
    ///
    /// 1. **Load Prelude**: Decode embedded stubs for PHP built-ins (unless `--no-stubs`)
    /// 2. **Create Orchestrator**: Initialize with configuration and color settings
    /// 3. **Apply Overrides**: Use `path` argument if provided to override config paths
    /// 4. **Load Database**: Scan workspace and include external files for context
    /// 5. **Validate Files**: Ensure at least one host file exists to analyze
    /// 6. **Create Service**: Initialize analysis service with database and prelude
    /// 7. **Run Analysis**: Perform type checking and issue detection
    /// 8. **Filter Issues**: Apply ignore rules from configuration
    /// 9. **Process Results**: Report issues through baseline processor
    ///
    /// # Arguments
    ///
    /// * `configuration` - The loaded configuration containing analyzer settings
    /// * `color_choice` - Whether to use colored output
    ///
    /// # Returns
    ///
    /// - `Ok(ExitCode::SUCCESS)` if analysis completed successfully
    /// - `Err(Error)` if database loading, analysis, or reporting failed
    ///
    /// # File Types
    ///
    /// The analyzer distinguishes between:
    /// - **Host files**: Source files to analyze (from configured paths)
    /// - **External files**: Context files (from includes) that provide type information
    ///
    /// Only host files are analyzed for issues; external files only contribute to
    /// the symbol table and type graph.
    pub fn execute(self, configuration: Configuration, color_choice: ColorChoice) -> Result<CommandOutcome, Error> {
        if !self.only.is_empty() {
            eprintln!("error: the `--only` flag is not available for the analyzer.");
            eprintln!();
            eprintln!("  Unlike the linter, the analyzer is not rule-based and does not support");
            eprintln!("  selectively enabling individual checks.");
            eprintln!();
            eprintln!("  To filter the output to specific issue codes, use `--retain-code`:");
            eprintln!();
            eprintln!("    mago analyze --retain-code {}", self.only.join(" --retain-code "));
            eprintln!();
            eprintln!("  This runs the full analysis but only reports issues matching the given codes.");
            eprintln!("  Use `mago analyze --list-codes` to see all available codes.");

            return Ok(ExitCode::FAILURE.into());
        }

        if self.list_codes {
            let codes: Vec<_> = IssueCode::all().iter().map(|c| c.as_str()).collect();

            println!("{}", serde_json::to_string_pretty(&codes)?);

            return Ok(ExitCode::SUCCESS.into());
        }

        // Check if watch mode is enabled early, since it needs a restart loop
        if self.watch {
            return self.run_watch_loop(configuration, color_choice).map(CommandOutcome::from);
        }

        let trace_enabled = tracing::enabled!(tracing::Level::TRACE);
        let command_start = trace_enabled.then(Instant::now);

        let orchestrator_init_start = trace_enabled.then(Instant::now);
        let substitutions = self.substitution.resolve()?;

        let mut orchestrator = create_orchestrator(&configuration, color_choice, true, false);
        analyze_the_whole_workspace_without_paths(&mut orchestrator);
        orchestrator.add_exclude_patterns(configuration.analyzer.excludes.iter());

        let stdin_override =
            stdin_input::resolve_stdin_override(self.stdin_input, &self.path, &configuration.source.workspace)?;

        let workspace = configuration.source.workspace.as_path();
        let mut scope = None;
        if !self.stdin_input && self.staged {
            let staged_paths = git::get_staged_file_paths(workspace)?;
            if staged_paths.is_empty() {
                tracing::info!("No staged files to analyze.");
                return Ok(ExitCode::SUCCESS.into());
            }

            if self.baseline_reporting.reporting.fix {
                git::ensure_staged_files_are_clean(workspace, &staged_paths)?;
            }

            scope = Some(scope_to(&mut orchestrator, workspace, &staged_paths, &substitutions)?);
        } else if !self.path.is_empty() {
            scope = Some(scope_to(&mut orchestrator, workspace, &self.path, &substitutions)?);
        }
        orchestrator.autoload_vendor(workspace)?;

        let orchestrator_init_duration = orchestrator_init_start.map(|s| s.elapsed());
        let load_inputs_start = trace_enabled.then(Instant::now);
        let mut prelude_duration = None;
        let mut load_database_duration = None;
        // A run over the whole project compiles it too, as an agent's save needs: into the `.sharp` folder and the
        // hosts' folder, from one analysis and one lowering. With no host enabled, a run that reads the files as the
        // compile reads them, without `--no-stubs` or `--substitute`, reports that analysis. Otherwise the hosts start
        // beside the compile, and the run reports that analysis as the hosts take it over. A run on named files, staged
        // files or standard input, or one that only scans, compiles only the hosts' folder.
        let mut compile_summary = None;
        let (external_analyzer, compiled, loaded) = if scope.is_some() || self.stdin_input || self.scan_only {
            let extension_hosts = compile_for_hosts(&configuration)?.0;
            let external_analyzer = start_external_analyzer(
                &extension_hosts,
                configuration.php_version,
                &configuration.analyzer.plugins,
                configuration.analyzer.disable_default_plugins,
                &configuration.environment,
            );
            (external_analyzer, None, Loaded::Nothing)
        } else {
            let analysis = !self.no_stubs && substitutions.is_empty();
            let (external_analyzer, outcome, loaded) =
                compile_with_hosts(&configuration, color_choice, analysis, self.keeps_hosts_run)?;
            // A fix pass goes on without a host that failed, so the fix of what made it fail still runs.
            if let Some(host) = outcome.failed_host().filter(|_| self.baseline_reporting.reporting.fix) {
                return Err(Error::FailedExtensionHost(host.to_owned()));
            }
            if outcome.refused() {
                return outcome.print_refusal(&configuration.source.workspace, &configuration, color_choice);
            }
            compile_summary = Some(outcome.summary().to_owned());
            (external_analyzer, Some(outcome.into_parts()), loaded)
        };

        let load_inputs_duration;
        let service_run_start;
        if let Some(external_analyzer) = external_analyzer {
            orchestrator.set_external_analyzer_handle(external_analyzer);
        }
        // The run reports from the compile's analysis, or from the analysis with the hosts that followed it.
        let (mut server, mut issues) = match loaded {
            Loaded::Analysis(server, issues) => {
                load_inputs_duration = load_inputs_start.map(|s| s.elapsed());
                service_run_start = trace_enabled.then(Instant::now);
                (*server, issues)
            }
            // A run over the whole project that reads the files as the compile reads them takes its analysis from the
            // one the last compile left, so it rechecks only what changed since.
            loaded @ (Loaded::Nothing | Loaded::Unchanged(_))
                if scope.is_none() && !self.stdin_input && !self.no_stubs && substitutions.is_empty() =>
            {
                let load = Phase::start("load");
                let mut server = match loaded {
                    Loaded::Unchanged(unchanged) => restored_unchanged(&configuration, &orchestrator, *unchanged)?,
                    _ => restored_server(&configuration, &orchestrator, None)?,
                };
                if self.scan_only {
                    server = server.scan_only();
                }
                load_inputs_duration = load_inputs_start.map(|s| s.elapsed());
                load.end();
                service_run_start = trace_enabled.then(Instant::now);
                let issues = server.analyze_changed()?.issues;
                (server, issues)
            }
            // A check of named files, staged files or standard input that reads the files as the compile reads them
            // rechecks, from the analysis the last compile left with its hosts' part, only what its files change, and
            // keeps nothing of it, so content that is not saved never reaches the stored analysis. It reports nothing in
            // a Composer package's files, which that analysis holds as the compile's own.
            Loaded::Nothing
                if (scope.is_some() || self.stdin_input)
                    && !self.scan_only
                    && !self.no_stubs
                    && substitutions.is_empty() =>
            {
                let load = Phase::start("load");
                let hosts = configuration
                    .extension_hosts
                    .values()
                    .any(|host| host.enabled)
                    .then(|| hosts_key(&configuration).to_vec());
                let mut server = restored_server(&configuration, &orchestrator, hosts.as_deref())?;
                if let Some((name, content)) = stdin_override {
                    let database = server.database_mut();
                    match database.get_id(name.as_bytes()) {
                        Some(id) => {
                            database.update(id, Cow::Owned(content));
                        }
                        None => {
                            let path = workspace.join(&name);
                            database.add(File::new(
                                Cow::Owned(name.into_bytes()),
                                FileType::Host,
                                Some(path),
                                Cow::Owned(content),
                            ));
                        }
                    }
                }
                orchestrator.add_external_initialization_files(server.database_mut())?;
                load_inputs_duration = load_inputs_start.map(|s| s.elapsed());
                load.end();
                service_run_start = trace_enabled.then(Instant::now);
                let issues = match hosts {
                    Some(hosts) => {
                        server
                            .analyze_with_hosts(
                                orchestrator.get_analyzer_plugin_registry(),
                                hosts,
                                &CanonicalFolders::default(),
                            )?
                            .issues
                    }
                    None => server.analyze_changed()?.issues,
                };
                let database = server.database();
                let issues = issues
                    .into_iter()
                    .filter(|issue| {
                        !issue
                            .primary_span()
                            .and_then(|span| database.get_ref(&span.file_id).ok())
                            .is_some_and(is_package_file)
                    })
                    .collect();
                (server, issues)
            }
            loaded => {
                let (files, scans) = match loaded {
                    Loaded::Files(files, scans) => (Some(*files), scans),
                    _ => (None, Scans::default()),
                };

                let load = Phase::start("load");
                let (prelude_database, database) = rayon::join(
                    || {
                        let start = trace_enabled.then(Instant::now);
                        let prelude_database = self.prelude_database();
                        prelude_duration = start.map(|s| s.elapsed());
                        prelude_database
                    },
                    || {
                        let start = trace_enabled.then(Instant::now);
                        let database = match files {
                            Some(mut database) => {
                                orchestrator.add_external_initialization_files(&mut database).map(|()| database)
                            }
                            None => orchestrator
                                .load_database(&configuration.source.workspace, true, None, stdin_override)
                                .map(Database::into_static),
                        };
                        load_database_duration = start.map(|s| s.elapsed());
                        database
                    },
                );

                let mut database = database?;
                substitute(&substitutions, &mut database, workspace)?;
                database.merge_base(prelude_database);
                load_inputs_duration = load_inputs_start.map(|s| s.elapsed());
                load.end();

                if !database.files().any(|f| f.file_type == FileType::Host) {
                    tracing::warn!("No files found to analyze.");

                    return Ok(ExitCode::SUCCESS.into());
                }

                service_run_start = trace_enabled.then(Instant::now);
                let mut server = Server::new(database.into_static(), self.prelude(), server_settings(&orchestrator))
                    .with_scans(scans);
                if self.scan_only {
                    server = server.scan_only();
                }
                let issues = server.analyze()?.issues;
                (server, issues)
            }
        };
        let awaited_files = if self.baseline_reporting.reporting.fix {
            self.await_whole_chains(
                &orchestrator,
                &configuration,
                color_choice,
                &mut server,
                &mut issues,
                scope.as_ref(),
            )?
        } else {
            Vec::new()
        };
        // A whole project's compile ran the law checks, whose refusals its outcome holds below, so only a run with no
        // compile of its own checks the laws here.
        if compiled.is_none() {
            issues.extend(server.law_refusals()?);
        }
        let report = Phase::start("report");
        // Each issue that refused a file of the compile and that the analysis did not report, as a law left unproven. A
        // file the async fixes changed was analyzed again, so what the compile found in it no longer holds.
        let refused: Vec<Issue> = match &compiled {
            Some((refused, _)) => refused
                .iter()
                .filter(|issue| !issues.iter().any(|held| held == *issue))
                .filter(|issue| !issue.primary_span().is_some_and(|span| awaited_files.contains(&span.file_id)))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        issues.extend(refused);
        let service_run_duration = service_run_start.map(|s| s.elapsed());
        let ignore_set = self.compile_ignore_set(&configuration);
        let database = server.database_mut();

        issues.filter_out_ignored(&ignore_set, |file_id| {
            database.get_ref(&file_id).ok().map(|f| String::from_utf8_lossy(&f.name).into_owned())
        });

        if let Some(scope) = &scope {
            issues = fixes_only_in(scope, database, issues);
        }

        let processor = self.baseline_reporting.get_processor(
            color_choice,
            None,
            BaselineVariant::default(),
            configuration.editor_url.clone(),
            configuration.analyzer.minimum_fail_level,
            self.staged || !self.path.is_empty() || self.stdin_input,
            &configuration.source.workspace,
        );

        let (mut exit_code, mut changed_file_ids) = processor.process_issues(&orchestrator, database, issues)?;
        for file in awaited_files {
            if !changed_file_ids.contains(&file) {
                changed_file_ids.push(file);
            }
        }
        // Each other error of the compile, as a PHP file someone wrote where a source's PHP file goes, fails the run.
        for error in compiled.iter().flat_map(|(_, errors)| errors) {
            tracing::error!("{error}");
            exit_code = ExitCode::FAILURE;
        }
        let mut outcome = CommandOutcome::with_changes(exit_code, database, changed_file_ids.iter().copied())?;
        outcome.summary = compile_summary.filter(|_| exit_code == ExitCode::SUCCESS);
        report.end();

        if self.staged && !changed_file_ids.is_empty() {
            git::stage_files(&configuration.source.workspace, database, changed_file_ids)?;
        }

        let drop_server_start = trace_enabled.then(Instant::now);
        if self.keeps_hosts_run {
            outcome.carries.files =
                compiled.is_some().then(|| server.database().files().filter(|file| file.path.is_some()).collect());
        }
        server.leak();
        let drop_server_duration = drop_server_start.map(|s| s.elapsed());

        let drop_orchestrator_start = trace_enabled.then(Instant::now);
        drop(orchestrator);
        let drop_orchestrator_duration = drop_orchestrator_start.map(|s| s.elapsed());

        if let Some(start) = command_start {
            tracing::trace!("Orchestrator initialized in {:?}.", orchestrator_init_duration.unwrap_or_default());
            tracing::trace!("Prelude decoded in {:?} (concurrent task).", prelude_duration.unwrap_or_default());
            tracing::trace!("Database loaded in {:?} (concurrent task).", load_database_duration.unwrap_or_default());
            tracing::trace!("Prelude and database loaded in {:?}.", load_inputs_duration.unwrap_or_default());
            tracing::trace!("Analysis server ran in {:?}.", service_run_duration.unwrap_or_default());
            tracing::trace!("Server dropped in {:?}.", drop_server_duration.unwrap_or_default());
            tracing::trace!("Orchestrator dropped in {:?}.", drop_orchestrator_duration.unwrap_or_default());
            tracing::trace!("Analyze command finished in {:?}.", start.elapsed());
        }

        Ok(outcome)
    }

    /// Compiles the configured ignore entries, or an empty set with `--skip-ignores`.
    fn compile_ignore_set(&self, configuration: &Configuration) -> CompiledIgnoreSet {
        if self.skip_ignores {
            return CompiledIgnoreSet::default();
        }

        CompiledIgnoreSet::compile(&configuration.analyzer.ignore, configuration.source.glob.to_database_settings())
    }

    /// Decodes the prelude's stub files, which join the workspace database, or none with `--no-stubs`.
    ///
    /// The server decodes the prelude's codebase itself, through [`Self::prelude`].
    fn prelude_database(&self) -> Database<'static> {
        if self.no_stubs {
            Prelude::default().database
        } else {
            Prelude::decode_database(mago_prelude::ENCODED).expect("Failed to decode embedded prelude")
        }
    }

    /// The function the server calls to decode the prelude's codebase for each analysis from scratch.
    fn prelude(&self) -> fn() -> (CodebaseMetadata, SymbolReferences) {
        if self.no_stubs { Default::default } else { decode_prelude }
    }

    /// Wraps watch mode in a restart loop.
    ///
    /// When configuration files, baseline files, or Composer files change,
    /// the watch session restarts with the reloaded configuration, in a thread pool of its `threads` and `stack-size`.
    /// The watcher of those files is live before each load of the configuration, so a change made after `mago` first
    /// read it restarts the watch too.
    fn run_watch_loop(&self, configuration: Configuration, color_choice: ColorChoice) -> Result<ExitCode, Error> {
        let (mut restart_watcher, mut configuration) = watch_and_reload(configuration)?;
        loop {
            let restart_reasons = &mut restart_watcher.reasons;
            match session_thread_pool(&configuration)?
                .install(|| self.run_watch_session(&configuration, color_choice, restart_reasons))?
            {
                WatchOutcome::Restart(reason) => {
                    tracing::info!("Restarting analysis: {reason}");

                    // The restart watcher stops here, once the next one is live.
                    (restart_watcher, configuration) = watch_and_reload(configuration)?;
                }
            }
        }
    }

    /// Runs one watch session under `configuration`, until a change to `restart_reasons`' files restarts it.
    ///
    /// `restart_reasons` is borrowed mutably, which lets the session move to the thread pool it runs in.
    fn run_watch_session(
        &self,
        configuration: &Configuration,
        color_choice: ColorChoice,
        restart_reasons: &mut mpsc::Receiver<String>,
    ) -> Result<WatchOutcome, Error> {
        let mut orchestrator = create_orchestrator(configuration, color_choice, false, true);
        analyze_the_whole_workspace_without_paths(&mut orchestrator);
        orchestrator.add_exclude_patterns(configuration.analyzer.excludes.iter());
        let scope = if self.path.is_empty() {
            None
        } else {
            Some(scope_to(&mut orchestrator, &configuration.source.workspace, &self.path, &[])?)
        };
        orchestrator.autoload_vendor(&configuration.source.workspace)?;

        // The watcher reports each change from here on before the hosts' compile or the analysis reads a file, so
        // an edit made after a file is read reaches it, and one made before is in what was read.
        tracing::info!("Starting watch mode. Press Ctrl+C to stop.");
        let workspace = &configuration.source.workspace;
        let mut watcher =
            DatabaseWatcher::new(Database::new(orchestrator.database_configuration(workspace, true).into_static()));
        watcher.watch(WatchOptions { poll_interval: Some(Duration::from_millis(500)), ..Default::default() })?;

        let mut hosts = HostsCompile::new(configuration)?;
        hosts.recompile(watcher.database(), &[])?;
        if let Some(external_analyzer) = initialize_external_analyzer(
            hosts.extension_hosts(),
            configuration.php_version,
            &configuration.analyzer.plugins,
            configuration.analyzer.disable_default_plugins,
            &configuration.environment,
        )
        .map_err(|error| mago_orchestrator::OrchestratorError::General(error.to_string()))?
        {
            orchestrator.set_external_analyzer(external_analyzer);
        }
        let database = orchestrator.load_database(workspace, true, Some(self.prelude_database()), None)?.into_static();
        *watcher.database_mut() = database;

        self.run_watch_mode(orchestrator, configuration, color_choice, scope, watcher, hosts, restart_reasons)
    }

    /// Runs in watch mode, continuously monitoring for file changes and re-analyzing.
    ///
    /// `watcher` holds the files the watch watches and reports each change to them, `hosts` compiles each change for
    /// the extension hosts, and `restart_receiver` reports each change to the configuration, baseline and Composer
    /// files, for which it returns `WatchOutcome::Restart` so the caller can reload configuration and restart. Each
    /// report renders from the server's database, which also holds each file the autoload maps served, as the one-shot
    /// command's does.
    #[allow(clippy::too_many_arguments)]
    fn run_watch_mode(
        &self,
        orchestrator: Orchestrator<'_>,
        configuration: &Configuration,
        color_choice: ColorChoice,
        scope: Option<WorkspaceMatcher>,
        mut watcher: DatabaseWatcher<'static>,
        mut hosts: HostsCompile,
        restart_receiver: &mpsc::Receiver<String>,
    ) -> Result<WatchOutcome, Error> {
        let mut server = Server::new(watcher.database().clone(), self.prelude(), server_settings(&orchestrator));

        tracing::info!("Watching {} for changes...", configuration.source.workspace.display());
        tracing::info!("Running initial analysis...");

        let mut issues = server.analyze()?.issues;
        issues.extend(server.law_refusals()?);

        let ignore_set = self.compile_ignore_set(configuration);

        issues.filter_out_ignored(&ignore_set, |file_id| {
            server.database().get_ref(&file_id).ok().map(|f| String::from_utf8_lossy(&f.name).into_owned())
        });

        let processor = self.baseline_reporting.get_processor(
            color_choice,
            None,
            BaselineVariant::default(),
            configuration.editor_url.clone(),
            configuration.analyzer.minimum_fail_level,
            self.staged || !self.path.is_empty() || self.stdin_input,
            &configuration.source.workspace,
        );

        report(&processor, &orchestrator, &mut server, issues, scope.as_ref());

        tracing::info!("Initial analysis complete. Watching for changes...");

        loop {
            // Check for restart triggers (config, baseline, composer changes).
            if let Ok(reason) = restart_receiver.try_recv() {
                return Ok(WatchOutcome::Restart(reason));
            }

            // The hosts read nothing until the next analysis, so other runs may compile into their folder meanwhile.
            release_hosts_folders();
            let changed_file_ids = watcher.wait()?;
            if changed_file_ids.is_empty() {
                continue;
            }

            tracing::info!("Detected {} file change(s), re-analyzing...", changed_file_ids.len());

            // A host's worker keeps each class it loaded, as PHP declares a class once, so the workers that loaded a
            // class whose compiled file changed start again, and the files whose hooks read one are checked again. The
            // classes a recompiled or deleted file declared in the last analysis count too: one it no longer declares
            // changed.
            let changed: Vec<Word> = match hosts.recompile(watcher.database(), &changed_file_ids)? {
                HostsChange::Unchanged => Vec::new(),
                HostsChange::Recompiled(Recompiled { files, classes }) => {
                    let deleted =
                        |file_id| changed_file_ids.contains(&file_id) && watcher.database().get_ref(&file_id).is_err();
                    declared_classes(server.codebase(), |file_id| files.contains(&file_id) || deleted(file_id))
                        .into_iter()
                        .chain(classes)
                        .collect()
                }
                HostsChange::Unknown => declared_classes(server.codebase(), |_| true),
            };
            *server.database_mut() = watcher.database().clone().into_static();
            let read = server.reload_classes(changed)?;
            let mut issues = server.analyze_incremental(&[changed_file_ids, read].concat())?.issues;
            issues.extend(server.law_refusals()?);
            issues.filter_out_ignored(&ignore_set, |file_id| {
                server.database().get_ref(&file_id).ok().map(|f| String::from_utf8_lossy(&f.name).into_owned())
            });

            report(&processor, &orchestrator, &mut server, issues, scope.as_ref());

            tracing::info!("Analysis complete. Watching for changes...");
        }
    }
}

/// The classes `codebase` declares in each file `in_file` accepts, each by its lowercase name, as a worker's class loads
/// name them.
fn declared_classes(codebase: &CodebaseMetadata, in_file: impl Fn(FileId) -> bool) -> Vec<Word> {
    codebase
        .class_likes
        .values()
        .filter(|class| in_file(class.span.file_id))
        .map(|class| ascii_lowercase_word(class.original_name.as_bytes()))
        .collect()
}

/// Reports one watch round's `issues` from `server`'s database. An issue that names a file the database lacks, as one
/// deleted after the analysis read it, is left out, and the round that analyzes the file again reports it. A report that
/// fails is logged, and the watch goes on to the next change.
fn report(
    processor: &BaselineIssueProcessor,
    orchestrator: &Orchestrator<'_>,
    server: &mut Server,
    issues: IssueCollection,
    scope: Option<&WorkspaceMatcher>,
) {
    let database = server.database();
    let issues = match scope {
        Some(scope) => fixes_only_in(scope, database, issues),
        None => issues,
    };
    let issues: IssueCollection = issues
        .into_iter()
        .filter(|issue| {
            issue.annotations.iter().all(|annotation| {
                annotation.span.file_id.is_zero() || database.get_ref(&annotation.span.file_id).is_ok()
            })
        })
        .collect();
    if let Err(error) = processor.process_issues(orchestrator, server.database_mut(), issues) {
        tracing::error!("Failed to report results: {error}");
    }
}

/// Projects the orchestrator's resolved configuration down to what an analysis server needs.
pub(crate) fn server_settings(orchestrator: &Orchestrator<'_>) -> ServerSettings {
    ServerSettings {
        parser: orchestrator.config.parser_settings,
        analyzer: orchestrator.config.analyzer_settings.clone(),
        plugin_registry: orchestrator.get_analyzer_plugin_registry(),
        use_progress_bars: orchestrator.config.use_progress_bars,
        autoloader: orchestrator.autoloader(),
    }
}

/// Makes an empty `[source] paths` mean the whole workspace, as the configuration documents.
pub(crate) fn analyze_the_whole_workspace_without_paths(orchestrator: &mut Orchestrator<'_>) {
    if orchestrator.config.paths.is_empty() {
        orchestrator.config.paths.push(".".to_owned());
    }
}

/// Adds the `named` files to the host paths and returns the scope that reports only their issues.
///
/// The rest of the workspace stays loaded, so rules that judge files against each other still see
/// it. A named file that `--substitute` replaces is loaded, for its replacement to take its place,
/// and scoped by its replacement's disk path, which the replacement keeps.
fn scope_to(
    orchestrator: &mut Orchestrator<'_>,
    workspace: &Path,
    named: &[PathBuf],
    substitutions: &[Substitution],
) -> Result<WorkspaceMatcher, Error> {
    let paths = named
        .iter()
        .map(|path| {
            let substituted = workspace.join(path).canonicalize().ok().and_then(|named| {
                substitutions
                    .iter()
                    .find(|substitution| substitution.original.canonicalize().is_ok_and(|original| original == named))
            });

            substituted.map_or(path, |substitution| &substitution.temporary).to_string_lossy().into_owned()
        })
        .collect::<Vec<_>>();

    let scope = WorkspaceMatcher::from_configuration(&DatabaseConfiguration {
        workspace: Cow::Borrowed(workspace),
        paths: paths.iter().map(|path| Cow::Borrowed(path.as_bytes())).collect(),
        includes: Vec::new(),
        patches: Vec::new(),
        excludes: Vec::new(),
        extensions: orchestrator
            .config
            .extensions
            .iter()
            .map(|extension| Cow::Borrowed(extension.as_bytes()))
            .collect(),
        glob: orchestrator.config.glob,
    })?;
    orchestrator.config.paths.extend(named.iter().map(|path| path.to_string_lossy().into_owned()));

    Ok(scope)
}

/// The codes of the async fixes, whose edits make a method `async` and await what it calls or emits, so the methods that
/// call it need the same fixes in turn.
const CHAIN_CODES: [IssueCode; 4] =
    [IssueCode::AwaitOutsideAsync, IssueCode::AsyncNotAwaited, IssueCode::AsyncNeedsAwait, IssueCode::InvalidArgument];

impl AnalyzeCommand {
    /// Applies the async fixes of `issues` and rechecks the files they change, until no async fix is left, so one fix
    /// pass makes a whole chain of callers `async`: each method its callee's new `async` reaches is awaited and made
    /// `async` in the same run. `issues` becomes the analysis after the last change. Returns the files it changed.
    ///
    /// # Errors
    ///
    /// Returns the error of writing a fix or of the analysis.
    fn await_whole_chains(
        &self,
        orchestrator: &Orchestrator<'_>,
        configuration: &Configuration,
        color_choice: ColorChoice,
        server: &mut Server,
        issues: &mut IssueCollection,
        scope: Option<&WorkspaceMatcher>,
    ) -> Result<Vec<FileId>, Error> {
        let codes = CHAIN_CODES.map(|code| code.to_string());
        let ignore_set = self.compile_ignore_set(configuration);
        let processor = self.baseline_reporting.get_processor(
            color_choice,
            None,
            BaselineVariant::default(),
            configuration.editor_url.clone(),
            configuration.analyzer.minimum_fail_level,
            self.staged || !self.path.is_empty() || self.stdin_input,
            &configuration.source.workspace,
        );
        let mut changed = Vec::new();
        let mut last = Vec::new();
        loop {
            let rewritten = rewrite_async_parameters(server, issues)?;
            if !rewritten.is_empty() {
                *issues = server.analyze_incremental(&rewritten)?.issues;
                for file in rewritten {
                    if !changed.contains(&file) {
                        changed.push(file);
                    }
                }
            }
            let mut chain: IssueCollection = issues
                .iter()
                .filter(|issue| !issue.edits.is_empty() && issue.code.as_ref().is_some_and(|code| codes.contains(code)))
                .cloned()
                .collect();
            let database = server.database_mut();
            chain.filter_out_ignored(&ignore_set, |file_id| {
                database.get_ref(&file_id).ok().map(|f| String::from_utf8_lossy(&f.name).into_owned())
            });
            if let Some(scope) = scope {
                chain = fixes_only_in(scope, database, chain);
            }
            let mut found: Vec<(Option<String>, String)> =
                chain.iter().map(|issue| (issue.code.clone(), issue.message.clone())).collect();
            found.sort();
            // A fix the analysis after it reports again would only repeat, so the chain is as settled as it gets.
            if chain.is_empty() || found == last {
                return Ok(changed);
            }
            last = found;
            let (_, mut written) = processor.process_issues(orchestrator, database, chain)?;
            if written.is_empty() {
                return Ok(changed);
            }
            let before = async_methods(server.codebase());
            *issues = server.analyze_incremental(&written)?.issues;
            let callers = make_callers_async(server, &before)?;
            if !callers.is_empty() {
                *issues = server.analyze_incremental(&callers)?.issues;
                written.extend(callers);
            }
            for file in written {
                if !changed.contains(&file) {
                    changed.push(file);
                }
            }
        }
    }
}

/// The methods of `codebase` declared `async`.
fn async_methods(codebase: &CodebaseMetadata) -> HashSet<(Word, Word)> {
    codebase.function_likes.iter().filter(|(_, method)| method.is_async).map(|(key, _)| *key).collect()
}

/// Declares `async` each method of the project that calls, from its body, a method the last fixes made `async`, then
/// each method that calls one of those, up the whole chain, so the next analysis awaits every call of the chain at once.
/// `before` holds the methods that were `async` before those fixes. Returns the files it changed.
///
/// # Errors
///
/// Returns the error of writing a file.
fn make_callers_async(server: &mut Server, before: &HashSet<(Word, Word)>) -> Result<Vec<FileId>, Error> {
    let codebase = server.codebase();
    let mut callers: HashMap<(Word, Word), Vec<(Word, Word)>> = HashMap::default();
    server.symbol_references().for_each_reference(|origin, target, kind| {
        if let (ReferenceOrigin::Symbol(caller), SymbolReferenceKind::Body) = (origin, kind)
            && !caller.1.is_empty()
        {
            callers.entry(target).or_default().push(caller);
        }
    });
    let mut reached: HashSet<(Word, Word)> = async_methods(codebase).difference(before).copied().collect();
    let mut frontier: Vec<(Word, Word)> = reached.iter().copied().collect();
    let mut insertions: HashMap<FileId, Vec<u32>> = HashMap::default();
    while let Some(callee) = frontier.pop() {
        for caller in callers.get(&callee).into_iter().flatten() {
            let Some(method) = codebase.function_likes.get(caller) else {
                continue;
            };
            // A method that overrides or implements another keeps that one's declaration, which the analysis fixes.
            let overrides = codebase
                .get_class_like(caller.0)
                .is_some_and(|class| class.overridden_method_ids.contains_key(&caller.1));
            if method.is_async || overrides || !reached.insert(*caller) {
                continue;
            }
            let Some(returned) = method.return_type_declaration_metadata.as_ref() else {
                continue;
            };
            insertions.entry(returned.span.file_id).or_default().push(returned.span.start.offset);
            frontier.push(*caller);
        }
    }
    let database = server.database_mut();
    let change_log = ChangeLog::new();
    for (file_id, mut offsets) in insertions {
        let Ok(file) = database.get_ref(&file_id) else {
            continue;
        };
        if file.path.is_none() || file.file_type != FileType::Host {
            continue;
        }
        offsets.sort_unstable();
        offsets.dedup();
        let mut contents = file.contents().to_vec();
        for offset in offsets.into_iter().rev() {
            contents.splice(offset as usize..offset as usize, *b"async ");
        }
        change_log.update(file_id, Cow::Owned(contents))?;
    }
    let changed = change_log.changed_file_ids()?;
    database.commit(change_log, true)?;

    Ok(changed)
}

/// Rewrites each project method's `Function<X(P)>` parameter that an issue of `issues` names, by its
/// [`mago_analyzer::ASYNC_PARAMETER`] data, as `Function<Async<X>(P)>` in each method of its family: the method, every
/// method it overrides or implements in the project, and every method of the project that overrides one of them. The
/// analysis after it asks each call of the parameter for its `await` and each caller for an `async` lambda, which the
/// fixes write. Returns the files it changed.
///
/// # Errors
///
/// Returns the error of writing a file.
fn rewrite_async_parameters(server: &mut Server, issues: &IssueCollection) -> Result<Vec<FileId>, Error> {
    let codebase = server.codebase();
    let mut families: HashSet<(Word, Word, usize)> = HashSet::default();
    for data in issues.iter().filter_map(|issue| issue.data.as_deref()) {
        let Some((member, position)) =
            data.strip_prefix(mago_analyzer::ASYNC_PARAMETER).and_then(|named| named.rsplit_once('#'))
        else {
            continue;
        };
        let (Some((class, method)), Ok(position)) = (member.split_once("::"), position.parse::<usize>()) else {
            continue;
        };
        let (mut class, method) = (word(class), word(method));
        while let Some(parent) = codebase
            .get_class_like(class)
            .and_then(|metadata| metadata.overridden_method_ids.get(&method))
            .and_then(|parents| parents.first())
            .filter(|parent| {
                codebase.get_class_like(parent.get_class_name()).is_some_and(|parent| parent.flags.is_user_defined())
            })
        {
            class = parent.get_class_name();
        }
        families.insert((class, method, position));
    }
    let mut hints: HashMap<FileId, Vec<(u32, u32)>> = HashMap::default();
    for (top, method, position) in families {
        for (name, class) in &codebase.class_likes {
            let in_family =
                *name == top || class.all_parent_classes.contains(&top) || class.all_parent_interfaces.contains(&top);
            if !in_family || !class.flags.is_user_defined() {
                continue;
            }
            let Some(span) = codebase
                .get_method(*name, method)
                .and_then(|member| member.parameters.get(position))
                .and_then(|parameter| {
                    parameter.get_type_declaration_metadata().or_else(|| parameter.get_type_metadata())
                })
                .map(|hint| hint.span)
            else {
                continue;
            };
            hints.entry(span.file_id).or_default().push((span.start.offset, span.end.offset));
        }
    }
    let database = server.database_mut();
    let change_log = ChangeLog::new();
    for (file_id, mut spans) in hints {
        let Ok(file) = database.get_ref(&file_id) else {
            continue;
        };
        if file.path.is_none() || file.file_type != FileType::Host {
            continue;
        }
        spans.sort_unstable();
        spans.dedup();
        let mut contents = file.contents().to_vec();
        for (start, end) in spans.into_iter().rev() {
            let Some(hint) = contents.get(start as usize..end as usize) else {
                continue;
            };
            if let Some(rewritten) = async_function_type(hint) {
                contents.splice(start as usize..end as usize, rewritten);
            }
        }
        change_log.update(file_id, Cow::Owned(contents))?;
    }
    let changed = change_log.changed_file_ids()?;
    database.commit(change_log, true)?;

    Ok(changed)
}

/// The function type `hint`, `Function<X(P)>`, written as `Function<Async<X>(P)>`, or none when it is another type or
/// its result is an `Async` already.
fn async_function_type(hint: &[u8]) -> Option<Vec<u8>> {
    let result = hint.strip_prefix(b"Function<")?;
    if result.starts_with(b"Async<") {
        return None;
    }
    let mut depth = 0usize;
    let open = result.iter().position(|byte| match byte {
        b'<' | b'[' => {
            depth += 1;
            false
        }
        b'>' | b']' => {
            depth = depth.saturating_sub(1);
            false
        }
        b'(' => depth == 0,
        _ => false,
    })?;

    Some([b"Function<Async<", &result[..open], b">", &result[open..]].concat())
}

/// `issues`, each one reported outside `scope` without its edits, so `--fix` writes only the named files.
fn fixes_only_in(scope: &WorkspaceMatcher, database: &Database<'_>, issues: IssueCollection) -> IssueCollection {
    issues
        .into_iter()
        .map(|mut issue| {
            let named = issue
                .primary_span()
                .and_then(|span| database.get_ref(&span.file_id).ok())
                .and_then(|file| file.path.as_deref())
                .is_some_and(|path| scope.contains(path, &CanonicalFolders::default()));
            if !named {
                issue.edits.clear();
            }
            issue
        })
        .collect()
}

/// Decodes the embedded prelude's codebase and symbol references.
pub(crate) fn decode_prelude() -> (CodebaseMetadata, SymbolReferences) {
    let Prelude { metadata, symbol_references, .. } =
        Prelude::decode(mago_prelude::ENCODED).expect("Failed to decode embedded prelude");

    (metadata, symbol_references)
}

/// A watcher of the non-PHP files whose change restarts watch mode, and the reason it gives for each change.
struct RestartWatcher {
    /// Watches while it lives.
    _watcher: Box<dyn notify::Watcher + Send>,
    /// The [`restart_files`] it watches.
    files: Vec<(PathBuf, &'static str)>,
    /// A human-readable reason for each change to one of the files.
    reasons: mpsc::Receiver<String>,
}

/// Starts the restart watcher of `configuration`'s files, then loads the configuration again under the same
/// command-line flags and checks it as a fresh start does, so a change to one of the files that the load misses
/// restarts the watch. A load or check that fails keeps `configuration`. While the loaded configuration names other
/// files, it starts the watcher of those and loads again. Each watcher stops once the next is live.
fn watch_and_reload(mut configuration: Configuration) -> Result<(RestartWatcher, Configuration), Error> {
    let mut restart_watcher = setup_restart_watcher(&configuration)?;
    loop {
        let reloaded = match Configuration::load(configuration.cli_overrides.clone(), configuration.environment.clone())
            .and_then(|reloaded| reloaded.check_versions().map(|()| reloaded))
        {
            Ok(reloaded) => reloaded,
            Err(e) => {
                tracing::error!("Failed to reload configuration: {e}");
                tracing::info!("Continuing with previous configuration.");

                return Ok((restart_watcher, configuration));
            }
        };
        if restart_files(&reloaded) == restart_watcher.files {
            return Ok((restart_watcher, reloaded));
        }

        restart_watcher = setup_restart_watcher(&reloaded)?;
        configuration = reloaded;
    }
}

/// Builds the thread pool a watch session runs its analysis in, from `configuration`'s `threads` and `stack-size`, as
/// `mago` builds its global pool from the configuration it first loads.
fn session_thread_pool(configuration: &Configuration) -> Result<rayon::ThreadPool, Error> {
    Ok(rayon::ThreadPoolBuilder::new()
        .num_threads(configuration.threads)
        .stack_size(configuration.stack_size)
        .build()?)
}

/// The non-PHP files whose change restarts watch mode, each with a label for the reason:
/// - Configuration files (`mago.toml`, `mago.dist.toml`, etc.)
/// - Baseline file (if configured)
/// - `composer.json` and `composer.lock` (if present)
/// - Composer's autoload maps in the vendor folder, which serve the analysis the folder's plain PHP files
/// - The code of each extension host, which its workers load once
fn restart_files(configuration: &Configuration) -> Vec<(PathBuf, &'static str)> {
    let workspace = configuration.source.workspace.as_path();
    let mut watch_files: Vec<(PathBuf, &'static str)> = Vec::new();

    if let Some(config_file) = &configuration.config_file {
        watch_files.push((config_file.clone(), "configuration file"));
    } else {
        // No config file was found, watch all possible locations so we detect creation of a new config file.
        for name in ["mago", "mago.dist"] {
            for ext in ["toml", "yaml", "yml", "json"] {
                watch_files.push((workspace.join(format!("{name}.{ext}")), "configuration file"));
            }
        }
    }

    watch_files.push((workspace.join("composer.json"), "composer.json"));
    watch_files.push((workspace.join("composer.lock"), "composer.lock"));
    let composer = vendor_folder(workspace).unwrap_or_else(|_| workspace.join("vendor")).join("composer");
    watch_files.extend(MAPS.map(|map| (composer.join(map), "Composer's autoload map")));
    for (name, host) in configuration.extension_hosts.iter().filter(|(_, host)| host.enabled) {
        watch_files.extend(host_source_files(name, host).into_iter().map(|file| (file, "extension host's code")));
    }

    watch_files
        .into_iter()
        .map(|(path, label)| (if path.is_absolute() { path } else { workspace.join(path) }, label))
        .collect()
}

/// Starts a watcher of `configuration`'s [`restart_files`], which gives a human-readable reason for each change made
/// to one after it returns, as [`start_watcher`] says.
fn setup_restart_watcher(configuration: &Configuration) -> Result<RestartWatcher, Error> {
    let workspace = configuration.source.workspace.as_path();
    let (tx, rx) = mpsc::channel();
    let files = restart_files(configuration);
    let folders: Vec<PathBuf> = configuration
        .extension_hosts
        .iter()
        .filter(|(_, host)| host.enabled)
        .filter_map(|(name, host)| host_code_folder(name, host))
        .map(|folder| folder.canonicalize().unwrap_or(folder))
        .collect();

    let mut watched_dirs: Vec<(PathBuf, RecursiveMode)> = Vec::new();
    for folder in folders.iter().filter(|folder| folder.is_dir()) {
        watched_dirs.push((folder.clone(), RecursiveMode::Recursive));
    }
    for (path, label) in &files {
        let watch_dir = path.parent().unwrap_or(workspace);
        if watched_dirs.iter().any(|(watched, _)| watched == watch_dir) {
            continue;
        }
        if watched_dirs
            .iter()
            .any(|(watched, mode)| *mode == RecursiveMode::Recursive && watch_dir.starts_with(watched))
        {
            continue;
        }
        if watch_dir.is_dir() {
            watched_dirs.push((watch_dir.to_path_buf(), RecursiveMode::NonRecursive));
            tracing::debug!("Watching {label}: {}", path.display());
        } else {
            tracing::warn!("Could not watch {label} at {}: the folder does not exist", watch_dir.display());
        }
    }

    let loaded: Vec<(PathBuf, &'static str, Option<u64>)> =
        files.iter().map(|(path, label)| (path.clone(), *label, contents_hash(path))).collect();
    let watched_folders = folders.clone();
    let watcher = start_watcher(
        move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res
                && let Some(reason) =
                    restart_reason(&event, &loaded).or_else(|| code_folder_reason(&event, &watched_folders))
            {
                let _ = tx.send(reason);
            }
        },
        &watched_dirs,
        Duration::from_millis(500),
    )?;

    Ok(RestartWatcher { _watcher: watcher, files, reasons: rx })
}

/// The hash of the contents of the file at `path`, or none when it can't be read, as when it doesn't exist.
fn contents_hash(path: &Path) -> Option<u64> {
    let contents = std::fs::read(path).ok()?;
    let mut hasher = DefaultHasher::new();
    hasher.write(&contents);

    Some(hasher.finish())
}

/// The reason `event` gives to restart watch mode: a change to one of the restart `files`, each given with the hash of
/// the contents the session loaded. An event that names a restart file, or events the operating system dropped, as a
/// `chmod -R` or a branch switch floods it into, restart it only when a file's contents differ from those it loaded:
/// FSEvents also reports a write made just before the watcher started, as a project's files written as `mago` starts.
fn restart_reason(event: &notify::Event, files: &[(PathBuf, &'static str, Option<u64>)]) -> Option<String> {
    let named = |file: &Path| {
        event.paths.iter().any(|path| match (path.canonicalize(), file.canonicalize()) {
            (Ok(path), Ok(file)) => path == file,
            _ => path == file,
        })
    };
    let reported: Vec<&(PathBuf, &'static str, Option<u64>)> = if event.need_rescan() {
        files.iter().collect()
    } else if matches!(event.kind, EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)) {
        files.iter().filter(|(path, _, _)| named(path)).collect()
    } else {
        return None;
    };

    let changed = reported.iter().find(|(path, _, loaded)| contents_hash(path) != *loaded);
    if changed.is_none() && !reported.is_empty() {
        tracing::info!("Each restart file the watcher reported holds what this session loaded.");
    }

    changed.map(|(path, label, _)| format!("{label} changed ({})", path.display()))
}

/// The reason `event` gives to restart watch mode when it creates or deletes a PHP or PHP# file under one of the
/// extension hosts' code `folders`, which no restart file names, since a host may load any file of its folder.
fn code_folder_reason(event: &notify::Event, folders: &[PathBuf]) -> Option<String> {
    if !matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_))
    ) {
        return None;
    }

    event
        .paths
        .iter()
        .find(|path| is_code_file(path) && folders.iter().any(|folder| path.starts_with(folder)))
        .map(|path| format!("extension host's code created or deleted ({})", path.display()))
}

#[cfg(test)]
mod tests {
    use mago_php_version::PHPVersion;

    use super::*;
    use crate::config::CliOverrides;
    use crate::config::Environment;

    /// A change to the configuration file made before its restart watcher is live, as one saved while `mago` starts,
    /// is in the configuration `watch_and_reload` returns, and the watcher it returns watches the configuration file.
    #[test]
    fn a_configuration_change_made_before_the_restart_watcher_is_live_is_loaded_and_watched() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");
        std::fs::write(&file, "php-version = \"8.4\"\n").unwrap();
        let configuration = Configuration::load(
            CliOverrides {
                workspace: Some(root.clone()),
                config: Some(file.clone()),
                no_version_check: true,
                ..Default::default()
            },
            Environment::new(),
        )
        .unwrap();
        std::fs::write(&file, "php-version = \"8.3\"\n").unwrap();

        let (restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!(configuration.php_version.to_string(), "8.3.0");
        assert!(restart_watcher.files.contains(&(file, "configuration file")), "{:?}", restart_watcher.files);
    }

    /// An environment whose cache folder is under `directory`, where a project with an extension host has mago write
    /// the SDK its analysis reads.
    fn cache_environment(directory: &tempfile::TempDir) -> Environment {
        Environment::from([(
            std::ffi::OsString::from("XDG_CACHE_HOME"),
            directory.path().join("cache").into_os_string(),
        )])
    }

    /// `--no-extensions` keeps the extension hosts off when watch mode loads the configuration again.
    #[test]
    fn a_reload_keeps_the_extension_hosts_off_under_no_extensions() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");
        std::fs::write(&file, "php-version = \"8.4\"\n\n[extension-hosts.logger]\nfile = \"host.php\"\n").unwrap();
        let cli_overrides = CliOverrides {
            workspace: Some(root.clone()),
            config: Some(file.clone()),
            no_version_check: true,
            ..Default::default()
        };
        assert!(
            Configuration::load(cli_overrides.clone(), cache_environment(&directory))
                .unwrap()
                .extension_hosts
                .contains_key("logger")
        );
        let configuration =
            Configuration::load(CliOverrides { no_extensions: true, ..cli_overrides }, cache_environment(&directory))
                .unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert!(configuration.extension_hosts.is_empty(), "{:?}", configuration.extension_hosts.keys());
    }

    /// A rescan, as a `chmod -R` or a branch switch floods the watcher into, restarts the watch only when a restart
    /// file's contents differ from those the session loaded, whether it names no folder, as inotify's does, or the
    /// folder that holds the file, as FSEvents' does. An edit to a restart file restarts it with the file's label.
    #[test]
    fn a_rescan_restarts_the_watch_only_when_a_restart_file_changed() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");
        std::fs::write(&file, "php-version = \"8.4\"\n").unwrap();
        let files = [(file.clone(), "configuration file", contents_hash(&file))];
        let rescan = || notify::Event::new(EventKind::Other).set_flag(notify::event::Flag::Rescan);

        assert_eq!(restart_reason(&rescan(), &files), None);
        assert_eq!(restart_reason(&rescan().add_path(root.clone()), &files), None);

        std::fs::write(&file, "php-version = \"8.5\"\n").unwrap();
        let changed = Some(format!("configuration file changed ({})", file.display()));
        assert_eq!(restart_reason(&rescan(), &files), changed);
        assert_eq!(restart_reason(&rescan().add_path(root.clone()), &files), changed);
        let edit = notify::Event::new(EventKind::Modify(notify::event::ModifyKind::Any)).add_path(file.clone());
        assert_eq!(restart_reason(&edit, &files), changed);
    }

    /// FSEvents reports a write made just before the watcher started, as a project's files written as `mago` starts,
    /// once the watcher is live. Such an event names a restart file that holds what the session loaded, which restarts
    /// nothing, so the session keeps the hosts it started.
    #[test]
    fn an_event_that_names_an_unchanged_restart_file_restarts_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("composer.json");
        std::fs::write(&file, "{}\n").unwrap();
        let files = [(file.clone(), "composer.json", contents_hash(&file))];

        let created = notify::Event::new(EventKind::Create(notify::event::CreateKind::File)).add_path(file.clone());
        assert_eq!(restart_reason(&created, &files), None);

        std::fs::write(&file, "{\"require\": {}}\n").unwrap();
        assert_eq!(restart_reason(&created, &files), Some(format!("composer.json changed ({})", file.display())));
    }

    /// A reload reads each value the edited configuration file gives, as a fresh start does, while a `--php-version`
    /// passed on the command line still wins over the file.
    #[test]
    fn a_reload_reads_the_edited_php_version_and_threads_and_keeps_a_command_line_php_version() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");

        let cli_overrides = CliOverrides {
            workspace: Some(root.clone()),
            config: Some(file.clone()),
            no_version_check: true,
            ..Default::default()
        };

        std::fs::write(&file, "php-version = \"8.3\"\nthreads = 2\n").unwrap();
        let configuration = Configuration::load(cli_overrides.clone(), Environment::new()).unwrap();
        std::fs::write(&file, "php-version = \"8.5\"\nthreads = 3\n").unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!((configuration.php_version, configuration.threads), (PHPVersion::PHP85, 3));

        let configuration = Configuration::load(
            CliOverrides { php_version: Some(PHPVersion::PHP83), ..cli_overrides.clone() },
            Environment::new(),
        )
        .unwrap();
        std::fs::write(&file, "php-version = \"8.4\"\nthreads = 4\n").unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!((configuration.php_version, configuration.threads), (PHPVersion::PHP83, 4));
    }

    /// A watch session after a reload analyzes on the reloaded `threads`, which the global pool `mago` built at start
    /// does not have.
    #[test]
    fn a_session_after_a_reload_runs_on_the_reloaded_thread_count() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");

        std::fs::write(&file, "threads = 2\n").unwrap();
        let configuration = Configuration::load(
            CliOverrides {
                workspace: Some(root.clone()),
                config: Some(file.clone()),
                no_version_check: true,
                ..Default::default()
            },
            Environment::new(),
        )
        .unwrap();
        std::fs::write(&file, "threads = 3\n").unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!(session_thread_pool(&configuration).unwrap().install(rayon::current_num_threads), 3);
    }

    /// A reload to a PHP version a fresh start refuses keeps the previous configuration.
    #[test]
    fn a_reload_to_an_unsupported_php_version_keeps_the_previous_configuration() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");

        std::fs::write(&file, "php-version = \"8.3\"\n").unwrap();
        let configuration = Configuration::load(
            CliOverrides {
                workspace: Some(root.clone()),
                config: Some(file.clone()),
                no_version_check: true,
                ..Default::default()
            },
            Environment::new(),
        )
        .unwrap();
        std::fs::write(&file, "php-version = \"7.4\"\n").unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!(configuration.php_version, PHPVersion::PHP83);
    }

    /// A reload reads again the workspace, `allow-unsupported-php-version` and `no-version-check` the edited
    /// configuration file gives, when the command line set none of them.
    #[test]
    fn a_reload_reads_the_edited_workspace_and_version_checks() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let file = root.join("mago.toml");
        for workspace in ["first", "second"] {
            std::fs::create_dir(root.join(workspace)).unwrap();
        }

        std::fs::write(
            &file,
            format!(
                "allow-unsupported-php-version = true\nno-version-check = true\n\n[source]\nworkspace = {:?}\n",
                root.join("first")
            ),
        )
        .unwrap();
        let configuration =
            Configuration::load(CliOverrides { config: Some(file.clone()), ..Default::default() }, Environment::new())
                .unwrap();
        std::fs::write(&file, format!("[source]\nworkspace = {:?}\n", root.join("second"))).unwrap();

        let (_restart_watcher, configuration) = watch_and_reload(configuration).unwrap();

        assert_eq!(
            (
                configuration.source.workspace,
                configuration.allow_unsupported_php_version,
                configuration.no_version_check
            ),
            (root.join("second"), false, false)
        );
    }
}
