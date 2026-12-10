#![allow(unused_imports, clippy::unwrap_used, clippy::expect_used)]

use mago_orchestrator::service::analysis::AnalysisService;
use std::sync::Arc;
use mago_allocator::LocalArena;
use mago_analyzer::Analyzer;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::analysis_result::LateSymbolReferenceIssueReconciler;
use mago_analyzer::effects::EffectSummary;
use mago_analyzer::effects::Effects;
use mago_analyzer::error::AnalysisError;
use mago_analyzer::external::FileAnalysisSnapshot;
use mago_analyzer::external::apply_refinements;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;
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
use mago_database::file::FileType;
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
use mago_syntax::parser::parse_file_with_settings;
use mago_syntax::settings::ParserSettings;
use mago_word::WordSet;
use mago_orchestrator::error::OrchestratorError;

use std::borrow::Cow;

use mago_database::file::File;
use mago_prelude::Prelude;

use crate::PRELUDE;

/// The analysis of one file, which the playground runs: the file is the whole project, so spec section 5's
/// too-wide warning reads its uses alone. A `public` member nothing outside its namespace uses warns, an `internal` or `private` one
/// does not, a `public` class nothing outside its namespace uses warns too, and the prelude's classes, which the
/// project does not declare, get none.
#[test]
fn oneshot_warns_on_a_public_member_nothing_outside_its_namespace_uses() {
    let source = "namespace App.Shop;\n\npublic class Cart\n{\n    public int total() => this.count();\n\n    internal int count() => this.spare();\n\n    private int spare() => 2;\n}\n";
    let Prelude { mut database, metadata, symbol_references } = PRELUDE.clone();
    let mut file = File::ephemeral(Cow::Borrowed(b"src/App/Shop/Cart.sharp"), Cow::Borrowed(source.as_bytes()));
    // The warning runs in a project, whose files the loader marks from its composer.json.
    file.is_project = true;
    let file_id = file.id;
    database.add(file);
    let service = AnalysisService::new(
        database.read_only(),
        metadata,
        symbol_references,
        Settings::default(),
        ParserSettings::default(),
        Arc::new(PluginRegistry::with_library_providers()),
    );

    let issues = service.oneshot(file_id).expect("the analysis runs");
    let too_wide: Vec<_> = issues
        .iter()
        .filter(|issue| issue.code.as_deref() == Some("too-wide-member"))
        .map(|issue| (issue.primary_span().map(|span| span.file_id), issue.message.as_str()))
        .collect();

    assert_eq!(
        too_wide,
        [
            (Some(file_id), "`Cart` is public, and nothing outside `App.Shop` uses it."),
            (Some(file_id), "`Cart.total` is public, and nothing outside `Cart` uses it."),
        ]
    );
}
