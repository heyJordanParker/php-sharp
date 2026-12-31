//! Who reaches a member or a class, and the private members nothing uses.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_syntax::cst::NodeKind;

use crate::declarations::Access;
use crate::declarations::At;
use crate::declarations::Sort;

use super::Checker;

/// A use of a private member.
pub(super) struct Use {
    pub member: u32,
    /// The member whose code uses it.
    pub from: u32,
    pub write: bool,
}

impl Checker<'_> {
    /// Whether the file of `at` is in the namespace of the class `class` or below it.
    fn within(&self, class: u32, at: At) -> bool {
        let full = self.text(self.declarations.classes[class as usize].name);
        let Some(end) = full.iter().rposition(|&byte| byte == b'\\') else {
            return true;
        };
        let namespace = &full[..end];
        let inner = self.declarations.namespaces.get(&at.file).map_or(&b""[..], |&one| self.text(one));

        inner.strip_prefix(namespace).is_some_and(|rest| rest.first().is_none_or(|&byte| byte == b'\\'))
    }

    /// Refuses a reach of `member` at `at` that its modifiers don't let through, with `code` for a `private` one.
    pub(super) fn reach(&mut self, member: u32, writes: bool, at: At, code: &'static str) {
        if self.reached.kept {
            self.reached.members.insert((member, self.declarations.classes[self.class as usize].outer));
        }
        if let Some(noted) = &mut self.noted {
            noted.push(member);
        }
        let found = &self.declarations.members[member as usize];
        let (owner, private, internal, set, sort) = (found.class, found.private, found.internal, found.set, found.sort);
        if private && sort != Sort::Constant && !self.shares(owner) {
            self.found(code, at);
        } else if internal && !self.within(owner, at) {
            self.found("internal-access", at);
        } else if writes && set == Access::Private && !self.shares(owner) {
            self.found("invalid-property-write", at);
        } else if writes && set == Access::Internal && !self.within(owner, at) {
            self.found("internal-access", at);
        }
    }

    /// Marks the use of `member` just recorded as a write.
    pub(super) fn wrote(&mut self, member: u32) {
        self.wrote_static |= self.declarations.members[member as usize].is_static;
        if let Some(used) = self.uses.last_mut()
            && used.member == member
        {
            used.write = true;
        }
    }

    /// Refuses an import of an `internal` class from outside its namespace.
    pub(super) fn imports(&mut self) {
        for (at, full) in self.declarations.imported.clone() {
            if let Some(&class) = self.declarations.by_name.get(&full)
                && self.declarations.classes[class as usize].internal
                && !self.within(class, at)
            {
                self.found("internal-access", at);
            }
        }
    }

    /// The row of the name the member at `at` declares, which its attributes stand before.
    pub(super) fn named_at(&self, at: At) -> At {
        let rows = &self.tables.files[at.file as usize];
        let after = self
            .parts(at)
            .into_iter()
            .filter(|&part| self.kind(part) == NodeKind::AttributeList)
            .map(|part| rows[part.row as usize].end)
            .max();

        (after.unwrap_or(at.row)..rows[at.row as usize].end)
            .map(|row| At { file: at.file, row })
            .find(|&one| matches!(self.kind(one), NodeKind::LocalIdentifier | NodeKind::DirectVariable))
            .unwrap_or(at)
    }

    /// Whether the code or a framework reaches `member` in a way no use shows.
    fn reached_unseen(&mut self, member: u32) -> bool {
        let found = &self.declarations.members[member as usize];
        let (name, class, at, attributes) = (found.name, found.class, found.at, found.attributes().to_vec());
        let text = self.text(name).to_vec();
        let short = self.short_name(self.declarations.classes[class as usize].name);
        if text.starts_with(b"_") || text.starts_with(b"#") || name == short {
            return true;
        }
        if attributes.into_iter().any(|one| {
            let Some(named) = self.child(one, NodeKind::Identifier) else {
                return true;
            };
            let full = self.name(named);
            self.class_named(full, named).is_none_or(|class| {
                self.declarations.classes[class as usize].at.file as usize >= self.tables.files.len()
                    || self.class_has(class, b"DynamicallyAccessed")
            })
        }) {
            return true;
        }
        let end = self.tables.files[at.file as usize][at.row as usize].end;

        // A computed property and a hooked one run when something reads or writes the value.
        (at.row..end).any(|row| {
            matches!(
                self.kind(At { file: at.file, row }),
                NodeKind::ComputedProperty
                    | NodeKind::PropertyHookConcreteBody
                    | NodeKind::PropertyHookConcreteExpressionBody
            )
        })
    }

    /// The private methods and properties of the declared classes that nothing uses, and the properties nothing reads.
    pub(super) fn unused_members(&mut self) {
        let mut checked = Vec::new();
        for class in 1..self.declarations.classes.len() as u32 {
            let row = &self.declarations.classes[class as usize];
            let (kind, at) = (row.kind, row.at);
            if matches!(kind, NodeKind::Interface | NodeKind::Extension)
                || at.file as usize >= self.tables.files.len()
                || self.open(class)
            {
                continue;
            }
            // The framework of a marked base class reaches what its subclasses declare.
            if self.parents(class).into_iter().any(|above| self.class_has(above, b"DynamicallyAccessed")) {
                continue;
            }
            let table = self.table_of(class).is_some();
            let above = self.ancestors(class);
            let mut members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
            members.sort_unstable();
            for member in members {
                let found = &self.declarations.members[member as usize];
                let (private, sort, field, is_static, file) =
                    (found.private, found.sort, found.field, found.is_static, found.at.file);
                let name = found.name;
                // A replacement of a parent's member is refused as one, and not as unused.
                // A field takes the place of none.
                let replaces = !field
                    && above.iter().any(|&one| {
                        let other = &self.declarations.classes[one as usize];

                        other.kind != NodeKind::Interface && other.members.contains_key(&name)
                    });
                let column = table && sort == Sort::Property && !field && !is_static;
                if private
                    && matches!(sort, Sort::Method | Sort::Property)
                    && (file as usize) < self.tables.files.len()
                    && !column
                    // A struct's equality reads each of its properties.
                    && !(sort == Sort::Property && kind == NodeKind::Struct)
                    && !replaces
                    && !self.reached_unseen(member)
                {
                    checked.push(member);
                }
            }
        }
        let mut uses: HashMap<u32, Vec<(u32, bool)>> = HashMap::default();
        for one in &self.uses {
            uses.entry(one.member).or_default().push((one.from, one.write));
        }
        let mut unused: HashSet<u32> = HashSet::default();
        loop {
            let more: Vec<u32> = checked
                .iter()
                .copied()
                .filter(|member| !unused.contains(member))
                .filter(|member| uses.get(member).is_none_or(|all| all.iter().all(|(from, _)| unused.contains(from))))
                .collect();
            if more.is_empty() {
                break;
            }
            unused.extend(more);
        }
        for member in checked {
            let found = &self.declarations.members[member as usize];
            let (at, sort) = (found.at, found.sort);
            let code = if unused.contains(&member) {
                if sort == Sort::Method { "unused-method" } else { "unused-property" }
            } else if sort == Sort::Property && uses.get(&member).is_some_and(|all| all.iter().all(|(_, write)| *write))
            {
                "write-only-property"
            } else {
                continue;
            };
            let named = self.named_at(at);
            self.found(code, named);
        }
    }
}
