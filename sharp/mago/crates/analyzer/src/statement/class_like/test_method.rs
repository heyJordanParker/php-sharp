use mago_names::ResolvedNames;
use mago_reporting::Annotation;
use mago_reporting::Issue;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Method;
use mago_syntax::cst::Node;

use crate::code::IssueCode;
use crate::context::Context;
use crate::utils::misc::unwrap_expression;

const TEST: &[u8] = b"Sharp\\Testing\\Test";
const EXPECT: &[u8] = b"Sharp\\Testing\\Expect";

/// What a `[Test]` method's body holds that a test may not: a call of `Expect`, one whose condition is the literal
/// `true`, a `return` outside any nested function, and the span of each nested function.
enum Found {
    Check,
    ConstantCheck(Span),
    Return(Span),
    Nested(Span),
}

/// A test proves something about the code it runs, as Swift Testing's does: each `[Test]` method of a class checks with
/// `Expect.that`, `Expect.require` or `Expect.throws`, makes no check that always holds, and runs to its end. Reports a
/// `[Test]` method with no check, an `Expect.that(true)`, and a `return` in the method's own body, each with what to
/// write.
pub(super) fn check_test_methods(context: &mut Context<'_, '_>, members: &[ClassLikeMember<'_>]) {
    for member in members {
        let ClassLikeMember::Method(method) = member else {
            continue;
        };
        if !is_test(context.resolved_names, method) {
            continue;
        }
        let names = context.resolved_names;
        let found = Node::Method(method).filter_map(|node| match node {
            Node::MethodCall(call) => {
                let class = names.static_call_class(call)?;
                let ClassLikeMemberSelector::Identifier(name) = &call.method else {
                    return None;
                };
                if !names.get(&class.name).eq_ignore_ascii_case(EXPECT)
                    || ![&b"that"[..], b"require", b"throws"].iter().any(|check| name.value.eq_ignore_ascii_case(check))
                {
                    return None;
                }
                let always_holds = name.value.eq_ignore_ascii_case(b"that")
                    && matches!(
                        call.argument_list.arguments.first(),
                        Some(Argument::Positional(argument))
                            if matches!(unwrap_expression(argument.value), Expression::Literal(Literal::True(_)))
                    );

                Some(if always_holds { Found::ConstantCheck(call.span()) } else { Found::Check })
            }
            Node::Return(statement) => Some(Found::Return(statement.span())),
            Node::Closure(function) => Some(Found::Nested(function.span())),
            Node::ArrowFunction(function) => Some(Found::Nested(function.span())),
            _ => None,
        });
        let nested: Vec<Span> = found
            .iter()
            .filter_map(|item| match item {
                Found::Nested(span) => Some(*span),
                _ => None,
            })
            .collect();
        let mut checks = 0;
        for item in &found {
            match item {
                Found::Check => checks += 1,
                Found::ConstantCheck(span) => {
                    checks += 1;
                    context.collector.report_with_code(
                        IssueCode::ConstantExpectation,
                        Issue::error("`Expect.that(true)` always holds, so it proves nothing.")
                            .with_annotation(Annotation::primary(*span).with_message("Always true."))
                            .with_help(
                                "Compare what the code gives with what it should give, as `Expect.that(codes.format(123456) == expected)`.",
                            ),
                    );
                }
                Found::Return(span) if !nested.iter().any(|inner| inner.has_offset(span.start.offset)) => {
                    context.collector.report_with_code(
                        IssueCode::TestEarlyReturn,
                        Issue::error("A test runs to its end: a `return` skips its checks, and PHP# has no skip.")
                            .with_annotation(Annotation::primary(*span).with_message("Returns here."))
                            .with_help(
                                "Remove the `return`, and build the state the test needs instead of leaving when it is missing.",
                            ),
                    );
                }
                _ => {}
            }
        }
        if checks == 0 {
            context.collector.report_with_code(
                IssueCode::TestWithoutExpect,
                Issue::error("A test with no `Expect` check proves nothing.")
                    .with_annotation(Annotation::primary(method.name.span).with_message("Checks nothing."))
                    .with_help(
                        "Write `Expect.that(actual == expected)`, `Expect.require(value)` or `Expect.throws<E>(body)` for what the test proves.",
                    ),
            );
        }
    }
}

/// Whether `method` is marked `[Test]`, the standard library's `Sharp.Testing.Test`.
fn is_test(names: &ResolvedNames<'_>, method: &Method<'_>) -> bool {
    method
        .attribute_lists
        .iter()
        .flat_map(|list| list.attributes.iter())
        .any(|attribute| names.get(&attribute.name).eq_ignore_ascii_case(TEST))
}
