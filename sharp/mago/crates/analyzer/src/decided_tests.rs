//! A check of PHP# code knows a value from its declared type, a literal written in the expression and the narrowing of
//! spec section 21. So a check that one of these values decides stands only where it also stands with each local and
//! named constant read by its declared type. What a law claims is the law's proof's to judge, so a law drops the checks
//! that say a test has one result, and keeps one that is an error by itself, as a pattern that never matches.

use mago_database::file::FileId;
use mago_reporting::Issue;
use mago_reporting::IssueCollection;
use mago_reporting::Level;
use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Node;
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

/// Whether `issue` is a check a value can decide, which is no error by itself.
pub(crate) fn a_value_can_decide(issue: &Issue) -> bool {
    issue.level != Level::Error && (is_one_of(issue, &DECIDED_TESTS) || is_one_of(issue, &DECIDED_VALUES))
}

/// Removes from `issues` each check a value can decide in `file` that `declared`, the issues of the same file with each
/// local and named constant read by its declared type, does not report at the same place.
pub(crate) fn drop_those_a_value_decides(issues: &mut IssueCollection, declared: &IssueCollection, file: FileId) {
    let at = |issue: &Issue| issue.primary_span();
    let stands = |issue: &Issue| declared.iter().any(|other| other.code == issue.code && at(other) == at(issue));

    *issues = std::mem::take(issues)
        .into_iter()
        .filter(|issue| {
            !a_value_can_decide(issue) || at(issue).is_none_or(|span| span.file_id != file) || stands(issue)
        })
        .collect();
}

/// Returns `issues` without each one that is no error by itself and says a test of a law has one result.
pub(crate) fn drop_decided_laws(issues: IssueCollection, program: &Program<'_>) -> IssueCollection {
    let decides = |issue: &Issue| issue.level != Level::Error && is_one_of(issue, &DECIDED_TESTS);
    if !issues.iter().any(decides) {
        return issues;
    }

    let mut laws = Vec::new();
    collect_laws(Node::Program(program), &mut laws);
    let inside = |at: Span| laws.iter().any(|law: &Span| (law.start..law.end).contains(&at.start));

    issues.into_iter().filter(|issue| !(decides(issue) && issue.primary_span().is_some_and(inside))).collect()
}

fn is_one_of(issue: &Issue, codes: &[&str]) -> bool {
    issue.code.as_deref().is_some_and(|code| codes.contains(&code))
}

/// Adds to `laws` the span of each law below `node`.
fn collect_laws(node: Node<'_, '_>, laws: &mut Vec<Span>) {
    if let Node::Law(law) = node {
        laws.push(law.span());
    }

    node.visit_children(&mut |child| collect_laws(child, laws));
}
