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
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use clap::ColorChoice;
use clap::Parser;

use mago_analyzer::code::IssueCode;
use mago_analyzer::reach::packages_on_the_server;
use mago_analyzer::reach::walk_tests;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::DatabaseReader;
use mago_database::change::ChangeLog;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::file::FileType;
use mago_database::file::FolderNamespace;
use mago_database::links::Paths;
use mago_database::links::links_of;
use mago_database::loader::mark_sharp_file;
use mago_database::membership::CanonicalFolders;
use mago_database::membership::WorkspaceMatcher;
use mago_database::script::is_of_a_package;
use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_orchestrator::Orchestrator;
use mago_orchestrator::OrchestratorError;
use mago_orchestrator::service::incremental_analysis::Scans;
use mago_orchestrator::service::phase::Phase;
use mago_prelude::Prelude;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_server::Server;
use mago_server::Settings as ServerSettings;
use mago_sharp_lean::Lean;
use mago_span::Position;
use mago_span::Span;
use mago_word::Word;
use mago_word::word;

use crate::commands::args::reporting::ReportingArgs;
use crate::commands::compile::Loaded;
use crate::commands::compile::compile_for_hosts;
use crate::commands::compile::compile_with_hosts;
use crate::commands::compile::hosts_key;
use crate::commands::compile::is_package_file;
use crate::commands::compile::keep_checked_analysis;
use crate::commands::compile::restore_checked_analysis;
use crate::commands::compile::restored_server;
use crate::commands::compile::restored_unchanged;
use crate::commands::fix::host_failure;
use crate::commands::outcome::CommandOutcome;
use crate::commands::outcome::KeptServer;
use crate::commands::stdin_input;
use crate::config::Configuration;
use crate::error::Error;
use crate::extensions::start_external_analyzer;
use crate::utils::create_orchestrator;
use crate::utils::git;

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
    /// The analyzer analyzes every source file composer.json autoloads, plus these paths,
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

    /// Keep the extension hosts' run in the `.sharp` folder, as `compile` does, which `build` sets.
    #[arg(skip)]
    pub keeps_hosts_run: bool,

    /// Hands the analysis to the command that follows, when no extension host is enabled, which `build` sets for a
    /// native compile.
    #[arg(skip)]
    pub keeps_server: bool,

    /// List all available analyzer issue codes in JSON format.
    ///
    /// Outputs a JSON array of all issue code strings that the analyzer
    /// can report. Useful for tooling integration and documentation.
    #[arg(long, conflicts_with_all = ["path", "no_stubs", "reporting_target", "reporting_format"])]
    pub list_codes: bool,

    /// Only analyze files that are staged in git.
    ///
    /// This flag is designed for git pre-commit hooks. It will find all PHP files
    /// currently staged for commit and analyze only those files.
    ///
    /// Fails if not in a git repository.
    #[arg(long, conflicts_with_all = ["path", "list_codes"])]
    pub staged: bool,

    /// Read the file content from stdin and use the given path for baseline and reporting.
    ///
    /// Intended for editor integrations: pipe unsaved buffer content and pass the real file path
    /// so baseline entries and issue locations use the correct path.
    #[arg(long, conflicts_with_all = ["list_codes", "staged"])]
    pub stdin_input: bool,

    /// Hidden flag to catch `--only` usage and show a helpful error.
    #[arg(long, hide = true, num_args = 1..)]
    pub only: Vec<String>,

    /// Arguments related to reporting and fixing issues.
    #[clap(flatten)]
    pub reporting: ReportingArgs,

    /// Hands each test's hash to the `sharp test` that runs after.
    #[arg(skip)]
    pub hashes_tests: bool,
}

/// The error of each link of the app to a path that neither a route of the app takes nor a file of `public/` has.
fn links_to_nothing(database: &mut Database<'_>, workspace: &Path) -> Vec<Issue> {
    let of_the_app = |file: &File| !file.is_standard_library && !file.name.starts_with(b"tests/");
    let files: Vec<_> = database.files().filter(|file| of_the_app(file)).collect();
    let Some(paths) = Paths::of(files.iter().map(AsRef::as_ref)) else {
        return Vec::new();
    };
    let links = files.iter().filter(|file| file.name.starts_with(b"app/")).flat_map(|file| {
        let links = links_of(&file.as_written()).into_iter();

        links.map(|link| (file.name.clone(), link)).collect::<Vec<_>>()
    });
    let wrong = links.filter(|(_, link)| !paths.take(link));
    let wrong: Vec<_> = wrong
        .filter(|(_, link)| !workspace.join("public").join(link.shown().trim_start_matches('/')).is_file())
        .collect();

    wrong
        .into_iter()
        .filter_map(|(name, link)| {
            let (file, at) = database.get_by_name(&name).ok()?.quoting(link.start, link.end);
            let end = at + link.end - link.start;
            let span = Span::new(file.id, Position::new(at as u32), Position::new(end as u32));
            database.add(file);
            let meant = paths.nearest(&link).map(|near| format!(" Did you mean `{near}`?")).unwrap_or_default();

            Some(
                Issue::error(format!("No route of the app takes `{}`.{meant}", link.shown()))
                    .with_code("no-such-route")
                    .with_annotation(Annotation::primary(span).with_message("This opens no page."))
                    .with_help("Write the path of a `RoutePath` of the app, or put the file it names in `public/`."),
            )
        })
        .collect()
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

        let stdin_override =
            stdin_input::resolve_stdin_override(self.stdin_input, &self.path, &configuration.source.workspace)?;
        match self.analyze(configuration.clone(), color_choice, stdin_override.clone(), None) {
            Err(Error::Orchestrator(OrchestratorError::Refused(refused))) => {
                let workspace = &configuration.source.workspace;
                let editor = configuration.editor_url.clone();
                let processor = self.reporting.get_processor(color_choice, editor, Level::Error, workspace);

                Ok(processor.report(refused.database, refused.issues)?.into())
            }
            // A check of named files, staged files or standard input goes on without a host that failed, as the
            // compile of the whole project does.
            Err(failure) if !self.reporting.fix => {
                let Some(host) = host_failure(&failure) else {
                    return Err(failure);
                };
                let mut without_hosts = configuration;
                without_hosts.extension_hosts.clear();

                self.analyze(without_hosts, color_choice, stdin_override, Some(host.issue()))
            }
            outcome => outcome,
        }
    }

    /// Analyzes once with the hosts `configuration` names, and reports `failed_host` beside what it finds.
    fn analyze(
        &self,
        configuration: Configuration,
        color_choice: ColorChoice,
        stdin_override: Option<(String, Vec<u8>)>,
        failed_host: Option<Issue>,
    ) -> Result<CommandOutcome, Error> {
        let trace_enabled = tracing::enabled!(tracing::Level::TRACE);
        let command_start = trace_enabled.then(Instant::now);

        let orchestrator_init_start = trace_enabled.then(Instant::now);

        let mut orchestrator = create_orchestrator(&configuration, color_choice, true, false);
        analyze_the_whole_workspace_without_paths(&mut orchestrator);

        let workspace = configuration.source.workspace.as_path();
        let mut scope = None;
        if !self.stdin_input && self.staged {
            let staged_paths = git::get_staged_file_paths(workspace)?;
            if staged_paths.is_empty() {
                tracing::info!("No staged files to analyze.");
                return Ok(ExitCode::SUCCESS.into());
            }

            if self.reporting.fix {
                git::ensure_staged_files_are_clean(workspace, &staged_paths)?;
            }

            scope = Some(scope_to(&mut orchestrator, workspace, &staged_paths)?);
        } else if !self.path.is_empty() {
            scope = Some(scope_to(&mut orchestrator, workspace, &self.path)?);
        }
        orchestrator.autoload_vendor(workspace)?;

        let orchestrator_init_duration = orchestrator_init_start.map(|s| s.elapsed());
        let load_inputs_start = trace_enabled.then(Instant::now);
        let mut prelude_duration = None;
        let mut load_database_duration = None;
        // A run over the whole project compiles it too, as an agent's save needs: into the `.sharp` folder and the
        // hosts' folder, from one analysis and one lowering. With no host enabled, a run that reads the files as the
        // compile reads them, without `--no-stubs`, reports that analysis. Otherwise the hosts start
        // beside the compile, and the run reports that analysis as the hosts take it over. A run on named files, staged
        // files or standard input compiles only the hosts' folder.
        let mut compile_summary = None;
        let (external_analyzer, compiled, loaded) = if scope.is_some() || self.stdin_input {
            let extension_hosts = compile_for_hosts(&configuration)?.0;
            let external_analyzer = start_external_analyzer(
                &extension_hosts,
                configuration.php_version,
                &[],
                false,
                &configuration.environment,
            );
            (external_analyzer, None, Loaded::Nothing)
        } else {
            let analysis = !self.no_stubs;
            let (external_analyzer, outcome, loaded) =
                compile_with_hosts(&configuration, color_choice, analysis, self.keeps_hosts_run)?;
            // A fix pass goes on without a host that failed, so the fix of what made it fail still runs.
            if let Some(host) = outcome.failed_host().filter(|_| self.reporting.fix) {
                return Err(Error::FailedExtensionHost(host.to_owned()));
            }
            // A host the engine refuses to load stops a fix pass, since no fix in the project changes that.
            if let Some(host) = outcome.refused_host().filter(|_| self.reporting.fix) {
                let host = host.to_owned();
                outcome.print_refusal(&configuration.source.workspace, &configuration, color_choice)?;

                return Err(Error::RefusedExtensionHost(host));
            }
            if outcome.refused() {
                return outcome.print_refusal(&configuration.source.workspace, &configuration, color_choice);
            }
            compile_summary = Some(outcome.summary().to_owned());
            (external_analyzer, Some(outcome.into_parts()), loaded)
        };

        let load_inputs_duration;
        let service_run_start;
        let mut saved = None;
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
                if scope.is_none() && !self.stdin_input && !self.no_stubs =>
            {
                let load = Phase::start("load");
                let mut server = match loaded {
                    Loaded::Unchanged(unchanged) => restored_unchanged(&configuration, &orchestrator, *unchanged)?,
                    _ => restored_server(&configuration, &orchestrator, None)?.0,
                };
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
            Loaded::Nothing if (scope.is_some() || self.stdin_input) && !self.no_stubs => {
                let load = Phase::start("load");
                let hosts = configuration
                    .extension_hosts
                    .values()
                    .any(|host| host.enabled)
                    .then(|| hosts_key(&configuration).to_vec());
                let (mut server, restored) = restored_server(&configuration, &orchestrator, hosts.as_deref())?;
                if let Some((name, content)) = stdin_override {
                    // With no analysis a build kept, the errors of the saved project come from an analysis of it that
                    // proves no law, kept for each later check and brought up to date by each.
                    if !restored {
                        restore_checked_analysis(&mut server, &configuration, hosts.as_deref())?;
                        orchestrator.add_external_initialization_files(server.database_mut())?;
                        analyze_again(&mut server, &orchestrator, hosts.clone())?;
                        keep_checked_analysis(&server, &configuration)?;
                    }
                    saved = Some(SavedIssues::of(&mut server, &name));
                    let database = server.database_mut();
                    match database.get_id(name.as_bytes()) {
                        Some(id) => {
                            database.update(id, Cow::Owned(content));
                        }
                        None => {
                            let path = workspace.join(&name);
                            let mut file = File::new(
                                Cow::Owned(name.into_bytes()),
                                FileType::Host,
                                Some(path),
                                Cow::Owned(content),
                            );
                            mark_sharp_file(&mut file, workspace);
                            database.add(file);
                        }
                    }
                }
                orchestrator.add_external_initialization_files(server.database_mut())?;
                load_inputs_duration = load_inputs_start.map(|s| s.elapsed());
                load.end();
                service_run_start = trace_enabled.then(Instant::now);
                let issues = analyze_again(&mut server, &orchestrator, hosts)?;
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
                let issues = server.analyze()?.issues;
                (server, issues)
            }
        };
        let awaited_files = if self.reporting.fix {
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
            issues.extend(server.law_refusals(&lean_of(&configuration)?, in_scope(scope.as_ref()))?);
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
        // A test refused for what it reaches is found by walking every test, which also hashes each.
        let walked = walk_tests(server.codebase(), server.symbol_references());
        issues.extend(walked.refusals);
        issues.extend(packages_on_the_server(server.codebase(), server.symbol_references(), |file| {
            server.database().get_ref(&file).is_ok_and(|file| is_of_a_package(&file.name))
        }));
        issues.extend(links_to_nothing(server.database_mut(), &configuration.source.workspace));
        issues.extend(failed_host);
        // The runner runs the tests that a PHP# file of the project's test folders declares.
        let mut tests = walked.tests;
        tests.retain(|test| {
            server.database().get_ref(&test.file).is_ok_and(|file| {
                file.file_type == FileType::Host
                    && file.folder_namespace == Some(FolderNamespace::Test)
                    && file.name.ends_with(b".sharp")
            })
        });
        let service_run_duration = service_run_start.map(|s| s.elapsed());
        if let Some(saved) = saved {
            issues = saved.added_elsewhere(issues);
        }
        let database = server.database_mut();

        if let Some(scope) = &scope {
            issues = fixes_only_in(scope, database, issues);
        }

        let processor = self.reporting.get_processor(
            color_choice,
            configuration.editor_url.clone(),
            Level::Error,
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
        if self.hashes_tests && exit_code == ExitCode::SUCCESS {
            outcome.carries.tests = Some(tests);
        }
        if self.keeps_server
            && exit_code == ExitCode::SUCCESS
            && !configuration.extension_hosts.values().any(|host| host.enabled)
        {
            outcome.carries.server = Some(KeptServer(server));
        } else {
            server.leak();
        }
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

    /// The function the server calls to decode the prelude's codebase for each analysis from scratch.
    fn prelude(&self) -> fn() -> (CodebaseMetadata, SymbolReferences) {
        if self.no_stubs { Default::default } else { decode_prelude }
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
}

/// The classes `codebase` declares in each file `in_file` accepts, each by its lowercase name, as a worker's class loads
/// name them.
fn in_scope(scope: Option<&WorkspaceMatcher>) -> impl Fn(&File) -> bool + '_ {
    move |file| {
        scope.is_none_or(|scope| {
            file.path.as_deref().is_some_and(|path| scope.contains(path, &CanonicalFolders::default()))
        })
    }
}

/// The issues of the saved project, which the check of a pending text prints in the written file alone: in another
/// file it prints only what the text adds.
struct SavedIssues {
    written: FileId,
    elsewhere: HashSet<(Option<String>, String, Option<Span>)>,
}

impl SavedIssues {
    /// What `server`, restored and not yet given the pending text of the file `name`, holds of the saved project.
    fn of(server: &mut Server, name: &str) -> Self {
        let written = FileId::new(name.as_bytes());
        let mut issues = server.kept_issues();
        issues.extend(walk_tests(server.codebase(), server.symbol_references()).refusals);

        Self { written, elsewhere: issues.iter().map(Self::named).collect() }
    }

    /// What tells `issue` apart from another: the text of the written file moves no line of another file.
    fn named(issue: &Issue) -> (Option<String>, String, Option<Span>) {
        (issue.code.clone(), issue.message.clone(), issue.primary_span())
    }

    fn added_elsewhere(&self, issues: IssueCollection) -> IssueCollection {
        issues
            .into_iter()
            .filter(|issue| {
                issue.primary_span().is_some_and(|span| span.file_id == self.written)
                    || !self.elsewhere.contains(&Self::named(issue))
            })
            .collect()
    }
}

/// Rechecks what changed since the analysis `server` holds, with the extension hosts whose key is `hosts` when the
/// project enables any.
fn analyze_again(
    server: &mut Server,
    orchestrator: &Orchestrator<'_>,
    hosts: Option<Vec<u8>>,
) -> Result<IssueCollection, Error> {
    let result = match hosts {
        Some(hosts) => server.analyze_with_hosts(
            orchestrator.get_analyzer_plugin_registry(),
            hosts,
            &CanonicalFolders::default(),
        )?,
        None => server.analyze_changed()?,
    };

    Ok(result.issues)
}

fn lean_of(configuration: &Configuration) -> Result<Lean, Error> {
    let workspace = &configuration.source.workspace;
    let root = workspace.canonicalize().map_err(|error| Error::CanonicalizingPath(workspace.clone(), error))?;

    Ok(Lean::new(&root, configuration.threads, &configuration.environment))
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
/// it.
fn scope_to(
    orchestrator: &mut Orchestrator<'_>,
    workspace: &Path,
    named: &[PathBuf],
) -> Result<WorkspaceMatcher, Error> {
    let paths = named.iter().map(|path| path.to_string_lossy().into_owned()).collect::<Vec<_>>();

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
const CHAIN_CODES: [IssueCode; 5] = [
    IssueCode::AwaitOutsideAsync,
    IssueCode::AsyncNotAwaited,
    IssueCode::AsyncNeedsAwait,
    IssueCode::InvalidArgument,
    IssueCode::InvalidReturnStatement,
];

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
        let processor = self.reporting.get_processor(
            color_choice,
            configuration.editor_url.clone(),
            Level::Error,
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
            let (_, written) = processor.process_issues(orchestrator, database, chain)?;
            if written.is_empty() {
                return Ok(changed);
            }
            *issues = server.analyze_incremental(&written)?.issues;
            for file in written {
                if !changed.contains(&file) {
                    changed.push(file);
                }
            }
        }
    }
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
