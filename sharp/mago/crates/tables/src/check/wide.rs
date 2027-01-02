//! The classes nothing uses, and the public types and members whose uses a narrower access reaches, spec section 5.
//! Only a project has them: the uses of a library are in the projects that install it.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::Place;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;
use super::plain_uses;
use super::plain_uses::PlainUses;

/// The code that uses a class or a member from outside every class.
const NOWHERE: u32 = 0;

/// Who uses each class and member, by the class the code is in.
#[derive(Default)]
pub(super) struct Reached {
    /// Whether a project has a class to check, which alone reads the record.
    pub(super) kept: bool,
    /// Each member a body reaches.
    pub(super) members: HashSet<(u32, u32)>,
    /// Each class a row names.
    classes: HashSet<(u32, u32)>,
    /// Each class a module binds as a service.
    served: HashSet<u32>,
}

impl Checker<'_> {
    /// Refuses each class of a project that nothing uses, and each public type and member a narrower access holds.
    pub(super) fn use_rules(&mut self) {
        if !self.reached.kept {
            return;
        }
        let checked = self.project_classes();
        self.named_classes();
        let plain = plain_uses::read(&self.plain.project_files());
        self.unused_classes(&checked, &plain);
        self.too_wide(&checked, &plain);
    }

    /// Keeps that the class value of `of`, written at `at`, leaves the code, which uses its class from outside every
    /// namespace, since whatever takes the value may be anywhere.
    pub(super) fn leaves(&mut self, at: At, of: TypeId) {
        if self.reached.kept
            && self.types.shape(of) == Shape::Class
            && self.tables.places[at.file as usize] != Place::Tests
        {
            let class = self.types.all[of as usize].key;
            let on = self.declarations.classes[class as usize].outer;
            self.reached.classes.insert((on, NOWHERE));
        }
    }

    fn unused_classes(&mut self, checked: &[u32], plain: &PlainUses) {
        let mut used = HashSet::default();
        let classes = self.reached.classes.iter().copied();
        let members = self.reached.members.iter().map(|&(member, from)| (self.owner(member), from));
        for (on, from) in classes.chain(members) {
            if on != from && !self.a_test_of(from, on) {
                used.insert(on);
            }
        }
        used.extend(self.reached.served.iter().copied());
        let mut unused = Vec::new();
        for &class in checked {
            // A query makes each class below a table's class from its row.
            if used.contains(&class) || self.table_of(class).is_some_and(|table| table != class) {
                continue;
            }
            if !self.reached_by_name(class) && !self.listens(class) {
                unused.push(class);
            }
        }
        unused.retain(|&class| !plain.classes.contains_key(&self.lowercase(class)));
        for class in unused {
            let at = self.declarations.classes[class as usize].at;
            let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
            self.found("unused-class", named);
        }
    }

    /// The class that declares `member`, or the one an extension's member is written in.
    fn owner(&self, member: u32) -> u32 {
        self.declarations.classes[self.declarations.members[member as usize].class as usize].outer
    }

    /// The full name of `class` in lowercase.
    fn lowercase(&self, class: u32) -> Vec<u8> {
        self.text(self.declarations.classes[class as usize].name).to_ascii_lowercase()
    }

    /// Whether code in `namespace`, in lowercase, is in the namespace of `class` or below it.
    fn holds(&self, class: u32, namespace: &[u8]) -> bool {
        let full = self.lowercase(class);
        let Some(end) = full.iter().rposition(|&byte| byte == b'\\') else {
            return true;
        };

        namespace.strip_prefix(&full[..end]).is_some_and(|rest| rest.first().is_none_or(|&byte| byte == b'\\'))
    }

    /// Whether the code of the class `from` is in the namespace of `class` or below it. Code outside every class is in
    /// none.
    fn beside(&self, class: u32, from: u32) -> bool {
        if from == NOWHERE {
            return false;
        }
        let full = self.lowercase(from);
        let end = full.iter().rposition(|&byte| byte == b'\\').unwrap_or(0);

        self.holds(class, &full[..end])
    }

    fn too_wide(&mut self, checked: &[u32], plain: &PlainUses) {
        let mut used: HashMap<u32, Vec<u32>> = HashMap::default();
        for &(member, from) in &self.reached.members {
            used.entry(member).or_default().push(from);
        }
        // Each class named or reached from outside its namespace.
        let mut outside = HashSet::default();
        let classes = self.reached.classes.iter().copied();
        let members = self.reached.members.iter().map(|&(member, from)| (self.owner(member), from));
        for (on, from) in classes.chain(members) {
            if !self.beside(on, from) && !self.a_test_of(from, on) {
                outside.insert(on);
            }
        }
        for &class in checked {
            let declared = &self.declarations.classes[class as usize];
            let (at, kind, internal) = (declared.at, declared.kind, declared.internal);
            if internal {
                continue;
            }
            let named = plain.classes.get(&self.lowercase(class));
            let reached = outside.contains(&class)
                || named.is_some_and(|all| all.iter().any(|namespace| !self.holds(class, namespace)))
                || self.reached_by_name(class);
            if !reached {
                let name = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
                self.found("too-wide-member", name);
            }
            if !matches!(kind, NodeKind::Interface | NodeKind::Event) && !self.open(class) {
                self.too_wide_members(class, &used, plain);
            }
        }
    }

    fn too_wide_members(&mut self, class: u32, used: &HashMap<u32, Vec<u32>>, plain: &PlainUses) {
        // A framework that marks the class or a class above it reaches every member.
        let attributes = self.declarations.classes[class as usize].attributes.clone();
        if self.marked(&attributes)
            || self.parents(class).into_iter().any(|above| self.class_has(above, b"DynamicallyAccessed"))
        {
            return;
        }
        let above = self.ancestors(class);
        let own = self.short_name(self.declarations.classes[class as usize].name);
        let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
        members.sort_unstable();
        let class_at = self.declarations.classes[class as usize].at;
        for member in members {
            let declared = &self.declarations.members[member as usize];
            // A member the compiler gives stands at its class, and nobody can narrow it.
            if declared.at == class_at {
                continue;
            }
            let (at, name, sort) = (declared.at, declared.name, declared.sort);
            let attributes = declared.attributes().to_vec();
            if declared.private
                || declared.internal
                || sort == Sort::Case
                || at.file as usize >= self.tables.files.len()
                || name == own
                || self.member_modified(at, b"protected")
                || self.member_modified(at, b"extern") && self.library(at.file)
                || sort != Sort::Constant
                    && above.iter().any(|&one| self.declarations.classes[one as usize].members.contains_key(&name))
                || self.called_by_the_library(class, name)
                || self.marked(&attributes)
                || self.text(name) == b"main"
            {
                continue;
            }
            let mut from = used.get(&member).cloned().unwrap_or_default();
            // An override uses the member it replaces.
            for one in 1..self.declarations.classes.len() as u32 {
                if self.declarations.classes[one as usize].members.contains_key(&name)
                    && self.ancestors(one).contains(&class)
                {
                    from.push(one);
                }
            }
            from.retain(|&one| !self.a_test_of(one, class));
            let written = self.text(name).to_ascii_lowercase();
            let namespaces: Vec<&Vec<u8>> = plain
                .members
                .get(&written)
                .into_iter()
                .flatten()
                .filter(|(on, _)| on.as_ref().is_none_or(|on| *on == self.lowercase(class)))
                .map(|(_, namespace)| namespace)
                .collect();
            let private = namespaces.is_empty() && from.iter().all(|&one| one == class);
            let protected = namespaces.is_empty()
                && from.iter().all(|&one| one == class || one != NOWHERE && self.ancestors(one).contains(&class));
            let internal = namespaces.iter().all(|namespace| self.holds(class, namespace))
                && from.iter().all(|&one| self.beside(class, one));
            if private || protected || internal {
                let named = self.named_at(at);
                self.found("too-wide-member", named);
            }
        }
    }

    /// The rows of the member at `at` of kind `wanted`, which a property holds one level down, before its hooks end.
    pub(super) fn member_rows(&self, at: At, wanted: NodeKind) -> impl Iterator<Item = At> + '_ {
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let hooks = (at.row + 1..end)
            .find(|&row| self.kind(At { file: at.file, row }) == NodeKind::PropertyHookList)
            .map_or(end, |row| row + 1);

        (at.row + 1..hooks).map(move |row| At { file: at.file, row }).filter(move |&one| self.kind(one) == wanted)
    }

    pub(super) fn member_modified(&self, at: At, word: &[u8]) -> bool {
        self.member_rows(at, NodeKind::Modifier).any(|one| self.text(self.name(one)) == word)
    }

    /// Whether the property at `at` has a `set` or `init` hook.
    pub(super) fn member_written(&self, at: At) -> bool {
        self.member_rows(at, NodeKind::PropertyHookList).any(|list| {
            self.parts(list).into_iter().any(|hook| {
                self.child(hook, NodeKind::LocalIdentifier)
                    .is_some_and(|one| matches!(self.text(self.name(one)), b"set" | b"init"))
            })
        })
    }

    /// Whether the standard library may call the member `name` of `class` for code that names no call of it.
    fn called_by_the_library(&mut self, class: u32, name: Name) -> bool {
        let text = self.text(name);
        if text.starts_with(b"__") || matches!(text, b"op_Equality" | b"op_Comparison") {
            return true;
        }
        let hashed = text == b"hash";
        let iterated = text == b"elements";
        let equal = self.tables.names.intern(b"op_Equality");

        hashed && self.declarations.classes[class as usize].members.contains_key(&equal)
            || iterated && !self.declarations.classes[class as usize].above.is_empty()
    }

    /// Whether `from` is a test and `on` is not. A deploy leaves the tests out, so such a use keeps nothing alive.
    fn a_test_of(&self, from: u32, on: u32) -> bool {
        let tests = |class: u32| {
            let at = self.declarations.classes[class as usize].at;

            class != NOWHERE && self.tables.places.get(at.file as usize) == Some(&Place::Tests)
        };

        tests(from) && !tests(on)
    }

    /// Keeps the record of who reaches what, when a project has a class to check.
    pub(super) fn record_reaches(&mut self) {
        self.reached.kept = !self.tables.library && !self.project_classes().is_empty();
    }

    /// The classes the project's own code declares, its tests apart.
    fn project_classes(&self) -> Vec<u32> {
        (1..self.declarations.classes.len() as u32)
            .filter(|&class| {
                let declared = &self.declarations.classes[class as usize];
                let place = self.tables.places.get(declared.at.file as usize);

                // A use is PHP#'s rule: a plain class is reached in ways nothing here reads.
                declared.kind != NodeKind::Extension
                    && !self.tables.plain(declared.at.file)
                    && declared.outer == class
                    && place.is_some_and(|&place| !matches!(place, Place::Outside | Place::Tests))
            })
            .collect()
    }

    /// Records each class a row names, by the class it is named in. An import alone names none, and a test's use of a
    /// class of the project keeps nothing alive.
    fn named_classes(&mut self) {
        let mut declared: HashMap<(u32, u32), u32> = HashMap::default();
        for number in 1..self.declarations.classes.len() {
            let at = self.declarations.classes[number].at;
            if (at.file as usize) < self.tables.files.len() {
                declared.insert((at.file, at.row), self.declarations.classes[number].outer);
            }
        }
        for file in 0..self.tables.files.len() as u32 {
            if self.tables.places[file as usize] == Place::Tests {
                continue;
            }
            // The class each row is in, with the row it ends before.
            let mut around: Vec<(u32, u32)> = Vec::new();
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                around.retain(|&(end, _)| end > row);
                if let Some(&class) = declared.get(&(file, row)) {
                    around.push((self.tables.files[file as usize][row as usize].end, class));
                }
                let naming = matches!(
                    self.kind(at),
                    NodeKind::Hint
                        | NodeKind::GenericHint
                        | NodeKind::ConstantAccess
                        | NodeKind::Instantiation
                        | NodeKind::Attribute
                        | NodeKind::GenericClass
                        | NodeKind::BindingValue
                        | NodeKind::BindingTarget
                        | NodeKind::BindingClasses
                );
                if !naming {
                    continue;
                }
                // A binding's list names a class in each of its parts, and every other row in its first one.
                let mut parts = self.parts(at);
                if self.kind(at) != NodeKind::BindingClasses {
                    parts.truncate(1);
                }
                for named in parts {
                    if !matches!(self.kind(named), NodeKind::Identifier | NodeKind::LocalIdentifier) {
                        continue;
                    }
                    let called = self.name(named);
                    if let Some(class) = self.class_named(called, named) {
                        let on = self.declarations.classes[class as usize].outer;
                        match around.last() {
                            Some(&(_, from)) => {
                                self.reached.classes.insert((on, from));
                            }
                            // The service a module binds uses its class and widens nothing, and what a module builds
                            // it reaches from outside every namespace.
                            None if matches!(self.kind(at), NodeKind::Hint | NodeKind::GenericHint) => {
                                self.reached.served.insert(on);
                            }
                            None => {
                                self.reached.classes.insert((on, NOWHERE));
                            }
                        }
                    }
                }
            }
        }
    }

    /// Whether the engine, plain PHP or a framework reaches `class` with no use the sources show.
    fn reached_by_name(&mut self, class: u32) -> bool {
        let attributes = self.declarations.classes[class as usize].attributes.clone();
        let mut members = Vec::new();
        members.extend(self.declarations.classes[class as usize].members.values().copied());
        let main = self.tables.names.intern(b"main");

        self.parents(class).into_iter().any(|above| self.class_has(above, b"DynamicallyAccessed"))
            || self.marked(&attributes)
            || members.into_iter().any(|member| {
                let declared = &self.declarations.members[member as usize];
                let (name, attributes) = (declared.name, declared.attributes().to_vec());

                name == main || self.marked(&attributes)
            })
    }

    /// Whether one of `attributes` marks what a framework reaches: `[Export]`, or an attribute whose class is marked
    /// `[DynamicallyAccessed]`.
    fn marked(&mut self, attributes: &[At]) -> bool {
        attributes.iter().any(|&one| {
            let Some(named) = self.child(one, NodeKind::Identifier) else {
                return false;
            };
            let full = self.name(named);
            let short = self.short_name(full);
            self.text(short) == b"Export"
                || self.class_named(full, named).is_some_and(|class| self.class_has(class, b"DynamicallyAccessed"))
        })
    }

    /// Whether a method of `class` is a listener, which PHP# creates its class to run.
    fn listens(&self, class: u32) -> bool {
        self.declarations.classes[class as usize].members.values().any(|&member| {
            let at = self.declarations.members[member as usize].at;

            self.child(at, NodeKind::On).is_some()
        })
    }
}
