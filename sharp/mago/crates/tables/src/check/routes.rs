//! The rules of `Sharp.Net.Routes`: a matched route's handler runs once `main` returns, so it is written where it is
//! mapped, holds no local, and nothing maps a route where leaving `main` would end it.

use mago_syntax::cst::NodeKind;

use crate::declarations::At;
use crate::declarations::Sort;
use crate::types::Shape;
use crate::types::TypeId;

use super::Checker;

const ROUTES: &[u8] = b"Sharp\\Net\\Routes";

impl Checker<'_> {
    pub(super) fn is_routes(&self, of: TypeId) -> bool {
        self.types.shape(of) == Shape::Class && {
            let class = self.types.all[of as usize].key;

            self.text(self.declarations.classes[class as usize].name) == ROUTES
        }
    }

    /// Refuses a `RoutePath` built from anything but one string literal, since each route check reads its pattern.
    pub(super) fn route_paths(&mut self) {
        for file in 0..self.tables.files.len() as u32 {
            for row in 0..self.tables.files[file as usize].len() as u32 {
                let at = At { file, row };
                if self.kind(at) != NodeKind::Instantiation {
                    continue;
                }
                let Some(&class) = self.parts(at).first() else {
                    continue;
                };
                let called = self.name(class);
                let short = self.short_name(called);
                if self.text(short) != b"RoutePath" {
                    continue;
                }
                let first = self
                    .child(at, NodeKind::ArgumentList)
                    .and_then(|list| self.parts(list).first().copied())
                    .and_then(|argument| self.parts(argument).last().copied());
                if let Some(pattern) = first
                    && self.kind(pattern) != NodeKind::LiteralString
                {
                    self.found("invalid-argument", pattern);
                }
            }
        }
    }

    /// Refuses a handler the compiler can't call after `main`, and `defaults` the route's struct can't take.
    pub(super) fn route_call(&mut self, of: TypeId, called: u32, arguments: Option<At>) {
        if self.types.shape(of) != Shape::Class {
            return;
        }
        let class = self.types.all[of as usize].key;
        let class = self.text(self.declarations.classes[class as usize].name).to_vec();
        let class = class.as_slice();
        let method = self.text(called).to_vec();
        let method = method.as_slice();
        let (handler, defaults) = match (class, method) {
            (ROUTES, b"mcp") => (usize::MAX, None),
            (ROUTES, b"get" | b"post" | b"put" | b"patch" | b"delete") => (1, Some((0, 2))),
            (ROUTES, b"map") => (2, Some((1, 3))),
            (ROUTES, b"group") => (1, None),
            (ROUTES, b"fallback") => (0, None),
            (b"Sharp\\System\\Commands", b"add") => (2, None),
            _ => return,
        };
        let written: Vec<At> = arguments.map(|list| self.parts(list)).unwrap_or_default();
        if class == ROUTES && method == b"mcp" {
            if let Some(&tools) = written.get(1)
                && let Some(&value) = self.parts(tools).last()
            {
                let count = self.report.found.len();
                let given = self.value(value, crate::types::ANY);
                self.report.found.truncate(count);
                self.mcp_server(given, value);
            }

            return;
        }
        let value_of = |checker: &Self, argument: At| checker.parts(argument).last().copied();
        if let Some(value) = written.get(handler).and_then(|&argument| value_of(self, argument)) {
            self.handler(value);
        }
        let Some((path, position)) = defaults else {
            return;
        };
        let named = written.iter().copied().find(|&argument| {
            self.kind(argument) == NodeKind::NamedArgument
                && self.parts(argument).first().is_some_and(|&one| self.text(self.name(one)) == b"defaults")
        });
        let defaults = named
            .or_else(|| written.get(position).copied().filter(|&one| self.kind(one) == NodeKind::PositionalArgument));
        let defaults = defaults.and_then(|argument| value_of(self, argument));
        let path = written.get(path).and_then(|&argument| value_of(self, argument));
        if let (Some(path), Some(defaults)) = (path, defaults)
            && self.kind(defaults) == NodeKind::Array
        {
            self.route_defaults(path, defaults);
        }
    }

    /// A handler is a method reference, or a lambda that holds none of the method's locals.
    fn handler(&mut self, at: At) {
        let fine = match self.kind(at) {
            NodeKind::ArrowFunction | NodeKind::Closure => !self.captures(at),
            _ => self.is_reference(at),
        };
        if !fine {
            self.found("invalid-argument", at);
        }
    }

    fn is_reference(&mut self, at: At) -> bool {
        match self.kind(at) {
            NodeKind::StaticPropertyAccess | NodeKind::ClassConstantAccess => true,
            NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess => {
                let mut object = at;
                while matches!(self.kind(object), NodeKind::PropertyAccess | NodeKind::NullSafePropertyAccess) {
                    let Some(&inner) = self.parts(object).first() else {
                        return false;
                    };
                    object = inner;
                }

                matches!(self.kind(object), NodeKind::ConstantAccess | NodeKind::Identifier)
                    && self.read(object).is_none()
                    || matches!(self.kind(object), NodeKind::StaticPropertyAccess | NodeKind::ClassConstantAccess)
            }
            _ => false,
        }
    }

    /// Whether the lambda `at` reads a local of the method around it.
    fn captures(&mut self, at: At) -> bool {
        let end = self.tables.files[at.file as usize][at.row as usize].end;
        let mut own = Vec::new();
        for row in at.row + 1..end {
            let one = At { file: at.file, row };
            match self.kind(one) {
                NodeKind::FunctionLikeParameter => {
                    if let Some(named) = self.child(one, NodeKind::DirectVariable) {
                        own.push(self.name(named));
                    }
                }
                NodeKind::ConstantAccess => {
                    if let Some(local) = self.read(one)
                        && !own.contains(&self.locals[local].name)
                    {
                        return true;
                    }
                }
                _ => {}
            }
        }

        false
    }

    /// The pattern the static of a class that `path` reads builds its `RoutePath` from.
    fn pattern(&mut self, path: At) -> Option<Vec<u8>> {
        let parts = self.parts(path);
        let &[object, named] = parts.as_slice() else {
            return None;
        };
        let class = self.parts(object).first().copied()?;
        let called = self.name(class);
        let class = self.class_named(called, class)?;
        let name = self.name(named);
        let member = *self.declarations.classes[class as usize].members.get(&name)?;
        let at = self.declarations.members[member as usize].at;
        let end = self.tables.files.get(at.file as usize)?[at.row as usize].end;
        let literal = (at.row..end)
            .map(|row| At { file: at.file, row })
            .find(|&one| self.kind(one) == NodeKind::LiteralString)?;

        self.string_of(literal)
    }

    /// Each key of `defaults` is a literal naming a field of the struct `path` reads, which the pattern doesn't give,
    /// and each value has that field's type.
    fn route_defaults(&mut self, path: At, defaults: At) {
        let pattern = self.pattern(path).unwrap_or_default();
        let count = self.report.found.len();
        let given = self.value(path, crate::types::ANY);
        self.report.found.truncate(count);
        if self.types.shape(given) != Shape::Class {
            return;
        }
        let route = self.types.argument(given, 0);
        if self.types.shape(route) != Shape::Class {
            return;
        }
        let route = self.types.all[route as usize].key;
        for element in self.parts(defaults) {
            let Some(&pair) = self.parts(element).first() else {
                continue;
            };
            let parts = self.parts(pair);
            let &[key, value] = parts.as_slice() else {
                continue;
            };
            let Some(name) = self.string_of(key) else {
                self.found("invalid-argument", key);
                continue;
            };
            let given_twice = pattern.split(|&byte| byte == b'/').any(|segment| segment_name(segment) == Some(&*name));
            let interned = self.tables.names.intern(&name);
            let field = self.declarations.classes[route as usize].members.get(&interned).copied();
            let field = field.filter(|&member| {
                let member = &self.declarations.members[member as usize];

                member.sort == Sort::Property && !member.is_static
            });
            let Some(field) = field.filter(|_| !given_twice) else {
                self.found("invalid-argument", key);
                continue;
            };
            let wanted = self.value_of(field);
            let count = self.report.found.len();
            let held = self.value(value, wanted);
            self.report.found.truncate(count);
            self.take(held, wanted, value, "invalid-argument", "invalid-argument");
        }
    }

    /// Refuses the routes the method at `method` maps inside a `try`, a `using` or a lambda another call takes.
    pub(super) fn route_chains(&mut self, method: At) {
        if self.routes.is_empty() {
            return;
        }
        let routes = std::mem::take(&mut self.routes);
        let end = self.tables.files[method.file as usize][method.row as usize].end;
        let rows: Vec<At> = (method.row..end).map(|row| At { file: method.file, row }).collect();
        let mut mapping = Vec::new();
        let mut calls = Vec::new();
        for &at in &rows {
            let call = matches!(
                self.kind(at),
                NodeKind::MethodCall | NodeKind::NullSafeMethodCall | NodeKind::StaticMethodCall
            );
            if !call {
                if self.kind(at) == NodeKind::Instantiation && routes.contains(&at.row) {
                    mapping.push(at.row);
                }
                continue;
            }
            let parts = self.parts(at);
            let arguments = self.child(at, NodeKind::ArgumentList).map(|list| self.parts(list)).unwrap_or_default();
            let values: Vec<At> =
                arguments.iter().filter_map(|&argument| self.parts(argument).last().copied()).collect();
            let receives = parts.first().is_some_and(|one| routes.contains(&one.row));
            if routes.contains(&at.row) || receives || values.iter().any(|one| routes.contains(&one.row)) {
                mapping.push(at.row);
            } else {
                calls.push(values);
            }
        }
        let mapped_within = |checker: &Self, at: At, from: u32| {
            let end = checker.tables.files[at.file as usize][at.row as usize].end;

            mapping.iter().copied().find(|&row| row >= from && row < end)
        };
        let mut wrapped = None;
        for &at in &rows {
            if self.kind(at) == NodeKind::Try {
                wrapped = wrapped.or_else(|| mapped_within(self, at, at.row));
            } else if self.kind(at) == NodeKind::Block {
                let using = self
                    .parts(at)
                    .into_iter()
                    .find(|&one| self.kind(one) == NodeKind::LocalDeclaration && self.text(self.name(one)) == b"using");
                if let Some(using) = using {
                    wrapped = wrapped.or_else(|| mapped_within(self, at, using.row));
                }
            }
        }
        for value in calls.into_iter().flatten() {
            if matches!(self.kind(value), NodeKind::ArrowFunction | NodeKind::Closure) {
                wrapped = wrapped.or_else(|| mapped_within(self, value, value.row));
            }
        }
        if let Some(row) = wrapped {
            self.found("invalid-argument", At { file: method.file, row });
        }
    }
}

/// The name a `{name}` segment of a route's pattern gives, as `{page?}`, `{**path}` and `{slug:regex(...)}` write one.
fn segment_name(segment: &[u8]) -> Option<&[u8]> {
    let inner = segment.strip_prefix(b"{")?;
    let head = &inner[..inner.iter().rposition(|&byte| byte == b'}')?];
    let head = head.split(|&byte| byte == b':').next().unwrap_or(head);
    let head = head.strip_prefix(b"**").unwrap_or(head);

    Some(head.strip_suffix(b"?").unwrap_or(head))
}
