//! Spec section 6.4: a behavior runs a property's `get` and `set`, so it is a class that is a `Behavior<T>` of the
//! property's type, which each object creates with no arguments.

use mago_syntax::cst::NodeKind;

use super::Checker;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;

impl Checker<'_> {
    /// Refuses each behavior a property of the project names that its object can't create or run.
    pub(super) fn behaviors(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let at = self.declarations.classes[class as usize].at;
            if at.file as usize >= self.tables.files.len() {
                continue;
            }
            let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                let declared = &self.declarations.members[member as usize];
                let (sort, at) = (declared.sort, declared.at);
                if sort != Sort::Property || at.file as usize >= self.tables.files.len() {
                    continue;
                }
                for named in self.behaviors_of(at) {
                    self.behavior(class, member, named);
                }
            }
        }
    }

    /// The hints after the accessors of the property at `at`.
    fn behaviors_of(&self, at: At) -> Vec<At> {
        let rows = &self.tables.files[at.file as usize];
        let end = rows[at.row as usize].end;
        let Some(hooks) =
            (at.row + 1..end).find(|&row| self.kind(At { file: at.file, row }) == NodeKind::PropertyHookList)
        else {
            return Vec::new();
        };
        let mut behaviors = Vec::new();
        let mut row = rows[hooks as usize].end;
        while row < end && self.kind(At { file: at.file, row }) == NodeKind::Hint {
            behaviors.push(At { file: at.file, row });
            row = rows[row as usize].end;
        }

        behaviors
    }

    fn behavior(&mut self, class: u32, member: u32, named: At) {
        let written = self.hint(named, class, u32::MAX);
        if self.types.shape(written) != Shape::Class {
            return;
        }
        let made = self.types.all[written as usize].key;
        let declared = self.declarations.classes[made as usize].at;
        let kind = self.declarations.classes[made as usize].kind;
        let abstracted = self.sharp(made) && self.modified(declared, b"abstract");
        let own = self.declarations.classes[made as usize].name;
        let short = self.short_name(own);
        let constructor = self.declarations.classes[made as usize].members.get(&short).copied();
        let closed = constructor.is_some_and(|one| {
            let constructor = &self.declarations.members[one as usize];
            let required = constructor.parameters.iter().any(|one| !one.default && !one.variadic);

            required || constructor.private && made != class
        });
        let held = self.value_of(member);
        let Some(behavior) = self.prelude(b"Sharp\\Behavior") else {
            return;
        };
        let wanted = self.types.make(Shape::Class, behavior, &[held]);
        if kind != NodeKind::Class || abstracted || closed || !self.fits(written, wanted) {
            self.found("invalid-property-behavior", named);
        }
    }
}
