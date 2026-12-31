//! Which names are effects and where one may be written or kept, spec section 29.

use crate::check::Level;
use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    /// Refuses each name a `uses` writes that is no effect, each effect class that no abstract one declares, and each
    /// static that holds an effect object.
    pub(super) fn effect_declarations(&mut self) {
        // Reading hints and classes here checks no expression again.
        let counted = (self.report.unknown, self.report.why.clone());
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if matches!(
                    self.kind(at),
                    NodeKind::Method | NodeKind::NamedConstructor | NodeKind::FunctionHint | NodeKind::Extern
                ) && let Some(uses) = self.child(at, NodeKind::Uses)
                {
                    self.uses_names(at, uses);
                }
            }
        }
        self.loose_effect_classes();
        self.static_effects();
        (self.report.unknown, self.report.why) = counted;
    }

    /// The names of the `uses` at `uses`, which the row `of` writes.
    fn uses_names(&mut self, of: At, uses: At) {
        let what = self.kind(of);
        let bodied = matches!(what, NodeKind::Method | NodeKind::NamedConstructor)
            && self
                .child(of, NodeKind::MethodBody)
                .is_some_and(|body| self.child(body, NodeKind::MethodAbstractBody).is_none());
        let names = self.parts(uses);
        let beside = names.len() > 1;
        for &one in &names {
            let called = self.name(one);
            let none = self.text(called) == b"none";
            let any = what == NodeKind::Extern && self.text(called) == b"any";
            if none || any {
                // `none` on a method says nothing new, and neither goes beside another.
                if beside {
                    self.found("invalid-effect", one);
                } else if none && !matches!(what, NodeKind::FunctionHint | NodeKind::Extern) {
                    self.found_at("invalid-effect", one, Level::Warning);
                }
            } else if !bodied && !self.is_effect(called, one) {
                self.found("invalid-effect", one);
            }
        }
    }

    /// Whether `called` names an abstract effect class, or `Events`, the effect of `emit`.
    fn is_effect(&mut self, called: crate::Name, at: At) -> bool {
        let named = self.class_named(called, at).or_else(|| self.standard_effect(called));

        named.is_some_and(|class| {
            self.text(self.declarations.classes[class as usize].name) == b"Sharp\\Events" || self.declares_effect(class)
        })
    }

    pub(super) fn declares_effect(&mut self, class: u32) -> bool {
        let at = self.declarations.classes[class as usize].at;

        self.is_effect_class(class) && self.modified(at, b"abstract")
    }

    /// An effect class that isn't abstract extends an abstract one, which declares its members.
    fn loose_effect_classes(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let declared = &self.declarations.classes[class as usize];
            let (at, kind) = (declared.at, declared.kind);
            if kind != NodeKind::Class
                || at.file as usize >= self.tables.files.len()
                || !self.is_effect_class(class)
                || self.modified(at, b"abstract")
            {
                continue;
            }
            if !self.ancestors(class).into_iter().any(|above| self.declares_effect(above)) {
                let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
                self.found("invalid-effect", named);
            }
        }
    }

    /// A static outlives every binding, so it holds no effect object, alone or inside a collection.
    fn static_effects(&mut self) {
        for member in 0..self.declarations.members.len() as u32 {
            let one = &self.declarations.members[member as usize];
            let (sort, fixed, at) = (one.sort, one.is_static, one.at);
            if sort == Sort::Property && fixed && (at.file as usize) < self.tables.files.len() {
                let held = self.value_of(member);
                if self.holds_effect_object(held) {
                    self.found("effect-object-in-static", at);
                }
            }
        }
    }

    /// Whether a value of `of` is an object of an effect class, or holds one.
    pub(super) fn holds_effect_object(&mut self, of: TypeId) -> bool {
        let made = &self.types.all[of as usize];
        let (shape, key, arguments) = (made.shape, made.key, made.arguments.clone());

        (shape == Shape::Class && self.is_effect_class(key))
            || (shape != Shape::Function && arguments.into_iter().any(|one| self.holds_effect_object(one)))
    }
}
