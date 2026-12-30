//! What a class takes from the classes and interfaces above it, spec sections 6.1 and 22.

use mago_syntax::cst::NodeKind;

use super::Checker;
use super::Given;
use crate::Name;
use crate::declarations::Access;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    pub(super) fn inheritance(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let declared = &self.declarations.classes[class as usize];
            let (at, outer, above) = (declared.at, declared.outer, declared.above.clone());
            if outer != class || at.file as usize >= self.tables.files.len() || self.library(at.file) {
                continue;
            }
            for hint in above {
                let above = self.hint(hint, class, u32::MAX);
                if self.types.shape(above) != Shape::Class {
                    continue;
                }
                let above = self.types.all[above as usize].key;
                if self.sharp(above) && self.modified(self.declarations.classes[above as usize].at, b"final") {
                    self.found("extend-final-class", hint);
                }
            }
            let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                self.replaces(class, member);
            }
            self.implements(class);
        }
    }

    fn sharp(&self, class: u32) -> bool {
        (self.declarations.classes[class as usize].at.file as usize) < self.tables.files.len()
    }

    fn declares(&self, member: u32, word: &[u8]) -> bool {
        let declared = &self.declarations.members[member as usize];
        if !self.sharp(declared.class) {
            return false;
        }
        match declared.sort {
            Sort::Method => self.modified(declared.at, word),
            _ => self.member_modified(declared.at, word),
        }
    }

    fn of_interface(&self, member: u32) -> bool {
        let owner = self.declarations.members[member as usize].class;

        self.declarations.classes[owner as usize].kind == NodeKind::Interface
    }

    /// Whether `member` is a method with no body.
    fn bodiless(&self, member: u32) -> bool {
        let declared = &self.declarations.members[member as usize];

        if !self.sharp(declared.class) {
            return declared.sort == Sort::Method && self.of_interface(member);
        }

        declared.sort == Sort::Method
            && self
                .child(declared.at, NodeKind::MethodBody)
                .is_some_and(|body| self.child(body, NodeKind::MethodAbstractBody).is_some())
    }

    /// Whether `member` is a property a subclass gives its value.
    fn unfilled(&self, member: u32) -> bool {
        let declared = &self.declarations.members[member as usize];
        if declared.sort != Sort::Property || declared.field || !self.sharp(declared.class) {
            return false;
        }

        self.declares(member, b"abstract")
            || self.of_interface(member)
                && self.member_rows(declared.at, NodeKind::ComputedProperty).next().is_none()
                && self.member_rows(declared.at, NodeKind::PropertyHookConcreteBody).next().is_none()
                && self.member_rows(declared.at, NodeKind::PropertyHookConcreteExpressionBody).next().is_none()
    }

    /// Whether no subclass replaces `member`: a PHP# member is closed unless it says otherwise.
    fn closed(&self, member: u32) -> bool {
        let declared = &self.declarations.members[member as usize];
        if self.of_interface(member) {
            return false;
        }
        if !self.sharp(declared.class) {
            return self.outside_closed(member);
        }
        if declared.sort == Sort::Constant {
            return self.declares(member, b"final");
        }

        !(self.declares(member, b"virtual")
            || self.declares(member, b"abstract")
            || self.declares(member, b"override") && !self.declares(member, b"final"))
    }

    /// How widely `member` is reached, from `private` up to `public`.
    fn width(&self, member: u32) -> u8 {
        let declared = &self.declarations.members[member as usize];
        if self.of_interface(member) {
            3
        } else if declared.private {
            0
        } else if declared.internal {
            1
        } else if self.declares(member, b"protected") || self.outside_protected(member) {
            2
        } else {
            3
        }
    }

    /// Checks the member `member` of `class` against the one it replaces.
    fn replaces(&mut self, class: u32, member: u32) {
        let declared = &self.declarations.members[member as usize];
        let (at, name, sort) = (declared.at, declared.name, declared.sort);
        let called = self.declarations.classes[class as usize].name;
        // A member the compiler gives stands at its class, and a constructor replaces none.
        if sort == Sort::Case
            || at == self.declarations.classes[class as usize].at
            || self.kind(at) == NodeKind::NamedConstructor
            || sort == Sort::Method && name == self.short_name(called)
        {
            return;
        }
        let own = self.instance(class);
        let mut above = Vec::new();
        for parent in self.above(own) {
            if self.types.shape(parent) != Shape::Class {
                continue;
            }
            if let Some((found, given)) = self.find(parent, name) {
                let found_one = &self.declarations.members[found as usize];
                if found_one.sort == sort && !found_one.private {
                    above.push((found, given));
                }
            }
        }
        let overrides = sort != Sort::Constant && self.declares(member, b"override");
        // A method with no body in an interface is implemented, and is replaced by nothing.
        if overrides
            && above.iter().all(|&(one, _)| self.of_interface(one) && self.bodiless(one))
            && !(above.is_empty() && self.open(class))
        {
            self.found("invalid-override-attribute", at);
        }
        let first = above.iter().position(|&(one, _)| !self.of_interface(one)).unwrap_or(0);
        if above.is_empty() {
            return;
        }
        let (replaced, mut given) = above.swap_remove(first);
        let closed = self.closed(replaced);
        let implements = self.of_interface(replaced) && self.bodiless(replaced);
        // A closed method's replacement is refused already, which `override` can't fix.
        let unfixable = sort == Sort::Method && closed;
        if sort != Sort::Constant && !overrides && !implements && !unfixable {
            self.found("missing-override-attribute", at);
        }
        match sort {
            Sort::Method => self.replaces_method(member, replaced, closed, &mut given),
            Sort::Property => {
                let one = &self.declarations.members[replaced as usize];
                let (set, owner, one_at, field) = (one.set, one.class, one.at, one.field);
                if closed || set == Access::Private {
                    self.found("override-final-property", at);
                }
                let changes = field || !self.sharp(owner) || self.member_written(one_at);
                if self.width(member) < self.width(replaced) {
                    self.found("incompatible-property-access", at);
                }
                let [mine, theirs] = self.both(member, replaced, &given);
                if !self.fits(mine, theirs) || changes && !self.fits(theirs, mine) {
                    self.found("incompatible-property-type", at);
                }
            }
            _ => {
                if closed {
                    self.found("override-final-constant", at);
                }
                if self.width(member) < self.width(replaced) {
                    self.found("incompatible-constant-access", at);
                }
                let [mine, theirs] = self.both(member, replaced, &given);
                if !self.fits(mine, theirs) {
                    self.found("incompatible-constant-type", at);
                }
            }
        }
    }

    /// The values of `member` and of the one it replaces.
    fn both(&mut self, member: u32, replaced: u32, given: &Given) -> [TypeId; 2] {
        let mine = self.value_of(member);
        let theirs = self.value_of(replaced);
        let theirs = self.apply(theirs, given);

        [self.thaw(mine), self.thaw(theirs)]
    }

    /// Reports the first way the method `member` is no replacement of `replaced`.
    fn replaces_method(&mut self, member: u32, replaced: u32, closed: bool, given: &mut Given) {
        let at = self.declarations.members[member as usize].at;
        if closed {
            return self.found("override-final-method", at);
        }
        if self.width(member) < self.width(replaced) {
            return self.found("incompatible-visibility", at);
        }
        // The parent's own type parameters read as the replacement's.
        for number in 0..self.declarations.members[replaced as usize].type_parameters().len() as u32 {
            let theirs = self.types.make(Shape::Parameter, (replaced << 8) | number, &[]);
            let mine = self.types.make(Shape::Parameter, (member << 8) | number, &[]);
            given.push((theirs, mine));
        }
        let counts = [member, replaced].map(|one| {
            let parameters = &self.declarations.members[one as usize].parameters;

            (parameters.len(), parameters.iter().filter(|one| !one.default && !one.variadic).count())
        });
        let [(mine, needed), (theirs, wanted)] = counts;
        if mine < theirs || needed > wanted {
            return self.found("incompatible-parameter-count", at);
        }
        for number in 0..theirs {
            let taken = self.parameter_of(member, number);
            let passed = self.parameter_of(replaced, number);
            let passed = self.apply(passed, given);
            let (taken, passed) = (self.thaw(taken), self.thaw(passed));
            if !self.fits(passed, taken) {
                return self.found("incompatible-parameter-type", at);
            }
        }
        let [mine, theirs] = self.both(member, replaced, given);
        if !self.fits(mine, theirs) {
            self.found("incompatible-return-type", at);
        }
    }

    /// Refuses a class that makes objects and leaves a method above it with no body.
    fn implements(&mut self, class: u32) {
        let declared = &self.declarations.classes[class as usize];
        let (at, kind) = (declared.at, declared.kind);
        if kind == NodeKind::Interface || self.modified(at, b"abstract") || self.open(class) {
            return;
        }
        let above = self.ancestors(class);
        let mut methods: Vec<Name> = Vec::new();
        let mut properties: Vec<Name> = Vec::new();
        for &one in &above {
            if !self.sharp(one) {
                methods.extend(self.outside_owed(one));
                continue;
            }
            for (&name, &member) in &self.declarations.classes[one as usize].members {
                if self.bodiless(member) {
                    methods.push(name);
                } else if self.unfilled(member) {
                    properties.push(name);
                }
            }
        }
        methods.sort_unstable();
        methods.dedup();
        properties.sort_unstable();
        properties.dedup();
        let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
        let all: Vec<u32> = std::iter::once(class).chain(above).collect();
        for name in methods {
            let filled = all.iter().any(|&one| match self.declarations.classes[one as usize].members.get(&name) {
                _ if !self.sharp(one) => self.outside_concrete(one, name),
                Some(&member) => !self.bodiless(member),
                None => false,
            });
            if !filled {
                self.found("unimplemented-abstract-method", named);
            }
        }
        for name in properties {
            let filled = all.iter().any(|&one| {
                let held = self.declarations.classes[one as usize].members.get(&name);
                held.is_some_and(|&member| !self.unfilled(member))
            });
            if !filled {
                self.found("unimplemented-abstract-property-hook", named);
            }
        }
    }
}
