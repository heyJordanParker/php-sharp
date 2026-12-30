//! What is stored and what must be set: the names of a family's classes, the fields of a protected cookie's struct, and
//! the properties a creation sets.

use mago_hash::HashMap;
use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::ANY;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;
use super::Given;

impl Checker<'_> {
    /// Whether a direct modifier of the row `at` is `word`.
    pub(super) fn modified(&self, at: At, word: &[u8]) -> bool {
        self.parts(at).into_iter().any(|one| self.kind(one) == NodeKind::Modifier && self.text(self.name(one)) == word)
    }

    /// Refuses each field written `public`: a field is `private` or `protected`.
    pub(super) fn public_fields(&mut self) {
        for number in 1..self.declarations.members.len() {
            let declared = &self.declarations.members[number];
            let (at, field) = (declared.at, declared.field);
            if !field || at.file as usize >= self.tables.files.len() || self.library(at.file) {
                continue;
            }
            let written = self.member_rows(at, NodeKind::Modifier).find(|&one| self.text(self.name(one)) == b"public");
            if let Some(written) = written {
                self.found_once("semantics", written);
            }
        }
    }

    /// The name `[Key("…")]` gives the class of a family, and the row that gives it.
    fn key_of(&mut self, class: u32) -> Option<(Vec<u8>, At)> {
        for at in self.declarations.classes[class as usize].attributes.clone() {
            if self.is_data_attribute(at, b"Key")
                && let Some(&written) = self.attribute_arguments(at).first().and_then(|(_, values)| values.first())
                && let Some(name) = self.string_of(written)
            {
                return Some((name, at));
            }
        }

        None
    }

    /// Refuses a class of a family that has no name, and one with a name another class of the family has.
    pub(super) fn family_keys(&mut self) {
        let declared = self.declarations.classes.len() as u32;
        let mut families: HashMap<u32, Vec<u32>> = HashMap::default();
        for class in 1..declared {
            let row = &self.declarations.classes[class as usize];
            let (kind, at) = (row.kind, row.at);
            if kind != NodeKind::Class || at.file as usize >= self.tables.files.len() || self.modified(at, b"abstract")
            {
                continue;
            }
            let mut above = self.parents(class);
            above.push(class);
            for family in above {
                if self.class_has(family, b"Tag") {
                    families.entry(family).or_default().push(class);
                }
            }
        }
        for (family, classes) in families {
            let table = self.class_has(family, b"Table");
            let mut taken: HashMap<Vec<u8>, usize> = HashMap::default();
            let mut keys = Vec::new();
            for &class in &classes {
                let Some((name, at)) = self.key_of(class) else {
                    let at = self.declarations.classes[class as usize].at;
                    let at = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
                    self.found("invalid-struct", at);
                    continue;
                };
                *taken.entry(name.clone()).or_default() += 1;
                keys.push((name, at));
            }
            let mut seen: Vec<Vec<u8>> = Vec::new();
            for (name, at) in keys {
                let twins = taken.get(&name).is_some_and(|&times| times > 1);
                // A table's twins are each reported, and any other family's once, at the later one.
                if twins && (table || seen.contains(&name)) {
                    self.found("invalid-struct", at);
                }
                seen.push(name);
            }
        }
    }

    /// Refuses each field of the struct `value` that a protected cookie would store in the clear.
    pub(super) fn protected_cookie(&mut self, value: TypeId, at: At) {
        let class = (self.types.shape(value) == Shape::Class).then(|| self.types.all[value as usize].key);
        let Some(class) = class.filter(|&class| self.declarations.classes[class as usize].kind == NodeKind::Struct)
        else {
            self.found("invalid-struct", at);

            return;
        };
        for (_, member) in self.properties_of(class) {
            let held = self.value_of(member);
            let secret = self.types.shape(held) == Shape::Class && {
                let held = self.types.all[held as usize].key;

                self.text(self.declarations.classes[held as usize].name).ends_with(b"\\Secret")
            };
            if !secret {
                self.found("invalid-struct", at);
            }
        }
    }

    /// Whether a creation of its class must set the property `member`.
    fn must_set(&self, class: u32, member: u32) -> bool {
        let property = &self.declarations.members[member as usize];
        if property.sort != Sort::Property || property.is_static {
            return false;
        }
        let at = property.at;
        if at.file as usize >= self.tables.files.len() {
            return false;
        }
        let Some(written) = self.parts(at).first().copied() else {
            return false;
        };

        self.modified(written, b"required")
            || self.declarations.classes[class as usize].kind == NodeKind::Struct
                && self.modified(written, b"public")
                && self.initializes(written)
    }

    /// Whether the property written at `at` has an `init` hook and no initial value.
    fn initializes(&self, at: At) -> bool {
        let Some(hooks) = self.child(at, NodeKind::PropertyHookList) else {
            return false;
        };
        let init = self.parts(hooks).into_iter().any(|hook| {
            self.child(hook, NodeKind::LocalIdentifier).is_some_and(|one| self.text(self.name(one)) == b"init")
        });
        let valued = self
            .child(at, NodeKind::PropertyItem)
            .is_some_and(|item| self.child(item, NodeKind::PropertyConcreteItem).is_some());

        init && !valued && self.parts(at).last() == Some(&hooks)
    }

    /// The names `this.name = …` writes in the constructor of `class`.
    fn set_in_constructor(&mut self, class: u32) -> Vec<Name> {
        let short = self.short_name(self.declarations.classes[class as usize].name);
        let Some(&constructor) = self.declarations.classes[class as usize].members.get(&short) else {
            return Vec::new();
        };
        let at = self.declarations.members[constructor as usize].at;
        if at.file as usize >= self.tables.files.len() {
            return Vec::new();
        }
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut all = Vec::new();
        for row in at.row..end {
            let one = At { file: at.file, row };
            if self.kind(one) != NodeKind::Assignment {
                continue;
            }
            if let Some(target) = self.parts(one).first().copied()
                && self.kind(target) == NodeKind::PropertyAccess
                && let &[object, named] = self.parts(target).as_slice()
                && self.parts(object).first().is_some_and(|&this| self.text(self.name(this)) == b"this")
            {
                all.push(self.name(named));
            }
        }

        all
    }

    /// The values the object initializer of `at` sets on an `instance`, each checked against its property.
    pub(super) fn initializer(&mut self, at: At, instance: TypeId, given: &Given) {
        let Some(initializer) = self.child(at, NodeKind::ObjectInitializer) else {
            return;
        };
        for written in self.parts(initializer) {
            let &[named, value] = self.parts(written).as_slice() else {
                continue;
            };
            let called = self.name(named);
            let Some((member, own)) = self.find(instance, called) else {
                if self.types.shape(instance) == Shape::Class && !self.open(self.types.all[instance as usize].key) {
                    self.found("non-existent-property", written);
                }
                self.value(value, ANY);
                continue;
            };
            self.reach(member, true, written, "invalid-property-write");
            self.wrote(member);
            let held = self.value_of(member);
            let held = self.apply(held, &own);
            let wanted = self.apply(held, given);
            let got = self.value(value, wanted);
            let code = "invalid-property-assignment-value";
            self.take(got, wanted, value, code, code);
        }
    }

    /// Refuses a creation of `class` at `at` that leaves out a property it must set.
    pub(super) fn required_properties(&mut self, class: u32, at: At) {
        let mut set = Vec::new();
        if let Some(initializer) = self.child(at, NodeKind::ObjectInitializer) {
            for value in self.parts(initializer) {
                if let Some(named) = self.child(value, NodeKind::LocalIdentifier) {
                    set.push(self.name(named));
                }
            }
        }
        let mut classes = self.parents(class);
        classes.insert(0, class);
        for &one in &classes {
            set.extend(self.set_in_constructor(one));
        }
        let missing = classes.iter().any(|&one| {
            self.properties_of(one).into_iter().any(|(name, member)| !set.contains(&name) && self.must_set(one, member))
        });
        if missing {
            self.found("missing-required-property", at);
        }
    }
}
