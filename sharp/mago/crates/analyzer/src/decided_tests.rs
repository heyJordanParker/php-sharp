//! A check of PHP# code knows a value from its declared type, a literal written in the expression and the narrowing of
//! spec section 21. So a test whose one result rests on the value of a named constant, or of a local an assignment made
//! known, is no error. What a law claims is the law's proof's to judge, so a law drops the checks that say a test has
//! one result, and keeps one that is an error by itself, as a pattern that never matches.

use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Node;
use mago_syntax::cst::PatternMatch;
use mago_syntax::cst::PatternMatchArm;
use mago_syntax::cst::Program;

/// The checks that say a test always has one result.
const DECIDED_TESTS: [&str; 12] = [
    "impossible-condition",
    "impossible-null-type-comparison",
    "impossible-type-comparison",
    "match-arm-always-true",
    "redundant-comparison",
    "redundant-condition",
    "redundant-logical-operation",
    "redundant-null-coalesce",
    "redundant-type-comparison",
    "unreachable-else-clause",
    "unreachable-match-arm",
    "unreachable-match-default-arm",
];

/// The other checks whose answer an assigned value can decide.
const DECIDED_VALUES: [&str; 6] = [
    "impossible-nonnull-entry-check",
    "match-default-arm-always-executed",
    "match-expression-only-default-arm",
    "redundant-cast",
    "redundant-nullsafe-operator",
    "type-confirmation",
];

/// Returns `issues` without each one that is no error by itself and says what a test always gives, where a law states
/// the test or the tested expression holds one of `unstated`, the spans of the file's reads whose value no declared
/// type, written literal or narrowing states.
pub(crate) fn drop_allowed_decided_tests(
    issues: IssueCollection,
    program: &Program<'_>,
    unstated: &[Span],
) -> IssueCollection {
    if !issues.iter().any(|issue| is_one_of(issue, &DECIDED_TESTS) || is_one_of(issue, &DECIDED_VALUES)) {
        return issues;
    }

    let mut tests = Vec::new();
    let mut laws = Vec::new();
    collect(Node::Program(program), unstated, &mut tests, &mut laws);

    let inside = |spans: &[Span], at: Span| spans.iter().any(|span| (span.start..span.end).contains(&at.start));

    let allowed = |issue: &Issue| {
        issue.level != Level::Error
            && issue.primary_span().is_some_and(|at| {
                let decided = is_one_of(issue, &DECIDED_TESTS);
                ((decided || is_one_of(issue, &DECIDED_VALUES)) && inside(&tests, at))
                    || (decided && inside(&laws, at))
            })
    };

    issues.into_iter().filter(|issue| !allowed(issue)).collect()
}

fn is_one_of(issue: &Issue, codes: &[&str]) -> bool {
    issue.code.as_deref().is_some_and(|code| codes.contains(&code))
}

/// Adds to `tests` the span of each expression below `node` that is tested and holds one of `unstated`, and to `laws`
/// the span of each law.
fn collect(node: Node<'_, '_>, unstated: &[Span], tests: &mut Vec<Span>, laws: &mut Vec<Span>) {
    let tested = match node {
        Node::Binary(binary) => vec![binary.span()],
        Node::Conditional(conditional) => vec![conditional.condition.span()],
        Node::If(statement) => vec![statement.condition.span()],
        Node::While(statement) => vec![statement.condition.span()],
        Node::DoWhile(statement) => vec![statement.condition.span()],
        Node::PatternMatch(expression) => match_tests(expression),
        Node::NullSafePropertyAccess(access) => vec![access.span()],
        Node::NullSafeMethodCall(call) => vec![call.span()],
        Node::UnaryPrefix(unary) => vec![unary.span()],
        Node::Law(law) => {
            laws.push(law.span());

            Vec::new()
        }
        _ => Vec::new(),
    };

    if tested.iter().any(|test| unstated.iter().any(|read| test.start <= read.start && read.end <= test.end)) {
        tests.extend(tested);
    }

    node.visit_children(&mut |child| collect(child, unstated, tests, laws));
}

/// The subject of a `match` and what each of its arms tests it against.
fn match_tests(expression: &PatternMatch<'_>) -> Vec<Span> {
    let arms = expression.arms.iter().flat_map(|arm| match arm {
        PatternMatchArm::Pattern(arm) => {
            let guard = arm.guard.as_ref().map(|guard| guard.condition.span());

            std::iter::once(arm.pattern.span()).chain(guard).collect()
        }
        PatternMatchArm::Default(_) => Vec::new(),
    });

    std::iter::once(expression.expression.span()).chain(arms).collect()
}
