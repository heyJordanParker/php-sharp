//! The single-workspace [`Server`]: the transport-agnostic core that owns one
//! workspace's file database and analysis service, and answers queries against them.

use std::sync::Arc;
use std::sync::OnceLock;

use mago_hash::HashMap;
use mago_hash::HashSet;

use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::artifacts::AnalysisArtifacts;
use mago_analyzer::artifacts::CallTarget;
use mago_analyzer::effects::Effects;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::reach::Walked;
use mago_analyzer::reach::walk_tests;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferenceParts;
use mago_codex::reference::SymbolReferences;
use mago_database::Database;
use mago_database::DatabaseReader;
use mago_database::error::DatabaseError;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_database::membership::CanonicalFolders;
use mago_objects::ObjectId;
use mago_objects::Objects;
use mago_orchestrator::error::OrchestratorError;
use mago_orchestrator::service::incremental_analysis::IncrementalAnalysisService;
use mago_orchestrator::service::incremental_analysis::Scans;
use mago_orchestrator::service::incremental_analysis::StoredAnalysis;
use mago_orchestrator::service::incremental_analysis::Work;
use mago_orchestrator::service::incremental_analysis::codex::LibraryCodex;
use mago_orchestrator::service::incremental_analysis::compile::Compiled;
use mago_orchestrator::service::incremental_analysis::compile::ExternAttributes;
use mago_orchestrator::service::incremental_analysis::compile::ExternEffects;
use mago_orchestrator::service::incremental_analysis::compile::Family;
use mago_orchestrator::service::incremental_analysis::compile::Folder;
use mago_orchestrator::service::incremental_analysis::compile::Listener;
use mago_orchestrator::service::incremental_analysis::compile::McpServer;
use mago_orchestrator::service::incremental_analysis::compile::RecordedModule;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_sharp_bridge::CheckedProgram;
use mago_sharp_bridge::InlineForms;
use mago_sharp_bridge::unit::Input;
use mago_sharp_bridge::unit::Library;
use mago_sharp_lean::Lean;
use mago_sharp_lean::Reach;
use mago_sharp_lean::Translation;
use mago_word::Word;

use crate::error::ServerError;
use crate::settings::Settings;

/// A transport-agnostic backend for a single workspace.
///
/// Owns the workspace's [`Database`] and an [`IncrementalAnalysisService`]. It
/// performs no I/O: callers supply file contents as in-memory buffers and the
/// server answers queries in terms of [`FileId`]s.
pub struct Server {
    database: Database<'static>,
    service: IncrementalAnalysisService,
    scope: Option<Scope>,
    /// What [`Self::walked_tests`] found in the last analysis, until another one.
    walked: Arc<OnceLock<Walked>>,
}

/// Whether a file is one [`Server::scoped_to`] reports in.
type Scope = Box<dyn Fn(&File) -> bool + Send + Sync>;

/// The tests [`Server::walk_tests_ahead`] works out.
pub struct TestsAhead(Arc<OnceLock<Walked>>);

impl TestsAhead {
    /// Waits for them.
    #[must_use]
    pub fn wait(&self) -> &Walked {
        self.0.wait()
    }
}

impl Server {
    /// Build a server for one workspace from an already-loaded file database,
    /// the function that decodes the prelude, and resolved [`Settings`].
    ///
    /// Construction performs no analysis; call [`Server::analyze`] for the
    /// initial pass. Each analysis from scratch decodes the prelude afresh.
    #[must_use]
    pub fn new(
        database: Database<'static>,
        prelude: fn() -> (CodebaseMetadata, SymbolReferences),
        settings: Settings,
    ) -> Self {
        let Settings { parser, analyzer, plugin_registry, use_progress_bars, autoloader } = settings;

        let service = IncrementalAnalysisService::new(database.read_only(), prelude, analyzer, parser, plugin_registry)
            .with_progress_bars(use_progress_bars)
            .with_autoloader(autoloader);

        Self { database, service, scope: None, walked: Arc::default() }
    }

    /// Keep, from each analysis from scratch, what it gives the lowering of each PHP# file, so [`Server::compile`]
    /// lowers each file from the analysis it already made instead of analyzing it again.
    #[must_use]
    pub fn keeping_lowering_inputs(mut self) -> Self {
        self.service = self.service.keeping_lowering_inputs();
        self
    }

    /// Keep a record of what the server analyzes and compiles again, which [`Server::work`] reads.
    #[must_use]
    pub fn recording_work(mut self) -> Self {
        self.service = self.service.recording_work();
        self
    }

    /// What the server did since [`Server::recording_work`], or nothing when no caller asked.
    #[must_use]
    pub fn work(&self) -> Work {
        self.service.work()
    }

    /// Keep, from each analysis from scratch, the first scan of each file, which [`Server::take_scans`] hands to the
    /// next analysis of the same files in the run, so that one parses and scans only the files that differ.
    #[must_use]
    pub fn keeping_scans(mut self) -> Self {
        self.service = self.service.keeping_scans();
        self
    }

    /// The scans the last analysis from scratch kept, which the server no longer holds.
    pub fn take_scans(&mut self) -> Scans {
        self.service.take_scans()
    }

    /// Give the first analysis `scans`, another analysis's, which it takes for each file it holds unchanged and scans
    /// with the same settings, instead of scanning the file again.
    #[must_use]
    pub fn with_scans(mut self, scans: Scans) -> Self {
        self.service = self.service.with_scans(scans);
        self
    }

    /// Keep the extension hosts from analyzing or reporting on `included_files`: the `.sharp` files under `includes` a
    /// compile checks as files of the workspace, which a host skips as it skips a `.php` include.
    #[must_use]
    pub fn with_included_files(mut self, included_files: impl IntoIterator<Item = FileId>) -> Self {
        self.service = self.service.with_included_files(included_files);
        self
    }

    /// Name no file outside the project's folder as an input of a compiled file, as
    /// [`IncrementalAnalysisService::with_package_sources_only`] does.
    #[must_use]
    pub fn with_package_sources_only(mut self) -> Self {
        self.service = self.service.with_package_sources_only();
        self
    }

    /// Take the standard library from `library`, its codex, in place of its files, as
    /// [`IncrementalAnalysisService::with_library`] does.
    #[must_use]
    pub fn with_library(mut self, library: Option<Arc<LibraryCodex>>) -> Self {
        self.service = self.service.with_library(library);
        self
    }

    /// Analyze the whole workspace, but report only the issues in the files `scope` holds, plus the
    /// issues that name no file. An issue is reported in its primary annotation's file, else in its
    /// first annotation's. The node-analysis hooks report only in the file they inspect, so they run
    /// only in the files `scope` holds.
    #[must_use]
    pub fn scoped_to(mut self, scope: impl Fn(&File) -> bool + Send + Sync + 'static) -> Self {
        self.scope = Some(Box::new(scope));
        self
    }

    /// Analyze and report in every file again, with the node-analysis hooks in each, as before
    /// [`Server::scoped_to`].
    #[must_use]
    pub fn unscoped(mut self) -> Self {
        self.scope = None;
        self
    }

    /// Borrow the workspace file database.
    #[must_use]
    pub fn database(&self) -> &Database<'static> {
        &self.database
    }

    /// The codebase of the last analysis, which stays empty until the first one.
    #[must_use]
    pub fn codebase(&self) -> &CodebaseMetadata {
        self.service.codebase()
    }

    /// Reads a restored analysis as it is when no file changed, as
    /// [`IncrementalAnalysisService::keep_restored_analysis`] does.
    pub fn keep_restored_analysis(&mut self) {
        self.service.keep_restored_analysis();
    }

    /// What each PHP# call of the file `file_id` runs, by the call's range in order, as the last analysis resolved it.
    pub fn call_targets(&self, file_id: FileId) -> impl Iterator<Item = ((u32, u32), &[CallTarget])> {
        self.service.call_targets(file_id)
    }

    /// The ranges of the file `file_id` whose name resolves to the class `name`, written as PHP writes it.
    #[must_use]
    pub fn name_references(&self, file_id: FileId, name: &[u8]) -> Vec<(u32, u32)> {
        self.service.name_references(file_id, name)
    }

    /// Whether the last analysis of the file `file_id` found that it doesn't parse.
    #[must_use]
    pub fn parse_failed(&self, file_id: FileId) -> bool {
        self.service.parse_failed(file_id)
    }

    /// The files the last pass analyzed.
    #[must_use]
    pub fn analyzed_files(&self) -> &HashSet<FileId> {
        self.service.analyzed_files()
    }

    /// The references between the symbols of the last analysis, as each property write with the member or the file
    /// that writes it, which `mago convert` reads to find who sets a property.
    #[must_use]
    pub fn symbol_references(&self) -> SymbolReferenceParts<'_> {
        self.service.symbol_references()
    }

    /// What each test of the last analysis reaches, worked out by the first caller. A caller on one of rayon's threads
    /// would keep [`Self::walk_tests_ahead`] from that thread while it waits for it, so none calls it there.
    pub fn walked_tests(&self) -> &Walked {
        self.walked.get_or_init(|| walk_tests(self.codebase(), self.symbol_references()))
    }

    /// What gives [`Self::walked_tests`] to a thread that outlives this borrow, once [`Self::walk_tests_ahead`] has them.
    #[must_use]
    pub fn tests_ahead(&self) -> TestsAhead {
        TestsAhead(Arc::clone(&self.walked))
    }

    /// Has the next [`Self::compile`] prepare for the [`Self::persist`] after it while it lowers the changed files.
    pub fn persist_after_compile(&mut self) {
        self.service.persist_after_compile();
    }

    /// Starts to work out [`Self::walked_tests`] on threads of its own, with a stack of `stack_size` bytes each, while the
    /// caller goes on. On the threads the caller uses, the caller would take tests to walk whenever it waits for one.
    pub fn walk_tests_ahead(&self, stack_size: usize) {
        let walked = Arc::clone(&self.walked);
        let codebase = self.service.shared_codebase();
        let references = self.service.shared_symbol_references();
        // Without the thread, the first caller works it out.
        let _ = std::thread::Builder::new().name("tests".to_owned()).stack_size(stack_size).spawn(move || {
            let [native, external, late] = &references;
            let walk = || walk_tests(&codebase, SymbolReferenceParts::new(native, external, late));
            let threads = rayon::ThreadPoolBuilder::new()
                .num_threads(rayon::current_num_threads())
                .stack_size(stack_size)
                .thread_name(|at| format!("tests {at}"))
                .build();
            walked.get_or_init(|| match threads {
                Ok(threads) => threads.install(walk),
                Err(_) => walk(),
            });
        });
    }

    /// The issues of `file_id` and what its analysis found in it, as the type of each expression, against the last
    /// analysis's codebase. `None` when the file is not in the database.
    #[must_use]
    pub fn analyze_file_with_artifacts(&self, file_id: FileId) -> Option<(IssueCollection, AnalysisArtifacts)> {
        self.service.analyze_file_with_artifacts(file_id)
    }

    /// Mutably borrow the workspace file database (to add / update / delete
    /// files as the workspace changes).
    pub fn database_mut(&mut self) -> &mut Database<'static> {
        &mut self.database
    }

    /// Ends a run that exits next: drops what holds processes and files open, and leaks the files and the analysis,
    /// which the process's exit frees at once, where dropping them would walk every file, symbol and type on one
    /// thread.
    pub fn leak(self) {
        std::mem::forget(self.database);
        self.service.leak();
    }

    /// Run a full analysis pass over the workspace.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] if the underlying analysis fails. The failed
    /// pass leaves no state behind: the next pass analyzes the whole workspace.
    pub fn analyze(&mut self) -> Result<AnalysisResult, ServerError> {
        self.pass(IncrementalAnalysisService::analyze)
    }

    /// Take the analysis the tree `root` of `objects` holds, as [`Server::persist`] stored it under `key` in an earlier
    /// run, as the server's last, so [`Server::analyze_changed`] rechecks only what changed since. Returns whether it
    /// took it: it takes none when the tree holds no analysis the service restores, as
    /// [`IncrementalAnalysisService::restore`] says, and the next pass analyzes the whole workspace. With `hosts`, the
    /// key of the extension hosts, it also takes the analysis with those hosts the tree holds, for
    /// [`Server::analyze_with_hosts`] to recheck from. Each vendor file is classified with `folders`, the run's real
    /// paths.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when the restored analysis can't read what it needs again.
    pub fn restore(
        &mut self,
        objects: &Objects,
        root: ObjectId,
        key: &[u8],
        hosts: Option<&[u8]>,
        folders: &CanonicalFolders,
    ) -> Result<bool, ServerError> {
        self.walked = Arc::default();

        Ok(self.service.restore(objects, root, key, hosts, folders)?)
    }

    /// As [`Self::restore`], with an analysis that is read already.
    ///
    /// # Errors
    ///
    /// Returns the errors [`Self::restore`] returns.
    pub fn take_stored(
        &mut self,
        stored: StoredAnalysis,
        hosts: Option<&[u8]>,
        folders: &CanonicalFolders,
    ) -> Result<bool, ServerError> {
        self.walked = Arc::default();

        Ok(self.service.take(stored, hosts, folders)?)
    }

    /// Analyze with the extension hosts of `plugin_registry`, whose key is `hosts`, as their own analysis over the one
    /// the last pass left, as [`IncrementalAnalysisService::analyze_with_hosts`] does, which keeps the last pass's
    /// analysis for [`Server::persist`] to store beside the hosts'. Each vendor file is classified with `folders`, the
    /// run's real paths.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] if the underlying analysis fails. The failed
    /// pass leaves no state behind: the next pass analyzes the whole workspace.
    pub fn analyze_with_hosts(
        &mut self,
        plugin_registry: Arc<PluginRegistry>,
        hosts: Vec<u8>,
        folders: &CanonicalFolders,
    ) -> Result<AnalysisResult, ServerError> {
        self.service.update_database(self.database.read_only());
        self.pass(|service| service.analyze_with_hosts(plugin_registry, hosts, folders))
    }

    /// Stores the last analysis's state in `objects` under `key`, for [`Server::restore`] in a later run, writing only
    /// the parts that changed since the server last stored or restored it, and gives the ID of its tree, or `None` when
    /// it holds state no store keeps, as [`IncrementalAnalysisService::persist`] says. `marker` is the start of the
    /// compile that stores it, which the store records beside each vendor file the analysis read.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when the analysis can't be kept, as when an object can't be written.
    pub fn persist(&self, key: &[u8], marker: i64, objects: &Objects) -> Result<ObjectId, ServerError> {
        Ok(self.service.persist(key, marker, objects)?)
    }

    /// Recheck each file whose contents changed since the analysis the server holds, hashing every file of the
    /// database, as watch mode's recheck does without a file watcher's hint, or analyze the whole workspace when no
    /// analysis has run.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] if the underlying analysis fails. The failed
    /// pass leaves no state behind: the next pass analyzes the whole workspace.
    pub fn analyze_changed(&mut self) -> Result<AnalysisResult, ServerError> {
        self.service.update_database(self.database.read_only());
        if self.service.is_initialized() {
            self.pass(|service| service.analyze_incremental(None))
        } else {
            self.pass(IncrementalAnalysisService::analyze)
        }
    }

    /// Refresh the analysis service's view of the database, then re-analyze the
    /// `changed` files, or the whole workspace when no pass has succeeded yet.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] if the underlying analysis fails. The failed
    /// pass leaves no state behind: the next pass analyzes the whole workspace.
    pub fn analyze_incremental(&mut self, changed: &[FileId]) -> Result<AnalysisResult, ServerError> {
        self.service.update_database(self.database.read_only());
        if self.service.is_initialized() {
            self.pass(|service| service.analyze_incremental(Some(changed)))
        } else {
            self.pass(IncrementalAnalysisService::analyze)
        }
    }

    /// Compile each `.sharp` file of the last analysis into the bytes of its `.sharpc` file in `folder`, which the
    /// folder's `write` takes as soon as they are made, or the errors that refuse it there, and give the
    /// [`CompiledFiles`] the next compile into it keeps files by. A file whose key
    /// the folder's `last` holds keeps its compiled file, which the folder's `compiled` gives, and is not lowered again.
    /// One the folder's `intact` vouches for, as the compiled file the last compile wrote, is read only when a stamp it
    /// holds changed, and is [`Compilation::Kept`] otherwise. `hosts`, when given, is the folder the extension hosts
    /// load the project's classes from, where no error and no law refuses a file, compiled from the same lowerings.
    /// `stamp` gives the size, modification time and hash of the file at a workspace-relative path, or none when no
    /// file is there, once for each path, called from several threads at once. `check` gets the Lean translation of
    /// each file whose laws are checked again and of each file they reach, with the reach and each file the analysis
    /// reported an error in, and returns the issues of each file whose law is not proved. `standard_library` is the
    /// standard library the workspace compiles against. `refusing` keeps the analysis's errors that refuse their file.
    ///
    /// [`CompiledFiles`]: mago_orchestrator::service::incremental_analysis::compile::CompiledFiles
    /// [`Compilation::Kept`]: mago_orchestrator::service::incremental_analysis::compile::Compilation::Kept
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when no analysis ran yet, or when re-analyzing a file, `compiled`, `stamp` or `check`
    /// fails.
    #[allow(clippy::too_many_arguments)]
    pub fn compile<Written>(
        &mut self,
        folder: Folder<'_, Written>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        check: impl FnOnce(
            Vec<Arc<Translation>>,
            &Reach,
            &HashSet<FileId>,
        ) -> std::io::Result<HashMap<FileId, IssueCollection>>,
        standard_library: &Library,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<Compiled<Written>, ServerError>
    where
        Written: Send,
    {
        self.service.set_lowering_files(None);

        self.service.compile(folder, stamp, check, standard_library, refusing).map_err(ServerError::from)
    }

    /// Lower the files of `files` alone into `folder`, before [`Server::compile`], as
    /// [`IncrementalAnalysisService::compile_ahead`] does.
    ///
    /// # Errors
    ///
    /// Returns the errors [`Server::compile`] returns.
    pub fn compile_ahead<Written>(
        &mut self,
        files: HashSet<FileId>,
        folder: Folder<'_, Written>,
        stamp: impl Fn(&[u8]) -> Result<Option<Input>, DatabaseError> + Sync,
        standard_library: &Library,
    ) -> Result<Compiled<Written>, ServerError>
    where
        Written: Send,
    {
        self.service.set_lowering_files(Some(files));

        self.service.compile_ahead(folder, stamp, standard_library).map_err(ServerError::from)
    }

    /// What `output` makes of each PHP# file of `selected`, checked, as
    /// [`IncrementalAnalysisService::checked_programs`] says.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when no analysis ran yet or when re-analyzing a file fails.
    pub fn checked_programs<T>(
        &self,
        selected: impl Fn(&File) -> bool,
        output: impl Fn(&CheckedProgram<'_>, &CodebaseMetadata) -> T + Sync,
    ) -> Result<Vec<Result<T, IssueCollection>>, ServerError>
    where
        T: Send,
    {
        self.service.checked_programs(selected, output).map_err(ServerError::from)
    }

    /// Every issue the analysis the server holds keeps, as [`IncrementalAnalysisService::kept_issues`] gives them.
    pub fn kept_issues(&mut self) -> IssueCollection {
        self.service.kept_issues()
    }

    /// The issues that refuse the laws of the last analysis, as `mago compile` reports them: the refusals of each law
    /// file that `in_scope` holds or whose laws reach a file it holds, with each proof `lean` judges for them.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when no analysis ran yet, when re-analyzing a file fails, or when the laws cannot be
    /// checked.
    pub fn law_refusals(
        &mut self,
        lean: &Lean,
        in_scope: impl Fn(&File) -> bool,
    ) -> Result<IssueCollection, ServerError> {
        let database = &self.database;
        let refused = self.service.law_refusals(
            |file_id| database.get_ref(&file_id).is_ok_and(&in_scope),
            |translations, reach, errored| lean.check(translations, reach, errored).map(|checked| checked.issues),
        )?;

        Ok(refused.into_values().flatten().collect())
    }

    /// The standard library's inline forms, which `mago convert` reads to find the library member that runs a PHP
    /// function: those of the library files [`Self::compile`] lowers and doesn't refuse, by `refusing` as `compile`
    /// takes it.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when no analysis ran yet, or when re-analyzing a library file fails.
    pub fn standard_library_forms(
        &mut self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<InlineForms, ServerError> {
        self.service.standard_library_forms(refusing).map_err(ServerError::from)
    }

    /// The standard library's codex, from the last analysis of the library's own package, as
    /// [`IncrementalAnalysisService::library_codex`] gives it.
    ///
    /// # Errors
    ///
    /// Returns [`ServerError`] when no analysis ran yet, or when re-analyzing a library file fails.
    pub fn library_codex(
        &mut self,
        refusing: impl FnOnce(IssueCollection) -> IssueCollection,
    ) -> Result<LibraryCodex, ServerError> {
        self.service.library_codex(refusing).map_err(ServerError::from)
    }

    /// Every PHP# listener of the last analysis, in the order the engine runs them.
    #[must_use]
    pub fn listeners(&self) -> Vec<Listener> {
        self.service.listeners()
    }

    /// Every PHP# family of the last analysis, by its full name, with each variant's name and class.
    #[must_use]
    pub fn families(&self) -> Vec<Family> {
        self.service.families()
    }

    /// Every PHP# class with MCP tools, by its full name, with each tool's name, method, description and argument.
    #[must_use]
    pub fn mcp_servers(&self) -> Vec<McpServer> {
        self.service.mcp_servers()
    }

    /// The namespace of the app's modules whose binding of the dispatcher serves the whole app.
    #[must_use]
    pub fn dispatcher_namespace(&self) -> Option<Word> {
        self.service.dispatcher_namespace()
    }

    /// Every base and environment module of the last analysis but the standard library's, by namespace, then by
    /// environment, then by file.
    #[must_use]
    pub fn modules(&self) -> Vec<RecordedModule> {
        self.service.modules()
    }

    /// Every `extern` line of the last analysis that gives a class, a method or a function attributes, by what it
    /// declares, then by the file.
    #[must_use]
    pub fn extern_attributes(&self) -> Vec<ExternAttributes> {
        self.service.extern_attributes()
    }

    /// The effects of each plain PHP class, method and function an `extern` line of the last analysis declares, by
    /// what it declares.
    #[must_use]
    pub fn extern_effects(&self) -> Vec<ExternEffects> {
        self.service.extern_effects()
    }

    /// The effects the last analysis solves over every file's bodies, which give a PHP# method the effects a function
    /// type of it lists, spec section 29, as `mago convert` reads them for the invoker it writes.
    #[must_use]
    pub fn effects(&self) -> &Effects {
        self.service.effects()
    }

    /// For each of `files`, the source files other than it whose signature edit makes the last analysis's warm path
    /// re-analyze it, which `mago convert` reads to find the converted files an issue in another file can come from.
    #[must_use]
    pub fn files_reaching(&self, files: &[FileId]) -> Vec<HashSet<FileId>> {
        self.service.files_reaching(files)
    }

    /// Run one analysis pass with the node-analysis hooks only in the scope's files, and report
    /// only their issues. A failed pass resets the service. The database then holds each file the
    /// autoloader served the pass, so an issue's annotation in one renders.
    fn pass(
        &mut self,
        analyze: impl FnOnce(&mut IncrementalAnalysisService) -> Result<AnalysisResult, OrchestratorError>,
    ) -> Result<AnalysisResult, ServerError> {
        let files = self
            .scope
            .as_ref()
            .map(|scope| self.database.files().filter(|file| scope(file)).map(|file| file.id).collect::<HashSet<_>>());
        self.service.set_node_analysis_files(files.clone());
        self.walked = Arc::default();

        let result = analyze(&mut self.service)
            .inspect_err(|_| self.service.reset())
            .map(|result| reported_in(result, files.as_ref()))
            .map_err(ServerError::from)?;
        for file in self.service.autoloaded() {
            if self.database.get(&file.id).is_err() {
                self.database.add(Arc::clone(file));
            }
        }

        Ok(result)
    }
}

/// `result` with only the issues reported in `files`, plus the issues that name no file, or every
/// issue when `files` is `None`.
fn reported_in(mut result: AnalysisResult, files: Option<&HashSet<FileId>>) -> AnalysisResult {
    if let Some(files) = files {
        result.issues = std::mem::take(&mut result.issues)
            .into_iter()
            .filter(|issue| reported_file(issue).is_none_or(|file_id| files.contains(&file_id)))
            .collect();
    }

    result
}

/// The file `issue` is reported in: its primary annotation's file, else its first annotation's, or
/// `None` when it names no file.
#[must_use]
pub fn reported_file(issue: &Issue) -> Option<FileId> {
    issue
        .annotations
        .iter()
        .find(|annotation| annotation.kind.is_primary())
        .or_else(|| issue.annotations.first())
        .map(|annotation| annotation.span.file_id)
        .filter(|file_id| !file_id.is_zero())
}
