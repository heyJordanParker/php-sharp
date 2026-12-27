use mago_allocator::LocalArena;
use std::sync::Arc;

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_word::Word;
use mago_word::WordMap;
use mago_word::WordSet;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::class_like::ClassLikeMetadata;
use mago_codex::reference::SymbolReferences;
use mago_codex::ttype::get_bool;
use mago_codex::ttype::resolution::TypeResolutionContext;
use mago_codex::ttype::union::TUnion;
use mago_collector::Collector;
use mago_database::file::File;
use mago_names::ResolvedNames;
use mago_names::scope::NamespaceScope;
use mago_phpdoc_syntax::PHPDocParser;
use mago_phpdoc_syntax::cst::Element;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::comments::docblock::PrecedingDocblocks;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Keyword;
use mago_syntax::cst::Pattern;
use mago_syntax::cst::Program;
use mago_syntax::cst::Trivia;
use mago_syntax::dialect::Dialect;

use crate::analysis_result::AnalysisResult;
use crate::code::IssueCode;
use crate::context::assertion::AssertionContext;
use crate::context::block::BlockContext;
use crate::expression::binary::utils::display_operand;
use crate::expression::is_refused_type;
use crate::external::ExternalAnalysisSession;
use crate::plugin::PluginRegistry;
use crate::settings::Settings;

pub mod assertion;
pub mod block;
pub mod block_flags;
pub mod scope;
pub mod utils;

#[allow(clippy::field_scoped_visibility_modifiers)]
#[allow(clippy::struct_field_names)]
pub struct Context<'ctx, 'arena> {
    pub(super) arena: &'arena LocalArena,
    pub(super) codebase: &'ctx CodebaseMetadata,
    pub(super) source_file: &'ctx File,
    /// The dialect of the analyzed program.
    pub(super) dialect: Dialect,
    pub(super) resolved_names: &'ctx ResolvedNames<'arena>,
    pub(super) type_resolution_context: TypeResolutionContext,
    pub(super) comments: &'arena [Trivia<'arena>],
    pub(super) settings: &'ctx Settings,
    /// The file's namespace and imports. It is shared with the effect summaries of the file's bodies, which name classes
    /// as the file does, so a change after a body copies it once.
    pub(super) scope: Arc<NamespaceScope>,
    /// The name each import of a `.sharp` file gives its class, as the file writes it: the name after `as`, or else the
    /// last segment of the class name. Keyed by the lowercase full name of the class. Shared as `scope` is.
    pub(super) imported_names: Arc<WordMap<Word>>,
    /// The lowercase full name of each class an import of a `.sharp` file refused, as `check_phpunit_import` refuses
    /// `PHPUnit.Framework.TestCase`. The refusal is the one error of its cause, so a later use of the name reports
    /// nothing. Shared as `scope` is.
    pub(super) refused_imports: Arc<WordSet>,
    pub(super) collector: Collector<'ctx, 'arena, LocalArena>,
    pub(super) statement_span: Span,
    pub(super) plugin_registry: &'ctx PluginRegistry,
    pub(super) external_analysis_session: Option<&'ctx ExternalAnalysisSession>,
    pub(super) additional_symbol_references: Option<&'ctx SymbolReferences>,
    /// The patterns of the PHP# `is` and `match` forms being analyzed, each with the `is` written before it, so a
    /// report on their PHP names a pattern as the file writes it.
    pub(super) patterns: Vec<(Option<Keyword<'arena>>, &'arena Pattern<'arena>)>,
    /// Each hidden variable the PHP of a PHP# pattern form assigns, with the value it holds, so a report on that PHP
    /// names the value as the file writes it, whenever the analysis of the body reads the form again. A body names each
    /// of its hidden variables apart. A later body takes a name again only once the body that took it first is analyzed.
    pub(super) hidden_variables: HashMap<&'arena [u8], &'arena Expression<'arena>>,
    class_initializers: WordMap<WordSet>,
    /// Each PHP# read that a test or an assignment narrowed, but that reads at its declared type, a property's always
    /// and a local's because a lambda assigns it, with the note and the help an error at the read adds, as Kotlin names
    /// why a smart cast is impossible.
    pub(super) unnarrowed_reads: HashMap<Span, (String, String)>,
    /// Each PHP# `?:` whose test reads a property and whose other branch reads it again, by its span, with the error
    /// an error at the `?:` gives instead: the read is not narrowed, and the bound name the test can give it.
    pub(super) unnarrowed_branches: HashMap<Span, String>,
    /// The value each PHP# type test tests, by the span of the test, the `is` or the pattern of a `match` arm, which
    /// a name the test binds records as its declaration, spec section 21.
    pub(crate) pattern_tests: HashMap<Span, Span>,
    /// The name of each PHP# `let` local where code changes the collection it holds, by a `ref` member call or an
    /// index write, spec section 2. The name is no read of the local there.
    pub(crate) local_changes: HashSet<Span>,
    /// Each PHP# expression of the type `Async<T>`, by its span, which an error there explains as the missing `await`.
    pub(crate) async_reads: HashMap<Span, crate::async_call::AsyncRead>,
    /// Each PHP# read of a named constant, or of a local whose value an assignment made known, spec section 21.
    pub(crate) unstated_reads: Vec<Span>,
    /// The PHP# locals of the method being analyzed that an assignment gave a type narrower than their declared one.
    pub(crate) assigned_locals: WordSet,
    pub(crate) async_list_reads: HashMap<Span, crate::async_call::AsyncListRead>,
    pub(crate) async_arm_reads: HashMap<Span, Vec<crate::async_call::AsyncRead>>,
    /// Each PHP# local that holds the `Async<T>` a call made.
    pub(crate) async_stored: Vec<crate::async_call::AsyncStored>,
    /// The calls whose `Async<T>` some code reads through a local.
    pub(crate) async_read_origins: HashSet<Span>,
    /// Each `Async` refused where a value that is no `Async` is wanted, which no `await` would fix.
    pub(crate) async_refused: HashSet<Span>,
    /// The values stored in a local as an `Async<T>` that `await` takes only in parentheses, by their spans.
    pub(crate) compound_async_origins: HashSet<Span>,
    /// The calls a local stores through a `??` whose fallback gives no `null`, by their spans.
    pub(crate) coalesced_async_origins: HashSet<Span>,
    /// Where each receiver whose `Async<T>` a fix awaits in parentheses starts.
    pub(crate) awaited_receiver_starts: HashSet<u32>,
    /// Each local declared with a function type and a lambda, by its name: the type's span and the lambda's.
    pub(crate) lambda_locals: mago_hash::HashMap<mago_word::Word, (Span, Span)>,
}

impl<'ctx, 'arena> Context<'ctx, 'arena> {
    /// The span of the statement the analysis is in.
    pub(crate) fn statement_span(&self) -> Span {
        self.statement_span
    }

    pub fn new(
        arena: &'arena LocalArena,
        codebase: &'ctx CodebaseMetadata,
        source: &'ctx File,
        dialect: Dialect,
        resolved_names: &'ctx ResolvedNames<'arena>,
        settings: &'ctx Settings,
        statement_span: Span,
        comments: &'arena [Trivia<'arena>],
        collector: Collector<'ctx, 'arena, LocalArena>,
        plugin_registry: &'ctx PluginRegistry,
        external_analysis_session: Option<&'ctx ExternalAnalysisSession>,
        additional_symbol_references: Option<&'ctx SymbolReferences>,
    ) -> Self {
        Self {
            arena,
            codebase,
            source_file: source,
            dialect,
            resolved_names,
            type_resolution_context: TypeResolutionContext::new(),
            comments,
            settings,
            scope: Arc::default(),
            imported_names: Arc::default(),
            refused_imports: Arc::default(),
            statement_span,
            collector,
            plugin_registry,
            external_analysis_session,
            additional_symbol_references,
            patterns: Vec::new(),
            hidden_variables: HashMap::default(),
            class_initializers: WordMap::default(),
            unnarrowed_reads: HashMap::default(),
            unnarrowed_branches: HashMap::default(),
            pattern_tests: HashMap::default(),
            local_changes: HashSet::default(),
            async_reads: HashMap::default(),
            unstated_reads: Vec::new(),
            assigned_locals: WordSet::default(),
            async_list_reads: HashMap::default(),
            async_arm_reads: HashMap::default(),
            async_stored: Vec::new(),
            async_read_origins: HashSet::default(),
            async_refused: HashSet::default(),
            compound_async_origins: HashSet::default(),
            coalesced_async_origins: HashSet::default(),
            awaited_receiver_starts: HashSet::default(),
            lambda_locals: mago_hash::HashMap::default(),
        }
    }

    pub(crate) fn prepare_class_initializers(
        &mut self,
        class_like: &ClassLikeMetadata,
    ) -> Result<(), crate::error::AnalysisError> {
        if self.external_analysis_session.is_none() || !self.plugin_registry.may_have_class_initializer_provider() {
            return Ok(());
        }

        let classes =
            std::iter::once(class_like.name).chain(class_like.all_parent_classes.iter().copied()).collect::<Vec<_>>();
        for class in classes {
            if self.class_initializers.contains_key(&class) {
                continue;
            }

            let Some(metadata) = self.codebase.get_class_like(class) else {
                continue;
            };
            let initializers = self.plugin_registry.get_class_initializers(
                self.codebase,
                self.source_file,
                metadata,
                self.external_analysis_session,
            );
            self.class_initializers.insert(class, initializers);
        }

        Ok(())
    }

    /// Whether thrown exceptions are tracked and reported. A PHP# file declares none: spec section 31 makes an exception
    /// a bug and an expected failure a `Result`.
    #[inline]
    pub(crate) fn check_throws(&self) -> bool {
        self.settings.check_throws && !self.dialect.is_sharp()
    }

    /// Makes an issue about a null check or a `?` that cannot matter a warning in a PHP# file, as spec section 14.4
    /// decides, as C#, Kotlin and Swift warn on one. A PHP file keeps the issue as Mago reports it.
    pub(crate) fn as_null_check_warning(&self, mut issue: Issue) -> Issue {
        if !self.dialect.is_sharp() {
            return issue;
        }

        issue.level = Level::Warning;
        issue
            .with_note("In PHP# a type holds null only when written with `?`, so this `?` or null check cannot matter.")
    }

    /// Reports a PHP# condition, or an operand of `&&`, `||` or `!`, whose type is not `bool`. Spec section 21 makes each
    /// of them a `bool`, so PHP's truthiness never applies. A PHP file keeps testing truthiness.
    pub(crate) fn report_non_bool_condition(
        &mut self,
        condition: &Expression<'_>,
        condition_type: Option<&TUnion>,
        construct: &str,
    ) {
        if !self.dialect.is_sharp() {
            return;
        }

        let Some(condition_type) = condition_type else {
            return;
        };

        if condition_type.is_bool() || condition_type.is_never() || is_refused_type(condition_type) {
            return;
        }

        crate::async_call::expect_value(self, condition.span(), &get_bool());
        let condition_type = display_operand(self, condition_type);

        self.collector.report_with_code(
            IssueCode::InvalidOperand,
            Issue::error(format!("`{construct}` takes a `bool`, but this is `{condition_type}`."))
                .with_annotation(Annotation::primary(condition.span()).with_message("This is not `bool`."))
                .with_note("PHP# conditions are `bool`, so PHP's truthiness never applies.")
                .with_help("Compare the value, as in `count > 0` or `name != \"\"`."),
        );
    }

    #[inline]
    pub(crate) fn is_class_initializer_for(&self, metadata: &ClassLikeMetadata, method: Word) -> bool {
        self.settings.is_class_initializer_for(metadata, method)
            || self.class_initializers.get(&metadata.name).is_some_and(|methods| methods.contains(&method))
    }

    pub(crate) fn applicable_class_initializers<'meta>(
        &'meta self,
        metadata: &'meta ClassLikeMetadata,
    ) -> impl Iterator<Item = Word> + 'meta {
        self.settings
            .applicable_class_initializers(metadata)
            .chain(self.class_initializers.get(&metadata.name).into_iter().flat_map(|methods| methods.iter().copied()))
    }

    pub fn get_assertion_context_from_block(
        &self,
        block_context: &BlockContext<'ctx>,
    ) -> AssertionContext<'ctx, 'arena> {
        self.get_assertion_context(block_context.scope.get_class_like_name())
    }

    #[inline]
    pub fn get_assertion_context(&self, this_class_name: Option<Word>) -> AssertionContext<'ctx, 'arena> {
        AssertionContext {
            arena: self.arena,
            resolved_names: self.resolved_names,
            codebase: self.codebase,
            this_class_name,
            trust_existence_checks: self.settings.trust_existence_checks,
            dialect: self.dialect,
        }
    }

    pub fn get_parsed_docblocks(&mut self) -> Vec<Element<'arena>> {
        let mut elements = vec![];
        for trivia in PrecedingDocblocks::new(self.comments, self.statement_span.start.offset) {
            let document = PHPDocParser::parse_with_span(self.arena, trivia.value, trivia.span);

            for error in document.errors {
                let error_span = error.span();

                let mut issue = Issue::error(error.to_string())
                    .with_annotation(
                        Annotation::primary(error_span).with_message("This part of the docblock has a syntax error"),
                    )
                    .with_note(error.note());

                if trivia.span != error_span {
                    issue = issue.with_annotation(
                        Annotation::secondary(trivia.span).with_message("The error is within this docblock"),
                    );
                }

                issue = issue.with_annotation(
                    Annotation::secondary(self.statement_span)
                        .with_message("This docblock is associated with the following statement"),
                );

                issue = issue.with_help(error.help());

                self.collector.report_with_code(IssueCode::InvalidDocblock, issue);
            }

            elements.extend(document.elements.iter().copied());
        }

        elements
    }

    pub fn record<T>(&mut self, callback: impl FnOnce(&mut Context<'ctx, 'arena>) -> T) -> (T, IssueCollection) {
        self.collector.start_recording();
        let result = callback(self);
        let issues = self.collector.finish_recording().unwrap_or_default();

        (result, issues)
    }

    /// Drain the collector into the analysis result. Used by
    /// [`crate::Analyzer::analyze_with_artifacts`], which keeps the
    /// [`crate::artifacts::AnalysisArtifacts`] for its caller after analysis completes.
    pub fn finish_collector(self, program: &Program<'arena>, analysis_result: &mut AnalysisResult) {
        let issues = self.collector.finish();
        let issues = crate::async_call::explain_async_issues(
            issues,
            &self.async_reads,
            &self.async_arm_reads,
            &self.async_list_reads,
            &self.async_stored,
            &self.async_read_origins,
            self.source_file.id,
        );
        let issues = explain_unnarrowed_reads(issues, &self.unnarrowed_reads, &self.unnarrowed_branches);
        analysis_result.issues.extend(if self.dialect.is_sharp() {
            crate::decided_tests::drop_allowed_decided_tests(issues, program, &self.unstated_reads)
        } else {
            issues
        });
    }
}

/// `issues`, where each error whose primary annotation is a read in `reads` says why the read is not narrowed and how
/// to keep the tested value, with its note and help, and each error at a `?:` of `branches` is that `?:`'s error.
/// Every rule that reports at a value reports there, so one pass covers a method call, a property read, an argument,
/// an operand and a returned value alike.
fn explain_unnarrowed_reads(
    issues: IssueCollection,
    reads: &HashMap<Span, (String, String)>,
    branches: &HashMap<Span, String>,
) -> IssueCollection {
    if reads.is_empty() && branches.is_empty() {
        return issues;
    }

    issues
        .into_iter()
        .map(|mut issue| {
            let span = issue.primary_span();
            if issue.level != Level::Error {
                return issue;
            }
            if let Some(message) = span.and_then(|span| branches.get(&span)) {
                issue.message.clone_from(message);
                return issue;
            }
            match span.and_then(|span| reads.get(&span)) {
                Some((note, help)) => issue.with_note(note.clone()).with_help(help.clone()),
                None => issue,
            }
        })
        .collect()
}
