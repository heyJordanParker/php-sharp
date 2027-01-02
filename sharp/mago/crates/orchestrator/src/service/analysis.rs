use std::sync::Arc;

use mago_allocator::LocalArena;
use mago_analyzer::Analyzer;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::Effects;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
use mago_analyzer::sharp_calls::is_gone_from_sharp;
use mago_analyzer::too_wide_members;
use mago_analyzer::unused_classes;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::r#extern::extern_namespace_classes;
use mago_codex::populator::populate_codebase;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_database::DatabaseReader;
use mago_database::ReadDatabase;
use mago_database::file::FileId;
use mago_database::file::FolderNamespace;
use mago_hash::HashSet;
use mago_names::resolver::ChangingMembers;
use mago_names::resolver::ExternNamespaces;
use mago_names::resolver::NameResolver;
use mago_names::resolver::NamespaceClasses;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_semantics::SemanticsChecker;
use mago_semantics::drop_follow_on_issues;
use mago_semantics::refuse_sharp_issues;
use mago_syntax::dialect::Dialect;
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_word::WordSet;

use crate::error::OrchestratorError;
use crate::service::incremental_analysis::receiver_changing_members;

pub struct AnalysisService {
    database: ReadDatabase,
    codebase: CodebaseMetadata,
    symbol_references: SymbolReferences,
    settings: Settings,
    parser_settings: ParserSettings,
    plugin_registry: Arc<PluginRegistry>,
}

impl std::fmt::Debug for AnalysisService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalysisService")
            .field("database", &self.database)
            .field("codebase", &self.codebase)
            .field("symbol_references", &self.symbol_references)
            .field("settings", &self.settings)
            .field("parser_settings", &self.parser_settings)
            .field("plugin_registry", &self.plugin_registry)
            .finish()
    }
}

impl AnalysisService {
    #[must_use]
    pub fn new(
        database: ReadDatabase,
        codebase: CodebaseMetadata,
        symbol_references: SymbolReferences,
        settings: Settings,
        parser_settings: ParserSettings,
        plugin_registry: Arc<PluginRegistry>,
    ) -> Self {
        Self { database, codebase, symbol_references, settings, parser_settings, plugin_registry }
    }

    /// Analyzes a single file synchronously without using parallel processing.
    ///
    /// This method is designed for environments where threading is not available,
    /// such as WebAssembly. It performs static analysis on a single file by:
    /// 1. Parsing the file
    /// 2. Resolving names
    /// 3. Scanning symbols and extending the provided codebase
    /// 4. Populating the codebase (resolving inheritance, traits, etc.)
    /// 5. Running the analyzer
    ///
    /// # Arguments
    ///
    /// * `file_id` - The ID of the file to analyze.
    ///
    /// # Returns
    ///
    /// An `IssueCollection` containing all issues found in the file.
    ///
    /// # Errors
    ///
    /// Returns [`OrchestratorError`] when analysis fails.
    pub fn oneshot(mut self, file_id: FileId) -> Result<IssueCollection, OrchestratorError> {
        let Ok(file) = self.database.get(&file_id) else {
            tracing::error!("File with ID {:?} not found in database", file_id);

            return Ok(IssueCollection::default());
        };

        let arena = LocalArena::new();

        let program = parse_file_with_settings(&arena, &file, self.parser_settings);
        let resolved_names = NameResolver::new(&arena).resolve(program);

        let mut issues = IssueCollection::new();
        if program.has_errors() {
            for error in program.errors.iter() {
                issues.push(Issue::from(error));
            }
        }

        let semantics_checker = SemanticsChecker::new(self.settings.version);
        let semantic_issues = semantics_checker.check(&file, program, &resolved_names);
        issues.extend(semantic_issues.iter().cloned());

        let user_codebase = scan_program(&arena, &file, program, &resolved_names, self.settings.version);
        self.codebase.extend(user_codebase);

        populate_codebase(&mut self.codebase, &mut self.symbol_references, WordSet::default(), HashSet::default());

        // The binder counts a call of a member that changes its receiver as a write, which the populated codebase names.
        let changing_members = ChangingMembers::new(receiver_changing_members(&self.codebase));
        let extern_namespaces = ExternNamespaces::new(extern_namespace_classes(&[&self.codebase]));
        let resolved_names = NameResolver::new(&arena).resolve_in(
            program,
            &NamespaceClasses::default(),
            &changing_members,
            &extern_namespaces,
        );

        // Run the analyzer
        let mut analysis_result = AnalysisResult::new(self.symbol_references);
        let analyzer =
            Analyzer::new(&arena, &file, &resolved_names, &self.codebase, &self.plugin_registry, self.settings);

        let artifacts = analyzer.analyze_with_artifacts(program, &mut analysis_result)?;
        analysis_result.issues =
            drop_follow_on_issues(&file, program.errors, &semantic_issues, std::mem::take(&mut analysis_result.issues));
        let effect_summaries: Vec<&EffectSummary> = artifacts.effect_summaries.iter().collect();
        let solved = Effects::solve(&self.codebase, &effect_summaries).issues(&self.codebase);
        analysis_result.issues = Effects::beside(&analysis_result.issues, &solved).cloned().collect();
        analysis_result.issues.extend(solved);

        // The file is the whole project here, so its uses, the late ones included, are every use, for the too-wide and
        // the unused-class errors.
        let test_files: Vec<FileId> = self
            .database
            .files()
            .filter(|file| file.folder_namespace == Some(FolderNamespace::Test))
            .map(|file| file.id)
            .collect();
        let references = (&analysis_result.symbol_references).into();
        analysis_result.issues.extend(too_wide_members(&self.codebase, references, &test_files).issues(&self.codebase));
        analysis_result.issues.extend(unused_classes(&self.codebase, references, &test_files).issues(&self.codebase));
        analysis_result.issues.extend(self.codebase.take_issues(true));
        issues.extend(analysis_result.issues.iter().cloned());
        let is_sharp = Dialect::of(&file).is_sharp();
        Ok(refuse_sharp_issues(issues, |id| is_sharp && id == file.id, is_gone_from_sharp))
    }
}
