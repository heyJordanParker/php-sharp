//! Why a local never changes, and a `let` local that changes and is read nowhere.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::types::NULL;
use crate::types::Shape;

use super::Checker;

/// How the code uses a local that changes.
pub(super) struct Kept {
    pub read: bool,
    pub change: Option<At>,
    /// How many lambdas are around its declaration.
    pub lambdas: u32,
}

/// Why a local never changes, spec section 2.
#[derive(Clone, Copy)]
pub(super) enum Fixed {
    Const,
    /// A value a loop goes over.
    Each,
    Parameter,
}

impl Checker<'_> {
    /// A change of `local` at `at`. In a lambda the local outlives, the change is read.
    pub(super) fn changed(&mut self, local: usize, at: At) {
        if let Some(kept) = &mut self.locals[local].kept {
            if self.lambdas > kept.lambdas {
                kept.read = true;
            }
            kept.change = Some(at);
        }
    }

    pub(super) fn was_read(&self, local: usize) -> bool {
        self.locals[local].kept.as_ref().is_some_and(|kept| kept.read)
    }

    /// Takes back the read of `local` that evaluating it as what a change writes counted.
    pub(super) fn set_read(&mut self, local: usize, read: bool) {
        if let Some(kept) = &mut self.locals[local].kept {
            kept.read = read;
        }
    }

    /// Refuses the locals from the `count`th that lose their last change.
    pub(super) fn lost(&mut self, count: usize) {
        let lost: Vec<At> = self.locals[count..]
            .iter()
            .filter_map(|local| local.kept.as_ref())
            .filter(|kept| !kept.read)
            .filter_map(|kept| kept.change)
            .collect();
        for at in lost {
            self.found("write-only-local", at);
        }
    }

    /// Keeps that one of the locals the operands of `coalesce` read through `?.` isn't `null`.
    pub(super) fn one_of(&mut self, coalesce: At) {
        let mut operands = vec![coalesce];
        let mut group = Vec::new();
        let mut thrown = false;
        while let Some(one) = operands.pop() {
            let parts = self.parts(one);
            match self.kind(one) {
                NodeKind::Binary if parts.len() == 3 && self.text(self.name(parts[1])) == b"??" => {
                    operands.extend([parts[0], parts[2]]);
                }
                NodeKind::NullSafePropertyAccess => {
                    let Some(local) = parts.first().and_then(|&base| self.read(base)) else {
                        return;
                    };
                    group.push(local);
                }
                NodeKind::Throw => thrown = true,
                _ => return,
            }
        }
        if thrown && group.len() > 1 {
            self.either.push(group);
        }
    }

    /// Where every local of a group but one is `null`, the one left isn't.
    pub(super) fn last_one(&mut self) {
        for number in 0..self.either.len() {
            let mut left = self.either[number].iter().copied().filter(|&local| self.now.types[local] != NULL);
            if let (Some(local), None) = (left.next(), left.next()) {
                self.now.types[local] = self.types.without(self.now.types[local], NULL);
            }
        }
    }

    /// The local at the root of an index write's target.
    pub(super) fn index_root(&mut self, mut at: At) -> Option<usize> {
        let mut through = false;
        while matches!(self.kind(at), NodeKind::ArrayAccess | NodeKind::ArrayAppend) {
            at = *self.parts(at).first()?;
            through = true;
        }

        if through { self.read(at) } else { None }
    }

    /// Says why the local just declared never changes.
    pub(super) fn fix(&mut self, how: Fixed) {
        if let Some(local) = self.locals.last_mut() {
            local.fixed = Some(how);
        }
    }

    /// Refuses a write of `target` when it names no local at all, and says whether it did.
    pub(super) fn writes_no_local(&mut self, target: At) -> bool {
        if self.kind(target) != NodeKind::ConstantAccess || self.read(target).is_some() {
            return false;
        }
        let full = self.parts(target).first().map_or(0, |&one| self.name(one));
        let short = self.short_name(full);
        let this = self.text(short) == b"this";
        self.found(if this { "assignment-to-this" } else { "assignment-to-constant" }, target);

        true
    }

    /// Refuses an assignment of the local `local` that never changes. A `const` one is refused from its syntax alone.
    pub(super) fn assigns(&mut self, local: usize, at: At) {
        match self.locals[local].fixed {
            Some(Fixed::Parameter) => self.found("parameter-change", at),
            Some(Fixed::Each) => self.found("assignment-to-constant", at),
            Some(Fixed::Const) | None => {}
        }
    }

    /// Refuses a change of the collection the local `local` holds, when the local never changes.
    pub(super) fn changes_collection(&mut self, local: usize, at: At) {
        let held = self.types.without(self.now.types[local], NULL);
        if !matches!(self.types.shape(held), Shape::List | Shape::Map | Shape::Set) {
            return;
        }
        match self.locals[local].fixed {
            Some(Fixed::Parameter) => self.found("parameter-change", at),
            Some(Fixed::Const | Fixed::Each) => self.found("const-local-change", at),
            None => {}
        }
    }
}
