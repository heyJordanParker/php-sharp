#![allow(clippy::unwrap_used, clippy::get_unwrap)]

use mago_reporting::IssueCollection;
use std::borrow::Cow;

use mago_database::Database;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::baseline::*;
use mago_span::Position;
use mago_span::Span;

fn create_test_database() -> (Database<'static>, FileId) {
    let file = File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(b"<?php\n// Line 1\n// Line 2\n// Line 3\n"));
    let file_id = file.id;
    let config = mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
        .into_static();
    let db = Database::single(file, config);
    (db, file_id)
}

fn create_test_issue(file_id: FileId, code: &str, start_offset: u32, end_offset: u32) -> Issue {
    Issue::error("test error").with_code(code).with_annotation(Annotation::primary(Span::new(
        file_id,
        Position::new(start_offset),
        Position::new(end_offset),
    )))
}

fn create_test_issue_with_message(
    file_id: FileId,
    code: &str,
    message: &str,
    start_offset: u32,
    end_offset: u32,
) -> Issue {
    Issue::error(message).with_code(code).with_annotation(Annotation::primary(Span::new(
        file_id,
        Position::new(start_offset),
        Position::new(end_offset),
    )))
}

fn baseline_key(name: &'static [u8]) -> String {
    let file = File::ephemeral(Cow::Borrowed(name), Cow::Borrowed(b"<?php\n"));
    let file_id = file.id;
    let config = mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
        .into_static();
    let db = Database::single(file, config).read_only();
    let issues = IssueCollection::from([create_test_issue(file_id, "E001", 0, 1)]);
    let baseline = StrictBaseline::generate_from_issues(&issues, &db);

    baseline.entries.keys().next().unwrap().to_string()
}

#[test]
fn a_baseline_names_a_file_by_its_forward_slash_path() {
    assert_eq!(baseline_key(b"foo/bar/baz.php"), "foo/bar/baz.php");
    assert_eq!(baseline_key(b"foo\\bar\\baz.php"), "foo/bar/baz.php");
    assert_eq!(baseline_key(b"C:\\Users\\test\\file.php"), "C:/Users/test/file.php");
}

#[test]
fn test_strict_generate_baseline_from_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E002", 10, 15));

    let baseline = StrictBaseline::generate_from_issues(&issues, &read_db);

    assert_eq!(baseline.variant, Some(BaselineVariant::Strict));
    assert_eq!(baseline.entries.len(), 1);
    let entry = baseline.entries.get("test.php").unwrap();
    assert_eq!(entry.issues.len(), 2);
}

#[test]
fn test_strict_filter_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut baseline = StrictBaseline::new();
    let mut entry = StrictBaselineEntry::default();
    entry.issues.push(StrictBaselineIssue { code: "E001".to_string(), start_line: 0, end_line: 0 });
    baseline.entries.insert(Cow::Borrowed("test.php"), entry);

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E002", 10, 15));

    let filtered = baseline.filter_issues(issues, &read_db);

    assert_eq!(filtered.len(), 1);
    assert_eq!(filtered.iter().next().unwrap().code.as_ref().unwrap(), "E002");
}

#[test]
fn test_strict_compare_baseline_with_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut baseline = StrictBaseline::new();
    let mut entry = StrictBaselineEntry::default();
    entry.issues.push(StrictBaselineIssue { code: "E001".to_string(), start_line: 0, end_line: 0 });
    entry.issues.push(StrictBaselineIssue { code: "E003".to_string(), start_line: 2, end_line: 2 });
    baseline.entries.insert(Cow::Borrowed("test.php"), entry);

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E002", 10, 15));

    let result = baseline.compare_with_issues(&issues, &read_db);

    assert!(!result.is_up_to_date);
    assert_eq!(result.removed_issues.len(), 1);
    assert_eq!(result.new_issues.len(), 1);
    assert_eq!(result.files_with_changes_count, 1);
}

#[test]
fn test_loose_generate_baseline_from_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue_with_message(file_id, "E001", "error 1", 0, 5));
    issues.push(create_test_issue_with_message(file_id, "E001", "error 1", 10, 15));
    issues.push(create_test_issue_with_message(file_id, "E002", "error 2", 20, 25));

    let baseline = LooseBaseline::generate_from_issues(&issues, &read_db);

    assert_eq!(baseline.variant, BaselineVariant::Loose);
    assert_eq!(baseline.issues.len(), 2);

    let e001 = baseline.issues.iter().find(|i| i.code == "E001").unwrap();
    assert_eq!(e001.count, 2);

    let e002 = baseline.issues.iter().find(|i| i.code == "E002").unwrap();
    assert_eq!(e002.count, 1);
}

#[test]
fn test_loose_filter_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let baseline = LooseBaseline {
        variant: BaselineVariant::Loose,
        issues: vec![LooseBaselineIssue {
            file: "test.php".to_string(),
            code: "E001".to_string(),
            message: "test error".to_string(),
            count: 2,
        }],
    };

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E001", 10, 15));
    issues.push(create_test_issue(file_id, "E001", 20, 25));

    let filtered = baseline.filter_issues(issues, &read_db);

    assert_eq!(filtered.len(), 1);
}

#[test]
fn test_loose_filter_keeps_a_sharp_error_after_a_warning() {
    let file = File::ephemeral(Cow::Borrowed(b"Broken.sharp"), Cow::Borrowed(b"namespace Demo;\n"));
    let file_id = file.id;
    let config = mago_database::DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![])
        .into_static();
    let db = Database::single(file, config);
    let read_db = db.read_only();

    let baseline = LooseBaseline {
        variant: BaselineVariant::Loose,
        issues: vec![LooseBaselineIssue {
            file: "Broken.sharp".to_string(),
            code: "E001".to_string(),
            message: "test error".to_string(),
            count: 1,
        }],
    };

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));

    let codes: Vec<String> =
        baseline.filter_issues(issues, &read_db).into_iter().map(|issue| issue.code.unwrap()).collect();

    assert_eq!(codes, [mago_reporting::UNSUPPRESSIBLE_ERROR, "E001"]);
}

#[test]
fn test_loose_compare_baseline_with_issues() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let baseline = LooseBaseline {
        variant: BaselineVariant::Loose,
        issues: vec![
            LooseBaselineIssue {
                file: "test.php".to_string(),
                code: "E001".to_string(),
                message: "test error".to_string(),
                count: 2,
            },
            LooseBaselineIssue {
                file: "test.php".to_string(),
                code: "E003".to_string(),
                message: "test error".to_string(),
                count: 1,
            },
        ],
    };

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E002", 10, 15));

    let result = baseline.compare_with_issues(&issues, &read_db);

    assert!(!result.is_up_to_date);
    assert_eq!(result.new_issues.len(), 1);
    assert_eq!(result.removed_issues.len(), 2);
    assert_eq!(result.files_with_changes_count, 1);
}

#[test]
fn test_unified_baseline_generate_strict() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));

    let baseline = Baseline::generate_from_issues(&issues, &read_db, BaselineVariant::Strict);

    assert!(matches!(baseline, Baseline::Strict(_)));
    assert_eq!(baseline.variant(), BaselineVariant::Strict);
}

#[test]
fn test_unified_baseline_generate_loose() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));

    let baseline = Baseline::generate_from_issues(&issues, &read_db, BaselineVariant::Loose);

    assert!(matches!(baseline, Baseline::Loose(_)));
    assert_eq!(baseline.variant(), BaselineVariant::Loose);
}

#[test]
fn test_strict_prune_outdated_entries() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let mut baseline = StrictBaseline::new();
    let mut entry = StrictBaselineEntry::default();
    entry.issues.push(StrictBaselineIssue { code: "E001".to_string(), start_line: 0, end_line: 0 });
    entry.issues.push(StrictBaselineIssue { code: "E999".to_string(), start_line: 2, end_line: 2 });
    baseline.entries.insert(Cow::Borrowed("test.php"), entry);

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E500", 10, 15));

    let (pruned, removed) = baseline.prune_outdated_entries(&issues, &read_db);

    assert_eq!(removed, 1, "the stale `E999` entry should be removed");
    let Some(kept) = pruned.entries.get("test.php") else {
        panic!("the file entry should be kept");
    };
    assert_eq!(kept.issues.len(), 1, "the new `E500` issue must not be added");
    assert_eq!(kept.issues.first().map(|issue| issue.code.as_str()), Some("E001"));
}

#[test]
fn test_strict_prune_drops_emptied_file_entry() {
    let (db, _file_id) = create_test_database();
    let read_db = db.read_only();

    let mut baseline = StrictBaseline::new();
    let mut entry = StrictBaselineEntry::default();
    entry.issues.push(StrictBaselineIssue { code: "E999".to_string(), start_line: 2, end_line: 2 });
    baseline.entries.insert(Cow::Borrowed("test.php"), entry);

    let issues = IssueCollection::new();

    let (pruned, removed) = baseline.prune_outdated_entries(&issues, &read_db);

    assert_eq!(removed, 1);
    assert!(pruned.entries.is_empty(), "a file with no surviving entries should be dropped");
}

#[test]
fn test_loose_prune_outdated_entries() {
    let (db, file_id) = create_test_database();
    let read_db = db.read_only();

    let baseline = LooseBaseline {
        variant: BaselineVariant::Loose,
        issues: vec![
            LooseBaselineIssue {
                file: "test.php".to_string(),
                code: "E001".to_string(),
                message: "test error".to_string(),
                count: 3,
            },
            LooseBaselineIssue {
                file: "test.php".to_string(),
                code: "E999".to_string(),
                message: "test error".to_string(),
                count: 1,
            },
        ],
    };

    let mut issues = IssueCollection::new();
    issues.push(create_test_issue(file_id, "E001", 0, 5));
    issues.push(create_test_issue(file_id, "E500", 10, 15));

    let (pruned, removed) = baseline.prune_outdated_entries(&issues, &read_db);

    assert_eq!(removed, 3);
    assert_eq!(pruned.issues.len(), 1, "the new `E500` issue must not be added");
    assert_eq!(pruned.issues[0].code, "E001");
    assert_eq!(pruned.issues[0].count, 1, "the count must be capped at the current occurrences");
}
