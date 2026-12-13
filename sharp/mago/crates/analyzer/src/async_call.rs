//! Spec section 34: an `async` method's call gives an `Async<T>` that runs nothing until it is awaited, and `await`
//! gives its `T`.

use mago_codex::metadata::CodebaseMetadata;
use mago_codex::metadata::function_like::FunctionLikeKind;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_codex::ttype::atomic::object::named::TNamedObject;
use mago_codex::ttype::combine_union_types;
use mago_codex::ttype::combiner::CombinerOptions;
use mago_codex::ttype::get_mixed;
use mago_codex::ttype::union::TUnion;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::UnaryPrefix;
use mago_text_edit::TextEdit;
use mago_word::word;

use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::utils::expression::get_direct_variable_id;
use crate::utils::names::display_type;

const ASYNC: &str = "Sharp\\Async";

/// The `Async<T>` a call of an `async` method that returns `value` gives.
pub(crate) fn async_of(value: TUnion) -> TUnion {
    let named = TNamedObject::new_with_type_parameters(word(ASYNC), Some(vec![value]));

    TUnion::from_atomic(TAtomic::Object(TObject::Named(named)))
}

/// The value `await` gives for `awaited`: the union of the `T` of each `Async<T>` it holds, and `None` when a part of it
/// is no `Async`.
pub(crate) fn async_value(codebase: &CodebaseMetadata, awaited: &TUnion) -> Option<TUnion> {
    let mut value: Option<TUnion> = None;
    for atomic in awaited.types.iter() {
        let TAtomic::Object(TObject::Named(named)) = atomic else {
            return None;
        };
        if !named.get_name().as_bytes().eq_ignore_ascii_case(ASYNC.as_bytes()) {
            return None;
        }
        let [inner] = named.get_type_parameters()? else {
            return None;
        };

        value = Some(match value {
            Some(existing) => combine_union_types(&existing, inner, codebase, CombinerOptions::default()),
            None => inner.clone(),
        });
    }

    value
}

/// Analyzes `await operand`, whose operand has the type `operand_type`, and gives the type of the whole expression.
pub(crate) fn analyze_await<'ctx, 'arena>(
    context: &mut Context<'ctx, 'arena>,
    block_context: &mut BlockContext<'ctx>,
    unary: &UnaryPrefix<'arena>,
    operand_type: Option<&TUnion>,
) -> TUnion {
    let Some(operand_type) = operand_type else {
        return get_mixed();
    };
    let Some(value) = async_value(context.codebase, operand_type) else {
        report_await_of_a_value(context, unary, operand_type);

        return operand_type.clone();
    };

    match block_context.scope.get_function_like() {
        Some(function) if function.is_async => {}
        Some(function) if function.kind == FunctionLikeKind::Method => {
            report_await_outside_async(context, unary, function);
        }
        _ => report_await_in_lambda(context, unary),
    }
    report_second_await(context, block_context, unary);

    value
}

fn report_await_of_a_value(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>, awaited: &TUnion) {
    let operand = text(context, unary.operand.span());
    let found = display_type(context, awaited);
    let article = if found.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
    let issue = Issue::error(format!(
        "`{operand}` is {article} {found}, not an Async, so there is nothing to await. Remove the `await`."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` has nothing to wait for."));
    let removed = Span::new(unary.operator.span().file_id, unary.operator.span().start, unary.operand.span().start);

    context.collector.propose_with_code(IssueCode::AwaitOfValue, issue, |edits| {
        edits.push(TextEdit::delete(removed));
    });
}

fn report_await_outside_async(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>, method: &FunctionLikeMetadata) {
    let line = context.source_file.line_number(unary.span().start.offset) + 1;
    let name = method.original_name;
    let Some((declaration, insert_at)) = async_declaration(context, method) else {
        return;
    };
    let issue = Issue::error(format!("`{name}` awaits on line {line}, so it's async. Declare it `{declaration}`."))
        .with_annotation(
            Annotation::primary(unary.span()).with_message("This `await` is in a method that isn't async."),
        );

    context.collector.propose_with_code(IssueCode::AwaitOutsideAsync, issue, |edits| {
        edits.push(TextEdit::insert(insert_at, "async "));
    });
}

fn report_await_in_lambda(context: &mut Context<'_, '_>, unary: &UnaryPrefix<'_>) {
    let line = context.source_file.line_number(unary.span().start.offset) + 1;
    let issue = Issue::error(format!(
        "This lambda awaits on line {line}. Move its body into an async method and pass that method's call."
    ))
    .with_annotation(Annotation::primary(unary.span()).with_message("This `await` is in a lambda."));

    context.collector.report_with_code(IssueCode::AwaitOutsideAsync, issue);
}

fn report_second_await<'ctx>(
    context: &mut Context<'ctx, '_>,
    block_context: &mut BlockContext<'ctx>,
    unary: &UnaryPrefix<'_>,
) {
    let Some(variable) = get_direct_variable_id(unary.operand, context.resolved_names) else {
        return;
    };
    let assigned = block_context.assigned_variable_ids.get(&variable).copied();
    let line = context.source_file.line_number(unary.span().start.offset) + 1;
    if let Some((first, earlier)) = block_context.awaited_variable_ids.insert(variable, (line, assigned))
        && earlier == assigned
    {
        let name = text(context, unary.operand.span());
        let issue = Issue::error(format!(
            "`{name}` is awaited on line {first} and again on line {line}, and an Async runs once. Keep the first result in a const and read the const."
        ))
        .with_annotation(Annotation::primary(unary.span()).with_message("This `Async` has run."));

        context.collector.report_with_code(IssueCode::AsyncAwaitedTwice, issue);
    }
}

/// The declaration of `method` as the first error writes it, with `async` before its return type, and where `async` goes.
fn async_declaration(context: &Context<'_, '_>, method: &FunctionLikeMetadata) -> Option<(String, u32)> {
    let name_span = method.name_span?;
    let returned = method.return_type_declaration_metadata.as_ref()?.span;
    let contents = context.source_file.contents();
    let mut depth = 0_u32;
    let mut end = name_span.end.offset as usize;
    for (offset, byte) in contents.iter().enumerate().skip(name_span.end.offset as usize) {
        match byte {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = offset + 1;
                    break;
                }
            }
            _ => {}
        }
    }
    let start = method.span.start.offset as usize;
    let at = returned.start.offset as usize;
    let before = String::from_utf8_lossy(contents.get(start..at)?);
    let after = String::from_utf8_lossy(contents.get(at..end)?);

    Some((format!("{}async {after}", before.trim_start()), returned.start.offset))
}

fn text(context: &Context<'_, '_>, span: Span) -> String {
    let contents = context.source_file.contents();

    String::from_utf8_lossy(contents.get(span.start.offset as usize..span.end.offset as usize).unwrap_or_default())
        .into_owned()
}
