//! What comparisons say of an `int` local, and the ones that can only come out one way.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::types::INT;

use super::Checker;

/// The lowest and the highest value a local can hold.
pub(super) type Range = (i64, i64);

pub(super) const ALL: Range = (i64::MIN, i64::MAX);

impl Checker<'_> {
    /// The value of an integer literal.
    pub(super) fn integer(&self, at: At) -> Option<i64> {
        let written = match self.kind(at) {
            NodeKind::Literal => *self.parts(at).first()?,
            _ => at,
        };
        if self.kind(written) != NodeKind::LiteralInteger {
            return None;
        }

        std::str::from_utf8(self.text(self.name(written))).ok()?.parse().ok()
    }

    /// The range `condition` leaves an `int` local when it compares it to a literal and is `yes`.
    fn bound(&mut self, condition: At, yes: bool) -> Option<(usize, Range)> {
        let &[first, operator, second] = self.parts(condition).as_slice() else {
            return None;
        };
        let mut operator = self.text(self.name(operator)).to_vec();
        let (local, value) = match (self.read(first), self.integer(second)) {
            (Some(local), Some(value)) => (local, value),
            _ => {
                let (value, local) = (self.integer(first)?, self.read(second)?);
                for byte in &mut operator {
                    *byte = match *byte {
                        b'<' => b'>',
                        b'>' => b'<',
                        other => other,
                    };
                }

                (local, value)
            }
        };
        if self.now.types[local] != INT {
            return None;
        }
        let range = match (operator.as_slice(), yes) {
            (b">", true) | (b"<=", false) => (value.saturating_add(1), i64::MAX),
            (b">=", true) | (b"<", false) => (value, i64::MAX),
            (b"<", true) | (b">=", false) => (i64::MIN, value.saturating_sub(1)),
            (b"<=", true) | (b">", false) => (i64::MIN, value),
            (b"==", true) | (b"!=", false) => (value, value),
            // What is left of a range without one of its numbers is no range.
            (b"==", false) | (b"!=", true) => ALL,
            _ => return None,
        };

        Some((local, range))
    }

    /// Narrows each local `condition` compares, when it is `yes`.
    pub(super) fn narrow(&mut self, condition: At, yes: bool) {
        let parts = self.parts(condition);
        match self.kind(condition) {
            NodeKind::Parenthesized => {
                if let Some(&inner) = parts.first() {
                    self.narrow(inner, yes);
                }
            }
            NodeKind::UnaryPrefix if parts.len() == 2 && self.text(self.name(parts[0])) == b"!" => {
                self.narrow(parts[1], !yes);
            }
            NodeKind::Binary if parts.len() == 3 => {
                let operator = self.text(self.name(parts[1])).to_vec();
                if matches!(operator.as_slice(), b"&&" | b"||") {
                    if (operator == b"&&") == yes {
                        self.narrow(parts[0], yes);
                        self.narrow(parts[2], yes);
                    }
                } else if let Some((local, range)) = self.bound(condition, yes) {
                    let held = &mut self.now.ranges[local];
                    *held = (held.0.max(range.0), held.1.min(range.1));
                }
            }
            _ => {}
        }
    }

    /// Says when the values its local can hold decide the comparison `condition`. Returns whether it said so.
    pub(super) fn decided(&mut self, condition: At) -> bool {
        let (Some((local, yes)), Some((_, no))) = (self.bound(condition, true), self.bound(condition, false)) else {
            return false;
        };
        let held = self.now.ranges[local];
        let none = |range: Range| held.0.max(range.0) > held.1.min(range.1);
        if held == ALL || held.0 > held.1 || !(none(yes) || none(no)) {
            return false;
        }
        self.found_once("redundant-comparison", condition);
        self.found(if none(yes) { "impossible-condition" } else { "redundant-condition" }, condition);

        true
    }
}
