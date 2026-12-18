//! The analysis SDK is the standard library's `Sharp.Analysis`, and its plain PHP names under `Mago\\Sdk` are gone. An
//! extension file, `.php` or `.sharp`, that still writes one is refused, naming the new name, and `sharp format` writes
//! the new name in its place.

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::Span;
use mago_text_edit::TextEdit;

use crate::code::IssueCode;
use crate::context::Context;

/// The namespace the SDK's plain PHP names were under.
const OLD_NAMESPACE: &str = "Mago\\Sdk\\";

/// The name `old`, a class-like under `Mago\\Sdk`, has now, or `None` when it has none, as the deleted
/// `SdkException` and the host's own `Internal` classes do.
pub(crate) fn renamed(old: &str) -> Option<String> {
    let rest = old.strip_prefix(OLD_NAMESPACE)?;
    let renamed = match rest {
        "Exception\\InvalidArgumentException" => return Some("Sharp\\ArgumentException".to_owned()),
        "Exception\\ProtocolException" => return Some("Sharp\\Analysis\\ProtocolViolationException".to_owned()),
        "Analyzer\\Type" => "Type".to_owned(),
        _ if rest.starts_with("Exception\\") || rest.starts_with("Internal\\") => return None,
        _ => match rest.strip_prefix("Analyzer\\Type\\") {
            Some(kind) => format!("Types\\{kind}"),
            None => rest.to_owned(),
        },
    };

    Some(format!("Sharp\\Analysis\\{renamed}"))
}

/// Reports each name in the file that resolves under `Mago\\Sdk`, with the edit that writes its new name where the file
/// writes the old namespace: in an import, a `use` line or a fully qualified name. A short name an import brings in
/// changes with its import.
pub(crate) fn check_sdk_names(context: &mut Context<'_, '_>) {
    let sharp = context.dialect.is_sharp();
    let source = context.source_file.sharp_source();
    let mut names: Vec<(u32, u32, &[u8], bool)> = context.resolved_names.iter().collect();
    names.sort_unstable_by_key(|(start, _, _, _)| *start);
    for (start, end, name, _) in names {
        let name = String::from_utf8_lossy(mago_bytes::trim_start_byte(name, b'\\')).into_owned();
        if !name.starts_with(OLD_NAMESPACE) {
            continue;
        }
        let written = String::from_utf8_lossy(source.get(start as usize..end as usize).unwrap_or_default()).into_owned();
        let qualified = written.trim_start_matches(['\\', '.']);
        let separator = if sharp { "." } else { "\\" };
        let old = if sharp { name.replace('\\', ".") } else { name.clone() };
        if !qualified.starts_with(&format!("Mago{separator}Sdk{separator}")) {
            continue;
        }
        let span = Span::new(context.source_file.id, start.into(), end.into());
        let mut issue = Issue::error(format!("`{old}` is gone: the analysis SDK is `Sharp.Analysis` now."))
            .with_annotation(Annotation::primary(span).with_message("Named here."));
        match renamed(&name) {
            Some(new) => {
                let new = if sharp { new.replace('\\', ".") } else { new };
                let leading = &written[..written.len() - qualified.len()];
                issue = issue
                    .with_help(format!("Write `{new}`."))
                    .with_file_edits(context.source_file.id, vec![TextEdit::replace(span, format!("{leading}{new}"))]);
            }
            None => issue = issue.with_help("Delete it: the SDK has no public type in its place."),
        }

        context.collector.report_with_code(IssueCode::RenamedSdkName, issue);
    }
}
