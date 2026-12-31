//! `readonly`, spec section 13: what is read through a readonly value is readonly, nothing is written through it, and
//! it goes only where `readonly` is written.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NEVER;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    /// `of` as a `readonly` value holds it: each object in it is readonly. A value that never changes stays as it is.
    pub(super) fn freeze(&mut self, of: TypeId) -> TypeId {
        let made = &self.types.all[of as usize];
        let (shape, key, arguments) = (made.shape, made.key, made.arguments.clone());
        // A collection or a union holding one readonly object may hold writable ones too.
        if made.readonly && matches!(shape, Shape::Class | Shape::Object | Shape::Parameter) {
            return of;
        }
        match shape {
            Shape::Class if self.never_changes(key) => of,
            Shape::Class | Shape::Object | Shape::Parameter => self.types.frozen(of),
            Shape::List | Shape::Set | Shape::Map | Shape::Iterable | Shape::Tuple => {
                let frozen: Vec<TypeId> = arguments.iter().map(|&one| self.freeze(one)).collect();

                self.types.make(shape, key, &frozen)
            }
            Shape::Union => arguments.iter().fold(NEVER, |all, &one| {
                let one = self.freeze(one);
                self.types.unite(all, one)
            }),
            _ => of,
        }
    }

    fn never_changes(&self, class: u32) -> bool {
        let one = &self.declarations.classes[class as usize];

        matches!(one.kind, NodeKind::Struct | NodeKind::Enum) || self.text(one.name) == b"Sharp\\Class"
    }

    /// `of` as a writable value holds it, to find the members a readonly one has.
    pub(super) fn thaw(&mut self, of: TypeId) -> TypeId {
        let made = &self.types.all[of as usize];
        let (shape, key, arguments, readonly) = (made.shape, made.key, made.arguments.clone(), made.readonly);
        if !readonly {
            return of;
        }
        let thawed: Vec<TypeId> = arguments.iter().map(|&one| self.thaw(one)).collect();
        if shape == Shape::Union {
            return thawed.into_iter().fold(NEVER, |all, one| self.types.unite(all, one));
        }

        self.types.make(shape, key, &thawed)
    }

    /// Whether `of` is one readonly object, or nothing: a collection is a copy its holder may change.
    pub(super) fn readonly_object(&mut self, of: TypeId) -> bool {
        let of = self.types.without(of, NULL);
        let made = &self.types.all[of as usize];

        made.readonly && matches!(made.shape, Shape::Class | Shape::Object | Shape::Parameter | Shape::Union)
    }

    /// Whether `member` keeps `this` readonly: it says so, or the language runs it on readonly values.
    pub(super) fn readonly_method(&self, member: u32) -> bool {
        let one = &self.declarations.members[member as usize];
        let (at, called) = (one.at, one.name);
        if at.file as usize >= self.tables.files.len()
            || !matches!(self.kind(at), NodeKind::Method | NodeKind::Operator)
        {
            return false;
        }

        self.text(self.name(at)) == b"readonly"
            || self.operator(at)
            || matches!(self.text(called), b"hash" | b"toString")
    }

    pub(super) fn operator(&self, at: At) -> bool {
        self.kind(at) == NodeKind::Operator
            || self
                .parts(at)
                .into_iter()
                .any(|part| matches!(self.kind(part), NodeKind::BinaryOperator | NodeKind::UnaryPrefixOperator))
    }

    /// Whether a readonly object refuses a call of `member`: an instance method of PHP# or of plain PHP that doesn't
    /// keep `this` readonly.
    pub(super) fn frozen_refuses(&self, member: u32) -> bool {
        let one = &self.declarations.members[member as usize];

        one.sort == Sort::Method
            && !one.is_static
            && one.extends().is_none()
            && !self.never_changes(one.class)
            && !self.readonly_method(member)
    }

    /// Whether `at` is a property of a struct, which only its constructor gives a value.
    pub(super) fn of_struct(&mut self, at: At) -> bool {
        if !matches!(self.kind(at), NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess) {
            return false;
        }
        let Some(&object) = self.parts(at).first() else {
            return false;
        };
        let of = self.type_at(object);
        let held = self.types.without(of, NULL);
        let built = self.effects.building && self.is_this(object);

        !built
            && self.types.shape(held) == Shape::Class
            && self.declarations.classes[self.types.all[held as usize].key as usize].kind == NodeKind::Struct
    }

    /// Refuses a write into the slot at `at` when a readonly object or a struct holds it.
    pub(super) fn frozen_write(&mut self, at: At) {
        if self.in_readonly(at) || self.of_struct(at) {
            self.found("invalid-property-write", at);
        }
    }

    fn in_readonly(&mut self, at: At) -> bool {
        let parts = self.parts(at);
        match (self.kind(at), parts.as_slice()) {
            (NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess, &[object, _]) => {
                let of = self.type_at(object);
                if self.copied_value(of) && !matches!(self.types.shape(of), Shape::Any) {
                    return self.in_readonly(object);
                }

                self.readonly_object(of)
            }
            (NodeKind::ArrayAccess | NodeKind::ArrayAppend, &[array, ..]) => self.in_readonly(array),
            (NodeKind::Parenthesized, &[one]) => self.in_readonly(one),
            _ => false,
        }
    }

    /// Refuses each `readonly` before a type that reaches plain PHP or holds nothing that changes, and each method that
    /// drops the `readonly` of one it overrides.
    pub(super) fn readonly_declarations(&mut self) {
        // Reading hints and classes here checks no expression again.
        let counted = (self.report.unknown, self.report.why.clone());
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) == NodeKind::ReadonlyHint
                    && let Some(&hint) = self.parts(at).last()
                    && !self.keyword_hint(hint)
                {
                    let mut plain = false;
                    let changes = self.can_change(hint, &mut plain);
                    if plain || !changes {
                        self.found("incompatible-readonly-modifier", at);
                    }
                }
            }
        }
        for member in 0..self.declarations.members.len() as u32 {
            let one = &self.declarations.members[member as usize];
            let (sort, fixed, at, class, called) = (one.sort, one.is_static, one.at, one.class, one.name);
            if sort == Sort::Method
                && !fixed
                && (at.file as usize) < self.tables.files.len()
                && !self.readonly_method(member)
                && self.ancestors(class).into_iter().any(|above| {
                    let found = self.declarations.classes[above as usize].members.get(&called).copied();
                    found.is_some_and(|above| self.readonly_method(above))
                })
            {
                let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
                self.found("incompatible-readonly-modifier", named);
            }
        }
        (self.report.unknown, self.report.why) = counted;
    }

    /// Whether `hint` is a type a keyword names, which the parser's checks warn on before any class is known.
    fn keyword_hint(&self, hint: At) -> bool {
        match self.kind(hint) {
            NodeKind::Hint => self.parts(hint).first().is_none_or(|&one| self.keyword_hint(one)),
            NodeKind::LocalIdentifier | NodeKind::Identifier | NodeKind::GenericHint => false,
            NodeKind::NullableHint | NodeKind::UnionHint | NodeKind::TupleHint | NodeKind::FunctionHint => false,
            _ => true,
        }
    }

    /// Whether a value of `hint` holds an object a write could change. `plain` is set for a plain PHP class in it.
    fn can_change(&mut self, hint: At, plain: &mut bool) -> bool {
        let parts = self.parts(hint);
        match self.kind(hint) {
            NodeKind::Hint | NodeKind::NullableHint | NodeKind::ParenthesizedHint | NodeKind::TupleElementHint => {
                parts.iter().any(|&one| self.can_change(one, plain))
            }
            NodeKind::UnionHint | NodeKind::TupleHint => self.any_change(parts, plain),
            NodeKind::FunctionHint => false,
            NodeKind::GenericHint => {
                let called = parts.first().map_or(0, |&one| self.name(one));
                let short = self.short_name(called);
                let collection = matches!(self.text(short), b"List" | b"Set" | b"Map" | b"Iterable");
                let given = parts.get(1).map(|&list| self.parts(list)).unwrap_or_default();
                let held = self.any_change(given, plain);
                if collection { held } else { self.class_changes(called, hint, plain) }
            }
            NodeKind::LocalIdentifier | NodeKind::Identifier => {
                let called = self.name(hint);
                self.class_changes(called, hint, plain)
            }
            _ => false,
        }
    }

    /// Reads every hint of `hints`, so each plain PHP class among them is seen.
    fn any_change(&mut self, hints: Vec<At>, plain: &mut bool) -> bool {
        let mut any = false;
        for one in hints {
            any |= self.can_change(one, plain);
        }

        any
    }

    fn class_changes(&mut self, called: crate::Name, at: At, plain: &mut bool) -> bool {
        let short = self.short_name(called);
        if matches!(self.text(short), b"int" | b"string" | b"bool" | b"float" | b"null" | b"never") {
            return false;
        }
        let Some(class) = self.class_named(called, at) else {
            return true;
        };
        let full = self.declarations.classes[class as usize].name;
        *plain |= self.outside.contains_key(&class) && !self.text(full).starts_with(b"Sharp\\");

        !self.never_changes(class)
    }
}
