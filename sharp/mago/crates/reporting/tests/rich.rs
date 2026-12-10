use std::borrow::Cow;
use std::path::PathBuf;

use mago_database::file::File;
use mago_database::file::FileType;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;
use mago_reporting::color::ColorChoice;
use mago_span::Span;

use crate::reporter::report_text;

#[test]
fn editor_url_uses_the_logical_name_for_the_relative_file_placeholder() {
    let file = File::new(
        Cow::Borrowed(b"src/Foo.php"),
        FileType::Host,
        Some(PathBuf::from("/workspace/src/Foo.php")),
        Cow::Borrowed(b"<?php\n"),
    );
    let file_id = file.id;
    let issue =
        Issue::error("message").with_annotation(Annotation::primary(Span::new(file_id, 0u32.into(), 1u32.into())));

    let output = report_text(
        ReportingFormat::Rich,
        file,
        ColorChoice::Always,
        Some("editor://%rel_file%:%line%:%column%"),
        IssueCollection::from([issue]),
    );

    assert!(output.contains("\x1b]8;;editor://src/Foo.php:1:1\x1b\\src/Foo.php\x1b]8;;\x1b\\"), "{output}");
}
