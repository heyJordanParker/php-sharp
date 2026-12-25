//! Spec section 34: the lambdas a call takes, by what they give and what the callee keeps of it. An `async` lambda
//! gives an `Async<T>`, which a PHP# `Function<Async<T>(P)>` parameter awaits, and a call from outside PHP# runs it to
//! its end. A callee that uses a plain value at once can't take one, and a callee outside PHP# keeps the `Async` a
//! lambda that isn't `async` gives.

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::metadata::flags::MetadataFlags;
use mago_codex::metadata::function_like::FunctionLikeKind;
use mago_codex::metadata::function_like::FunctionLikeMetadata;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::union::TUnion;
use mago_database::markup::is_markup_name;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Keyword;
use mago_syntax::cst::Statement;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_text_edit::TextEdit;
use mago_word::Word;

use crate::artifacts::AnalysisArtifacts;
use crate::async_call::async_value;
use crate::async_call::await_edits;
use crate::async_call::is_compound;
use crate::async_call::text;
use crate::code::IssueCode;
use crate::context::Context;
use crate::invocation::InvocationTarget;
use crate::utils::names::display_class_like_name;
use crate::utils::names::display_type;

/// A lambda written as an argument: its `async`, its span and parameters, and the value its body gives, the expression
/// of an arrow body or the value of a block body's first `return`.
struct Lambda<'ast, 'arena> {
    r#async: Option<&'ast Keyword<'arena>>,
    span: Span,
    parameters: &'ast FunctionLikeParameterList<'arena>,
    given: Option<&'ast Expression<'arena>>,
    statements: usize,
}

impl<'ast, 'arena> Lambda<'ast, 'arena> {
    fn of(expression: &'ast Expression<'arena>) -> Option<Self> {
        match expression.unparenthesized() {
            Expression::ArrowFunction(arrow) => Some(Self {
                r#async: arrow.r#async.as_ref(),
                span: arrow.span(),
                parameters: &arrow.parameter_list,
                given: Some(arrow.expression),
                statements: 1,
            }),
            Expression::Closure(closure) => Some(Self {
                r#async: closure.r#async.as_ref(),
                span: closure.span(),
                parameters: &closure.parameter_list,
                given: closure.body.statements.iter().find_map(|statement| match statement {
                    Statement::Return(r#return) => r#return.value,
                    _ => None,
                }),
                statements: closure.body.statements.len(),
            }),
            _ => None,
        }
    }

    /// The awaited call of a body that only awaits one call, as `this.mail.send(o)` of `await this.mail.send(o)`.
    fn only_awaited(&self) -> Option<&'ast Expression<'arena>> {
        let Expression::UnaryPrefix(UnaryPrefix { operator: UnaryPrefixOperator::Await(_), operand }) =
            self.given?.unparenthesized()
        else {
            return None;
        };

        // A call that awaits in its arguments needs the lambda's `async`, so the lambda does more than await it.
        (self.statements == 1
            && matches!(operand.unparenthesized(), Expression::Call(_))
            && !crate::async_call::has_await(operand))
        .then_some(*operand)
    }

    /// The fix that writes `async` before the lambda.
    fn insert_async(&self) -> TextEdit {
        TextEdit::insert(self.span.start.offset, "async ")
    }
}

/// Refuses the lambda `expression`, of the type `input_type`, passed for a parameter of the type `parameter_type` to
/// `target`, when the callee can't take what it gives, and gives whether it did, so the call's own check of the
/// argument's type reports nothing more.
pub(crate) fn refuses_lambda_argument(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    input_type: &TUnion,
    parameter_type: &TUnion,
    expression: &Expression<'_>,
    target: &InvocationTarget<'_>,
    argument_offset: usize,
) -> bool {
    if !context.dialect.is_sharp() {
        return false;
    }
    let Some(callee) = target.get_function_like_metadata() else {
        return false;
    };
    if refuses_async_escaping_finally(context, input_type, expression, callee, argument_offset) {
        return true;
    }
    let Some(lambda) = Lambda::of(expression) else {
        return callee.flags.is_sharp()
            && refuses_function_argument(context, input_type, parameter_type, expression, target, callee);
    };
    let is_async = lambda.r#async.is_some();
    let given = result_of(input_type);
    let gives_async = given.as_ref().is_some_and(|given| async_value(context.codebase, given).is_some());
    let expected = result_of(parameter_type);
    let expects_async = expected.as_ref().is_some_and(|expected| async_value(context.codebase, expected).is_some());

    if let Some(function) = engine_function(context, callee) {
        if is_async {
            refuse_async_lambda_for_engine_function(context, &lambda, function);
        }
        return is_async;
    }
    if !callee.flags.is_sharp() {
        let refused = !is_async && gives_async;
        if refused {
            refuse_lambda_giving_async(context, artifacts, &lambda, &outside_name(context, target, callee));
        }
        return refused;
    }
    if !is_async
        && gives_async
        && expected.as_ref().is_some_and(|expected| {
            !expected.is_mixed()
                && !expected.has_template_types()
                && crate::async_call::dropped_async_value(context.codebase, expected).is_none()
        })
    {
        refuse_lambda_giving_async_to_function(context, &lambda, parameter_type, target, callee, argument_offset);
        return true;
    }
    if !is_async && expects_async && !gives_async {
        // A call that returns nothing gives the lambda `null`, which a reader wrote as `void`.
        let shown = given
            .as_ref()
            .filter(|result| !result.is_null() && !result.is_void())
            .map_or_else(|| "void".to_owned(), |result| display_type(context, result));
        let wanted = expected.as_ref().map_or_else(String::new, |result| display_type(context, result));
        if is_events_on(target) {
            refuse_listener_that_is_not_async(context, &lambda, &shown);
        } else {
            refuse_lambda_that_is_not_async(context, &lambda, &sharp_name(context, target, callee), &wanted, &shown);
        }
        return true;
    }
    if is_async && expects_async {
        let Some(call) = lambda.only_awaited() else {
            return false;
        };
        // An awaited call behind `?.` is refused at its `await`, which names the null check that runs it.
        if matches!(call.unparenthesized(), Expression::Call(Call::NullSafeMethod(_))) {
            return false;
        }
        refuse_lambda_that_only_awaits(context, &lambda, call);
        return true;
    }
    if !is_async {
        return false;
    }
    let Some(expected) = expected.filter(|expected| !expected.is_mixed() && !expected.has_template_types()) else {
        return false;
    };
    let name = sharp_name(context, target, callee);
    let expected = display_type(context, &expected);
    let declared_by_library = match target.get_function_like_identifier() {
        Some(FunctionLikeIdentifier::Method(class, _)) => is_library(*class),
        _ => false,
    };
    if !callee.flags.is_user_defined() || declared_by_library {
        refuse_async_lambda_for_library(context, &lambda, &name, &expected, callee.original_name);
        return true;
    }
    match kept_family_top(context, target) {
        Some(top) => refuse_async_lambda_for_kept_parameter(context, &lambda, &name, &expected, &top),
        None => refuse_async_lambda_for_parameter(
            context,
            &lambda,
            &name,
            &expected,
            parameter_type,
            target,
            argument_offset,
        ),
    }

    true
}

/// Refuses a function value that isn't a lambda, of the type `input_type`, passed for a PHP# parameter whose function
/// type gives an `Async<T>`, where the value gives a plain `T`, with the fix `sharp format` writes: a local's lambda
/// gets `async` and the local the function type, a parameter the caller forwards gets the same rewrite in the
/// caller's family, and a method reference becomes a lambda that calls it.
fn refuses_function_argument(
    context: &mut Context<'_, '_>,
    input_type: &TUnion,
    parameter_type: &TUnion,
    expression: &Expression<'_>,
    target: &InvocationTarget<'_>,
    callee: &FunctionLikeMetadata,
) -> bool {
    let (Some(given), Some(expected)) = (result_of(input_type), result_of(parameter_type)) else {
        return false;
    };
    let Some(value) = async_value(context.codebase, &expected) else {
        return false;
    };
    if async_value(context.codebase, &given).is_some() || given.is_mixed() {
        return false;
    }
    let name = sharp_name(context, target, callee);
    let wanted = display_type(context, &expected);
    let value = display_type(context, &value);
    let written = text(context, expression.span());
    let expression = expression.unparenthesized();
    if let Expression::ConstantAccess(access) = expression
        && let mago_syntax::cst::Identifier::Local(local) = &access.name
    {
        if let Some(&(hint, lambda)) = context.lambda_locals.get(&mago_word::word(local.value)) {
            let hint_text = text(context, hint);
            let Some(rewritten) = async_function_hint(&hint_text) else {
                return false;
            };
            let issue = Issue::error(format!(
                "`{name}` takes a lambda that gives `{wanted}`, and the local `{written}` gives `{value}`. Write `async` before its lambda and declare it `{rewritten}`."
            ))
            .with_annotation(Annotation::primary(expression.span()).with_message("This lambda isn't async."));
            context.collector.propose_with_code(IssueCode::InvalidArgument, issue, |edits| {
                edits.push(TextEdit::replace(hint, rewritten));
                edits.push(TextEdit::insert(lambda.start.offset, "async "));
            });
            return true;
        }
        let Some((class, method, position)) = enclosing_parameter(context, expression.span(), local.value) else {
            return false;
        };
        if keeps_parameters(context, class, method) {
            let declared = context.codebase.get_method(class, method).map_or(method, |method| method.original_name);
            let owner = short(&display_class_like_name(context, class).as_str_lossy(), '.');
            let issue = Issue::error(format!(
                "`{name}` takes a lambda that gives `{wanted}`, and the parameter `{written}` of the library's `{owner}.{declared}` gives `{value}`, so it can't wait. Move the awaits into an `async` method and pass its call."
            ))
            .with_annotation(Annotation::primary(expression.span()).with_message("This parameter's lambda isn't async."));
            context.collector.report_with_code(IssueCode::InvalidArgument, issue);
            return true;
        }
        let takes =
            format!("`{name}` takes a lambda that gives `{wanted}`, and the parameter `{written}` gives `{value}`.");
        let issue = if stands_in_view(context, class, method) {
            let given = display_type(context, input_type);
            let by_hand = async_function_hint(&given).unwrap_or(given);
            Issue::error(format!(
                "{takes} `sharp format` leaves a view as written, so declare the parameter `{by_hand}` yourself."
            ))
        } else {
            Issue::error(format!("{takes} `sharp format` makes its type `Function<{wanted}(…)>`."))
                .with_data(format!("{ASYNC_PARAMETER}{class}::{method}#{position}"))
        };
        let issue = issue.with_annotation(
            Annotation::primary(expression.span()).with_message("This parameter's lambda isn't async."),
        );
        context.collector.report_with_code(IssueCode::InvalidArgument, issue);
        return true;
    }
    if !matches!(expression, Expression::Access(_)) {
        return false;
    }
    let [TAtomic::Callable(TCallable::Signature(signature))] = parameter_type.types.as_ref() else {
        return false;
    };
    let mut names: Vec<String> = Vec::new();
    let mut parameters = Vec::new();
    for parameter in &signature.parameters {
        let shown = parameter.get_type_signature().map_or_else(|| "Any".to_owned(), |hint| display_type(context, hint));
        let first = shown.chars().find(char::is_ascii_alphabetic).unwrap_or('v').to_ascii_lowercase();
        let mut local = first.to_string();
        let mut count = 1;
        while names.contains(&local) {
            count += 1;
            local = format!("{first}{count}");
        }
        parameters.push(format!("{shown} {local}"));
        names.push(local);
    }
    // The lambda gives the method's call, and no `async`: a method that turns `async` in the same `sharp format` gives
    // the `Async` itself, and one that stays sync is refused next with the `async` it lacks.
    let lambda = format!("({}) => {written}({})", parameters.join(", "), names.join(", "));
    let issue = Issue::error(format!(
        "`{name}` takes a lambda that gives `{wanted}`, and `{written}` gives `{value}`. Write `{lambda}`."
    ))
    .with_annotation(Annotation::primary(expression.span()).with_message("This method isn't async."));
    let span = expression.span();
    context.collector.propose_with_code(IssueCode::InvalidArgument, issue, |edits| {
        edits.push(TextEdit::replace(span, lambda));
    });

    true
}

/// The function type `hint`, `Function<X(P)>`, written as `Function<Async<X>(P)>`.
pub(crate) fn async_function_hint(hint: &str) -> Option<String> {
    let result = hint.strip_prefix("Function<")?;
    let mut depth = 0usize;
    let open = result.char_indices().find_map(|(at, character)| match character {
        '<' | '[' => {
            depth += 1;
            None
        }
        '>' | ']' => {
            depth = depth.saturating_sub(1);
            None
        }
        '(' if depth == 0 => Some(at),
        _ => None,
    })?;

    Some(format!("Function<Async<{}>{}", &result[..open], &result[open..]))
}

/// The method of the analyzed file whose body holds `at` and that has a parameter named `name`, with the parameter's
/// position.
/// Whether the project's method `class::method` keeps its parameters' types: a public or protected member of a library
/// package, which other projects call and override.
fn keeps_parameters(context: &Context<'_, '_>, class: Word, method: Word) -> bool {
    context.settings.library_package
        && context
            .codebase
            .get_method(class, method)
            .filter(|method| !method.flags.contains(MetadataFlags::INTERNAL_REACH))
            .and_then(|method| method.method_metadata.as_ref())
            .is_some_and(|method| !method.visibility.is_private())
}

/// Whether the project's method `class::method` stands in a `.sharphtml` view, which `sharp format` leaves as written.
/// A view is final and implements no interface, so no other method's parameter is rewritten with one of its own.
fn stands_in_view(context: &Context<'_, '_>, class: Word, method: Word) -> bool {
    context
        .codebase
        .get_method(class, method)
        .and_then(|method| context.codebase.file_name(method.span.file_id))
        .is_some_and(|name| is_markup_name(name.as_bytes()))
}

fn enclosing_parameter(context: &Context<'_, '_>, at: Span, name: &[u8]) -> Option<(Word, Word, usize)> {
    let variable = [b"$".as_slice(), name].concat();
    context.codebase.function_likes.iter().find_map(|((class, method), metadata)| {
        let span = metadata.span;
        let holds =
            span.file_id == at.file_id && span.start.offset <= at.start.offset && at.end.offset <= span.end.offset;
        if !holds || metadata.kind != FunctionLikeKind::Method {
            return None;
        }
        let position = metadata.parameters.iter().position(|parameter| parameter.name.0.as_bytes() == variable)?;

        Some((*class, *method, position))
    })
}

/// Refuses `expression`, of the type `input_type`, passed to the parameter at `argument_offset` of `callee`, a method
/// that isn't `async` and calls that parameter inside a `try` that has a `finally`, when it gives an `Async`: the
/// method gives the work back unstarted, and the `finally` runs before anything awaits it, spec section 34. The error
/// names the async method that awaits the work inside the `try`.
fn refuses_async_escaping_finally(
    context: &mut Context<'_, '_>,
    input_type: &TUnion,
    expression: &Expression<'_>,
    callee: &FunctionLikeMetadata,
    argument_offset: usize,
) -> bool {
    let marked = !callee.is_async
        && callee
            .parameters
            .get(argument_offset)
            .is_some_and(|parameter| parameter.flags.contains(MetadataFlags::CALLED_BEFORE_FINALLY));
    let Some(given) = result_of(input_type).filter(|given| marked && async_value(context.codebase, given).is_some())
    else {
        return false;
    };
    let name = callee.original_name;
    let declared = |metadata: Option<&mago_codex::metadata::ttype::TypeMetadata>| {
        metadata.map_or_else(|| "void".to_owned(), |metadata| display_type(context, &metadata.type_union))
    };
    let result = declared(callee.return_type_declaration_metadata.as_ref());
    let templates = callee.template_types.keys().map(ToString::to_string).collect::<Vec<_>>().join(", ");
    let templates = if templates.is_empty() { String::new() } else { format!("<{templates}>") };
    let parameters = callee
        .parameters
        .iter()
        .enumerate()
        .map(|(offset, parameter)| {
            let written = declared(parameter.type_declaration_metadata.as_ref());
            let written =
                if offset == argument_offset { async_function_hint(&written).unwrap_or(written) } else { written };

            format!("{written} {}", parameter.get_name().0.to_string().trim_start_matches('$'))
        })
        .collect::<Vec<_>>()
        .join(", ");
    context.collector.report_with_code(
        IssueCode::AsyncEscapesFinally,
        Issue::error(format!(
            "`{name}` returns its `{result}` from inside a `try` whose `finally` runs first, so this {} would run after the `finally`. Await the work inside the `try` in an async method: `async {result} {name}{templates}({parameters})`.",
            display_type(context, &given)
        ))
        .with_annotation(Annotation::primary(expression.span()).with_message("This work runs after the `finally`")),
    );

    true
}

/// The result type of the one function type `union` holds.
fn result_of(union: &TUnion) -> Option<TUnion> {
    match union.types.as_ref() {
        [TAtomic::Callable(TCallable::Signature(signature))] => signature.get_return_type().cloned(),
        _ => None,
    }
}

/// The name of the engine's own function the call of `callee` runs: the function itself, or the one its `[Import]`
/// names. The engine runs such a function's lambda with the PHP# method as the caller.
fn engine_function(context: &Context<'_, '_>, callee: &FunctionLikeMetadata) -> Option<Word> {
    if callee.flags.is_built_in() {
        return Some(callee.original_name);
    }
    let imported = callee
        .attributes
        .iter()
        .find(|attribute| attribute.name.as_bytes() == mago_names::IMPORT.as_bytes())
        .and_then(|attribute| attribute.arguments.first())
        .and_then(|argument| match argument.value.as_ref() {
            Some(mago_codex::metadata::attribute::ConstantExpression::String(name)) => Some(*name),
            _ => None,
        })?;

    context.codebase.get_function(imported).is_some_and(|function| function.flags.is_built_in()).then_some(imported)
}

/// Whether the class `class` is the standard library's, which its `Sharp` namespace holds.
fn is_library(class: Word) -> bool {
    class.as_bytes().get(..6).is_some_and(|namespace| namespace.eq_ignore_ascii_case(b"Sharp\\"))
}

/// Whether `target` is `Sharp.Events`'s `on`.
fn is_events_on(target: &InvocationTarget<'_>) -> bool {
    matches!(target.get_function_like_identifier(), Some(FunctionLikeIdentifier::Method(class, method))
        if class.as_bytes().eq_ignore_ascii_case(b"Sharp\\Events") && method.as_bytes().eq_ignore_ascii_case(b"on"))
}

/// The last part of the class name `name`, split at `separator`.
fn short(name: &str, separator: char) -> String {
    name.rsplit(separator).next().unwrap_or_default().to_owned()
}

/// The PHP# method `target` calls as a `.sharp` file names it, by its class's short name: `List.filter`.
fn sharp_name(context: &Context<'_, '_>, target: &InvocationTarget<'_>, callee: &FunctionLikeMetadata) -> String {
    match target.get_function_like_identifier() {
        Some(FunctionLikeIdentifier::Method(class, _)) => {
            let class = context.codebase.get_class_like(*class).map_or(*class, |class| class.original_name);

            let shown = short(&display_class_like_name(context, class).as_str_lossy(), '.');
            let shown =
                if is_library(class) { shown.strip_suffix("Members").unwrap_or(&shown).to_owned() } else { shown };

            format!("{shown}.{}", callee.original_name)
        }
        _ => callee.original_name.to_string(),
    }
}

/// A method of a `.php` file by its class's short name, as `Container::call`, or a function by its name.
fn outside_name(context: &Context<'_, '_>, target: &InvocationTarget<'_>, callee: &FunctionLikeMetadata) -> String {
    match target.get_function_like_identifier() {
        Some(FunctionLikeIdentifier::Method(class, _)) => {
            let class = context.codebase.get_class_like(*class).map_or(*class, |class| class.original_name);

            format!("{}::{}", short(&class.as_str_lossy(), '\\'), callee.original_name)
        }
        _ => callee.original_name.to_string(),
    }
}

/// Where the parameter of the project method `target` calls comes from when its family's topmost declaration keeps
/// it: a `.php` file's or a PHP# library's method, or a public or protected one of a library package, whose callers
/// are outside the project.
fn kept_family_top(context: &Context<'_, '_>, target: &InvocationTarget<'_>) -> Option<String> {
    let Some(FunctionLikeIdentifier::Method(class, method)) = target.get_function_like_identifier() else {
        return None;
    };
    let (mut class, method) = (*class, *method);
    for _ in 0..64 {
        let Some(parent) = context
            .codebase
            .get_class_like(class)
            .and_then(|metadata| metadata.overridden_method_ids.get(&method))
            .and_then(|parents| parents.first())
        else {
            break;
        };
        class = parent.get_class_name();
    }
    let top = context.codebase.get_class_like(class)?;
    if top.flags.is_user_defined() && top.flags.is_sharp() && !keeps_parameters(context, class, method) {
        return None;
    }
    let declared = context.codebase.get_method(class, method).map_or(method, |method| method.original_name);
    if top.flags.is_sharp() {
        let name = short(&display_class_like_name(context, top.original_name).as_str_lossy(), '.');
        return Some(format!("the library's `{name}.{declared}`"));
    }

    Some(format!("`{}.{declared}`, which the project doesn't declare", short(&top.original_name.as_str_lossy(), '\\')))
}

fn refuse_async_lambda_for_engine_function(context: &mut Context<'_, '_>, lambda: &Lambda<'_, '_>, function: Word) {
    let issue = Issue::error(format!(
        "`{function}` keeps what this lambda gives, an `Async` that never runs. Use `List.map` and await the calls with `Async.parallel`."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("This `Async` never runs."));

    context.collector.report_with_code(IssueCode::AsyncNotAwaited, issue);
}

fn refuse_lambda_giving_async(
    context: &mut Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    lambda: &Lambda<'_, '_>,
    callee: &str,
) {
    let issue = Issue::error(format!(
        "`{callee}` runs this lambda and keeps what it gives, an `Async` nothing awaits. Write `async` before it and `await` the call."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("Nothing awaits this `Async`."));
    let mut fix = vec![lambda.insert_async()];
    if let Some(given) = lambda.given.filter(|given| artifacts.get_expression_type(*given).is_some()) {
        fix.extend(await_edits(given.span(), is_compound(given), false));
    }

    context.collector.propose_with_code(IssueCode::AsyncNotAwaited, issue, |edits| edits.extend(fix));
}

/// Refuses `lambda`, which gives an `Async` to the PHP# parameter at `argument_offset` of `callee`, whose function type
/// `parameter_type` gives none, so its `Async` is dropped. A project method's parameter is one `sharp format` makes
/// `Function<Async<X>(P)>`, as a waiting lambda's is, and the analysis after it awaits each call of it.
fn refuse_lambda_giving_async_to_function(
    context: &mut Context<'_, '_>,
    lambda: &Lambda<'_, '_>,
    parameter_type: &TUnion,
    target: &InvocationTarget<'_>,
    callee: &FunctionLikeMetadata,
    argument_offset: usize,
) {
    let written = display_type(context, parameter_type);
    let wanted = async_function_hint(&written).unwrap_or(written);
    let issue = Issue::error(format!(
        "`{}` runs this lambda and keeps what it gives, an `Async` nothing awaits. Make its parameter `{wanted}` and `await` its call.",
        callee.original_name
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("Nothing awaits this `Async`."));
    let declared_by_library = match target.get_function_like_identifier() {
        Some(FunctionLikeIdentifier::Method(class, _)) => is_library(*class),
        _ => false,
    };
    let issue = match target.get_function_like_identifier() {
        Some(FunctionLikeIdentifier::Method(class, method))
            if callee.flags.is_user_defined()
                && !declared_by_library
                && kept_family_top(context, target).is_none()
                && !stands_in_view(context, *class, *method) =>
        {
            issue.with_data(format!("{ASYNC_PARAMETER}{class}::{method}#{argument_offset}"))
        }
        _ => issue,
    };

    context.collector.report_with_code(IssueCode::AsyncNotAwaited, issue);
}

fn refuse_listener_that_is_not_async(context: &mut Context<'_, '_>, lambda: &Lambda<'_, '_>, gives: &str) {
    let issue = Issue::error(format!(
        "`Events.on` takes a listener that gives `Async<void>`, and this one gives `{gives}`. Write `async` before it."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("This listener isn't async."));
    let fix = lambda.insert_async();

    context.collector.propose_with_code(IssueCode::InvalidArgument, issue, |edits| edits.push(fix));
}

fn refuse_lambda_that_is_not_async(
    context: &mut Context<'_, '_>,
    lambda: &Lambda<'_, '_>,
    callee: &str,
    wanted: &str,
    gives: &str,
) {
    let issue = Issue::error(format!(
        "`{callee}` takes a lambda that gives `{wanted}`, and this one gives `{gives}`. Write `async` before it."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("This lambda isn't async."));
    let fix = lambda.insert_async();

    context.collector.propose_with_code(IssueCode::InvalidArgument, issue, |edits| edits.push(fix));
}

fn refuse_lambda_that_only_awaits(context: &mut Context<'_, '_>, lambda: &Lambda<'_, '_>, call: &Expression<'_>) {
    let call = text(context, call.span());
    let parameters = text(context, lambda.parameters.span());
    let parameters = if parameters.starts_with('(') { parameters } else { format!("({parameters})") };
    let issue = Issue::error(format!("This lambda only awaits `{call}`. Write `{parameters} => {call}`."))
        .with_annotation(Annotation::primary(lambda.span).with_message("This lambda only awaits one call."));

    context.collector.report_with_code(IssueCode::AwaitOfValue, issue);
}

fn refuse_async_lambda_for_library(
    context: &mut Context<'_, '_>,
    lambda: &Lambda<'_, '_>,
    callee: &str,
    expected: &str,
    method: Word,
) {
    let verb = method.as_str_lossy().to_lowercase();
    let issue = Issue::error(format!(
        "`{callee}` takes a lambda that gives `{expected}`, so it can't wait. Await the values first, then {verb} them."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("This lambda waits."));

    context.collector.report_with_code(IssueCode::AwaitOutsideAsync, issue);
}

fn refuse_async_lambda_for_kept_parameter(
    context: &mut Context<'_, '_>,
    lambda: &Lambda<'_, '_>,
    callee: &str,
    expected: &str,
    top: &str,
) {
    let issue = Issue::error(format!(
        "`{callee}` takes a lambda that gives `{expected}`, and its parameter comes from {top}, so it can't wait. Move the awaits into an `async` method and pass its call."
    ))
    .with_annotation(Annotation::primary(lambda.span).with_message("This lambda waits."));

    context.collector.report_with_code(IssueCode::AwaitOutsideAsync, issue);
}

/// The prefix of the data of an issue whose fix rewrites a project method's parameter in its whole family.
///
/// The parameter, by its position, is a `Function<X(P)>` that takes an `async` lambda, and `sharp format` writes it as
/// `Function<Async<X>(P)>`: `async-parameter:<class>::<method>#<position>`.
pub const ASYNC_PARAMETER: &str = "async-parameter:";

fn refuse_async_lambda_for_parameter(
    context: &mut Context<'_, '_>,
    lambda: &Lambda<'_, '_>,
    callee: &str,
    expected: &str,
    parameter_type: &TUnion,
    target: &InvocationTarget<'_>,
    argument_offset: usize,
) {
    let Some(FunctionLikeIdentifier::Method(class, method)) = target.get_function_like_identifier() else {
        return;
    };
    let takes = format!("`{callee}` takes a lambda that gives `{expected}`, so it can't wait.");
    let issue = if stands_in_view(context, *class, *method) {
        let written = display_type(context, parameter_type);
        let by_hand = async_function_hint(&written).unwrap_or(written);
        Issue::error(format!(
            "{takes} `sharp format` leaves a view as written, so declare its parameter `{by_hand}` yourself."
        ))
    } else {
        Issue::error(format!("{takes} `sharp format` makes its parameter `Function<Async<{expected}>(…)>`."))
            .with_data(format!("{ASYNC_PARAMETER}{class}::{method}#{argument_offset}"))
    };
    let issue = issue.with_annotation(Annotation::primary(lambda.span).with_message("This lambda waits."));

    context.collector.report_with_code(IssueCode::InvalidArgument, issue);
}
