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
use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Program;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UseItems;
use mago_text_edit::TextEdit;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;

/// A `new` of a class written as a name: where its argument list opens, if it has one, and its arguments.
struct Construction {
    after_parenthesis: Option<u32>,
    arguments: Vec<Passed>,
}

/// An argument of a `new`: its span, whether it is named, the parameter of PHP's exception constructor it fills, by its
/// name or its position, and its value's text.
struct Passed {
    span: Span,
    named: bool,
    parameter: String,
    value: String,
}

/// Reports each name in `program`, a `.sharp` file outside the standard library, that names one of
/// [`HOST_EXCEPTIONS`]: in an `import` line, a type, a `new`, a `catch` or a class's parent. `sharp format` deletes an
/// `import` of one, since `Sharp`'s types need none, and writes the PHP# type in place of every other name of one,
/// `Exception` as `InvalidOperationException` where a class extends it or a `new` makes one and as `Throwable`
/// elsewhere. A `new` passes PHP's default message, `""`, where it passed none, and drops the code `0`, which no PHP#
/// type takes; one that passes another code keeps its name.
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
    let source = context.source_file.sharp_source();
    let constructions: Vec<(u32, Construction)> = Node::Program(program).filter_map(|node| {
        let Node::Instantiation(instantiation) = node else {
            return None;
        };
        let Expression::Identifier(identifier) = instantiation.class else {
            return None;
        };
        let list = instantiation.argument_list.as_ref();
        let text = |span: Span| {
            String::from_utf8_lossy(
                source.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default(),
            )
            .into_owned()
        };
        let arguments = list.map_or(Vec::new(), |list| {
            list.arguments
                .iter()
                .enumerate()
                .map(|(position, argument)| match argument {
                    Argument::Positional(positional) => Passed {
                        span: positional.span(),
                        named: false,
                        parameter: ["message", "code", "previous"].get(position).unwrap_or(&"").to_string(),
                        value: text(positional.value.span()),
                    },
                    Argument::Named(named) => Passed {
                        span: named.span(),
                        named: true,
                        parameter: String::from_utf8_lossy(named.name.value).into_owned(),
                        value: text(named.value.span()),
                    },
                })
                .collect()
        });
        let after_parenthesis = list.map(|list| list.left_parenthesis.end.offset);

        Some((identifier.span().start.offset, Construction { after_parenthesis, arguments }))
    });
    let parents: Vec<u32> = Node::Program(program)
        .filter_map(|node| match node {
            Node::Inheritance(inheritance) => {
                Some(inheritance.names().map(|name| name.span().start.offset).collect::<Vec<u32>>())
            }
            Node::Extends(extends) => Some(extends.types.iter().map(|name| name.span().start.offset).collect()),
            _ => None,
        })
        .into_iter()
        .flatten()
        .collect();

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
        let written = source.get(start as usize..end as usize).unwrap_or_default();
        if !written.ends_with(host.as_bytes()) {
            continue;
        }

        let message = match sharp {
            Some(sharp) => format!("`{host}` is no PHP# exception type. Write `{sharp}`."),
            None => format!(
                "`{host}` is no PHP# exception type. Catch `Throwable`, or extend or throw one of PHP#'s, such as `InvalidOperationException`."
            ),
        };
        let mut issue = Issue::error(message).with_annotation(Annotation::primary(span).with_message("Named here."));
        let construction =
            constructions.iter().find(|(offset, _)| *offset == start).map(|(_, construction)| construction);
        let replacement = sharp.unwrap_or(if construction.is_some() || parents.contains(&start) {
            "InvalidOperationException"
        } else {
            "Throwable"
        });
        let edits = if let Some((_, statement)) = imports.iter().find(|(offset, _)| *offset == start) {
            Ok(vec![TextEdit::delete(*statement)])
        } else if let Some(construction) = construction {
            constructor_edits(span, replacement, construction)
        } else {
            Ok(vec![TextEdit::replace(span, replacement)])
        };
        match edits {
            Ok(edits) => issue = issue.with_file_edits(context.source_file.id, edits),
            Err(help) => issue = issue.with_help(help),
        }

        context.collector.report_with_code(IssueCode::PhpExceptionName, issue);
    }
}

/// The edits that write `new replacement(…)` in place of the `new` of a host exception named at `span`: its name, and
/// its arguments fit to the replacement's constructor, which takes the message and a previous throwable, after
/// `ArgumentException`'s parameter, by the same names: PHP's code `0` goes. Where they don't fit, gives the help that
/// says what to write: for a code other than `0`, an argument PHP's constructor doesn't take, or any argument for
/// `ArgumentOutOfRangeException`, whose parameter comes first.
fn constructor_edits(span: Span, replacement: &str, construction: &Construction) -> Result<Vec<TextEdit>, String> {
    let arguments = &construction.arguments;
    if replacement == "ArgumentOutOfRangeException" {
        return Err("`ArgumentOutOfRangeException` takes the parameter that is out of range before the message.".into());
    }
    let mut edits = vec![TextEdit::replace(span, replacement)];
    if arguments.is_empty() {
        edits.push(match construction.after_parenthesis {
            Some(offset) => TextEdit::insert(offset, "\"\""),
            None => TextEdit::insert(span.end.offset, "(\"\")"),
        });
    }
    for (index, argument) in arguments.iter().enumerate() {
        match argument.parameter.as_str() {
            "message" | "previous" => {}
            "code" if argument.value != "0" => {
                return Err(format!(
                    "`{replacement}` takes no code, so write the code `{}` into the message and pass only the message and the previous throwable.",
                    argument.value
                ));
            }
            "code" => edits.push(
                match (index.checked_sub(1).and_then(|before| arguments.get(before)), arguments.get(index + 1)) {
                    (_, Some(next)) if replacement == "ArgumentException" && !next.named => {
                        TextEdit::replace(argument.span, "null")
                    }
                    (Some(before), _) => TextEdit::delete(before.span.end.offset..argument.span.end.offset),
                    (None, Some(next)) => TextEdit::delete(argument.span.start.offset..next.span.start.offset),
                    (None, None) => TextEdit::replace(argument.span, "\"\""),
                },
            ),
            _ => return Err(format!("`{replacement}` takes a message and a previous throwable, and no more.")),
        }
    }
    let passes = |parameter: &str| arguments.iter().any(|argument| argument.parameter == parameter);
    if passes("previous") && !passes("message") {
        return Err(format!("`{replacement}` takes its message first."));
    }

    Ok(edits)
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
