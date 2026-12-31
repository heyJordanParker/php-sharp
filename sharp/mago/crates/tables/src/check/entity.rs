//! The rules of `Sharp.Data`'s model: what a type argument of a method marked `[EntityType]` or `[ColumnType]` may name,
//! and what names a query filter.

use mago_hash::HashMap;
use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::BOOL;
use crate::types::FLOAT;
use crate::types::INT;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TEXT;
use crate::types::TypeId;

use super::Checker;
use super::Given;

impl Checker<'_> {
    /// Refuses the first type argument of a call of `member`, once `given` says what it is.
    pub(super) fn data_call(&mut self, member: u32, given: &Given, at: At) {
        let owner = &self.declarations.members[member as usize];
        let (name, class, attributes) = (owner.name, owner.class, owner.attributes().to_vec());
        let entity = attributes.iter().any(|&one| self.is_data_attribute(one, b"EntityType"));
        let column = attributes.iter().any(|&one| self.is_data_attribute(one, b"ColumnType"));
        let filter = self.text(name) == b"hasQueryFilter"
            && self.text(self.declarations.classes[class as usize].name) == b"Sharp\\Data\\EntityTypeBuilder";
        let cookie = self.text(self.declarations.classes[class as usize].name) == b"Sharp\\Net\\ProtectedCookie";
        if !entity && !column && !filter && !cookie {
            return;
        }
        let parameter = self.types.make(Shape::Parameter, member << 8, &[]);
        let value = self.apply(parameter, given);
        if self.types.is_any(value) || self.types.shape(value) == Shape::Parameter {
            return;
        }
        if cookie {
            self.protected_cookie(value, at);

            return;
        }
        let bare = self.types.without(value, NULL);
        let class = (self.types.shape(bare) == Shape::Class).then(|| self.types.all[bare as usize].key);
        if entity && let Some(class) = class {
            for _ in 0..self.entity_problems(class) {
                self.found("invalid-template-parameter", at);
            }
        }
        if column && ![INT, TEXT, FLOAT, BOOL].contains(&bare) && !class.is_some_and(|class| self.is_column(class)) {
            self.found("invalid-template-parameter", at);
        }
        if filter && class.is_none_or(|class| self.declarations.classes[class as usize].kind != NodeKind::Enum) {
            self.found("invalid-template-parameter", at);
        }
    }

    /// Whether a column holds a value of `class`.
    fn is_column(&self, class: u32) -> bool {
        let declared = &self.declarations.classes[class as usize];
        if declared.kind == NodeKind::Enum {
            return self.child(declared.at, NodeKind::EnumBackingTypeHint).is_some();
        }
        let held: [&[u8]; 4] = [b"Sharp\\Instant", b"Sharp\\Date", b"Sharp\\Decimal", b"Sharp\\Encoding\\JsonValue"];

        held.contains(&self.text(declared.name))
    }

    /// The classes above `class`, the nearest first.
    pub(super) fn parents(&mut self, class: u32) -> Vec<u32> {
        let mut all = vec![class];
        let mut next = 0;
        while let Some(&class) = all.get(next) {
            next += 1;
            let own = self.instance(class);
            for above in self.above(own) {
                // A header may name a type parameter, which the semantic checks refuse, and it is no class.
                if self.types.shape(above) != Shape::Class {
                    continue;
                }
                let above = self.types.all[above as usize].key;
                if !all.contains(&above) && self.declarations.classes[above as usize].kind == NodeKind::Class {
                    all.push(above);
                }
            }
        }
        all.remove(0);

        all
    }

    pub(super) fn class_has(&mut self, class: u32, name: &[u8]) -> bool {
        let attributes = self.declarations.classes[class as usize].attributes.clone();

        attributes.into_iter().any(|at| self.is_data_attribute(at, name))
    }

    fn member_has(&mut self, member: u32, name: &[u8]) -> bool {
        let attributes = self.declarations.members[member as usize].attributes().to_vec();

        attributes.into_iter().any(|at| self.is_data_attribute(at, name))
    }

    /// The class that names the table of `class`: itself, or the family's class above it.
    pub(super) fn table_of(&mut self, class: u32) -> Option<u32> {
        if self.class_has(class, b"Table") {
            return Some(class);
        }

        self.parents(class).into_iter().find(|&one| self.class_has(one, b"Tag") && self.class_has(one, b"Table"))
    }

    /// The properties `class` declares that are no static, each with its name, in the order they are written.
    pub(super) fn properties_of(&self, class: u32) -> Vec<(Name, u32)> {
        let mut all: Vec<(Name, u32)> = self.declarations.classes[class as usize]
            .members
            .iter()
            .map(|(&name, &member)| (name, member))
            .filter(|&(_, member)| {
                let member = &self.declarations.members[member as usize];

                member.sort == Sort::Property && !member.is_static
            })
            .collect();
        all.sort_by_key(|&(_, member)| member);

        all
    }

    fn says(&self, at: At, word: &[u8]) -> bool {
        // A member of the prelude is in no file.
        let Some(rows) = self.tables.files.get(at.file as usize) else {
            return true;
        };
        let end = rows[at.row as usize].end;

        (at.row..end).any(|row| {
            let one = At { file: at.file, row };

            self.kind(one) == NodeKind::Modifier && self.text(self.name(one)) == word
        })
    }

    /// The type of a property, without `null`.
    fn held(&mut self, member: u32) -> (TypeId, TypeId) {
        let value = self.value_of(member);

        (value, self.types.without(value, NULL))
    }

    /// Whether no accessor stores the property, so no column does.
    fn computed(&self, member: u32) -> bool {
        let at = self.declarations.members[member as usize].at;

        (at.file as usize) < self.tables.files.len() && self.child(at, NodeKind::ComputedProperty).is_some()
    }

    /// The names `[PrimaryKey(...)]` of `class` gives.
    fn primary_key(&mut self, class: u32) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        for at in self.declarations.classes[class as usize].attributes.clone() {
            if self.is_data_attribute(at, b"PrimaryKey") {
                for (_, values) in self.attribute_arguments(at) {
                    all.extend(values.into_iter().filter_map(|value| self.string_of(value)));
                }
            }
        }

        all
    }

    /// How many ways `class` breaks the model of a table.
    fn entity_problems(&mut self, class: u32) -> usize {
        let table = self.table_of(class);
        let mut problems = usize::from(table.is_none());
        let primary = self.primary_key(table.unwrap_or(class));
        let own = self.properties_of(class);
        // A class of a table that a family shares inherits its key from the class that names the table.
        let mut all = own.clone();
        if let Some(table) = table.filter(|&table| table != class) {
            let inherited = self.properties_of(table);
            all.extend(inherited.into_iter().filter(|(name, _)| !own.iter().any(|(mine, _)| mine == name)));
        }
        let mut keys = Vec::new();
        for (name, member) in all {
            if self.member_has(member, b"Key") || primary.iter().any(|one| one == self.text(name)) {
                keys.push(member);
            }
            let (_, held) = self.held(member);
            if self.types.shape(held) == Shape::Function {
                problems += 1;
            }
            if !self.computed(member)
                && !self.member_has(member, b"ToJson")
                && !self.member_has(member, b"NotMapped")
                && self.is_unstored_collection(held)
            {
                problems += 1;
            }
        }
        match keys.as_slice() {
            [] => problems += 1,
            &[key] if !self.says(self.declarations.members[key as usize].at, b"late") => problems += 1,
            _ => {}
        }
        for (_, member) in own {
            problems += usize::from(self.breaks_foreign_key(class, member));
        }
        if let Some(table) = table.filter(|&table| self.class_has(table, b"Tag")) {
            problems += self.family_problems(table);
        }

        problems
    }

    /// Whether `held` is a `List`, a `Map` or a `Set` that no table holds: every one but a `List` of entities.
    fn is_unstored_collection(&mut self, held: TypeId) -> bool {
        match self.types.shape(held) {
            Shape::Map | Shape::Set => true,
            Shape::List => {
                let element = self.types.argument(held, 0);

                self.types.shape(element) != Shape::Class || {
                    let element = self.types.all[element as usize].key;

                    self.table_of(element).is_none()
                }
            }
            _ => false,
        }
    }

    /// Whether the `[ForeignKey]` of `member` is on no relation to an entity, or its column has not the key's type.
    fn breaks_foreign_key(&mut self, class: u32, member: u32) -> bool {
        let attributes = self.declarations.members[member as usize].attributes().to_vec();
        let Some(attribute) = attributes.into_iter().find(|&at| self.is_data_attribute(at, b"ForeignKey")) else {
            return false;
        };
        let (_, held) = self.held(member);
        let target = (self.types.shape(held) == Shape::Class).then(|| self.types.all[held as usize].key);
        let Some(target) = target.filter(|&target| self.table_of(target).is_some()) else {
            return true;
        };
        let Some(&written) = self.attribute_arguments(attribute).first().and_then(|(_, values)| values.first()) else {
            return false;
        };
        // The column is named by a literal or by `nameof`, whose last name it is.
        let column = self.string_of(written).or_else(|| {
            let end = self.tables.files[written.file as usize][written.row as usize].end;
            let last = (written.row..end)
                .rev()
                .map(|row| self.name(At { file: written.file, row }))
                .find(|&name| name != 0)?;
            let text = self.text(last);
            let part = text.rsplit(|&byte| byte == b'.' || byte == b'\\').next().unwrap_or(text);

            Some(part.to_vec())
        });
        let Some(column) = column else {
            return false;
        };
        let column = self.tables.names.intern(&column);
        let table = self.table_of(target).unwrap_or(target);
        let key = self.properties_of(table).into_iter().find(|&(_, member)| self.member_has(member, b"Key"));
        let column = self.declarations.classes[class as usize].members.get(&column).copied();
        match (column, key) {
            (Some(column), Some((_, key))) => self.value_of(column) != self.value_of(key),
            _ => false,
        }
    }

    /// How many ways the classes of the family `table` can't share its one table: a class that names a table of its own,
    /// and two properties of one column that differ in type.
    fn family_problems(&mut self, table: u32) -> usize {
        let mut problems = 0;
        let mut columns: HashMap<Vec<u8>, TypeId> = HashMap::default();
        let mut differing = Vec::new();
        for class in 1..self.declarations.classes.len() as u32 {
            if self.declarations.classes[class as usize].kind != NodeKind::Class
                || (class != table && !self.parents(class).contains(&table))
            {
                continue;
            }
            if class != table && self.class_has(class, b"Table") {
                problems += 1;
            }
            for (name, member) in self.properties_of(class) {
                if self.declarations.members[member as usize].field
                    || self.computed(member)
                    || self.member_has(member, b"NotMapped")
                {
                    continue;
                }
                let attributes = self.declarations.members[member as usize].attributes().to_vec();
                let mut column = self.text(name).to_vec();
                for at in attributes {
                    if self.is_data_attribute(at, b"Column")
                        && let Some(&written) =
                            self.attribute_arguments(at).first().and_then(|(_, values)| values.first())
                        && let Some(written) = self.string_of(written)
                    {
                        column = written;
                    }
                }
                let (_, held) = self.held(member);
                let known = *columns.entry(column.clone()).or_insert(held);
                if known != held && !differing.contains(&(column.clone(), held)) {
                    differing.push((column, held));
                    problems += 1;
                }
            }
        }

        problems
    }
}
