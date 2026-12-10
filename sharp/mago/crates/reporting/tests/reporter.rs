use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;
use mago_reporting::color::ColorChoice;
use mago_reporting::output::ReportingTarget;

use std::borrow::Cow;

use mago_database::Database;
use mago_database::DatabaseConfiguration;
use mago_database::file::File;
use mago_span::Span;

use mago_reporting::Annotation;
use mago_reporting::Issue;

use mago_reporting::reporter::*;

pub(crate) fn reporter_with(
    format: ReportingFormat,
    file: File,
    color_choice: ColorChoice,
    editor_url: Option<&str>,
) -> Reporter {
    let configuration =
        DatabaseConfiguration::new(std::path::Path::new("/"), vec![], vec![], vec![], vec![]).into_static();
    let database = Database::single(file, configuration).read_only();

    Reporter::new(
        database,
        ReporterConfig {
            target: ReportingTarget::Stdout,
            format,
            color_choice,
            filter_fixable: false,
            sort: false,
            minimum_report_level: None,
            editor_url: editor_url.map(str::to_owned),
            tool_version: "1.2.3",
        },
    )
}

pub(crate) fn report_text(
    format: ReportingFormat,
    file: File,
    color_choice: ColorChoice,
    editor_url: Option<&str>,
    issues: IssueCollection,
) -> String {
    let reporter = reporter_with(format, file, color_choice, editor_url);
    let mut buffer = Vec::new();

    let Ok(_) = reporter.report_to(issues, None, &mut buffer) else {
        panic!("reporting should succeed");
    };

    String::from_utf8_lossy(&buffer).into_owned()
}

fn reporter_for_file(format: ReportingFormat, file: File) -> Reporter {
    reporter_with(format, file, ColorChoice::Never, None)
}

fn reporter_for(format: ReportingFormat) -> Reporter {
    reporter_for_file(format, File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(b"<?php\n")))
}

fn report_hostile_values(format: ReportingFormat) -> Vec<u8> {
    let file = File::ephemeral(Cow::Borrowed(b"src/<evil>\r\nname.php"), Cow::Borrowed(b"<?php\n"));
    let file_id = file.id;
    let reporter = reporter_for_file(format, file);
    let issue = Issue::error("message\0\u{1}\r\n</error>")
        .with_code("code\r\nvalue")
        .with_annotation(Annotation::primary(Span::new(file_id, 0u32.into(), 1u32.into())));
    let mut buffer = Vec::new();

    let Ok(_) = reporter.report_to(IssueCollection::from([issue]), None, &mut buffer) else {
        panic!("reporting hostile values should succeed");
    };

    buffer
}

fn report_invalid_utf8_source(format: ReportingFormat) -> Vec<u8> {
    let source = b"<?php\nclass \xa9 {}\n";
    let file = File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(source));
    let file_id = file.id;
    let reporter = reporter_for_file(format, file);
    let Some(invalid_offset) = source.iter().position(|byte| *byte == 0xa9) else {
        panic!("test source should contain invalid UTF-8");
    };
    let invalid_offset = invalid_offset as u32;
    let issue = Issue::error("invalid class name").with_annotation(Annotation::primary(Span::new(
        file_id,
        invalid_offset.into(),
        (invalid_offset + 1).into(),
    )));
    let mut buffer = Vec::new();

    let Ok(_) = reporter.report_to(IssueCollection::from([issue]), None, &mut buffer) else {
        panic!("reporting invalid UTF-8 source should succeed");
    };

    buffer
}

fn report_empty(format: ReportingFormat) -> Vec<u8> {
    let reporter = reporter_for(format);
    let mut buffer = Vec::new();

    let Ok(status) = reporter.report_to(IssueCollection::new(), None, &mut buffer) else {
        panic!("reporting an empty collection should succeed");
    };

    assert_eq!(status.total_reported_issues, 0, "an empty collection reports no issue");

    buffer
}

#[test]
fn human_formats_write_nothing_when_empty() {
    assert_eq!(report_empty(ReportingFormat::Rich), b"");
    assert_eq!(report_empty(ReportingFormat::Medium), b"");
    assert_eq!(report_empty(ReportingFormat::Short), b"");
}

#[test]
fn source_rendering_handles_invalid_utf8() {
    for format in [ReportingFormat::Rich, ReportingFormat::Medium, ReportingFormat::Short, ReportingFormat::Ariadne] {
        let Ok(output) = String::from_utf8(report_invalid_utf8_source(format)) else {
            panic!("human-readable report should be UTF-8");
        };

        assert!(output.contains("invalid class name"));
    }
}

#[test]
fn checkstyle_writes_document_when_empty() {
    let output = String::from_utf8_lossy(&report_empty(ReportingFormat::Checkstyle)).into_owned();

    assert!(output.contains("<?xml"));
    assert!(output.contains("<checkstyle>"));
    assert!(output.contains("</checkstyle>"));
}

#[test]
fn checkstyle_escapes_hostile_values_as_valid_xml_text() {
    let Ok(output) = String::from_utf8(report_hostile_values(ReportingFormat::Checkstyle)) else {
        panic!("Checkstyle output should be UTF-8");
    };

    assert!(!output.contains('\0'));
    assert!(!output.contains('\u{1}'));
    assert!(output.contains("name=\"src/&lt;evil&gt;&#13;&#10;name.php\""));
    assert!(output.contains("message=\"message&#13;&#10;&lt;/error&gt;\""));
}

#[test]
fn emacs_escapes_hostile_values_to_one_record() {
    let Ok(output) = String::from_utf8(report_hostile_values(ReportingFormat::Emacs)) else {
        panic!("Emacs output should be UTF-8");
    };

    assert_eq!(output.bytes().filter(|byte| *byte == b'\n').count(), 1);
    assert!(!output.contains('\r'));
    assert!(output.contains(r"src/<evil>\r\nname.php"));
    assert!(output.contains(r"code\r\nvalue"));
    assert!(output.contains("message\0\u{1}\\r\\n</error>"));
}

#[cfg(feature = "serde")]
#[test]
fn sarif_writes_document_when_empty() {
    let output = report_empty(ReportingFormat::Sarif);

    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("empty SARIF report should be valid JSON");
    };

    assert_eq!(value["version"], "2.1.0");
    assert!(value["runs"][0]["results"].as_array().is_some_and(Vec::is_empty));
}

#[cfg(feature = "serde")]
#[test]
fn sarif_names_the_version_of_the_tool_that_reports() {
    let output = report_empty(ReportingFormat::Sarif);

    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("empty SARIF report should be valid JSON");
    };

    assert_eq!(value["runs"][0]["tool"]["driver"]["version"], "1.2.3");
}

#[cfg(feature = "serde")]
#[test]
fn sarif_serializes_hostile_values_as_json_data() {
    let output = report_hostile_values(ReportingFormat::Sarif);
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("SARIF output should be valid JSON");
    };

    assert_eq!(value["runs"][0]["results"][0]["message"]["text"], "message\0\u{1}\r\n</error>");
}

#[cfg(feature = "serde")]
#[test]
fn json_writes_document_when_empty() {
    let output = report_empty(ReportingFormat::Json);

    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("empty JSON report should be valid JSON");
    };

    assert!(value["issues"].as_array().is_some_and(Vec::is_empty));
}

#[cfg(feature = "serde")]
#[test]
fn json_serializes_hostile_values_as_data() {
    let output = report_hostile_values(ReportingFormat::Json);
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("JSON report should be valid JSON");
    };

    assert_eq!(value["issues"][0]["message"], "message\0\u{1}\r\n</error>");
}

#[cfg(feature = "serde")]
#[test]
fn gitlab_writes_empty_list_when_empty() {
    assert_eq!(report_empty(ReportingFormat::Gitlab), b"[]");
}

#[cfg(feature = "serde")]
#[test]
fn gitlab_serializes_hostile_values_as_json_data() {
    let output = report_hostile_values(ReportingFormat::Gitlab);
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&output) else {
        panic!("GitLab report should be valid JSON");
    };

    assert_eq!(value[0]["description"], "message\0\u{1}\r\n</error>");
}
