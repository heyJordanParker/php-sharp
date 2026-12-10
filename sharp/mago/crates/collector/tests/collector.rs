use std::borrow::Cow;

use mago_allocator::prelude::LocalArena;
use mago_database::file::File;
use mago_reporting::Issue;

use mago_collector::Collector;

/// An issue reported with no code is reported as the internal error of its missing code, in every build, so a
/// debug build and a release build report the same issues.
#[test]
fn an_issue_with_no_code_is_reported_as_missing_its_code() {
    let arena = LocalArena::new();
    let file = File::ephemeral(Cow::Borrowed(b"src/Order.php"), Cow::Borrowed(b"<?php\n"));
    let mut collector = Collector::new(&arena, &file);

    let added = collector.report(Issue::error("An order has no total."));

    let issues = collector.finish();
    let reported: Vec<(Option<&str>, &str)> =
        issues.iter().map(|issue| (issue.code.as_deref(), issue.message.as_str())).collect();
    assert!(!added);
    assert_eq!(reported, [(Some("missing-code"), "Internal: Diagnostic is missing a code.")]);
}
