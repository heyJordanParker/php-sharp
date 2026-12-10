use std::borrow::Cow;

use mago_database::file::File;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::ReportingFormat;
use mago_reporting::color::ColorChoice;

use crate::reporter::report_text;

fn emacs_record(message: &str) -> String {
    let file = File::ephemeral(Cow::Borrowed(b"test.php"), Cow::Borrowed(b"<?php\n"));

    report_text(ReportingFormat::Emacs, file, ColorChoice::Never, None, IssueCollection::from([Issue::error(message)]))
}

#[test]
fn escapes_physical_line_boundaries() {
    assert_eq!(emacs_record("plain"), "<unknown>:0:0:error - other: plain\n");
    assert_eq!(emacs_record("first\r\nsecond"), "<unknown>:0:0:error - other: first\\r\\nsecond\n");
}
