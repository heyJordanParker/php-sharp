use mago_php_version::feature::Feature;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Call;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;

use crate::internal::checker::expression::check_for_new_without_parenthesis;
use crate::internal::checker::sharp::is_standard_library_namespace;
use crate::internal::context::Context;

#[inline]
pub fn check_call(call: &Call, context: &mut Context<'_, '_, '_>) {
    match call {
        Call::Function(function_call) => {
            check_for_closure_invocation_without_parentheses(function_call.function, context);
        }
        Call::Method(method_call) => {
            check_for_new_without_parenthesis(method_call.object, context, "method call");
            if let ClassLikeMemberSelector::Identifier(method) = &method_call.method {
                check_written_markup(method_call.object, method.value, &method_call.argument_list, context);
            }
        }
        Call::StaticMethod(static_method_call) => {
            if let ClassLikeMemberSelector::Identifier(method) = &static_method_call.method {
                check_written_markup(
                    static_method_call.class,
                    method.value,
                    &static_method_call.argument_list,
                    context,
                );
            }
        }
        Call::NullSafeMethod(null_safe_method_call) => {
            if !context.version.is_supported(Feature::NullSafeOperator) {
                context.report(
                    Issue::error("Nullsafe operator is available in PHP 8.0 and above.")
                        .with_annotation(
                            Annotation::primary(null_safe_method_call.question_mark_arrow)
                                .with_message("Nullsafe operator used here."),
                        )
                        .with_help("Upgrade to PHP 8.0 or later to use nullsafe method calls."),
                );
            }

            check_for_new_without_parenthesis(null_safe_method_call.object, context, "nullsafe method call");
        }
        _ => {}
    }
}

/// Checks for closures being immediately invoked without wrapping parentheses,
/// e.g. `function(){}()`.
///
/// PHP requires these to be wrapped: `(function(){})()`. A PHP# lambda is called where it is written in parentheses too,
/// spec section 14.1.
fn check_for_closure_invocation_without_parentheses(function: &Expression<'_>, context: &mut Context<'_, '_, '_>) {
    if let Expression::Closure(closure) = function {
        context.report(if context.program.dialect.is_sharp() {
            Issue::error(
                "Write the lambda in parentheses to call it where it is written, as in `((int a) => a + 1)(2)`.",
            )
            .with_annotation(Annotation::primary(closure.span()).with_message("Called here without parentheses."))
        } else {
            Issue::error("Immediately invoked closure must be wrapped in parentheses.")
                .with_annotation(
                    Annotation::primary(closure.span())
                        .with_message("Closure is invoked here without wrapping parentheses."),
                )
                .with_help("Wrap the closure in parentheses before invoking it, e.g. `(function() { ... })()`.")
        });
    }
}

/// What a view's markup holds as the code wrote it, by class and method, with the argument that holds it. A `new` of
/// the class is its `__construct`.
const WRITTEN_MARKUP: [(&[u8], &[u8], usize); 8] = [
    (b"Sharp\\Text\\Html", b"raw", 0),
    (b"Sharp\\Web\\Text", b"raw", 0),
    (b"Sharp\\Web\\ElementAttribute", b"raw", 0),
    (b"Sharp\\Web\\ElementAttribute", b"raw", 1),
    (b"Sharp\\Web\\ElementAttribute", b"of", 0),
    (b"Sharp\\Web\\ElementAttribute", b"flag", 0),
    (b"Sharp\\Web\\ElementAttribute", b"url", 0),
    (b"Sharp\\Web\\Element", b"__construct", 0),
];

/// Checks that markup the code writes is a string literal, spec section 33: it prints as it is, so no text a user typed
/// reaches a page unescaped.
pub fn check_written_markup(
    class: &Expression,
    method: &[u8],
    arguments: &ArgumentList,
    context: &mut Context<'_, '_, '_>,
) {
    let name = match class {
        Expression::Identifier(identifier) => context.names.resolve(identifier),
        Expression::ConstantAccess(access) => context.names.resolve(&access.name),
        _ => None,
    };
    let Some(name) = name.filter(|_| !is_standard_library_namespace(context.program)) else {
        return;
    };

    for (class, _, position) in
        WRITTEN_MARKUP.iter().filter(|(class, member, _)| *member == method && name.eq_ignore_ascii_case(class))
    {
        let Some(argument) = arguments.arguments.get(*position) else {
            continue;
        };
        let value = match argument {
            Argument::Positional(argument) => argument.value,
            Argument::Named(argument) => argument.value,
        };
        if matches!(value, Expression::Literal(Literal::String(_))) {
            continue;
        }

        let class = String::from_utf8_lossy(class.rsplit(|byte| *byte == b'\\').next().unwrap_or(class)).into_owned();
        let call = if method == b"__construct" {
            format!("new {class}")
        } else {
            format!("{class}.{}", String::from_utf8_lossy(method))
        };
        context.report(
            Issue::error(format!("`{call}` takes a string literal, so no text a user wrote prints unescaped."))
                .with_annotation(Annotation::primary(value.span()).with_message("This is not a string literal."))
                .with_help(format!(
                    "Write the markup as a literal, as in `{call}(\"{}\")`, or print the text with `@`, which escapes it.",
                    if class == "Html" || class == "Text" { "<hr>" } else { "hr" }
                )),
        );
    }
}
