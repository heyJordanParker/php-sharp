//! The shape of a project, spec section 35: its app has one web entry, `app/Web.sharp`, its migrations are the classes
//! of `app/Migrations/`, named `M<yyyyMMddHHmmss>_<Name>`, and no module binds their list.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::types::Shape;

use super::Checker;

impl Checker<'_> {
    /// Refuses a class of the project that breaks its shape, and a module that binds `List<Migration>`.
    pub(super) fn project_shape(&mut self) {
        for class in 1..self.declarations.classes.len() as u32 {
            let declared = &self.declarations.classes[class as usize];
            let (kind, at) = (declared.kind, declared.at);
            if kind == NodeKind::Class {
                self.class_shape(class, at);
            }
        }
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) == NodeKind::Binding && self.binds_migrations(at) {
                    self.found("project-shape", at);
                }
            }
        }
    }

    fn class_shape(&mut self, class: u32, at: At) {
        let path = self.tables.names.text(self.tables.paths[at.file as usize]);
        // The compile refuses a file of the project outside these before it checks any.
        if !path.starts_with(b"app/") && !path.starts_with(b"tests/") {
            return;
        }
        let (entry, migrations) = (path == b"app/Web.sharp", path.starts_with(b"app/Migrations/"));
        let place = self.child(at, NodeKind::LocalIdentifier).unwrap_or(at);
        let migration = self
            .parents(class)
            .into_iter()
            .any(|above| self.text(self.declarations.classes[above as usize].name) == b"Sharp\\Data\\Migration");
        if migration {
            let name = self.text(self.declarations.classes[class as usize].name);
            let name = name.rsplit(|&byte| byte == b'\\').next().unwrap_or(name);
            if !migrations || !is_timestamped(name) {
                self.found("project-shape", place);
            }
        } else if !entry && self.has_web_entry(class) {
            self.found("project-shape", place);
        }
    }

    /// Whether `class` has a `main` whose first parameter is the `HttpContext`.
    fn has_web_entry(&mut self, class: u32) -> bool {
        let main = self.tables.names.intern(b"main");
        let Some(&member) = self.declarations.classes[class as usize].members.get(&main) else {
            return false;
        };
        let Some(hint) = self.declarations.members[member as usize].parameters.first().and_then(|one| one.hint) else {
            return false;
        };
        let taken = self.hint(hint, class, member);

        self.types.shape(taken) == Shape::Class && {
            let taken = self.types.all[taken as usize].key;

            self.text(self.declarations.classes[taken as usize].name) == b"Sharp\\Net\\HttpContext"
        }
    }

    fn binds_migrations(&mut self, binding: At) -> bool {
        let Some(hint) = self.child(binding, NodeKind::Hint) else {
            return false;
        };
        let service = self.hint(hint, 0, u32::MAX);
        if self.types.shape(service) != Shape::List {
            return false;
        }
        let element = self.types.argument(service, 0);

        self.types.shape(element) == Shape::Class && {
            let element = self.types.all[element as usize].key;

            self.text(self.declarations.classes[element as usize].name) == b"Sharp\\Data\\Migration"
        }
    }
}

/// Whether `name` is `M`, 14 digits, `_` and a name.
fn is_timestamped(name: &[u8]) -> bool {
    let Some((digits, tail)) = name.strip_prefix(b"M").and_then(|rest| rest.split_at_checked(14)) else {
        return false;
    };

    digits.iter().all(u8::is_ascii_digit) && tail.len() > 1 && tail.starts_with(b"_")
}
