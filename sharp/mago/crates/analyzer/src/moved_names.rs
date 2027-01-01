//! The standard library's names that moved into another namespace. A `.sharp` file that writes an old one is refused,
//! naming the new one, and `sharp format` writes it.

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_text_edit::TextEdit;

use crate::code::IssueCode;
use crate::context::Context;

/// Each namespace a name left, with the names that now stand in `Sharp.CommandLine`.
const MOVED: [(&str, &[&str]); 2] = [
    ("Sharp\\IO", &["Console", "SystemConsole"]),
    (
        "Sharp\\System",
        &[
            "Argument",
            "ChildProcess",
            "Commands",
            "ExitCode",
            "PosixSignal",
            "Process",
            "ProcessResult",
            "Stdio",
            "SystemProcess",
        ],
    ),
];

/// Reports each place in a `.sharp` file outside the standard library that writes a moved name in full, in an `import`
/// line or in the code.
pub(crate) fn check_moved_names(context: &mut Context<'_, '_>) {
    if context.source_file.is_standard_library {
        return;
    }
    let source = context.source_file.sharp_source();
    let mut names: Vec<(u32, u32, &[u8], bool)> = context.resolved_names.iter().collect();
    names.sort_unstable_by_key(|(start, _, _, _)| *start);
    for (start, end, name, _) in names {
        let full = String::from_utf8_lossy(mago_bytes::trim_start_byte(name, b'\\'));
        let Some((namespace, short)) = full.rsplit_once('\\') else {
            continue;
        };
        if !MOVED.iter().any(|(left, moved)| *left == namespace && moved.contains(&short)) {
            continue;
        }
        let old = format!("{}.{short}", namespace.replace('\\', "."));
        if source.get(start as usize..end as usize) != Some(old.as_bytes()) {
            continue;
        }
        let new = format!("Sharp.CommandLine.{short}");
        let span = Span::new(context.source_file.id, start.into(), end.into());
        let issue = Issue::error(format!("`{old}` is now `{new}`."))
            .with_annotation(Annotation::primary(span).with_message("Named here."))
            .with_help("Run `sharp format`, which writes the new name.")
            .with_file_edits(context.source_file.id, vec![TextEdit::replace(span, new.as_str())]);

        context.collector.report_with_code(IssueCode::MovedLibraryName, issue);
    }
}
