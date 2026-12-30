//! Whether a write changes what existed before the code that makes it, spec sections 12 and 28: a local is the code's
//! own only when the code made the value it holds.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    /// Whether the value at `at` is an object the code makes there, or one a local of its own holds.
    pub(super) fn made(&mut self, at: At) -> bool {
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Instantiation => true,
            NodeKind::Parenthesized => parts.first().is_some_and(|&one| self.made(one)),
            NodeKind::Conditional if parts.len() == 3 => self.made(parts[1]) && self.made(parts[2]),
            _ => self.read(at).is_some_and(|local| self.locals[local].made),
        }
    }

    /// Whether changing the value at `at` changes nothing that existed before the locals from `floor` on did. A
    /// collection and a struct are copies their holder owns, and an object is only its own when the code made it.
    pub(super) fn owned(&mut self, at: At, floor: usize) -> bool {
        if let Some(local) = self.read(at) {
            let held = self.now.types[local];

            return local >= floor && (self.copied_value(held) || self.locals[local].made);
        }
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Instantiation => true,
            NodeKind::Parenthesized => parts.first().is_some_and(|&one| self.owned(one, floor)),
            _ => self.holder(at).is_some_and(|holder| self.owned(holder, floor)),
        }
    }

    /// Whether the value at `at` is `this`, or a value `this` holds.
    pub(super) fn of_this(&mut self, at: At) -> bool {
        if self.kind(at) == NodeKind::ConstantAccess {
            let full = self.parts(at).first().map_or(0, |&one| self.name(one));
            let short = self.short_name(full);

            return self.local(short).is_none() && self.text(short) == b"this";
        }

        self.holder(at).is_some_and(|holder| self.of_this(holder))
    }

    /// What holds the value at `at`, when `at` names a collection or a struct inside it.
    fn holder(&mut self, at: At) -> Option<At> {
        if !matches!(self.kind(at), NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess | NodeKind::ArrayAccess)
        {
            return None;
        }
        let held = self.type_at(at);
        if !self.copied_value(held) {
            return None;
        }

        self.parts(at).first().copied()
    }

    /// The type of the local, property or element at `at`, without checking it again.
    fn type_at(&mut self, at: At) -> TypeId {
        if let Some(local) = self.read(at) {
            return self.now.types[local];
        }
        let parts = self.parts(at);
        match (self.kind(at), parts.as_slice()) {
            (NodeKind::ConstantAccess, _) if self.of_this(at) => self.this,
            (NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess, &[before, after]) => {
                let of = self.type_at(before);
                let of = self.types.without(of, crate::types::NULL);
                let called = self.name(after);
                // The walk already recorded this use.
                let uses = self.uses.len();
                let found = self.find(of, called);
                self.uses.truncate(uses);
                found.map_or(crate::types::ANY, |(member, given)| {
                    let value = self.value_of(member);

                    self.apply(value, &given)
                })
            }
            (NodeKind::ArrayAccess, &[before, _]) => {
                let of = self.type_at(before);
                match self.types.shape(of) {
                    Shape::List | Shape::Set => self.types.argument(of, 0),
                    Shape::Map => self.types.argument(of, 1),
                    _ => crate::types::ANY,
                }
            }
            _ => crate::types::ANY,
        }
    }

    /// Whether a value of `of` is copied where it goes, rather than shared as an object is.
    fn copied_value(&mut self, of: TypeId) -> bool {
        match self.types.shape(of) {
            Shape::Any | Shape::Parameter | Shape::Variable => false,
            Shape::Class => {
                let class = self.types.all[of as usize].key;

                self.declarations.classes[class as usize].kind == NodeKind::Struct
            }
            Shape::Union => {
                let all = self.types.all[of as usize].arguments.clone();

                all.into_iter().all(|one| self.copied_value(one))
            }
            _ => true,
        }
    }
}
