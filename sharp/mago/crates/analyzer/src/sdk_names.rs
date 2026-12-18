//! The analysis SDK is the standard library's `Sharp.Analysis`, and its plain PHP names under `Mago\\Sdk` are gone. An
//! extension file, `.php` or `.sharp`, that still writes one is refused, naming the new name, and `sharp format` writes
//! the new name in its place.

use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::MethodBody;
use mago_text_edit::TextEdit;
use mago_word::Word;
use mago_word::word;

use mago_codex::metadata::class_like::ClassLikeMetadata;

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

/// Reports a call of `method`, a `getX` method the analysis SDK's class `class` no longer has, when the class has `x`:
/// a property, read with no call, when the old method took no argument, or a method. The edit writes the new member in
/// place of the old one. Gives whether it reported.
pub(crate) fn report_renamed_getter(context: &mut Context<'_, '_>, class: Word, method: Word, selector: Span) -> bool {
    let name = class.as_str_lossy();
    let old = method.as_str_lossy();
    let Some(rest) = old.strip_prefix("get") else {
        return false;
    };
    if !name.get(..15).is_some_and(|prefix| prefix.eq_ignore_ascii_case("Sharp\\Analysis\\")) || rest.is_empty() {
        return false;
    }
    let mut renamed = rest.to_owned();
    renamed[..1].make_ascii_lowercase();
    let source = context.source_file.sharp_source();
    let after = source.get(selector.end.offset as usize..).unwrap_or_default();
    let called_bare = after.starts_with(b"()");
    let is_property = context.codebase.property_exists(class, word(&format!("${renamed}")));
    if !is_property && !context.codebase.method_exists(class, word(&renamed)) {
        return false;
    }
    let mut edits = vec![TextEdit::replace(selector, renamed.clone())];
    let new = if is_property && called_bare {
        edits.push(TextEdit::delete(selector.end.offset..selector.end.offset + 2));
        renamed.clone()
    } else {
        format!("{renamed}(…)")
    };
    if is_property && !called_bare {
        return false;
    }

    context.collector.report_with_code(
        IssueCode::RenamedSdkName,
        Issue::error(format!("`{old}()` is gone: the analysis SDK names it `{new}` now."))
            .with_annotation(Annotation::primary(selector).with_message("Named here."))
            .with_help(format!("Write `{new}`."))
            .with_file_edits(context.source_file.id, edits),
    );

    true
}

/// Reports `case`, a case the analysis SDK's enum `metadata` no longer has, when the enum has its new name: the old
/// trailing underscore dropped, a class-like kind's `Declaration` name, `ClassLikeStringKind`'s `ClassString`, or the
/// PascalCase of an upper-case name. The edit writes the new name in place of the old one. Gives whether it reported.
pub(crate) fn report_renamed_case(
    context: &mut Context<'_, '_>,
    metadata: &ClassLikeMetadata,
    case: Word,
    span: Span,
) -> bool {
    let enumeration = metadata.original_name.as_str_lossy();
    if !metadata.kind.is_enum()
        || !enumeration.get(..15).is_some_and(|prefix| prefix.eq_ignore_ascii_case("Sharp\\Analysis\\"))
    {
        return false;
    }
    let old = case.as_str_lossy();
    let bare = old.trim_end_matches('_');
    let pascal: String = bare
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let lower = part.to_ascii_lowercase();
            let mut letters = lower.chars();
            letters.next().map_or_else(String::new, |first| first.to_ascii_uppercase().to_string() + letters.as_str())
        })
        .collect();
    let candidates = [format!("{bare}Declaration"), format!("{bare}String"), bare.to_owned(), pascal];
    let Some(new) = candidates.into_iter().find(|candidate| {
        candidate.as_str() != old.as_ref() && metadata.enum_cases.contains_key(&word(candidate))
    }) else {
        return false;
    };

    context.collector.report_with_code(
        IssueCode::RenamedSdkName,
        Issue::error(format!("The case `{old}` is gone: the analysis SDK names it `{new}` now."))
            .with_annotation(Annotation::primary(span).with_message("Named here."))
            .with_help(format!("Write `{new}`."))
            .with_file_edits(context.source_file.id, vec![TextEdit::replace(span, new.clone())]),
    );

    true
}

/// Reports the method `getX` among `members` that gave the property `property` the analysis SDK's type `parent` states
/// now, as `getDefinition()` gave `Rule`'s `definition`. The edit makes the method the property's `get`, keeping its
/// body. Gives whether it reported.
pub(crate) fn report_implemented_getter(
    context: &mut Context<'_, '_>,
    parent: &ClassLikeMetadata,
    members: &[ClassLikeMember<'_>],
    property: Word,
) -> bool {
    let parent_name = parent.original_name.as_str_lossy();
    if !parent_name.get(..15).is_some_and(|prefix| prefix.eq_ignore_ascii_case("Sharp\\Analysis\\")) {
        return false;
    }
    let bare = property.as_str_lossy();
    let bare = bare.trim_start_matches('$');
    let mut capitalized = bare.to_owned();
    capitalized[..1].make_ascii_uppercase();
    let old = format!("get{capitalized}");
    let Some(method) = members.iter().find_map(|member| match member {
        ClassLikeMember::Method(method) if method.name.value == old.as_bytes() => Some(method),
        _ => None,
    }) else {
        return false;
    };
    let source = context.source_file.sharp_source();
    let text = |span: Span| {
        String::from_utf8_lossy(source.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default())
            .into_owned()
    };
    let block = matches!(method.body, MethodBody::Concrete(_));
    let mut edits = Vec::new();
    if context.dialect.is_sharp() {
        let head = Span::between(method.name.span, method.parameter_list.span());
        edits.push(TextEdit::replace(head, if block { format!("{bare} {{ get") } else { bare.to_owned() }));
    } else {
        let (Some(function), Some(returned)) = (&method.function, &method.return_type_hint) else {
            return false;
        };
        let head = Span::between(function.span, returned.span());
        edits.push(TextEdit::replace(head, format!("{} ${bare} {{ get", text(returned.hint.span()))));
    }
    if block || !context.dialect.is_sharp() {
        edits.push(TextEdit::insert(method.body.span().end.offset, " }"));
    }

    context.collector.report_with_code(
        IssueCode::RenamedSdkName,
        Issue::error(format!("`{old}()` is gone: `{parent_name}` states the property `{bare}` now."))
            .with_annotation(Annotation::primary(method.name.span).with_message("Declared here."))
            .with_help(format!("Give the property `{bare}` with this method's body as its `get`."))
            .with_file_edits(context.source_file.id, edits),
    );

    true
}
