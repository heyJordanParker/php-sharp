#![cfg_attr(coverage_nightly, feature(coverage_attribute))]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::wildcard_imports)]
#![allow(clippy::exhaustive_enums)]
#![allow(clippy::float_arithmetic)]
#![allow(clippy::pub_use)]
#![allow(clippy::match_wildcard_for_single_variants)]

use std::sync::Arc;

use mago_allocator::LocalArena;

use mago_codex::context::ScopeContext;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::ReferenceOrigin;
use mago_codex::reference::SymbolReferences;
use mago_collector::Collector;
use mago_database::file::File;
use mago_names::ResolvedNames;
use mago_span::HasSpan;
use mago_syntax::cst::Node;
use mago_syntax::cst::NodeKind;
use mago_syntax::cst::Program;
use mago_word::word;

use crate::analysis_result::AnalysisResult;
use crate::artifacts::AnalysisArtifacts;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::error::AnalysisError;
use crate::external::ExternalAnalysisSession;
use crate::external::NodeAnalysisRequirements;
use crate::plugin::PluginRegistry;
use crate::plugin::context::HookContext;
use crate::plugin::hook::HookAction;
use crate::settings::Settings;
use crate::statement::analyze_statements;

pub mod analysis_result;
pub mod artifacts;
pub mod code;
pub mod effects;
pub mod error;
pub mod external;
pub mod plugin;
pub mod reach;
pub mod settings;
pub mod sharp_calls;
pub mod smaller;
#[cfg(not(target_arch = "wasm32"))]
pub mod telemetry;

/// The engine's bridge lowers each PHP# pattern from the PHP the analyzer analyzed, so both build it with these names.
pub use crate::context::assertion::CodebasePatternNames;
/// The engine's bridge calls the operator each PHP# operation runs, so both choose it with this rule.
pub use crate::expression::binary::utils::chosen_operator;
pub use crate::expression::binary::utils::taking_operator;
/// The engine's bridge lowers a lambda a query takes to the SQL the checker wrote for it.
pub use crate::expression::call::query_lambda;
/// The engine's bridge tests the kind a value holds, and runs that kind's members, by the kinds the analyzer knows.
pub use crate::resolver::extension::CollectionKind;
/// The engine's bridge lowers an operation on a `List`, as `list[i] = v`, through the standard library's member this
/// finds.
pub use crate::resolver::extension::collection_member;
/// The engine's bridge lowers a collection's members as the analyzer resolves them, so both know them by this rule.
pub use crate::resolver::extension::collection_member_kind;
pub use crate::resolver::extension::is_collection_member;
/// The orchestrator reports each import cycle of the project from its whole import graph, which no file's analysis holds.
pub use crate::statement::module::import_cycle_issues;

mod analyzable;
mod assertion;
mod async_call;
mod async_lambda;

pub use async_lambda::ASYNC_PARAMETER;
mod async_safety;
mod check_runs_app;
mod common;
mod context;
mod decided_tests;
mod exception_names;
mod expression;
mod facts;
mod formula;
mod invocation;
mod readonly;
mod readonly_types;
mod reconciler;
mod repeated_code;
mod resolver;
mod sdk_names;
mod statement;
mod utils;
mod visibility;

pub use crate::repeated_code::repeated_code;
pub use crate::statement::class_like::unused_members::UseFindings;
pub use crate::statement::class_like::unused_members::too_wide_members;
pub use crate::statement::class_like::unused_members::types_only_their_namespace_uses;
pub use crate::statement::class_like::unused_members::unused_classes;
pub use crate::statement::module::answered_names;

pub struct Analyzer<'ctx, 'ast, 'arena> {
    pub arena: &'arena LocalArena,
    pub source_file: &'ctx File,
    pub resolved_names: &'ast ResolvedNames<'arena>,
    pub codebase: &'ctx CodebaseMetadata,
    pub settings: Settings,
    pub plugin_registry: &'ctx PluginRegistry,
    pub external_analysis_session: Option<&'ctx ExternalAnalysisSession>,
    pub additional_symbol_references: Option<&'ctx SymbolReferences>,
    variable_definedness_targets: Option<Arc<[bool; NodeKind::COUNT]>>,
    /// Whether a PHP# local and a named constant are read by their declared type, as a check knows them.
    reads_declared_types: bool,
}

impl<'ctx, 'ast, 'arena> Analyzer<'ctx, 'ast, 'arena> {
    pub fn new(
        arena: &'arena LocalArena,
        source_file: &'ctx File,
        resolved_names: &'ast ResolvedNames<'arena>,
        codebase: &'ctx CodebaseMetadata,
        plugin_registry: &'ctx PluginRegistry,
        settings: Settings,
    ) -> Self {
        Self {
            arena,
            source_file,
            resolved_names,
            codebase,
            settings,
            plugin_registry,
            external_analysis_session: None,
            additional_symbol_references: None,
            variable_definedness_targets: None,
            reads_declared_types: false,
        }
    }

    #[must_use]
    pub fn with_external_analysis_session(mut self, session: &'ctx ExternalAnalysisSession) -> Self {
        self.external_analysis_session = Some(session);
        self
    }

    #[must_use]
    pub fn with_additional_symbol_references(mut self, references: &'ctx SymbolReferences) -> Self {
        self.additional_symbol_references = Some(references);
        self
    }

    #[must_use]
    pub fn with_node_analysis_requirements(mut self, requirements: &NodeAnalysisRequirements) -> Self {
        self.variable_definedness_targets = requirements.variable_definedness_targets();
        self
    }

    /// Runs the analyzer over `program` and accumulates findings into `analysis_result`.
    ///
    /// # Errors
    ///
    /// Returns [`AnalysisError`] when a plugin hook fails or analysis cannot complete.
    pub fn analyze(
        &self,
        program: &'ast Program<'arena>,
        analysis_result: &mut AnalysisResult,
    ) -> Result<(), AnalysisError> {
        self.analyze_with_artifacts(program, analysis_result).map(|_| ())
    }

    /// Same as [`Self::analyze`], but returns the [`AnalysisArtifacts`]
    /// produced during analysis. Used by editor integrations (e.g. the
    /// LSP server) that need to query per-expression types after analysis
    /// has finished.
    ///
    /// # Errors
    ///
    /// Returns [`AnalysisError`] when a plugin hook fails or analysis cannot complete.
    pub fn analyze_with_artifacts(
        &self,
        program: &'ast Program<'arena>,
        analysis_result: &mut AnalysisResult,
    ) -> Result<AnalysisArtifacts, AnalysisError> {
        #[cfg(not(target_arch = "wasm32"))]
        let start_time = std::time::Instant::now();

        if !program.has_script() {
            #[cfg(not(target_arch = "wasm32"))]
            {
                analysis_result.time_in_analysis = start_time.elapsed();
            }

            return Ok(
                AnalysisArtifacts::new().with_variable_definedness_targets(self.variable_definedness_targets.clone())
            );
        }

        #[cfg(not(target_arch = "wasm32"))]
        let trace_enabled = tracing::enabled!(tracing::Level::TRACE);

        let statements = program.statements.as_slice();

        #[cfg(not(target_arch = "wasm32"))]
        let setup_start = trace_enabled.then(std::time::Instant::now);
        let collector = Collector::new(self.arena, self.source_file);

        let mut context = Context::new(
            self.arena,
            self.codebase,
            self.source_file,
            program.dialect,
            self.resolved_names,
            &self.settings,
            statements[0].span(),
            program.trivia.as_slice(),
            collector,
            self.plugin_registry,
            self.external_analysis_session,
            self.additional_symbol_references,
        );
        context.reads_declared_types = self.reads_declared_types;

        let mut block_context = BlockContext::new(
            ScopeContext::new(ReferenceOrigin::File(word(context.source_file.name.as_ref()))),
            context.settings.register_super_globals,
        );
        let mut artifacts =
            AnalysisArtifacts::new().with_variable_definedness_targets(self.variable_definedness_targets.clone());
        // An analysis that failed on this thread leaves what it asked.
        drop(statement::module::take_asked());
        artifacts.record_variable_definedness(Node::Program(program), &block_context);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(start) = setup_start {
            telemetry::record_setup(start.elapsed());
        }

        if self.plugin_registry.has_program_hooks() {
            let mut hook_context = HookContext::new(&context, &mut block_context, &mut artifacts);

            if self.plugin_registry.before_program(self.source_file, program, &mut hook_context)? == HookAction::Skip {
                for reported in hook_context.take_issues() {
                    context.collector.report_with_code(reported.code, reported.issue);
                }

                analysis_result.symbol_references.extend(std::mem::take(&mut artifacts.symbol_references));
                context.finish_collector(program, analysis_result);

                #[cfg(not(target_arch = "wasm32"))]
                {
                    analysis_result.time_in_analysis = start_time.elapsed();
                }

                return Ok(artifacts);
            }

            for reported in hook_context.take_issues() {
                context.collector.report_with_code(reported.code, reported.issue);
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        let statements_start = trace_enabled.then(std::time::Instant::now);
        if !context.source_file.is_standard_library {
            sdk_names::check_sdk_names(&mut context);
        }
        analyze_statements(statements, &mut context, &mut block_context, &mut artifacts)?;
        if program.dialect.is_sharp() {
            statement::class_like::enum_case::report_dotted_types(program, &mut context);
            exception_names::check_host_exception_names(&mut context, program);
            statement::class_like::enum_case::report_defaults_trait_names(program, &mut context);
            effects::check::check_uses(&mut context, &block_context, &mut artifacts, program);
            readonly_types::check_readonly_types(&mut context, program);
            visibility::check_test_file_classes(&mut context);
            check_runs_app::check_runs_app(&mut context, program);
            visibility::check_dev_package_classes(&mut context, program);
            statement::function_like::write_only_local::check_write_only_locals(&mut context, program);
            statement::function_like::unowned_disposable::check_unowned_disposables(&mut context, &artifacts, program);
            statement::function_like::borrowed_disposable::check_borrowed_disposables(
                &mut context,
                &artifacts,
                program,
            );
            statement::class_like::routes_chain::check_routes_chains(&mut context, &mut artifacts, program);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(start) = statements_start {
            telemetry::record_statements(start.elapsed());
        }

        // Call after_program hooks
        if self.plugin_registry.has_program_hooks() {
            let mut hook_context = HookContext::new(&context, &mut block_context, &mut artifacts);
            self.plugin_registry.after_program(self.source_file, program, &mut hook_context)?;
            for reported in hook_context.take_issues() {
                context.collector.report_with_code(reported.code, reported.issue);
            }
        }

        #[cfg(not(target_arch = "wasm32"))]
        let finish_start = trace_enabled.then(std::time::Instant::now);
        analysis_result.symbol_references.extend(std::mem::take(&mut artifacts.symbol_references));
        analysis_result.symbol_references.add_member_reads(mago_codex::member_reads::take());
        artifacts.asked_bindings = statement::module::take_asked();
        context.finish_collector(program, analysis_result);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(start) = finish_start {
            telemetry::record_finish(start.elapsed());
        }

        if program.dialect.is_sharp() && !self.reads_declared_types {
            self.drop_checks_a_value_decides(program, analysis_result)?;
        }

        // Filter issues through registered issue filter hooks
        if self.plugin_registry.has_issue_filter_hooks() {
            analysis_result.issues = self.plugin_registry.filter_issues(
                self.source_file,
                std::mem::take(&mut analysis_result.issues),
                self.codebase,
                self.external_analysis_session,
            )?;
        }

        #[cfg(not(target_arch = "wasm32"))]
        telemetry::record_file();

        #[cfg(not(target_arch = "wasm32"))]
        {
            analysis_result.time_in_analysis = start_time.elapsed();
        }

        Ok(artifacts)
    }

    /// A check of PHP# code knows a value from its declared type, a literal written in the expression and the narrowing
    /// of spec section 21. So a check that says a value decides it stands only where it also stands with each local and
    /// named constant read by its declared type, which analyzing the file a second time tells.
    fn drop_checks_a_value_decides(
        &self,
        program: &'ast Program<'arena>,
        analysis_result: &mut AnalysisResult,
    ) -> Result<(), AnalysisError> {
        if !analysis_result.issues.iter().any(decided_tests::a_value_can_decide) {
            return Ok(());
        }

        let declared = Self {
            settings: self.settings.clone(),
            variable_definedness_targets: self.variable_definedness_targets.clone(),
            reads_declared_types: true,
            ..*self
        };
        let mut declared_result = AnalysisResult::new(SymbolReferences::default());
        declared.analyze_with_artifacts(program, &mut declared_result)?;
        decided_tests::drop_those_a_value_decides(
            &mut analysis_result.issues,
            &declared_result.issues,
            self.source_file.id,
        );

        Ok(())
    }
}
