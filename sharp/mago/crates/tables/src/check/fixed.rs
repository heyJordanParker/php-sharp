//! A text fixed at compile time, which selects one of a closed set of values, spec section 24.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TypeId;

/// A local that holds a text the code fixes, or a list of them.
pub(super) const NOTHING: u8 = 0;
pub(super) const ONE_TEXT: u8 = 1;
pub(super) const TEXTS: u8 = 2;

impl Checker<'_> {
    /// What a local given the value at `at` holds.
    pub(super) fn fixed_kind(&mut self, at: At) -> u8 {
        if self.fixed_by_itself(at) {
            ONE_TEXT
        } else if self.fixed_list(at) {
            TEXTS
        } else {
            NOTHING
        }
    }

    /// Refuses a comparison at `at` of the two sides, where one of them is fixed and the other a text.
    pub(super) fn selects(&mut self, at: At, left: (At, TypeId), right: (At, TypeId)) {
        let first = self.fixed(left.0);
        let second = self.fixed(right.0);
        let itself = |one: &Option<Vec<u32>>| one.as_ref().is_some_and(Vec::is_empty);
        let text = |checker: &mut Self, one: TypeId| checker.types.without(one, NULL) == TEXT;
        let (compared, callees) = if itself(&second) && text(self, left.1) {
            (left.0, Vec::new())
        } else if itself(&first) && text(self, right.1) {
            (right.0, Vec::new())
        } else if let Some(callees) = second
            && text(self, left.1)
        {
            (left.0, callees)
        } else if let Some(callees) = first
            && text(self, right.1)
        {
            (right.0, callees)
        } else {
            return;
        };
        self.selected(at, compared, callees);
    }

    /// A search of `receiver` for the first argument, as `contains` makes, and `equals` of two texts.
    pub(super) fn search_selects(&mut self, at: At, receiver: At, of: TypeId, called: Name, arguments: Option<At>) {
        let Some(&argument) = arguments.map(|list| self.parts(list)).as_deref().and_then(<[At]>::first) else {
            return;
        };
        let Some(&value) = self.parts(argument).last() else {
            return;
        };
        let of = self.types.without(of, NULL);
        if self.types.shape(of) == Shape::Map
            && let Some((member, _)) = self.extension(of, called)
            && let Some(first) = self.declarations.members[member as usize].parameters.first()
            && self.text(first.name) == b"key"
        {
            self.fixed_key(value);
        }
        let method = self.text(called);
        if of == TEXT && method == b"equals" {
            self.selects(at, (receiver, TEXT), (value, TEXT));
        } else if matches!(method, b"contains" | b"indexOf" | b"remove")
            && matches!(self.types.shape(of), Shape::List | Shape::Set)
            && self.types.without(self.types.argument(of, 0), NULL) == TEXT
        {
            if let Some(callees) = self.fixed(value) {
                self.selected(at, receiver, callees);
            } else if self.fixed_list(receiver) && self.kind(self.unwrapped(receiver)) == NodeKind::Array {
                self.selected(at, value, Vec::new());
            }
        }
    }

    /// Refuses at `at` that `compared` is matched against a fixed text, at once or, where methods compute it, once
    /// their effects are known.
    pub(super) fn selected(&mut self, at: At, compared: At, callees: Vec<u32>) {
        // A member's name comes from the code, and is no data.
        let member_name = self.kind(compared) == NodeKind::PropertyAccess
            && self.parts(compared).last().is_some_and(|&one| self.text(self.name(one)) == b"name");
        if member_name || self.library(at.file) || self.in_tests(at.file) {
            return;
        }
        if callees.is_empty() {
            self.found_once("invalid-operand", at);
        } else {
            self.effects.fixed.push((callees, at, "invalid-operand"));
        }
    }

    /// Refuses the key at `at` of a `Map` when the code fixes it, since such a key names a field of a fixed shape.
    /// Whether the key is fixed by itself.
    pub(super) fn fixed_key(&mut self, at: At) -> bool {
        if self.library(at.file) {
            return false;
        }
        match self.fixed(at) {
            Some(callees) if callees.is_empty() => {
                self.found_once("invalid-array-index", at);

                true
            }
            Some(callees) => {
                self.effects.fixed.push((callees, at, "invalid-array-index"));

                false
            }
            None => false,
        }
    }

    /// The methods through which `at` is a fixed text, none when it is fixed by itself. A call is fixed when its
    /// receiver and arguments are, with a text written among them.
    fn fixed(&mut self, at: At) -> Option<Vec<u32>> {
        let mut callees = Vec::new();
        let mut texts = 0;

        (self.fixed_through(at, &mut callees, &mut texts) && texts > 0).then_some(callees)
    }

    fn fixed_through(&mut self, at: At, callees: &mut Vec<u32>, texts: &mut usize) -> bool {
        let at = self.unwrapped(at);
        if self.fixed_by_itself(at) {
            *texts += 1;

            return true;
        }
        let parts = self.parts(at);
        if self.kind(at) != NodeKind::MethodCall || parts.len() < 3 {
            return false;
        }
        let called = self.name(parts[1]);
        let receiver = self.unwrapped(parts[0]);
        let member = if let Some(class) = self.class_row(receiver) {
            self.declarations.classes[class as usize].members.get(&called).copied()
        } else if self.fixed_through(receiver, callees, texts) {
            self.extension(TEXT, called).map(|found| found.0)
        } else {
            return false;
        };
        let Some(member) = member else {
            return false;
        };
        if self.value_of(member) != TEXT {
            return false;
        }
        callees.push(member);

        self.parts(parts[2])
            .into_iter()
            .all(|argument| self.parts(argument).last().is_some_and(|&value| self.fixed_through(value, callees, texts)))
    }

    /// Whether `at` is a literal, a constant, a backed case's `.value`, a local that holds one, or a join of them.
    pub(super) fn fixed_by_itself(&mut self, at: At) -> bool {
        let at = self.unwrapped(at);
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::LiteralString => true,
            NodeKind::CompositeString => {
                let end = self.tables.files[at.file as usize][at.row as usize].end;

                (at.row + 1..end).map(|row| At { file: at.file, row }).all(|one| {
                    self.kind(one) != NodeKind::BracedExpressionStringPart
                        || self
                            .parts(one)
                            .into_iter()
                            .all(|inner| self.kind(inner) == NodeKind::LiteralInteger || self.fixed_by_itself(inner))
                })
            }
            NodeKind::Binary if parts.len() == 3 && matches!(self.text(self.name(parts[1])), b"+" | b"??") => {
                self.fixed_by_itself(parts[0]) && self.fixed_by_itself(parts[2])
            }
            NodeKind::Conditional if parts.len() == 3 => {
                self.fixed_by_itself(parts[1]) && self.fixed_by_itself(parts[2])
            }
            NodeKind::ConstantAccess => self.read(at).is_some_and(|local| self.now.fixed[local] == ONE_TEXT),
            NodeKind::ArrayAccess if parts.len() == 2 => {
                self.read(parts[0]).is_some_and(|local| self.now.fixed[local] == TEXTS)
            }
            NodeKind::PropertyAccess if parts.len() == 2 => {
                let called = self.name(parts[1]);
                if let Some(class) = self.class_row(parts[0]) {
                    return self.declarations.classes[class as usize].members.get(&called).copied().is_some_and(
                        |member| {
                            self.declarations.members[member as usize].sort == Sort::Constant
                                && self.value_of(member) == TEXT
                        },
                    );
                }
                let case = self.parts(parts[0]);
                if self.text(called) != b"value" || self.kind(parts[0]) != NodeKind::PropertyAccess || case.len() != 2 {
                    return false;
                }
                let Some(class) = self.class_row(case[0]) else {
                    return false;
                };

                self.declarations.classes[class as usize]
                    .members
                    .get(&called)
                    .copied()
                    .is_some_and(|member| self.value_of(member) == TEXT)
            }
            _ => false,
        }
    }

    /// Whether `at` is a list written out of fixed texts, or a local that holds one.
    fn fixed_list(&mut self, at: At) -> bool {
        let at = self.unwrapped(at);
        if self.kind(at) == NodeKind::ConstantAccess {
            return self.read(at).is_some_and(|local| self.now.fixed[local] == TEXTS);
        }
        let elements = self.parts(at);

        self.kind(at) == NodeKind::Array
            && !elements.is_empty()
            && elements.into_iter().all(|element| {
                self.parts(element).first().is_some_and(|&one| {
                    self.kind(one) == NodeKind::ValueArrayElement
                        && self.parts(one).first().is_some_and(|&value| self.fixed_by_itself(value))
                })
            })
    }

    /// The class `at` names, when it is a class written as a value.
    pub(super) fn class_row(&mut self, at: At) -> Option<u32> {
        if self.kind(at) != NodeKind::ConstantAccess || self.read(at).is_some() {
            return None;
        }
        let full = self.name(*self.parts(at).first()?);

        self.class_named(full, at)
    }
}
