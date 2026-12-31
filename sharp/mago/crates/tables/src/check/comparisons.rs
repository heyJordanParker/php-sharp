//! A comparison of two values the code writes, which is always the same.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;

/// A value the code writes out, or an enum's case.
#[derive(PartialEq)]
enum Known {
    Int(i64),
    Float(Vec<u8>),
    Text(Vec<u8>),
    Bool(bool),
    Null,
    Case(u32, u32),
}

impl Checker<'_> {
    /// Refuses the comparison at `at` when both of its sides are written values of one kind. Where one side is a local,
    /// its `==` also says whether the local can be what it is compared with.
    pub(super) fn compares_written(&mut self, at: At, first: At, operator: &[u8], second: At) {
        let (Some(left), Some(right)) = (self.known_value(first), self.known_value(second)) else {
            return;
        };
        if std::mem::discriminant(&left) != std::mem::discriminant(&right) {
            return;
        }
        if !self.report.found.iter().any(|one| one.file == at.file && one.row == at.row) {
            self.found("redundant-comparison", at);
        }
        // A condition that is always the same is refused as that.
        if operator == b"=="
            && self.condition_at != Some(at)
            && (self.read(first).is_some() || self.read(second).is_some())
        {
            if left == right {
                self.found("redundant-type-comparison", at);
            } else {
                self.found("impossible-type-comparison", at);
            }
        }
    }

    fn known_value(&mut self, at: At) -> Option<Known> {
        let at = self.unwrapped(at);
        if let Some(number) = self.integer(at) {
            return Some(Known::Int(number));
        }
        match self.kind(at) {
            NodeKind::LiteralFloat => Some(Known::Float(self.text(self.name(at)).to_vec())),
            NodeKind::LiteralString => {
                let written = self.text(self.name(at));

                Some(Known::Text(written.get(1..written.len().saturating_sub(1))?.to_vec()))
            }
            NodeKind::CompositeString => {
                let end = self.tables.files[at.file as usize][at.row as usize].end;
                let mut written = Vec::new();
                for row in at.row + 1..end {
                    let one = At { file: at.file, row };
                    match self.kind(one) {
                        NodeKind::InterpolatedString | NodeKind::StringPart => {}
                        NodeKind::LiteralStringPart => written.extend_from_slice(self.text(self.name(one))),
                        _ => return None,
                    }
                }

                Some(Known::Text(written))
            }
            NodeKind::Literal => match self.text(self.name(at)) {
                b"true" => Some(Known::Bool(true)),
                b"false" => Some(Known::Bool(false)),
                b"null" => Some(Known::Null),
                _ => None,
            },
            NodeKind::PropertyAccess => {
                let &[on, named] = self.parts(at).as_slice() else {
                    return None;
                };
                let class = self.class_row(on)?;
                let called = self.name(named);
                let member = self.declarations.classes[class as usize].members.get(&called).copied()?;

                (self.declarations.members[member as usize].sort == Sort::Case).then_some(Known::Case(class, called))
            }
            _ => None,
        }
    }
}
