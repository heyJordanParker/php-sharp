use diffy::PatchFormatter;

use mago_codex::identifier::function_like::FunctionLikeIdentifier;
use mago_codex::ttype::TType;
use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::array::TArray;
use mago_codex::ttype::atomic::callable::DroppedReadonly;
use mago_codex::ttype::atomic::callable::TCallable;
use mago_codex::ttype::atomic::callable::TCallableSignature;
use mago_codex::ttype::comparator::ComparisonResult;
use mago_codex::ttype::union::TUnion;
use mago_names::binding::Binding;
use mago_reporting::Annotation;
use mago_reporting::AnnotationKind;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::ArrayElement;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::LiteralInteger;
use mago_syntax::cst::NullSafePropertyAccess;
use mago_syntax::cst::PropertyAccess;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;

use crate::artifacts::AnalysisArtifacts;
use crate::artifacts::CallTarget;
use crate::code::IssueCode;
use crate::context::Context;
use crate::context::block::BlockContext;
use crate::effects::FixedCall;
use crate::effects::Report;
use crate::expression::call::function_call::Given;
use crate::expression::call::function_call::returned_by;
use crate::expression::call::function_call::stated_type_line;

pub mod availability;
pub mod casing;
pub mod conditional;
pub mod docblock;
pub mod experimental;
pub mod expression;
pub mod misc;
pub mod missing_type_hints;
pub mod names;
pub mod php_emulation;
pub mod symbol_existence;
pub mod template;

/// Generates a diff between two complex types if both are complex.
///
/// # Arguments
///
/// * `context` - The analysis context containing settings.
/// * `container` - The first type to compare (e.g., a parameter type).
/// * `input` - The second type to compare (e.g., an argument type).
///
/// # Returns
///
/// An `Option<String>` containing the formatted diff if both types are complex, or `None` otherwise.
pub fn get_type_diff(context: &Context<'_, '_>, container: &TUnion, input: &TUnion) -> Option<String> {
    if !container.is_complex() || !input.is_complex() {
        return None;
    }

    let mut formatter = PatchFormatter::new().missing_newline_message(false).suppress_blank_empty(false);
    if context.settings.use_colors {
        formatter = formatter.with_color();
    }

    let (container_id, input_id) = if context.dialect.is_sharp() {
        (names::display_sharp_type(context, container), names::display_sharp_type(context, input))
    } else {
        (container.get_pretty_id().to_string(), input.get_pretty_id().to_string())
    };
    let patch = diffy::create_patch(&container_id, &input_id);
    let diff = formatter.fmt_patch(&patch);

    Some(format!("{diff}"))
}

/// The `int` a failed PHP# comparison of `value` refused only because a `float` was expected: `value` itself, or the
/// first element of a literal list or map in it whose type is an `int`. A value of any other type, such as a
/// collection of ints, has none, so its place keeps the message of any value of the wrong type.
pub fn int_refused_for_float<'expression, 'arena>(
    comparison_result: &ComparisonResult,
    artifacts: &AnalysisArtifacts,
    value: &'expression Expression<'arena>,
) -> Option<&'expression Expression<'arena>> {
    if !comparison_result.int_for_float {
        return None;
    }

    match value.unparenthesized() {
        Expression::Array(literal) => literal.elements.iter().find_map(|element| match element {
            ArrayElement::Value(element) => int_refused_for_float(comparison_result, artifacts, element.value),
            ArrayElement::KeyValue(element) => int_refused_for_float(comparison_result, artifacts, element.value),
            ArrayElement::Variadic(_) | ArrayElement::Missing(_) => None,
        }),
        _ => artifacts.get_expression_type(value).is_some_and(TUnion::has_int).then_some(value),
    }
}

/// Reports `value`, a PHP# `int` that lands where `declared` expects a `float`, with the `code` of the place it lands.
/// The message quotes the one fix for the code written: an int literal's float form, as "write 2.0", or a cast around
/// the expression, as "convert with (float) count".
pub fn report_int_for_float(context: &mut Context<'_, '_>, code: IssueCode, value: &Expression<'_>, declared: &TUnion) {
    let fix = match float_literal(value) {
        Some(float) => format!("write {float}"),
        None => format!("convert with {}", float_cast(context, value)),
    };
    let declared = names::display_type(context, declared);

    context.collector.report_with_code(
        code,
        Issue::error(format!("`int` is not `float`: {fix}"))
            .with_annotation(Annotation::primary(value.span()).with_message(format!("Declared `{declared}`."))),
    );
}

/// Spec section 12: "A `List` variable passed there is a compile error, and where a `Set` is expected the error names
/// `toSet()`." Gives `issue`, the refusal of `value` of the type `given` where `declared` goes, with the help that
/// writes the conversion, as "write `picked.toSet()`", and as it is for any other value.
pub fn with_set_conversion_help(
    context: &Context<'_, '_>,
    value: Option<&Expression<'_>>,
    (declared, given): (&TUnion, &TUnion),
    issue: Issue,
) -> Issue {
    let is_list = !given.types.is_empty()
        && given.types.iter().all(|atomic| matches!(atomic, TAtomic::Array(TArray::List(_)) | TAtomic::Null));
    let expects_set = declared.types.iter().any(|atomic| matches!(atomic, TAtomic::Array(TArray::Set(_))));
    match value {
        Some(value) if context.dialect.is_sharp() && is_list && expects_set => issue
            .with_help(format!("A `List` is not a `Set`: write `{}.toSet()`.", quoted_source(context, value.span()))),
        _ => issue,
    }
}

/// Gives `issue`, the refusal of `value` of the type `given` where the function type `declared` goes, the message that
/// says why a function value does not fit it, spec section 14.1:
///
/// - too few parameters, as in C#, Kotlin and Swift: "`Function<int(int, int)>` takes 2 parameters, and this lambda
///   takes 1.",
/// - a function plain PHP returns with no types declared, as an untyped `\Closure`, which arrives as `Any?` arrives,
///   and fits only once an `extern` line states its type, which the message names, spec section 21,
/// - a plain PHP `callable`, which may be a function's name or an array.
pub fn with_function_fit_message(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    value: Option<&Expression<'_>>,
    (declared, given): (&TUnion, &TUnion),
    mut issue: Issue,
) -> Issue {
    let (Some(value), [TAtomic::Callable(TCallable::Signature(declared_signature))]) = (value, declared.types.as_ref())
    else {
        return issue;
    };
    if !context.dialect.is_sharp() {
        return issue;
    }

    let function_type = names::display_type(context, declared);
    let written = quoted_source(context, value.span());
    let (message, annotation) = match given.types.as_ref() {
        [TAtomic::Callable(TCallable::Signature(given_signature))]
            if declared_signature.takes_more_parameters_than(given_signature) =>
        {
            let passed = declared_signature
                .get_parameters()
                .iter()
                .filter(|parameter| !parameter.is_variadic() && !parameter.has_default())
                .count();
            let taken = given_signature.get_parameters().len();
            let function = match value.unparenthesized() {
                Expression::Closure(_) | Expression::ArrowFunction(_) => "this lambda".to_owned(),
                _ => format!("`{written}`"),
            };

            (
                format!(
                    "`{function_type}` takes {passed} parameter{}, and {function} takes {taken}.",
                    if passed == 1 { "" } else { "s" }
                ),
                format!("Takes {taken}."),
            )
        }
        // Spec section 21: an `Async` fits only a type that holds one, so a lambda that gives one fits only a function
        // type whose result does.
        [TAtomic::Callable(TCallable::Signature(given_signature))]
            if matches!(value.unparenthesized(), Expression::Closure(_) | Expression::ArrowFunction(_))
                && gives_async(context, given_signature)
                && !gives_async(context, declared_signature) =>
        {
            let async_result = given_signature
                .return_type
                .as_deref()
                .map(|returned| names::display_type(context, returned))
                .unwrap_or_default();
            let declared_result = declared_signature
                .return_type
                .as_deref()
                .map(|returned| names::display_type(context, returned))
                .unwrap_or_default();
            let wanted = function_type
                .strip_prefix("Function<")
                .and_then(|rest| rest.strip_prefix(declared_result.as_str()))
                .map_or_else(|| function_type.clone(), |rest| format!("Function<{async_result}{rest}"));

            (
                format!(
                    "`{written}` gives an {async_result}, and `{function_type}` takes no Async. Write `{wanted}` and await its call."
                ),
                format!("Gives an {async_result}."),
            )
        }
        [TAtomic::Callable(TCallable::Signature(given_signature))]
            if gives_async(context, given_signature) && !gives_async(context, declared_signature) =>
        {
            let async_type = names::display_type(context, given);

            (
                format!(
                    "`{written}` is a `{async_type}`, since a call of an `async` method gives an `Async`, so it is no `{function_type}`. Declare the type `{async_type}` where it goes, and await its call."
                ),
                "An `async` method.".to_owned(),
            )
        }
        [TAtomic::Callable(TCallable::Signature(given_signature))] if !given_signature.is_closure() => (
            format!(
                "`{written}` gives a plain PHP `callable`, which may be a function's name or an array, so it is no `{function_type}`."
            ),
            "A plain PHP `callable`.".to_owned(),
        ),
        // A `mixed ...` parameter is what plain PHP's `\Closure` declares with no docblock, and PHP# never writes one.
        [TAtomic::Callable(TCallable::Signature(given_signature))]
            if given_signature.get_parameters().iter().any(|parameter| {
                parameter.is_variadic() && parameter.get_type_signature().is_some_and(TUnion::is_mixed)
            }) =>
        {
            let given_by = returned_by(context, artifacts, value);
            let given = match value.unparenthesized() {
                Expression::Access(Access::Property(_) | Access::NullSafeProperty(_)) => Given::Property,
                _ => given_by.as_deref().map_or(Given::Other, Given::Call),
            };

            (
                format!(
                    "`{written}` gives a function whose types plain PHP doesn't declare, so it is no `{function_type}`: state its type on {}.",
                    stated_type_line(&given, &function_type)
                ),
                "Its types are not declared.".to_owned(),
            )
        }
        _ => return issue,
    };
    issue.message = message;
    for primary in issue.annotations.iter_mut().filter(|annotation| matches!(annotation.kind, AnnotationKind::Primary))
    {
        primary.message = Some(annotation.clone());
    }

    issue
}

/// Whether a call of a function of `signature` gives an `Async`, as an `async` method's value does, spec section 34.
fn gives_async(context: &Context<'_, '_>, signature: &TCallableSignature) -> bool {
    signature
        .return_type
        .as_deref()
        .is_some_and(|returned| crate::async_call::async_value(context.codebase, returned).is_some())
}

/// Reports `value`, a PHP# value of the type `given` that would lose a readonly where the type `declared` goes, spec
/// section 13, with the `code` of the place it lands. `action` says what the code does with it, as "pass order to
/// this.save", and `fix` follows "is readonly" with the `readonly` to declare, as ". Declare it `readonly Order o`.", or
/// why there is none. A function value names the parameter or the return that would lose it instead.
pub fn report_dropped_readonly(
    context: &mut Context<'_, '_>,
    block_context: &BlockContext<'_>,
    code: IssueCode,
    value: &Expression<'_>,
    (declared, given): (&TUnion, &TUnion),
    action: &str,
    fix: &str,
) {
    let writer = names::readonly_writer(block_context.scope.get_function_like());
    let quoted = quoted_source(context, value.span());
    let dropped = given.types.iter().find_map(|given| {
        let TAtomic::Callable(TCallable::Signature(given)) = given else {
            return None;
        };

        declared.types.iter().find_map(|declared| match declared {
            TAtomic::Callable(TCallable::Signature(declared)) => declared.drops_readonly_of(context.codebase, given),
            _ => None,
        })
    });
    let reason = match dropped {
        Some(DroppedReadonly::Parameter { taken, .. }) => {
            let taken = names::display_type(context, taken);
            format!(
                "it takes a writable `{taken}` where a readonly one is passed. Declare its parameter `readonly {taken}`."
            )
        }
        Some(DroppedReadonly::Return { expected, .. }) => {
            let expected = names::display_type(context, expected);
            format!(
                "it returns a readonly `{expected}` where a writable one is expected. Declare the return `readonly {expected}`."
            )
        }
        None => format!("{quoted} is readonly{fix}"),
    };

    context.collector.report_with_code(
        code,
        Issue::error(format!("{writer} cannot {action}: {reason}"))
            .with_annotation(Annotation::primary(value.span()).with_message("This value is readonly."))
            .with_note("A readonly value stays read only: it never goes where code could change it."),
    );
}

/// The cast that makes `value` a `float`, around its source text, as `(float) count`. A cast binds tighter than any
/// binary, ternary or assignment operator, so only an operand that binds at least as tightly as the cast is quoted
/// bare, and `a + b` gives `(float) (a + b)`.
pub(crate) fn float_cast(context: &Context<'_, '_>, value: &Expression<'_>) -> String {
    let text = quoted_source(context, value.span());

    if matches!(
        value,
        Expression::Parenthesized(_)
            | Expression::Literal(_)
            | Expression::Variable(_)
            | Expression::ConstantAccess(_)
            | Expression::Access(_)
            | Expression::Call(_)
            | Expression::ArrayAccess(_)
            | Expression::UnaryPrefix(_)
            | Expression::UnaryPostfix(_)
    ) {
        format!("(float) {text}")
    } else {
        format!("(float) ({text})")
    }
}

/// Whether `expression` is a string fixed at compile time, spec section 24's `literal-string`: a literal, `""`, a
/// constant, a member of a value fixed at compile time, as a backed case's `.value`, or a join of them. The check reads
/// declared types, so a member read through a value from data, as `limit.value`, is its member's declared `string`,
/// whatever strings its type lists.
pub(crate) fn is_compile_time_string(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    expression: &Expression<'_>,
) -> bool {
    artifacts.get_expression_type(expression).is_some_and(|value| {
        !value.types.is_empty()
            && value
                .types
                .iter()
                .all(|atomic| matches!(atomic, TAtomic::Scalar(scalar) if scalar.is_literal_origin_string()))
    }) && reads_no_member_of_data(context, expression)
}

/// The methods through which `expression` is a string fixed at compile time, spec sections 12 and 24: none when it is
/// fixed by itself, as [`is_compile_time_string`] reads it, and each PHP# method of the calls that compute it, a
/// string, from a receiver and arguments that are each fixed in turn, with at least one string fixed by itself among
/// them, since a call of no fixed string computes its value from the code it runs. A plain PHP function the stubs mark
/// `@pure` is such a call that adds no method. `None` when it is fixed in none of these ways. A value a PHP# method
/// computes is fixed only where each of those methods has no effects, which only the solve knows, so a check reports
/// it through [`report_fixed`].
pub(crate) fn fixed_through_calls(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    expression: &Expression<'_>,
) -> Option<Vec<FunctionLikeIdentifier>> {
    let mut callees = Vec::new();
    let mut strings = 0;

    (collect_fixed_calls(context, artifacts, expression, &mut callees, &mut strings) && strings > 0).then_some(callees)
}

fn collect_fixed_calls(
    context: &Context<'_, '_>,
    artifacts: &AnalysisArtifacts,
    expression: &Expression<'_>,
    callees: &mut Vec<FunctionLikeIdentifier>,
    strings: &mut usize,
) -> bool {
    if is_compile_time_string(context, artifacts, expression) {
        *strings += 1;

        return true;
    }
    let Expression::Call(Call::Method(call)) = expression.unparenthesized() else {
        return false;
    };
    let span = call.span();
    let Some(targets) = artifacts.call_targets.get(&(span.start.offset, span.end.offset)) else {
        return false;
    };
    if targets.is_empty() || !artifacts.get_expression_type(call).is_some_and(TUnion::is_string) {
        return false;
    }
    let mut names_receiver = context.resolved_names.static_call_class(call).is_some();
    for target in targets {
        match target {
            CallTarget::FunctionLike { callee: callee @ FunctionLikeIdentifier::Method(..), .. } => {
                if !callees.contains(callee) {
                    callees.push(*callee);
                }
            }
            CallTarget::FunctionLike { callee: FunctionLikeIdentifier::Function(name), .. }
                if context.codebase.get_function(*name).is_some_and(|function| function.flags.is_pure()) =>
            {
                names_receiver = true;
            }
            _ => return false,
        }
    }

    (names_receiver || collect_fixed_calls(context, artifacts, call.object, callees, strings))
        && call.argument_list.arguments.iter().all(|argument| {
            !argument.is_unpacked() && collect_fixed_calls(context, artifacts, argument.value(), callees, strings)
        })
}

/// Reports `issue` under `code` for a value fixed through `callees`, as [`fixed_through_calls`] gives them: at once when
/// there are none, and otherwise once the effects are solved, when the callees have none. A callee with an effect
/// reports `otherwise`, the error the value gets from data, if there is one.
pub(crate) fn report_fixed(
    context: &mut Context<'_, '_>,
    artifacts: &mut AnalysisArtifacts,
    callees: &[FunctionLikeIdentifier],
    code: IssueCode,
    issue: Issue,
    otherwise: Option<(IssueCode, &Issue)>,
) {
    if callees.is_empty() {
        context.collector.report_with_code(code, issue);

        return;
    }
    artifacts.fixed_calls.push(FixedCall {
        callees: callees.to_vec(),
        reported: Report::of(code, &issue),
        otherwise: otherwise.map(|(code, issue)| Report::of(code, issue)),
    });
}

/// Whether each member `expression` reads, itself or as a part of a join, a `??` or a conditional, is read from a value
/// fixed at compile time.
fn reads_no_member_of_data(context: &Context<'_, '_>, expression: &Expression<'_>) -> bool {
    match expression.unparenthesized() {
        Expression::Access(
            Access::Property(PropertyAccess { object, .. })
            | Access::NullSafeProperty(NullSafePropertyAccess { object, .. }),
        ) => is_fixed_at_compile_time(context, object),
        Expression::Binary(binary) => {
            reads_no_member_of_data(context, binary.lhs) && reads_no_member_of_data(context, binary.rhs)
        }
        Expression::Conditional(conditional) => {
            reads_no_member_of_data(context, conditional.then.unwrap_or(conditional.condition))
                && reads_no_member_of_data(context, conditional.r#else)
        }
        _ => true,
    }
}

/// Whether `object` is a value fixed at compile time: a class or a constant named in the code, or a member of one, as
/// the case `Feature.Reports`.
fn is_fixed_at_compile_time(context: &Context<'_, '_>, object: &Expression<'_>) -> bool {
    match object.unparenthesized() {
        Expression::ConstantAccess(access) => {
            matches!(context.resolved_names.binding(&access.name), Some(Binding::Class | Binding::Constant))
        }
        Expression::Access(Access::Property(PropertyAccess { object, .. })) => {
            is_fixed_at_compile_time(context, object)
        }
        _ => false,
    }
}

/// The source text at `span`, as one line: every run of whitespace that holds a newline becomes one space, so a value
/// written over several lines keeps a message's title on one line.
pub(crate) fn quoted_source(context: &Context<'_, '_>, span: Span) -> String {
    let text = String::from_utf8_lossy(&context.source_file.sharp_source()[span.to_range_usize()]);
    let mut quoted = String::with_capacity(text.len());
    let mut whitespace = String::new();

    for character in text.chars() {
        if character.is_whitespace() {
            whitespace.push(character);
            continue;
        }

        if whitespace.contains('\n') {
            quoted.push(' ');
        } else {
            quoted.push_str(&whitespace);
        }

        whitespace.clear();
        quoted.push(character);
    }

    quoted
}

/// The float form of an int literal, negated or not, as `2` gives `2.0` and `-3` gives `-3.0`. A decimal literal keeps
/// the digits written, so `1_000_000` gives `1_000_000.0`. A hex, octal or binary literal gives its value, as `0x1F`
/// gives `31.0`, since `0x1F.0` is no float and `017.0` is seventeen.
pub(crate) fn float_literal(value: &Expression<'_>) -> Option<String> {
    let integer = |expression: &Expression<'_>| match expression.unparenthesized() {
        Expression::Literal(Literal::Integer(LiteralInteger { raw, value: Some(integer), .. })) => {
            let decimal = *raw == b"0"
                || (raw.first().is_some_and(|digit| matches!(digit, b'1'..=b'9'))
                    && raw.iter().all(|byte| byte.is_ascii_digit() || *byte == b'_'));

            Some(if decimal { String::from_utf8_lossy(raw).into_owned() } else { integer.to_string() })
        }
        _ => None,
    };

    match value.unparenthesized() {
        Expression::UnaryPrefix(UnaryPrefix { operator: UnaryPrefixOperator::Negation(_), operand }) => {
            integer(operand).map(|integer| format!("-{integer}.0"))
        }
        literal => integer(literal).map(|integer| format!("{integer}.0")),
    }
}
