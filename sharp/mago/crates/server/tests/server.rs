#![allow(clippy::expect_used)]

use mago_database::Database;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_reporting::Issue;
use mago_server::settings::Settings;
use std::sync::Arc;

use std::borrow::Cow;
use std::path::Path;

use mago_analyzer::plugin::PluginRegistry;
use mago_analyzer::settings::Settings as AnalyzerSettings;
use mago_database::DatabaseConfiguration;
use mago_database::file::FileType;
use mago_reporting::Annotation;
use mago_syntax::settings::ParserSettings;

use mago_server::server::*;

fn host(name: &'static str, contents: &'static str) -> File {
    File::new(
        Cow::Borrowed(name.as_bytes()),
        FileType::Host,
        Some(Path::new("/scope").join(name)),
        Cow::Borrowed(contents.as_bytes()),
    )
}

/// A server over two host files, `src/a.php` and `src/b.php`, that each report an issue.
fn two_file_server() -> (Server, FileId, FileId) {
    let mut database = Database::new(DatabaseConfiguration::new(Path::new("/scope"), vec![], vec![], vec![], vec![]));
    let a = database.add(host("src/a.php", "<?php\nfunction a(): int { return 'a'; }\n"));
    let b = database.add(host("src/b.php", "<?php\nfunction b(): int { return 'b'; }\n"));
    let settings = Settings {
        parser: ParserSettings::default(),
        analyzer: AnalyzerSettings::default(),
        plugin_registry: Arc::new(PluginRegistry::with_library_providers()),
        use_progress_bars: false,
        autoloader: None,
    };

    (Server::new(database, Default::default, settings), a, b)
}

#[test]
fn a_scoped_server_reports_the_issues_whose_primary_annotation_lies_in_its_scope() {
    let (mut server, _, b) = two_file_server();
    let all = server.analyze().expect("analysis").issues;

    let scoped = two_file_server()
        .0
        .scoped_to(|file| file.name.as_ref() == b"src/b.php")
        .analyze()
        .expect("scoped analysis")
        .issues;

    let primary_file = |issue: &Issue| {
        issue
            .annotations
            .iter()
            .find(|annotation| annotation.kind.is_primary())
            .map(|annotation| annotation.span.file_id)
    };
    assert!(all.iter().any(|issue| primary_file(issue).is_some_and(|file| file != b)), "{all:#?}");
    assert!(!scoped.is_empty());
    assert_eq!(
        scoped.iter().collect::<Vec<_>>(),
        all.iter().filter(|issue| primary_file(issue) == Some(b)).collect::<Vec<_>>()
    );
}

#[test]
fn an_issue_is_reported_in_its_primary_file_else_its_first_annotated_file() {
    let (mut server, a, b) = two_file_server();
    let issues = server.analyze().expect("analysis").issues;
    let span_in = |file_id: FileId| {
        issues
            .iter()
            .flat_map(|issue| &issue.annotations)
            .find(|annotation| annotation.span.file_id == file_id)
            .expect("an issue in the file")
            .span
    };

    let primary =
        Issue::error("x").with_annotations([Annotation::secondary(span_in(a)), Annotation::primary(span_in(b))]);
    let secondary_only =
        Issue::error("x").with_annotations([Annotation::secondary(span_in(a)), Annotation::secondary(span_in(b))]);

    assert_eq!(reported_file(&primary), Some(b));
    assert_eq!(reported_file(&secondary_only), Some(a));
    assert_eq!(reported_file(&Issue::error("x")), None);
}

#[test]
fn a_fork_reports_an_edit_of_its_own_as_a_fresh_server_does_and_leaves_the_first_as_it_was() {
    let (mut server, _, b) = two_file_server();
    let before = server.analyze().expect("analysis").issues;
    let edited = b"<?php\nfunction b(): int { return 1; }\n";

    let mut fork = server.fork();
    fork.database_mut().update(b, Cow::Borrowed(edited));
    let issues = fork.analyze_changed().expect("analysis of the edit").issues;

    assert!(issues.iter().all(|issue| reported_file(issue) != Some(b)), "{issues:#?}");
    assert_eq!(issues.len(), before.iter().filter(|issue| reported_file(issue) != Some(b)).count());
    assert_eq!(server.analyze_changed().expect("an analysis with no edit").issues.len(), before.len());
}
