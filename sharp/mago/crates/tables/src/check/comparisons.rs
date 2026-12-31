//! A comparison of two values the code writes, which is always the same.

use mago_syntax::cst::NodeKind;

use super::Checker;
use super::Level;
use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;

/// A value the code writes out, directly or through a name that can hold no other.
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
            self.found_at("redundant-comparison", at, Level::Help);
        }
        // A condition that is always the same is refused as that.
        if operator == b"=="
            && self.condition_at != Some(at)
            && (self.read(first).is_some() || self.read(second).is_some())
        {
            if left == right {
                self.found_at("redundant-type-comparison", at, Level::Help);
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
            NodeKind::ConstantAccess => {
                let local = self.read(at)?;
                let value = self.locals[local].from?;
                let known = self.known_value(value)?;
                let kept = matches!(self.locals[local].fixed, Some(super::locals::Fixed::Const))
                    || !self.written_again(self.locals[local].name, value.file);

                kept.then_some(known)
            }
            NodeKind::PropertyAccess => {
                let &[on, named] = self.parts(at).as_slice() else {
                    return None;
                };
                let class = self.class_row(on)?;
                let called = self.name(named);
                let member = self.declarations.classes[class as usize].members.get(&called).copied()?;
                let declared = &self.declarations.members[member as usize];
                let (sort, row) = (declared.sort, declared.at);
                match sort {
                    Sort::Case => Some(Known::Case(class, called)),
                    Sort::Constant if (row.file as usize) < self.tables.files.len() => {
                        let end = self.tables.files[row.file as usize][row.row as usize].end;
                        let item = (row.row..end).map(|one| At { file: row.file, row: one }).find(|&one| {
                            self.kind(one) == NodeKind::ClassLikeConstantItem
                                && self.parts(one).first().is_some_and(|&first| self.name(first) == called)
                        })?;
                        let &[_, value] = self.parts(item).as_slice() else {
                            return None;
                        };

                        self.known_value(value)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Whether a row of `file` writes a local called `called` after declaring it, as a loop's step does, or passes it
    /// to a call, which may take it by reference.
    fn written_again(&mut self, called: Name, file: u32) -> bool {
        (0..self.tables.files[file as usize].len() as u32).map(|row| At { file, row }).any(|one| {
            matches!(
                self.kind(one),
                NodeKind::Assignment
                    | NodeKind::UnaryPostfix
                    | NodeKind::UnaryPrefix
                    | NodeKind::PositionalArgument
                    | NodeKind::NamedArgument
            ) && self.parts(one).into_iter().any(|part| {
                self.kind(part) == NodeKind::ConstantAccess
                    && self.parts(part).first().is_some_and(|&named| {
                        let full = self.name(named);

                        self.short_name(full) == called
                    })
            })
        })
    }
}
