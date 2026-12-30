//! The rules of `Sharp.Data`: what a query lambda reads, what a chain includes, which key an upsert matches, and where
//! the attributes of a column go.

use mago_syntax::cst::NodeKind;

use crate::Name;
use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::NULL;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;

/// The attributes of `Sharp.Data` that describe a column or a relation.
const COLUMN_ATTRIBUTES: [&[u8]; 9] = [
    b"Key",
    b"Column",
    b"ToJson",
    b"ForeignKey",
    b"InverseProperty",
    b"MaxLength",
    b"NotMapped",
    b"ComputedColumnSql",
    b"OnDelete",
];

/// The methods a query runs on a column of text.
const TEXT_METHODS: [&[u8]; 5] = [b"isEmpty", b"isNotEmpty", b"startsWith", b"endsWith", b"contains"];

impl Checker<'_> {
    /// Refuses an attribute of a column on a field, which `Sharp.Data` doesn't map.
    pub(super) fn field_attributes(&mut self) {
        for number in 0..self.declarations.members.len() {
            let member = &self.declarations.members[number];
            if !member.field || member.sort != Sort::Property {
                continue;
            }
            for at in member.attributes().to_vec() {
                if COLUMN_ATTRIBUTES.iter().any(|name| self.is_data_attribute(at, name)) {
                    self.found("invalid-attribute-target", at);
                }
            }
        }
    }

    /// Whether the attribute row `at` writes `Sharp.Data`'s attribute `name`.
    pub(super) fn is_data_attribute(&mut self, at: At, name: &[u8]) -> bool {
        let Some(&written) = self.parts(at).first() else {
            return false;
        };
        let full = self.name(written);
        let short = self.short_name(full);
        if self.text(short) != name {
            return false;
        }
        let full = self.declarations.imports.get(&(at.file, short)).copied().unwrap_or(full);

        self.text(full).starts_with(b"Sharp\\")
    }

    pub(super) fn has_attribute(&mut self, attributes: &[At], name: &[u8]) -> bool {
        attributes.iter().any(|&at| self.is_data_attribute(at, name))
    }

    /// The arguments of an attribute: each name it writes, or none, and its value as the source writes it.
    pub(super) fn attribute_arguments(&self, at: At) -> Vec<(Option<Name>, Vec<At>)> {
        let Some(list) = self.child(at, NodeKind::PartialArgumentList) else {
            return Vec::new();
        };
        let mut all = Vec::new();
        for argument in self.parts(list) {
            let Some(&written) = self.parts(argument).first() else {
                continue;
            };
            let parts = self.parts(written);
            all.push(match (self.kind(written), parts.as_slice()) {
                (NodeKind::NamedArgument, &[named, value]) => (Some(self.name(named)), vec![value]),
                _ => (None, parts),
            });
        }

        all
    }

    /// The string the value `at` writes.
    pub(super) fn string_of(&self, at: At) -> Option<Vec<u8>> {
        (self.kind(at) == NodeKind::LiteralString).then(|| {
            let text = self.text(self.name(at));
            let bare = text.strip_prefix(b"\"").and_then(|rest| rest.strip_suffix(b"\""));

            bare.unwrap_or(text).to_vec()
        })
    }

    /// The class of the rows of `of`, when it is a query of them.
    fn rows_of(&self, of: TypeId) -> Option<u32> {
        if self.types.shape(of) != Shape::Class {
            return None;
        }
        let class = self.types.all[of as usize].key;
        if self.text(self.declarations.classes[class as usize].name) != b"Sharp\\Data\\DbSet" {
            return None;
        }
        let row = self.types.argument(of, 0);

        (self.types.shape(row) == Shape::Class).then(|| self.types.all[row as usize].key)
    }

    /// Whether a property is a relation: a table's row, or a list of them, that no `[ToJson]` stores.
    fn is_relation(&mut self, member: u32) -> bool {
        let attributes = self.declarations.members[member as usize].attributes().to_vec();
        if self.has_attribute(&attributes, b"ToJson") || self.has_attribute(&attributes, b"NotMapped") {
            return false;
        }
        let value = self.value_of(member);
        let mut value = self.types.without(value, NULL);
        if self.types.shape(value) == Shape::List {
            value = self.types.argument(value, 0);
        }
        if self.types.shape(value) != Shape::Class {
            return false;
        }
        let class = self.types.all[value as usize].key;
        let attributes = self.declarations.classes[class as usize].attributes.clone();

        self.has_attribute(&attributes, b"Table")
    }

    /// The names a chain of property reads writes from the row `parameter`, the row not among them.
    fn path(&mut self, at: At, parameter: Name) -> Option<Vec<Name>> {
        let parts = self.parts(at);
        match (self.kind(at), parts.as_slice()) {
            (NodeKind::ConstantAccess, &[named]) => {
                let full = self.name(named);

                (self.short_name(full) == parameter).then(Vec::new)
            }
            (NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess, &[object, named]) => {
                let mut path = self.path(object, parameter)?;
                path.push(self.name(named));

                Some(path)
            }
            (NodeKind::Parenthesized, &[inner]) => self.path(inner, parameter),
            _ => None,
        }
    }

    /// The member the path reads from a row of `class`.
    fn column(&mut self, class: u32, path: &[Name]) -> Option<u32> {
        let mut class = class;
        let mut found = None;
        for &name in path {
            let member = *self.declarations.classes[class as usize].members.get(&name)?;
            found = Some(member);
            let value = self.value_of(member);
            let value = self.types.without(value, NULL);
            if self.types.shape(value) == Shape::Class {
                class = self.types.all[value as usize].key;
            }
        }

        found
    }

    /// The name of the first parameter of the lambda `at`, and what it gives.
    fn lambda_of(&mut self, at: At) -> Option<(Name, At)> {
        let mut parameter = None;
        let mut body = None;
        for part in self.parts(at) {
            if self.kind(part) == NodeKind::FunctionLikeParameterList {
                let first = self.parts(part).first().copied()?;
                parameter = self.child(first, NodeKind::DirectVariable).map(|one| self.name(one));
            } else {
                body = Some(part);
            }
        }
        let text = self.text(parameter?);
        let bare = text.strip_prefix(b"$").unwrap_or(text).to_vec();

        Some((self.tables.names.intern(&bare), body?))
    }

    /// Refuses what the database can't read in the lambda `at` that the method `member` takes, whose type is `wanted`.
    pub(super) fn query_lambda(&mut self, member: u32, at: At, wanted: TypeId) {
        if self.types.shape(wanted) != Shape::Function {
            return;
        }
        let row = self.types.argument(wanted, 1);
        if self.types.shape(row) != Shape::Class {
            return;
        }
        let class = self.types.all[row as usize].key;
        let Some((parameter, body)) = self.lambda_of(at) else {
            return;
        };
        let method = self.text(self.declarations.members[member as usize].name).to_vec();
        if method == b"include" {
            let read = self.path(body, parameter).and_then(|path| self.column(class, &path));
            if let Some(read) = read
                && !self.is_relation(read)
            {
                self.found("invalid-argument", at);
            }

            return;
        }
        if method.starts_with(b"sortedBy")
            && let Some(read) = self.path(body, parameter).and_then(|path| self.column(class, &path))
            && self.is_relation(read)
        {
            self.found("invalid-argument", body);

            return;
        }
        self.query_reads(body, class, parameter);
    }

    fn query_reads(&mut self, at: At, class: u32, parameter: Name) {
        if let Some(path) = self.path(at, parameter) {
            if let Some(read) = self.column(class, &path) {
                let attributes = self.declarations.members[read as usize].attributes().to_vec();
                if self.has_attribute(&attributes, b"NotMapped") {
                    self.found("invalid-argument", at);
                }
            }

            return;
        }
        let parts = self.parts(at);
        if let (NodeKind::MethodCall | NodeKind::NullSafeMethodCall, &[object, named, ..]) =
            (self.kind(at), parts.as_slice())
            && let Some(read) = self.path(object, parameter).and_then(|path| self.column(class, &path))
        {
            let value = self.value_of(read);
            let value = self.types.without(value, NULL);
            let called = self.name(named);
            if value == crate::types::TEXT && !TEXT_METHODS.contains(&self.text(called)) {
                self.found("invalid-argument", at);

                return;
            }
        }
        for part in parts {
            self.query_reads(part, class, parameter);
        }
    }

    /// Refuses a second list in one chain of includes, and an upsert matched on columns no unique index holds.
    pub(super) fn query_call(&mut self, of: TypeId, before: At, called: Name, arguments: Option<At>) {
        let method = self.text(called).to_vec();
        if method != b"include" && method != b"executeUpsert" {
            return;
        }
        let Some(class) = self.rows_of(of) else {
            return;
        };
        let written: Vec<At> = arguments.map(|list| self.parts(list)).unwrap_or_default();
        if method == b"include" {
            self.include_chain(class, before, &written);
        } else if let Some(&second) = written.get(1)
            && let Some(&build) = self.parts(second).last()
        {
            self.upsert_key(class, build);
        }
    }

    /// Whether the lambda the first of `arguments` writes reads a list of the row `class`.
    fn includes_list(&mut self, class: u32, arguments: &[At]) -> bool {
        let Some(&first) = arguments.first() else {
            return false;
        };
        let Some(&value) = self.parts(first).last() else {
            return false;
        };
        let Some((parameter, body)) = self.lambda_of(value) else {
            return false;
        };
        let Some(read) = self.path(body, parameter).and_then(|path| self.column(class, &path)) else {
            return false;
        };
        let value = self.value_of(read);
        let value = self.types.without(value, NULL);

        self.types.shape(value) == Shape::List
    }

    fn include_chain(&mut self, class: u32, before: At, arguments: &[At]) {
        if !self.includes_list(class, arguments) {
            return;
        }
        let mut receiver = before;
        loop {
            let parts = self.parts(receiver);
            let (NodeKind::MethodCall, &[object, named, ..]) = (self.kind(receiver), parts.as_slice()) else {
                return;
            };
            let called = self.name(named);
            if self.text(called) == b"include" {
                let earlier = self.child(receiver, NodeKind::ArgumentList).map(|list| self.parts(list));
                if self.includes_list(class, &earlier.unwrap_or_default()) {
                    let list = self.parts(arguments[0]).last().copied().unwrap_or(before);
                    self.found("invalid-argument", list);

                    return;
                }
            }
            receiver = object;
        }
    }

    /// The columns each `match` of the lambda `build` names, or nothing when the lambda is not a chain of them.
    fn matched(&mut self, build: At) -> Option<Vec<Name>> {
        let (parameter, mut receiver) = self.lambda_of(build)?;
        let mut matches = Vec::new();
        loop {
            let parts = self.parts(receiver);
            let (NodeKind::MethodCall, &[object, named, ..]) = (self.kind(receiver), parts.as_slice()) else {
                break;
            };
            let called = self.name(named);
            if self.text(called) != b"match" {
                return None;
            }
            let list = self.child(receiver, NodeKind::ArgumentList)?;
            let mut columns = Vec::new();
            for argument in self.parts(list) {
                let value = *self.parts(argument).last()?;
                let (row, body) = self.lambda_of(value)?;
                match self.path(body, row)?.as_slice() {
                    &[column] => columns.push(column),
                    _ => return None,
                }
            }
            match columns.as_slice() {
                &[target, source] if target == source => matches.push(target),
                _ => return None,
            }
            receiver = object;
        }
        let ends = self.path(receiver, parameter).is_some_and(|path| path.is_empty());

        (ends && !matches.is_empty()).then_some(matches)
    }

    /// Whether the primary key or a unique index of `class` holds exactly `names`.
    fn indexed(&mut self, class: u32, names: &[Vec<u8>]) -> bool {
        let same = |key: &[Vec<u8>]| key.len() == names.len() && names.iter().all(|name| key.contains(name));
        let mut primary = Vec::new();
        let members: Vec<u32> = self.declarations.classes[class as usize].members.values().copied().collect();
        for member in members {
            let attributes = self.declarations.members[member as usize].attributes().to_vec();
            if self.has_attribute(&attributes, b"Key") {
                primary.push(self.text(self.declarations.members[member as usize].name).to_vec());
            }
        }
        for at in self.declarations.classes[class as usize].attributes.clone() {
            let key = self.is_data_attribute(at, b"PrimaryKey");
            let index = self.is_data_attribute(at, b"Index");
            if !key && !index {
                continue;
            }
            let mut columns = Vec::new();
            let mut unique = key;
            for (named, values) in self.attribute_arguments(at) {
                if named.is_some_and(|named| self.text(named) == b"isUnique") {
                    unique = values.iter().any(|&one| self.text(self.name(one)) == b"true");
                    continue;
                }
                for value in values {
                    let mut all = vec![value];
                    while let Some(one) = all.pop() {
                        match self.string_of(one) {
                            Some(text) => columns.push(text),
                            None => all.extend(self.parts(one)),
                        }
                    }
                }
            }
            if unique && same(&columns) {
                return true;
            }
        }

        same(&primary)
    }

    fn upsert_key(&mut self, class: u32, build: At) {
        let matched = self.matched(build);
        let held = matched.is_some_and(|names| {
            let names: Vec<Vec<u8>> = names.into_iter().map(|name| self.text(name).to_vec()).collect();

            self.indexed(class, &names)
        });
        if !held {
            self.found("invalid-argument", build);
        }
    }
}
