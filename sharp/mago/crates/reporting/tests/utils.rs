use std::borrow::Cow;

use mago_database::file::File;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;
use mago_reporting::color::ColorChoice;
use mago_reporting::osc8_file_hyperlink;
use mago_span::Span;

use crate::reporter::report_text;

fn checkstyle_message(message: &str) -> String {
    let file = File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(b"<?php\n"));
    let file_id = file.id;
    let issue =
        Issue::error(message).with_annotation(Annotation::primary(Span::new(file_id, 0u32.into(), 1u32.into())));

    report_text(ReportingFormat::Checkstyle, file, ColorChoice::Never, None, IssueCollection::from([issue]))
}

fn linked_file(absolute_path: &str) -> String {
    osc8_file_hyperlink("editor://%file%", absolute_path, "src/Foo.php", 1, 1, "src/Foo.php")
}

#[test]
fn preserves_byte_offsets_when_replacing_invalid_utf8() {
    let source = b"<?php\n// valid \xc2\xa9 invalid \xa9 truncated \xf0\x9f\nnext\n";
    let file = File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(source));
    let file_id = file.id;
    let invalid = source.iter().rposition(|byte| *byte == 0xa9).unwrap_or(0);
    let issue = Issue::error("invalid byte").with_annotation(Annotation::primary(Span::new(
        file_id,
        (invalid as u32).into(),
        (invalid as u32 + 1).into(),
    )));

    let output = report_text(ReportingFormat::Rich, file, ColorChoice::Never, None, IssueCollection::from([issue]));

    assert!(output.contains("// valid \u{a9} invalid ? truncated ??"), "{output}");
}

#[test]
fn xml_encoding_escapes_markup_and_line_boundaries() {
    assert!(checkstyle_message("<&>\"'\r\n").contains("message=\"&lt;&amp;&gt;&quot;&apos;&#13;&#10;\""));
}

#[test]
fn xml_encoding_removes_characters_forbidden_by_xml_1_0() {
    assert!(checkstyle_message("a\0\u{1}\u{B}\u{C}\u{1F}\u{FFFE}\u{FFFF}b\t").contains("message=\"ab\t\""));
}

#[test]
fn strips_verbatim_drive_prefix() {
    assert!(linked_file(r"\\?\C:\Users\foo\bar.php").contains(r"editor://C:\Users\foo\bar.php"));
}

#[test]
fn strips_verbatim_unc_prefix() {
    assert!(linked_file(r"\\?\UNC\server\share\file.php").contains(r"editor://\\server\share\file.php"));
}

#[test]
fn leaves_plain_windows_paths_unchanged() {
    assert!(linked_file(r"C:\Users\foo\bar.php").contains(r"editor://C:\Users\foo\bar.php"));
}

#[test]
fn leaves_unix_paths_unchanged() {
    assert!(linked_file("/home/foo/bar.php").contains("editor:///home/foo/bar.php"));
}

#[test]
fn leaves_unc_without_verbatim_unchanged() {
    assert!(linked_file(r"\\server\share\file.php").contains(r"editor://\\server\share\file.php"));
}

#[test]
fn editor_url_replaces_absolute_and_relative_file_placeholders() {
    assert_eq!(
        osc8_file_hyperlink(
            "editor://%file%?relative=%rel_file%&line=%line%&column=%column%",
            "/workspace/src/Foo.php",
            "src/Foo.php",
            12,
            34,
            "src/Foo.php",
        ),
        "\x1b]8;;editor:///workspace/src/Foo.php?relative=src/Foo.php&line=12&column=34\x1b\\src/Foo.php\x1b]8;;\x1b\\",
    );
}

#[test]
fn editor_url_does_not_expand_placeholders_inside_file_paths() {
    assert_eq!(
        osc8_file_hyperlink(
            "editor://%file%?relative=%rel_file%",
            "/workspace/%line%/Foo.php",
            "src/%column%/Foo.php",
            12,
            34,
            "src/Foo.php",
        ),
        "\x1b]8;;editor:///workspace/%line%/Foo.php?relative=src/%column%/Foo.php\x1b\\src/Foo.php\x1b]8;;\x1b\\",
    );
}
