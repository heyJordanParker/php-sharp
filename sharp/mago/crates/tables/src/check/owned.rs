//! Whether a write changes what existed before the code that makes it, spec sections 12 and 28: a local is the code's
//! own only when the code made the value it holds.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::types::Shape;
use crate::types::TypeId;

/// Where the value a local holds came from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// The code made it, so writing into it changes nothing from before.
    Made,
    /// It is `this`.
    This,
    /// It is a parameter, which a write changes for the caller.
    Given,
    /// A call gave it, such as a row read from the database.
    Got,
    Other,
}

impl Origin {
    /// What a local holds that may hold either.
    pub(super) fn or(self, other: Self) -> Self {
        match (self, other) {
            _ if self == other => self,
            (Self::This, _) | (_, Self::This) => Self::This,
            (Self::Given, _) | (_, Self::Given) => Self::Given,
            _ => Self::Other,
        }
    }
}

impl Checker<'_> {
    /// Says the local just declared holds what the method was given.
    pub(super) fn given_to_the_method(&mut self) {
        if let Some(local) = self.locals.last_mut() {
            local.origin = Origin::Given;
        }
    }

    /// Where the value at `at` came from.
    pub(super) fn origin(&mut self, at: At) -> Origin {
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Instantiation => Origin::Made,
            NodeKind::UnaryPrefix if parts.len() == 2 && self.text(self.name(parts[0])) == b"await" => {
                self.origin(parts[1])
            }
            // A member of a collection gives back what was in it before.
            NodeKind::MethodCall | NodeKind::NullSafeMethodCall
                if parts.first().is_some_and(|&of| {
                    let of = self.type_at(of);
                    matches!(self.types.shape(of), Shape::List | Shape::Map | Shape::Set)
                }) =>
            {
                Origin::Other
            }
            NodeKind::MethodCall
            | NodeKind::NullSafeMethodCall
            | NodeKind::StaticMethodCall
            | NodeKind::FunctionCall => Origin::Got,
            NodeKind::Parenthesized => parts.first().map_or(Origin::Other, |&one| self.origin(one)),
            NodeKind::Conditional if parts.len() == 3 => {
                let then = self.origin(parts[1]);

                then.or(self.origin(parts[2]))
            }
            _ => match self.read(at) {
                Some(local) => self.locals[local].origin,
                None if self.is_this(at) => Origin::This,
                None => Origin::Other,
            },
        }
    }

    /// Where the object came from that changing the value at `at` changes.
    pub(super) fn written(&mut self, at: At) -> Origin {
        match self.holder(at) {
            Some(holder) => self.written(holder),
            None => self.origin(at),
        }
    }

    /// Whether changing the value at `at` changes nothing that existed before the locals from `floor` on did. A
    /// collection and a struct are copies their holder owns, and an object is only its own when the code made it.
    pub(super) fn owned(&mut self, at: At, floor: usize) -> bool {
        if let Some(local) = self.read(at) {
            let held = self.now.types[local];

            return local >= floor && (self.copied_value(held) || self.locals[local].origin == Origin::Made);
        }
        let parts = self.parts(at);
        match self.kind(at) {
            NodeKind::Instantiation => true,
            NodeKind::Parenthesized => parts.first().is_some_and(|&one| self.owned(one, floor)),
            _ => self.holder(at).is_some_and(|holder| self.owned(holder, floor)),
        }
    }

    /// Whether `at` names `this`.
    pub(super) fn is_this(&mut self, at: At) -> bool {
        if self.kind(at) != NodeKind::ConstantAccess {
            return false;
        }
        let full = self.parts(at).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(full);

        self.local(short).is_none() && self.text(short) == b"this"
    }

    /// Whether giving the value at `at` to a call gives it an object that existed before the locals from `floor` on did.
    pub(super) fn gives(&mut self, at: At, floor: usize) -> bool {
        let read = matches!(
            self.kind(at),
            NodeKind::ConstantAccess
                | NodeKind::PropertyAccess
                | NodeKind::NullSafePropertyAccess
                | NodeKind::ArrayAccess
                | NodeKind::MethodCall
                | NodeKind::NullSafeMethodCall
                | NodeKind::StaticMethodCall
                | NodeKind::FunctionCall
        );
        if !read || self.owned(at, floor) {
            return false;
        }
        let held = self.type_at(at);

        !self.copied_value(held)
    }

    /// What holds the value at `at`, when `at` names a collection or a struct inside it.
    pub(super) fn holder(&mut self, at: At) -> Option<At> {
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
    pub(super) fn type_at(&mut self, at: At) -> TypeId {
        if let Some(local) = self.read(at) {
            return self.now.types[local];
        }
        let parts = self.parts(at);
        match (self.kind(at), parts.as_slice()) {
            (NodeKind::ConstantAccess, _) if self.is_this(at) => self.this,
            (NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess, &[before, after]) => {
                let of = self.type_at(before);
                let of = self.types.without(of, crate::types::NULL);
                let called = self.name(after);
                // The walk already recorded this use.
                let uses = self.uses.len();
                let found = self.find(of, called);
                self.uses.truncate(uses);
                let held = found.map_or(crate::types::ANY, |(member, given)| {
                    let value = self.value_of(member);

                    self.apply(value, &given)
                });
                if self.readonly_object(of) { self.freeze(held) } else { held }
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
    pub(super) fn copied_value(&mut self, of: TypeId) -> bool {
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
