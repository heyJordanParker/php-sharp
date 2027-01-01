//! What a class takes from the classes and interfaces above it, spec sections 6.1 and 22.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use super::Checker;
use super::Given;
use crate::Name;
use crate::declarations::Access;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::INT;
use crate::types::Shape;
use crate::types::TypeId;

impl Checker<'_> {
    pub(super) fn inheritance(&mut self) {
        for at in self.declarations.clashes.clone() {
            if !self.library(at.file) {
                self.found("named-constructor-clash", at);
            }
        }
        // Each namespace, and each one it stands in.
        let mut namespaces: HashSet<Vec<u8>> = HashSet::default();
        for &namespace in self.declarations.namespaces.values() {
            let text = self.tables.names.text(namespace);
            namespaces.extend(
                (0..=text.len()).filter(|&end| end == text.len() || text[end] == b'\\').map(|end| text[..end].to_vec()),
            );
        }
        for class in 1..self.declarations.classes.len() as u32 {
            let declared = &self.declarations.classes[class as usize];
            let (at, outer, above) = (declared.at, declared.outer, declared.above.clone());
            if outer != class || at.file as usize >= self.tables.files.len() || self.library(at.file) {
                continue;
            }
            let kind = self.declarations.classes[class as usize].kind;
            let called = self.declarations.classes[class as usize].name;
            if namespaces.contains(self.text(called)) {
                self.found("name-already-in-use", at);
            }
            if kind != NodeKind::Interface {
                self.ambiguous(class, at);
            }
            for hint in above {
                let above = self.hint(hint, class, u32::MAX);
                if self.types.shape(above) != Shape::Class {
                    continue;
                }
                let above = self.types.all[above as usize].key;
                let [fixed, frozen, listed] = self.outside_declared(above);
                let above_kind = self.declarations.classes[above as usize].kind;
                // An enum is no class to stand on, and an enum stands on no class.
                if listed || above_kind == NodeKind::Enum || kind == NodeKind::Enum && above_kind == NodeKind::Class {
                    self.found("invalid-implement", hint);
                } else if fixed
                    || self.sharp(above) && self.modified(self.declarations.classes[above as usize].at, b"final")
                {
                    self.found("extend-final-class", hint);
                } else if frozen {
                    self.found("invalid-extend", hint);
                }
            }
            self.reached_twice(class, at);
            if kind == NodeKind::Enum {
                self.case_values(at);
            }
            if kind == NodeKind::Class {
                self.calls_super(class);
                self.keeps_required(class);
            }
            let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                self.replaces(class, member);
            }
            self.implements(class);
        }
    }

    pub(super) fn sharp(&self, class: u32) -> bool {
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
        if declared.sort == Sort::Constant || self.tables.plain(declared.at.file) {
            return self.declares(member, b"final");
        }

        !(self.declares(member, b"virtual")
            || self.declares(member, b"abstract")
            || self.declares(member, b"override") && !self.declares(member, b"final"))
    }

    /// The accessors written on `member`, a PHP# property with no `set` among them, and whether one has a body.
    fn unset_accessors(&self, member: u32) -> Option<bool> {
        let declared = &self.declarations.members[member as usize];
        if declared.sort != Sort::Property || !self.sharp(declared.class) {
            return None;
        }
        let at = declared.at;
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let list = (at.row..end)
            .map(|row| At { file: at.file, row })
            .find(|&one| self.kind(one) == NodeKind::PropertyHookList)?;
        let set = self.parts(list).into_iter().any(|hook| {
            self.child(hook, NodeKind::LocalIdentifier).is_some_and(|named| self.text(self.name(named)) != b"get")
        });
        let bodied = (list.row..self.tables.files[at.file as usize][list.row as usize].end)
            .any(|row| self.kind(At { file: at.file, row }) == NodeKind::PropertyHookConcreteBody);

        (!set).then_some(bodied)
    }

    /// Refuses each name of a header through which its class inherits from itself, and takes it out of the header, so
    /// every walk up the classes ends.
    pub(crate) fn cycles(&mut self) {
        let mut back = Vec::new();
        for class in 1..self.declarations.classes.len() as u32 {
            if self.declarations.classes[class as usize].at.file as usize >= self.tables.files.len() {
                continue;
            }
            for hint in self.declarations.classes[class as usize].above.clone() {
                if self.named_above(hint, class).is_some_and(|above| self.stands_above(class, above)) {
                    self.found("invalid-extend", hint);
                    back.push((class, hint));
                }
            }
        }
        for (class, hint) in back {
            self.declarations.classes[class as usize].above.retain(|&one| one != hint);
        }
    }

    /// The class the name `hint` of the header of `class` names.
    fn named_above(&mut self, hint: At, class: u32) -> Option<u32> {
        let named = self.hint(hint, class, u32::MAX);
        let made = &self.types.all[named as usize];

        (made.shape == Shape::Class).then_some(made.key)
    }

    /// Whether `class` is `from` or stands above it.
    fn stands_above(&mut self, class: u32, from: u32) -> bool {
        let mut next = vec![from];
        let mut seen = HashSet::default();
        while let Some(one) = next.pop() {
            if one == class {
                return true;
            }
            if seen.insert(one) {
                for hint in self.declarations.classes[one as usize].above.clone() {
                    next.extend(self.named_above(hint, one));
                }
            }
        }

        false
    }

    /// Refuses the class `class` when its header reaches one generic class or interface with two sets of types.
    fn reached_twice(&mut self, class: u32, at: At) {
        let own = self.instance(class);
        let mut next = self.above(own);
        let mut reached: HashMap<u32, TypeId> = HashMap::default();
        let mut refused: Vec<u32> = Vec::new();
        while let Some(one) = next.pop() {
            if self.types.shape(one) != Shape::Class {
                continue;
            }
            let above = self.types.all[one as usize].key;
            if let Some(&other) = reached.get(&above) {
                if other != one && !refused.contains(&above) {
                    refused.push(above);
                    self.found("invalid-implement", at);
                }
                continue;
            }
            reached.insert(above, one);
            next.extend(self.above(one));
        }
    }

    /// Refuses the class `class` when two of what stands above it each give one method a body, and it writes none.
    fn ambiguous(&mut self, class: u32, at: At) {
        let above = self.ancestors(class);
        let givers: Vec<u32> = above
            .iter()
            .copied()
            .filter(|&one| self.declarations.classes[one as usize].kind == NodeKind::Interface && self.sharp(one))
            .collect();
        if givers.is_empty() {
            return;
        }
        let mut given: HashMap<Name, Vec<u32>> = HashMap::default();
        for &giver in &givers {
            for (&name, &member) in &self.declarations.classes[giver as usize].members {
                let declared = &self.declarations.members[member as usize];
                if declared.sort == Sort::Method && !declared.is_static && !self.bodiless(member) {
                    given.entry(name).or_default().push(giver);
                }
            }
        }
        for (name, mut from) in given {
            if self.declarations.classes[class as usize].members.contains_key(&name) {
                continue;
            }
            // What an interface below another gives stands before the other's.
            let below: Vec<Vec<u32>> = from.iter().map(|&one| self.ancestors(one)).collect();
            from.retain(|one| !below.iter().any(|all| all.contains(one)));
            let parent = above.iter().any(|&one| {
                self.declarations.classes[one as usize].kind == NodeKind::Class
                    && self.declarations.classes[one as usize].members.contains_key(&name)
            });
            if from.len() + usize::from(parent) > 1 {
                return self.found("ambiguous-inherited-member", at);
            }
        }
    }

    /// How widely `member` is reached, from `private` up to `public`.
    /// Whether the property `member` is written by `init`, and how far what writes it reaches, or none when nothing
    /// writes it once its object is created.
    fn writes(&self, member: u32) -> Option<(bool, u8)> {
        let declared = &self.declarations.members[member as usize];
        let at = declared.at;
        let width = self.width(member);
        if !self.sharp(declared.class) {
            return Some((false, width));
        }
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let Some(list) = (at.row..end)
            .map(|row| At { file: at.file, row })
            .find(|&one| self.kind(one) == NodeKind::PropertyHookList)
        else {
            return Some((false, width));
        };
        self.parts(list).into_iter().find_map(|hook| {
            let named = self.child(hook, NodeKind::LocalIdentifier)?;
            let init = match self.text(self.name(named)) {
                b"set" => false,
                b"init" => true,
                _ => return None,
            };
            let level = if self.modified(hook, b"private") {
                0
            } else if self.modified(hook, b"internal") {
                1
            } else if self.modified(hook, b"protected") {
                2
            } else {
                width
            };

            Some((init, level.min(width)))
        })
    }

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
            // A replaced member keeps its parent's name, and PHP#'s own are written in camel case.
            let written = self.text(name);
            // An operator's name is no word.
            let word = written.first().is_some_and(u8::is_ascii_alphabetic) && !written.starts_with(b"operator");
            if sort == Sort::Method && word && !mago_casing::is_camel_case(written) {
                self.found("method-name-case", at);
            }

            return;
        }
        let (replaced, mut given) = above.swap_remove(first);
        let closed = self.closed(replaced);
        // An interface's property holds nothing, so a class's own implements it.
        let implements = self.of_interface(replaced) && (sort == Sort::Property || self.bodiless(replaced));
        // A closed method's replacement is refused already, which `override` can't fix.
        let unfixable = sort == Sort::Method && closed;
        if sort != Sort::Constant && !overrides && !implements && !unfixable && !self.tables.plain(at.file) {
            self.found("missing-override-attribute", at);
        }
        let [mine, theirs] = [member, replaced].map(|one| self.declarations.members[one as usize].is_static);
        if sort != Sort::Constant && !unfixable && mine != theirs {
            self.found("incompatible-static-modifier", at);
            if sort == Sort::Method {
                return;
            }
        }
        let named = |one: u32| self.kind(self.declarations.members[one as usize].at) == NodeKind::NamedConstructor;
        if sort == Sort::Method
            && self.sharp(self.declarations.members[replaced as usize].class)
            && named(member) != named(replaced)
        {
            return self.found("named-constructor-clash", at);
        }
        match sort {
            Sort::Method => {
                let reported = self.report.found.len();
                self.replaces_method(member, replaced, closed, &mut given);
                // It has to stand in for the method of each class and interface it has that name from.
                for (other, mut given) in above {
                    if other == replaced {
                        continue;
                    }
                    let found = self.report.found.len();
                    self.replaces_method(member, other, false, &mut given);
                    for one in self.report.found.split_off(found) {
                        if !self.report.found[reported..].iter().any(|had| had.code == one.code) {
                            self.report.found.push(one);
                        }
                    }
                }
            }
            Sort::Property => {
                let one = &self.declarations.members[replaced as usize];
                let (set, owner, one_at, field) = (one.set, one.class, one.at, one.field);
                // A field with no accessor is closed to nothing: a subclass's own takes its place.
                if !field && (closed || set == Access::Private || self.declares(replaced, b"final")) {
                    self.found("override-final-property", at);
                }
                let changes = field || !self.sharp(owner) || self.member_written(one_at);
                // A property with a `get` alone and no body keeps what it was built with, and one that computes it
                // has nowhere to store what the class it replaces writes.
                let [mine, theirs] = [member, replaced].map(|one| self.unset_accessors(one));
                let interface = self.of_interface(replaced);
                let unwritable =
                    !interface && theirs.is_none() && (mine == Some(false) || mine.is_some() && !self.sharp(owner));
                let writes = self.writes(member);
                let stated = self.writes(replaced);
                // An override keeps or widens what may write, and an interface's `set` or `init` is given as such.
                let narrowed = match (writes, stated) {
                    _ if !self.sharp(owner) => false,
                    (Some((init, level)), Some((as_init, at_least))) if interface => {
                        init != as_init || level < at_least
                    }
                    (None, Some(_)) => interface,
                    (Some((_, level)), Some((_, at_least))) => level < at_least,
                    _ => false,
                };
                if self.width(member) < self.width(replaced) || unwritable || narrowed {
                    self.found("incompatible-property-access", at);
                }
                // An abstract property stores nothing, so it is not readonly.
                let stored = !(self.sharp(owner)
                    && self.parts(one_at).first().is_some_and(|&written| self.modified(written, b"abstract")));
                if !interface && (mine == Some(false)) != (stored && theirs == Some(false)) {
                    self.found("incompatible-readonly-modifier", at);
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
                if self.of_interface(replaced) && self.width(member) < 3 {
                    self.found("incompatible-constant-visibility", at);
                } else if self.width(member) < self.width(replaced) {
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
        // A named argument goes to the same parameter through every class.
        let renamed = (0..theirs).any(|number| {
            let [mine, theirs] =
                [member, replaced].map(|one| self.declarations.members[one as usize].parameters[number].name);

            mine != theirs
        });
        // Plain PHP has no `async`, so only two PHP# methods can differ in it.
        let written = [member, replaced].map(|one| self.declarations.members[one as usize].at);
        if written.iter().all(|one| (one.file as usize) < self.tables.files.len())
            && self.modified(written[0], b"async") != self.modified(written[1], b"async")
        {
            self.found("incompatible-async-modifier", at);
        }
        if renamed {
            self.found("incompatible-parameter-name", at);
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

    /// Refuses a class below a `required` constructor that leaves it out, or declares one `new Self` can't call.
    fn keeps_required(&mut self, class: u32) {
        let declared = &self.declarations.classes[class as usize];
        let (at, called) = (declared.at, declared.name);
        let own = self.instance(class);
        let Some(parent) = self.above(own).into_iter().find(|&one| {
            self.types.shape(one) == Shape::Class
                && self.declarations.classes[self.types.all[one as usize].key as usize].kind == NodeKind::Class
        }) else {
            return;
        };
        // Each constructor a class above requires, by the name it is declared under there.
        let mut required = Vec::new();
        let mut up = self.types.all[parent as usize].key;
        for _ in 0..64 {
            let above = &self.declarations.classes[up as usize];
            let (name, members) = (above.name, above.members.values().copied().collect::<Vec<_>>());
            let short = self.short_name(name);
            for member in members {
                let one = &self.declarations.members[member as usize];
                // What the compiler gives is written in no file, and requires nothing.
                if one.at.file as usize >= self.tables.files.len() {
                    continue;
                }
                let named = self.kind(one.at) == NodeKind::NamedConstructor;
                if (named || one.name == short)
                    && self.modified(one.at, b"required")
                    && !required.iter().any(|&(name, _)| name == one.name)
                {
                    required.push((one.name, named));
                }
            }
            let above = self.instance(up);
            let Some(next) = self.above(above).into_iter().find(|&one| {
                self.types.shape(one) == Shape::Class
                    && self.declarations.classes[self.types.all[one as usize].key as usize].kind == NodeKind::Class
            }) else {
                break;
            };
            up = self.types.all[next as usize].key;
        }
        let short = self.short_name(called);
        let open = self.modified(at, b"abstract");
        required.sort_unstable();
        for (name, named) in required {
            let Some((theirs, given)) = self.find(parent, name) else {
                continue;
            };
            let name = if named { name } else { short };
            let Some(&mine) = self.declarations.classes[class as usize].members.get(&name) else {
                // A named constructor is not inherited, so a class with objects declares its own.
                if named && !open {
                    self.found("missing-constructor", at);
                }
                continue;
            };
            let written = self.declarations.members[mine as usize].at;
            if mine != theirs && written != at {
                self.fits_required(mine, theirs, &given);
            }
        }
    }

    /// Refuses a constructor `mine` that the arguments of the `required` constructor `theirs` can't call.
    fn fits_required(&mut self, mine: u32, theirs: u32, given: &Given) {
        let at = self.declarations.members[mine as usize].at;
        let [mine_taken, theirs_taken] = [mine, theirs].map(|one| {
            let parameters = &self.declarations.members[one as usize].parameters;

            parameters.iter().map(|one| (one.name, one.default || one.variadic)).collect::<Vec<_>>()
        });
        let extra = mine_taken
            .iter()
            .enumerate()
            .any(|(number, &(_, default))| !default && theirs_taken.get(number).is_none_or(|&(_, had)| had));
        if mine_taken.len() < theirs_taken.len() || extra {
            return self.found("incompatible-parameter-count", at);
        }
        if theirs_taken.iter().zip(&mine_taken).any(|(theirs, mine)| theirs.0 != mine.0) {
            return self.found("incompatible-parameter-name", at);
        }
        for number in 0..theirs_taken.len() {
            let taken = self.parameter_of(mine, number);
            let passed = self.parameter_of(theirs, number);
            let passed = self.apply(passed, given);
            let (taken, passed) = (self.thaw(taken), self.thaw(passed));
            if !self.fits(passed, taken) {
                return self.found("incompatible-parameter-type", at);
            }
        }
    }

    /// Refuses a class whose parent has a constructor it has to call and doesn't.
    fn calls_super(&mut self, class: u32) {
        let declared = &self.declarations.classes[class as usize];
        let (at, called) = (declared.at, declared.name);
        if self.in_tests(at.file) {
            return;
        }
        let own = self.instance(class);
        let Some((base, taken)) = self.base_constructor(own) else {
            return;
        };
        let short = self.short_name(called);
        let mine = self.declarations.classes[class as usize].members.get(&short).copied();
        match mine.map(|member| self.declarations.members[member as usize].at) {
            Some(constructor) if constructor != at => {
                if self.child(constructor, NodeKind::ConstructorInitializer).is_none() {
                    self.found("missing-super-call", constructor);
                }
            }
            _ => {
                let end = self.tables.files[at.file as usize][at.row as usize].end;
                let runs = self.declarations.classes[class as usize].members.values().any(|&member| {
                    let one = &self.declarations.members[member as usize];

                    one.sort == Sort::Property
                        && !one.is_static
                        && (at.row + 1..end).contains(&one.at.row)
                        && self.member_rows(one.at, NodeKind::PropertyConcreteItem).any(|item| self.runs_as_code(item))
                });
                if runs && !self.declarations.members[base as usize].parameters.is_empty() && taken {
                    self.found("missing-super-call", at);
                }
            }
        }
    }

    /// Whether the initial value of the field at `item` runs as code, so the constructor sets it.
    fn runs_as_code(&self, item: At) -> bool {
        let end = self.tables.files[item.file as usize][item.row as usize].end;

        (item.row..end).any(|row| {
            matches!(
                self.kind(At { file: item.file, row }),
                NodeKind::Instantiation
                    | NodeKind::FunctionCall
                    | NodeKind::MethodCall
                    | NodeKind::NullSafeMethodCall
                    | NodeKind::StaticMethodCall
                    | NodeKind::Call
                    | NodeKind::ArrowFunction
                    | NodeKind::Closure
                    | NodeKind::CompositeString
                    | NodeKind::PropertyAccess
            )
        })
    }

    /// The constructor of the nearest class above `own`.
    fn base_constructor(&mut self, own: TypeId) -> Option<(u32, bool)> {
        for parent in self.above(own) {
            if self.types.shape(parent) != Shape::Class {
                continue;
            }
            let class = self.types.all[parent as usize].key;
            let declared = &self.declarations.classes[class as usize];
            if declared.kind != NodeKind::Class {
                continue;
            }
            let called = declared.name;
            let named =
                if self.sharp(class) { self.short_name(called) } else { self.tables.names.intern(b"__construct") };
            return match self.declarations.classes[class as usize].members.get(&named) {
                Some(&member) => Some((member, true)),
                None => {
                    self.find(parent, named).map(|(member, _)| (member, true)).or_else(|| self.base_constructor(parent))
                }
            };
        }

        None
    }

    /// Refuses each case of the enum at `at` whose value is another kind than its enum's, or another case's.
    fn case_values(&mut self, at: At) {
        let Some(backing) = self.child(at, NodeKind::EnumBackingTypeHint) else {
            return;
        };
        let Some(hint) = self.child(backing, NodeKind::Hint) else {
            return;
        };
        let wanted = if self.hint(hint, self.class, u32::MAX) == INT {
            NodeKind::LiteralInteger
        } else {
            NodeKind::LiteralString
        };
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for row in at.row + 1..end {
            let item = At { file: at.file, row };
            if self.kind(item) != NodeKind::EnumCaseBackedItem {
                continue;
            }
            let Some(&value) = self.parts(item).get(1) else {
                continue;
            };
            let value = match self.kind(value) {
                NodeKind::Literal => self.parts(value).first().copied().unwrap_or(value),
                _ => value,
            };
            let kind = self.kind(value);
            if !matches!(kind, NodeKind::LiteralInteger | NodeKind::LiteralString) {
                continue;
            }
            if kind != wanted {
                self.found("invalid-enum-case-value", value);
                continue;
            }
            let written = self.text(self.name(value)).to_vec();
            if seen.contains(&written) {
                self.found("duplicate-enum-case-value", value);
            } else {
                seen.push(written);
            }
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
