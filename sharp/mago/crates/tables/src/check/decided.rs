//! A check knows a value from its declared type, a literal written in the expression and a test of it. So a check that
//! a value decides stands only where it also stands with each local read by its declared type.

use super::Checker;
use super::Found;

/// The checks a value can decide. `impossible-type-comparison` and its like are errors by themselves where they test a
/// pattern, so a comparison reports them only for what is written.
const DECIDED: [&str; 12] = [
    "impossible-condition",
    "match-arm-always-true",
    "match-default-arm-always-executed",
    "match-expression-only-default-arm",
    "redundant-cast",
    "redundant-comparison",
    "redundant-condition",
    "redundant-logical-operation",
    "redundant-null-coalesce",
    "redundant-nullsafe-operator",
    "redundant-type-comparison",
    "unreachable-match-arm",
];

fn decided(found: &Found) -> bool {
    DECIDED.contains(&found.code)
}

impl Checker<'_> {
    /// Reads the body `read` reads, a second time by declared types when it holds a check a value can decide. A law
    /// states what always holds, which its proof judges, so it keeps none of those checks.
    pub(super) fn judged(&mut self, law: bool, read: impl Fn(&mut Self)) {
        let before = self.report.found.len();
        read(self);
        if !self.report.found[before..].iter().any(decided) {
            return;
        }
        let first = self.report.found.split_off(before);
        let second = if law {
            Vec::new()
        } else {
            self.declared_read = true;
            read(self);
            self.declared_read = false;
            self.report.found.split_off(before)
        };
        let stands = |one: &Found| {
            !decided(one)
                || second.iter().any(|other| (other.code, other.file, other.row) == (one.code, one.file, one.row))
        };
        self.report.found.extend(first.into_iter().filter(stands));
    }
}
