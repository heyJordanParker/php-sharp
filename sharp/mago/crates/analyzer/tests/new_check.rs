//! The new check of `mago-tables`, run over the files of each test of today's checker.
//!
//! With `MAGO_NEW_CHECK` naming a file, each test writes there the lines and codes on which the two differ.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;

use mago_allocator::LocalArena;
use mago_codex::metadata::CodebaseMetadata;
use mago_codex::reference::SymbolReferences;
use mago_database::file::File;
use mago_database::file::FileId;
use mago_reporting::Issue;
use mago_tables::Tables;
use mago_tables::check::load::Plain;

/// A test's project holds no plain PHP beside the files it names.
struct Alone;

impl Plain for Alone {
    fn class(&self, _full: &[u8]) -> Option<File> {
        None
    }

    fn functions(&self) -> Vec<File> {
        Vec::new()
    }

    fn holders(&self, _namespace: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }

    fn project_files(&self) -> Vec<File> {
        Vec::new()
    }
}

/// What a build adds to `issues` once it has analyzed every file: the too-wide and the unused-class errors, as its
/// analysis service runs them.
pub fn with_use_rules(
    mut issues: Vec<Issue>,
    codebase: &CodebaseMetadata,
    references: &SymbolReferences,
    test_files: &[FileId],
) -> Vec<Issue> {
    issues.extend(mago_analyzer::too_wide_members(codebase, references.into(), test_files).issues(codebase));
    issues.extend(mago_analyzer::unused_classes(codebase, references.into(), test_files).issues(codebase));

    issues
}

/// Writes how the new check differs from `issues`, today's, on the first file of `files`.
pub fn compare(files: &[&File], issues: &[Issue]) {
    let Some(into) = std::env::var_os("MAGO_NEW_CHECK") else {
        return;
    };
    let test = std::thread::current().name().unwrap_or_default().to_owned();
    let file = files[0];
    let today: BTreeSet<(u32, String)> = issues
        .iter()
        .filter_map(|issue| {
            let span = issue.primary_span()?;

            (span.file_id == file.id)
                .then(|| (file.line_number(span.start.offset) + 1, issue.code.clone().unwrap_or_default()))
        })
        .collect();

    let mut lines = String::new();
    match catch_unwind(AssertUnwindSafe(|| new(files))) {
        Ok((new, walked)) => {
            if walked > 0 {
                let _ = writeln!(lines, "walked\t{walked}\t{test}\t0");
            }
            for (line, code) in today.difference(&new) {
                let _ = writeln!(lines, "missed\t{code}\t{test}\t{line}");
            }
            for (line, code) in new.difference(&today) {
                let _ = writeln!(lines, "extra\t{code}\t{test}\t{line}");
            }
        }
        Err(_) => {
            let _ = writeln!(lines, "panic\t-\t{test}\t0");
        }
    }

    // One write a test, so tests on other threads do not cut its lines.
    std::io::Write::write_all(&mut OpenOptions::new().create(true).append(true).open(into).unwrap(), lines.as_bytes())
        .unwrap();
}

/// The lines and codes the new check reports in the first file of `files`, and how many bodies the rules walked.
fn new(files: &[&File]) -> (BTreeSet<(u32, String)>, usize) {
    let mut tables = Tables::default();
    let mut arena = LocalArena::new();
    for file in files {
        tables.read(&arena, file);
        arena.reset();
    }

    let report = mago_tables::check::check(&mut tables, &Alone, &mut |_, _, _| {});

    // Read once more, alone, for where its rows stand.
    let file = files[0];
    let mut one = Tables::default();
    one.read(&arena, file);

    let found = report
        .found
        .iter()
        .filter(|found| found.file == 0)
        .map(|found| {
            let (start, end) = one.offsets[found.row as usize];
            let at = if found.closing { end.saturating_sub(1) } else { start };
            let line = file.sharp_source()[..at as usize].split(|&byte| byte == b'\n').count();

            (line as u32, found.code.to_owned())
        })
        .collect();

    (found, report.walked)
}
