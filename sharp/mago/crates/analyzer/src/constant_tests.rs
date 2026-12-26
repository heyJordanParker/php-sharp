//! A test of a named constant isn't flagged in a PHP# file, wherever it stands.

use mago_reporting::Issue;
use mago_reporting::IssueCollection;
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

/// Returns `issues` without each decided test whose tested expression reads one of `constants`, the spans of the named
/// constants the file reads. A constant is a setting somebody can change, so the code has to be right for each value.
pub(crate) fn drop_tests_of_constants(
    issues: IssueCollection,
    program: &Program<'_>,
    constants: &[Span],
) -> IssueCollection {
    if constants.is_empty() {
        return issues;
    }

    let mut tests = Vec::new();
    collect(Node::Program(program), constants, &mut tests);

    issues.into_iter().filter(|issue| !is_decided_test_in(issue, &tests)).collect()
}

fn is_decided_test_in(issue: &Issue, tests: &[Span]) -> bool {
    let decided = issue.code.as_deref().is_some_and(|code| DECIDED_TESTS.contains(&code));
    let inside = |at: Span| tests.iter().any(|test| (test.start..test.end).contains(&at.start));

    decided && issue.primary_span().is_some_and(inside)
}

/// Adds to `tests` the span of each expression below `node` that is tested and reads one of `constants`.
fn collect(node: Node<'_, '_>, constants: &[Span], tests: &mut Vec<Span>) {
    let tested = match node {
        Node::Binary(binary) => vec![binary.span()],
        Node::Conditional(conditional) => vec![conditional.condition.span()],
        Node::If(statement) => vec![statement.condition.span()],
        Node::While(statement) => vec![statement.condition.span()],
        Node::DoWhile(statement) => vec![statement.condition.span()],
        Node::PatternMatch(expression) => match_tests(expression),
        _ => Vec::new(),
    };

    if tested.iter().any(|test| constants.iter().any(|read| test.start <= read.start && read.end <= test.end)) {
        tests.extend(tested);
    }

    node.visit_children(&mut |child| collect(child, constants, tests));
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
