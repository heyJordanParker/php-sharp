#![allow(clippy::expect_used, clippy::missing_panics_doc, clippy::unwrap_used)]

use std::borrow::Cow;
use std::path::Path;

use mago_allocator::LocalArena;
use mago_database::file::File;
use mago_linter::Linter;
use mago_linter::external::ExternalLintError;
use mago_linter::external::ExternalLinter;
use mago_linter::settings::Settings;
use mago_names::resolver::NameResolver;
use mago_php_version::PHPVersion;
use mago_reporting::IssueCollection;
use mago_syntax::parser::parse_file;
use mago_text_edit::Safety;

use crate::common;

#[test]
fn external_linter_issue_preserves_suggested_edits() -> Result<(), Box<dyn std::error::Error>> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let host =
        common::host(&repository.join("composer/tests/Sdk/worker.php"), common::NO_DEADLINE, common::NO_DEADLINE, &[]);
    let external = ExternalLinter::initialize([host], PHPVersion::PHP85)?;

    let source = b"<?php\n\nPsl\\Iter\\any([1], static fn(int $value): bool => $value > 0);\n";
    let file = File::ephemeral(Cow::Borrowed(b"src/example.php"), Cow::Borrowed(source));
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    let resolved_names = NameResolver::new(&arena).resolve(program);
    let settings = Settings { php_version: PHPVersion::PHP85, ..Settings::default() };
    let only = vec!["mago-sdk-test/prefer-array-any".to_owned()];
    let linter = Linter::new(&arena, &settings, Some(&only), false);

    let issues = linter.lint_with_external(&file, program, &resolved_names, &external)?;
    let issue = issues
        .iter()
        .find(|issue| issue.code.as_deref() == Some("mago-sdk-test/prefer-array-any"))
        .expect("the PHP rule should report its issue");
    let edits = issue.edits.get(&file.id).expect("the PHP rule should attach one edit batch");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].new_text, b"array_any");
    assert_eq!(edits[0].safety, Safety::Safe);
    assert_eq!(&source[edits[0].range.start as usize..edits[0].range.end as usize], b"Psl\\Iter\\any");

    Ok(())
}

fn external_linter(scenario: &str, identifiers: &[&str]) -> Result<ExternalLinter, ExternalLintError> {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"));
    common::require_php_sdk(repository);

    let worker = repository.join("composer/tests/Sdk/Fixtures/linter-worker.php");
    let hosts: Vec<_> = if identifiers.is_empty() {
        vec![common::host(&worker, common::NO_DEADLINE, common::NO_DEADLINE, &[("MAGO_LINTER_SCENARIO", scenario)])]
    } else {
        identifiers
            .iter()
            .map(|identifier| {
                common::host(
                    &worker,
                    common::NO_DEADLINE,
                    common::NO_DEADLINE,
                    &[("MAGO_LINTER_SCENARIO", scenario), ("MAGO_LINTER_IDENTIFIER", identifier)],
                )
            })
            .collect()
    };

    ExternalLinter::initialize(hosts, PHPVersion::PHP85)
}

fn lint_calls(file_name: &'static str, source: &'static [u8]) -> (File, IssueCollection) {
    let external = external_linter("calls", &[]).expect("the fixture worker registers");
    let file = File::ephemeral(Cow::Borrowed(file_name.as_bytes()), Cow::Borrowed(source));
    let arena = LocalArena::new();
    let program = parse_file(&arena, &file);
    let resolved_names = NameResolver::new(&arena).resolve(program);
    let settings = Settings { php_version: PHPVersion::PHP85, ..Settings::default() };
    let only = vec!["acme/no-call".to_owned()];
    let linter = Linter::new(&arena, &settings, Some(&only), false);

    let issues =
        linter.lint_with_external(&file, program, &resolved_names, &external).expect("the external lint succeeds");

    (file, issues)
}

#[test]
fn an_external_issue_names_the_file_that_was_linted() {
    let (file, issues) = lint_calls("src/test.php", b"<?php\nrun();\n");

    assert_eq!(issues.len(), 1);
    let issue = issues.iter().next().unwrap();
    assert_eq!(issue.annotations[0].span.file_id, file.id);
}

#[test]
fn every_matching_subtree_reports_its_issue_with_its_edit() {
    let source = b"<?php\n\n/** docs */\nuse Vendor\\Package as P;\nP\\run();\n";
    let call_start = source.windows(b"P\\run()".len()).position(|window| window == b"P\\run()").unwrap() as u32;

    let (file, issues) = lint_calls("src/test.php", source);

    assert_eq!(issues.len(), 1);
    let issue = issues.iter().next().unwrap();
    assert_eq!(issue.code.as_deref(), Some("acme/no-call"));
    let edits = issue.edits.get(&file.id).expect("the issue keeps its edit batch");
    assert_eq!(edits.len(), 1);
    assert_eq!(edits[0].range.start, call_start);
    assert_eq!(edits[0].range.end, call_start + 1);
    assert_eq!(edits[0].new_text, b"run_safely");
    assert_eq!(edits[0].safety, Safety::PotentiallyUnsafe);
}

#[test]
fn a_nested_match_reports_its_issue_once() {
    let (_, issues) = lint_calls("src/test.php", b"<?php\nouter(inner());\n");

    assert_eq!(issues.len(), 2);
    let mut starts: Vec<_> = issues.iter().map(|issue| issue.annotations[0].span.start.offset).collect();
    starts.sort_unstable();
    starts.dedup();
    assert_eq!(starts.len(), 2);
}

#[test]
fn an_external_issue_stays_reported_whatever_comment_names_it() {
    let (_, issues) = lint_calls("test.php", b"<?php\n// @mago-expect lint:acme/no-call\nfoo();\n");

    let codes: Vec<_> = issues.iter().filter_map(|issue| issue.code.as_deref()).collect();
    assert_eq!(codes, ["acme/no-call"], "a comment hides no issue: {issues:#?}");
}

#[test]
fn hosts_that_register_one_extension_identifier_in_two_cases_are_refused() {
    let result = external_linter("identifier", &["Acme/Tools", "acme/tools"]);

    assert!(matches!(result, Err(ExternalLintError::DuplicateExtension(identifier)) if identifier == "acme/tools"));
}

#[test]
fn an_extension_rule_with_the_code_of_a_native_rule_is_refused() {
    let result = external_linter("native-code", &[]);

    assert!(matches!(result, Err(ExternalLintError::DuplicateRule(code)) if code == "array-style"));
}

#[test]
fn one_host_registers_each_of_its_extensions() {
    let external = external_linter("two-extensions", &[]).expect("the fixture worker registers");

    assert_eq!(external.extensions().len(), 2);
    assert_eq!(external.extensions()[0].identifier, "acme/iteration");
    assert_eq!(external.extensions()[1].identifier, "acme/architecture");
    assert!(external.contains_rule("acme/prefer-array-any"));
    assert!(external.contains_rule("acme/no-interface"));
}
