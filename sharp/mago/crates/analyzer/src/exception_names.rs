//! Spec section 23: PHP# throws its own exception types, so a `.sharp` file outside the standard library that names one
//! of the host's exception classes is refused, naming the PHP# type to write in its place, and names any other standard
//! root class but the four a bare name names through its import.

use mago_names::BARE_ROOT_CLASSES;
use mago_names::HOST_EXCEPTIONS;
use mago_names::STANDARD_ROOT_CLASSES;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Program;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UseItems;
use mago_text_edit::TextEdit;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;

/// The PHP# exception types whose constructor takes a message alone, as the class each replaces does, so `sharp format`
/// writes one in place of a `new` that passes a message alone.
const SAME_CONSTRUCTOR: [&str; 6] = [
    "ArgumentException",
    "DivideByZeroException",
    "FormatException",
    "IOException",
    "InvalidOperationException",
    "OverflowException",
];

/// Reports each name in `program`, a `.sharp` file outside the standard library, that names one of
/// [`HOST_EXCEPTIONS`]: in an `import` line, a type, a `new`, a `catch` or a class's parent. `sharp format` deletes an
/// `import` of one, since `Sharp`'s types need none, and writes the PHP# type in place of every other name of one, but a
/// `new` that passes more than a message, whose arguments the PHP# constructor reads in another order.
pub(crate) fn check_host_exception_names(context: &mut Context<'_, '_>, program: &Program<'_>) {
    if context.source_file.is_standard_library {
        return;
    }

    let mut imports: Vec<(u32, Span)> = Vec::new();
    for statement in program.statements.iter() {
        if let Statement::Use(r#use) = statement
            && let UseItems::Sequence(sequence) = &r#use.items
            && let [item] = sequence.items.as_slice()
        {
            imports.push((item.name.span().start.offset, r#use.span()));
        }
    }
    let arguments: Vec<(u32, usize)> = Node::Program(program).filter_map(|node| match node {
        Node::Instantiation(instantiation) => match instantiation.class {
            Expression::Identifier(identifier) => Some((
                identifier.span().start.offset,
                instantiation.argument_list.as_ref().map_or(0, |list| list.arguments.len()),
            )),
            _ => None,
        },
        _ => None,
    });

    let mut names: Vec<(u32, u32, &[u8], bool)> = context.resolved_names.iter().collect();
    names.sort_unstable_by_key(|(start, _, _, _)| *start);
    for (start, end, name, imported) in names {
        if !imported && !imports.iter().any(|(offset, _)| *offset == start) {
            report_bare_root_class(context, start, end, name);
        }
        // A bare name resolves against the file's namespace, so one the namespace doesn't declare names the host's class.
        let name = mago_bytes::trim_start_byte(name, b'\\');
        let short = name.rsplit(|byte| *byte == b'\\').next().unwrap_or(name);
        let Some((host, sharp)) = HOST_EXCEPTIONS.iter().find(|(host, _)| host.as_bytes() == short) else {
            continue;
        };
        if short != name && context.codebase.class_like_exists(word(name)) {
            continue;
        }
        let span = Span::new(context.source_file.id, start.into(), end.into());
        let written = context.source_file.sharp_source().get(start as usize..end as usize).unwrap_or_default();
        if !written.ends_with(host.as_bytes()) {
            continue;
        }

        let message = match sharp {
            Some(sharp) => format!("`{host}` is no PHP# exception type. Write `{sharp}`."),
            None => format!(
                "`{host}` is no PHP# exception type. Extend or throw one of PHP#'s, such as `InvalidOperationException`."
            ),
        };
        let mut issue = Issue::error(message).with_annotation(Annotation::primary(span).with_message("Named here."));
        let import = imports.iter().find(|(offset, _)| *offset == start).map(|(_, statement)| *statement);
        let constructed = arguments.iter().find(|(offset, _)| *offset == start).map(|(_, count)| *count);
        if let Some(sharp) = sharp {
            if let Some(statement) = import {
                issue = issue.with_file_edits(context.source_file.id, vec![TextEdit::delete(statement)]);
            } else if SAME_CONSTRUCTOR.contains(sharp) && constructed.is_none_or(|count| count == 1) {
                issue = issue.with_file_edits(context.source_file.id, vec![TextEdit::replace(span, *sharp)]);
            }
        }

        context.collector.report_with_code(IssueCode::PhpExceptionName, issue);
    }
}

/// Reports `name`, written bare from `start` to `end`, when it names a standard root class other than
/// [`BARE_ROOT_CLASSES`] and the host exceptions, which a `.sharp` file names through its import.
fn report_bare_root_class(context: &mut Context<'_, '_>, start: u32, end: u32, name: &[u8]) {
    let Some(class) =
        STANDARD_ROOT_CLASSES.iter().find(|class| !class.contains('\\') && class.as_bytes().eq_ignore_ascii_case(name))
    else {
        return;
    };
    if BARE_ROOT_CLASSES.contains(class) || HOST_EXCEPTIONS.iter().any(|(host, _)| host == class) {
        return;
    }
    let written = context.source_file.sharp_source().get(start as usize..end as usize).unwrap_or_default();
    if written != class.as_bytes() {
        return;
    }

    let span = Span::new(context.source_file.id, start.into(), end.into());
    context.collector.report_with_code(
        IssueCode::NonExistentClassLike,
        Issue::error(format!("`{class}` is not imported."))
            .with_annotation(Annotation::primary(span).with_message("Used here without an import."))
            .with_help(format!("Add `import {class};` to the file.")),
    );
}
