//! The classes nothing uses, and the public types and members whose uses a narrower access reaches, spec section 5.
//! Only a project has them: the uses of a library are in the projects that install it.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use crate::Place;
use crate::declarations::At;

use super::Checker;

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
}

impl Checker<'_> {
    /// Refuses each class of a project that nothing uses.
    pub(super) fn unused_classes(&mut self) {
        if !self.reached.kept {
            return;
        }
        let checked = self.project_classes();
        self.named_classes();
        let mut used = HashSet::default();
        let classes = self.reached.classes.iter().copied();
        let members = self.reached.members.iter().map(|&(member, from)| {
            (self.declarations.classes[self.declarations.members[member as usize].class as usize].outer, from)
        });
        for (on, from) in classes.chain(members) {
            if on != from && !self.a_test_of(from, on) {
                used.insert(on);
            }
        }
        let mut unused = Vec::new();
        for class in checked {
            // A query makes each class below a table's class from its row.
            if used.contains(&class) || self.table_of(class).is_some_and(|table| table != class) {
                continue;
            }
            if !self.reached_by_name(class) && !self.listens(class) {
                unused.push(class);
            }
        }
        self.written_in_plain_code(&mut unused);
        for class in unused {
            let at = self.declarations.classes[class as usize].at;
            let named = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
            self.found("unused-class", named);
        }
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

                declared.kind != NodeKind::Extension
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
                );
                if !naming {
                    continue;
                }
                let Some(&named) = self.parts(at).first() else {
                    continue;
                };
                if !matches!(self.kind(named), NodeKind::Identifier | NodeKind::LocalIdentifier) {
                    continue;
                }
                let called = self.name(named);
                if let Some(class) = self.class_named(called, named) {
                    let on = self.declarations.classes[class as usize].outer;
                    self.reached.classes.insert((on, around.last().map_or(NOWHERE, |&(_, class)| class)));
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

    /// Drops each of `classes` whose name the project's plain PHP writes, which may be its use.
    fn written_in_plain_code(&self, classes: &mut Vec<u32>) {
        if classes.is_empty() {
            return;
        }
        let words = self.plain.project_words();
        classes.retain(|&class| {
            let name = self.text(self.declarations.classes[class as usize].name);
            let short = name.rsplit(|&byte| byte == b'\\').next().unwrap_or(name);

            !words.contains(&short.to_ascii_lowercase())
        });
    }
}
