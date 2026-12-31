//! How loud each report is. Only an error refuses a build.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Error,
    Warning,
    Help,
}

impl Checker<'_> {
    /// The level of `code` at `at`, which a comparison with `null` and a `readonly` hint raise or lower.
    pub(super) fn level(&self, code: &str, at: At) -> Level {
        match code {
            "avoid-catching-error" => Level::Warning,
            "redundant-comparison" if self.names_null(at) => Level::Warning,
            "incompatible-readonly-modifier" if self.kind(at) == NodeKind::ReadonlyHint => Level::Warning,
            "impossible-condition"
            | "match-arm-always-true"
            | "possibly-invalid-array-access"
            | "possibly-invalid-operand"
            | "possibly-null-iterator"
            | "possibly-null-operand"
            | "redundant-condition"
            | "redundant-null-coalesce"
            | "redundant-nullsafe-operator"
            | "unreachable-match-arm"
            | "unused-template-parameter" => Level::Warning,
            "redundant-comparison"
            | "redundant-type-comparison"
            | "unused-method"
            | "unused-property"
            | "write-only-property" => Level::Help,
            _ => Level::Error,
        }
    }

    /// Whether a `null` is written at or below `at`.
    fn names_null(&self, at: At) -> bool {
        let end = self.tables.files[at.file as usize][at.row as usize].end;

        (at.row..end)
            .map(|row| At { file: at.file, row })
            .any(|one| self.kind(one) == NodeKind::Literal && self.text(self.name(one)) == b"null")
    }
}
