//! The harness of the tests that moved out of `src/`, and the macro each of them runs through.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use mago_allocator::LocalArena;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::populator::populate_codebase;
use mago_codex::reference::SymbolReferences;
use mago_codex::scanner::scan_program;
use mago_database::file::File;
use mago_hash::HashSet;
use mago_names::resolver::NameResolver;
use mago_syntax::parser::parse_file;
use mago_word::WordSet;

use mago_analyzer::Analyzer;
use mago_analyzer::analysis_result::AnalysisResult;
use mago_analyzer::code::IssueCode;
use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings;

#[derive(Debug, Clone)]
pub struct TestCase {
    name: &'static str,
    content: &'static str,
    settings: Settings,
    expected_issues: Vec<IssueCode>,
    expected_messages: Vec<&'static str>,
}

impl TestCase {
    pub fn new(name: &'static str, content: &'static str) -> Self {
        Self {
            name,
            content,
            settings: Settings { find_unused_expressions: true, find_unused_definitions: true, ..Default::default() },
            expected_issues: vec![],
            expected_messages: vec![],
        }
    }

    pub fn settings(mut self, settings: Settings) -> Self {
        self.settings = settings;
        self
    }

    pub fn expect_success(mut self) -> Self {
        self.expected_issues = vec![];
        self
    }

    pub fn expect_issues(mut self, codes: Vec<IssueCode>) -> Self {
        self.expected_issues = codes;
        self
    }

    pub fn expect_messages(mut self, messages: Vec<&'static str>) -> Self {
        self.expected_messages = messages;
        self
    }

    pub fn run(self) {
        run_test_case_inner(self);
    }
}

fn run_test_case_inner(config: TestCase) {
    let arena = LocalArena::new();
    let source_file = File::ephemeral(Cow::Borrowed(config.name.as_bytes()), Cow::Borrowed(config.content.as_bytes()));

    let program = parse_file(&arena, &source_file);
    assert!(!program.has_errors(), "Parse failed: {:?}", program.errors);

    let resolver = NameResolver::new(&arena);
    let resolved_names = resolver.resolve(program);
    let mut codebase = scan_program(&arena, &source_file, program, &resolved_names, config.settings.version);
    let mut symbol_references = SymbolReferences::new();

    populate_codebase(&mut codebase, &mut symbol_references, WordSet::default(), HashSet::default());

    let plugin_registry = PluginRegistry::with_library_providers();

    let mut analysis_result = AnalysisResult::new(symbol_references);
    let analyzer = Analyzer::new(&arena, &source_file, &resolved_names, &codebase, &plugin_registry, config.settings);

    let analysis_run_result = analyzer.analyze(program, &mut analysis_result);

    if let Err(err) = analysis_run_result {
        panic!("Test '{}': Expected analysis to succeed, but it failed with an error: {}", config.name, err);
    }

    verify_reported_issues(config.name, analysis_result, codebase, &config.expected_issues, &config.expected_messages);
}

fn verify_reported_issues(
    test_name: &str,
    mut analysis_result: AnalysisResult,
    mut codebase: CodebaseMetadata,
    expected_issue_codes: &[IssueCode],
    expected_messages: &[&str],
) {
    let mut actual_issues_collected = std::mem::take(&mut analysis_result.issues);

    actual_issues_collected.extend(codebase.take_issues(true));

    let actual_issues_count = actual_issues_collected.len();
    let mut expected_issue_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for kind in expected_issue_codes {
        *expected_issue_counts.entry(kind.as_str()).or_insert(0) += 1;
    }

    let mut actual_issue_counts: BTreeMap<String, usize> = BTreeMap::new();
    for actual_issue in &actual_issues_collected {
        let Some(issue_code) = actual_issue.code.clone() else {
            panic!("Analyzer returned an issue with no code: {actual_issue:?}");
        };

        *actual_issue_counts.entry(issue_code).or_insert(0) += 1;
    }

    let mut discrepancies = Vec::new();

    for (actual_kind, &actual_count) in &actual_issue_counts {
        let expected_count = expected_issue_counts.get(actual_kind.as_str()).copied().unwrap_or(0);
        if actual_count > expected_count {
            discrepancies.push(format!(
                "- Unexpected issue(s) of kind `{}`: found {}, expected {}.",
                actual_kind.as_str(),
                actual_count,
                expected_count
            ));
        }
    }

    for (expected_kind, expected_count) in expected_issue_counts {
        let actual_count = actual_issue_counts.get(expected_kind).copied().unwrap_or(0);
        if actual_count < expected_count {
            discrepancies.push(format!(
                    "- Missing expected issue(s) of kind `{expected_kind}`: expected {expected_count}, found {actual_count}.",
                ));
        }
    }

    if !discrepancies.is_empty() {
        let mut panic_message = format!("Test '{test_name}' failed with issue discrepancies:\n");
        for d in discrepancies {
            let _ = writeln!(panic_message, "  {d}");
        }

        panic!("{}", panic_message);
    }

    for expected_message in expected_messages {
        assert!(
            actual_issues_collected.iter().any(|issue| issue.message == *expected_message),
            "Test '{test_name}': Expected issue message {expected_message:?}, but found: {actual_issues_collected:?}",
        );
    }

    if expected_issue_codes.is_empty() && actual_issues_count != 0 {
        let mut panic_message = format!("Test '{test_name}': Expected no issues, but found:\n");
        for issue in actual_issues_collected {
            let _ = writeln!(
                panic_message,
                "  - Code: `{}`, Message: \"{}\"",
                issue.code.unwrap_or_default(),
                issue.message
            );
        }

        panic!("{}", panic_message);
    }
}

#[test]
fn unused_method_message_preserves_declaration_casing() {
    TestCase::new(
        "unused_method_message_preserves_declaration_casing",
        "<?php

final class Test
{
    private function getRandomString(): string
    {
        return 'string';
    }
}
",
    )
    .expect_issues(vec![IssueCode::UnusedMethod])
    .expect_messages(vec!["Method `getRandomString()` is never used."])
    .run();
}

#[macro_export]
macro_rules! test_analysis {
        (name = $test_name:ident, code = $code_str:expr $(,)?) => {
            #[test]
            fn $test_name() {
                $crate::crate_root::TestCase::new(stringify!($test_name), $code_str).expect_success().run();
            }
        };
        (name = $test_name:ident, settings = $settings:expr, code = $code_str:expr $(,)?) => {
            #[test]
            fn $test_name() {
                $crate::crate_root::TestCase::new(stringify!($test_name), $code_str).settings($settings).expect_success().run();
            }
        };
        (name = $test_name:ident, code = $code_str:expr, issues = [$($issue_kind:expr),* $(,)?] $(,)?) => {
            #[test]
            fn $test_name() {
                $crate::crate_root::TestCase::new(stringify!($test_name), $code_str)
                    .expect_issues(vec![$($issue_kind),*])
                    .run();
            }
        };
        (name = $test_name:ident, settings = $settings:expr, code = $code_str:expr, issues = [$($issue_kind:expr),* $(,)?] $(,)?) => {
            #[test]
            fn $test_name() {
                $crate::crate_root::TestCase::new(stringify!($test_name), $code_str)
                    .settings($settings)
                    .expect_issues(vec![$($issue_kind),*])
                    .run();
            }
        };
    }
