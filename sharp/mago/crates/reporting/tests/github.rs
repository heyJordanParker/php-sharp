use std::borrow::Cow;

use mago_database::file::File;
use mago_span::Span;

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;
use mago_reporting::color::ColorChoice;

use crate::reporter::report_text;

fn github_commands(file: File, issues: IssueCollection) -> String {
    report_text(ReportingFormat::Github, file, ColorChoice::Never, None, issues)
}

fn empty_file() -> File {
    File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(b"<?php\n"))
}

#[test]
fn escapes_workflow_command_data() {
    let plain = github_commands(empty_file(), IssueCollection::from([Issue::error("plain")]));
    let escaped = github_commands(empty_file(), IssueCollection::from([Issue::error("100%\r\nnext")]));

    assert_eq!(plain, "::error::plain\n");
    assert_eq!(escaped, "::error::100%25%0D%0Anext\n");
}

#[test]
fn escapes_workflow_command_properties() {
    let plain = github_commands(empty_file(), IssueCollection::from([Issue::error("message").with_code("plain")]));
    let escaped =
        github_commands(empty_file(), IssueCollection::from([Issue::error("message").with_code("a:b,c%\r\nnext")]));

    assert_eq!(plain, "::error title=plain::message\n");
    assert_eq!(escaped, "::error title=a%3Ab%2Cc%25%0D%0Anext::message\n");
}

#[test]
fn hostile_values_cannot_create_additional_workflow_commands() {
    let file = File::ephemeral(Cow::Borrowed(b"src/%\r\n::notice::injected,evil.php"), Cow::Borrowed(b"<?php\n"));
    let file_id = file.id;
    let issue = Issue::error("message%0A\r\n::warning::injected").with_code("analysis:%\r\n,code").with_annotation(
        Annotation::primary(Span::new(file_id, 0u32.into(), 1u32.into()))
            .with_message("annotation\r\n::error::injected"),
    );

    let output = github_commands(file, IssueCollection::from([issue]));

    assert_eq!(output.bytes().filter(|byte| *byte == b'\n').count(), 1);
    assert!(!output.contains('\r'));
    assert!(output.contains("file=src/%25%0D%0A%3A%3Anotice%3A%3Ainjected%2Cevil.php"));
    assert!(output.contains("title=analysis%3A%25%0D%0A%2Ccode"));
    assert!(output.contains("message%250A%0D%0A::warning::injected"));
    assert!(output.contains("%0A>annotation%0D%0A::error::injected"));
}

#[test]
fn omits_property_separator_when_no_properties_exist() {
    let output = github_commands(empty_file(), IssueCollection::from([Issue::error("message")]));

    assert_eq!(output, "::error::message\n");
}
