//! PHP's `extract` and `compact` in a compiled method, which write and read its variables by their names. Such a method
//! holds each of its variables as one that may hold nothing.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use super::scope;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the code calls `extract` or `compact`.
fn lists(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::FunctionCall(call) if matches!(
        call.function,
        Expression::Identifier(name) if [b"extract".as_slice(), b"compact"]
            .iter()
            .any(|listing| name.last_segment().eq_ignore_ascii_case(listing))
    ));
    node.visit_children(&mut |child| found = found || lists(child));

    found
}

impl Front<'_> {
    /// Holds each variable of a method that lists its variables as one that may hold nothing, of any type.
    pub(super) fn unsettle_listed(&mut self, node: Node<'_, '_>) {
        if self.script || self.scoped || !lists(node) {
            return;
        }
        let mut names = Vec::new();
        scope::variables(node, &mut names);
        for name in names {
            if !self.is_unsettled(&name) {
                self.widened.insert(name.clone());
                self.unsettled.push(name);
            }
        }
    }

    /// The method's variables as the array of those that hold something, which `setup` makes.
    fn held(&self, body: &mut Body, this: bool, setup: &mut Vec<mir::Statement>) -> mir::Local {
        let mut names: Vec<_> = body.names.iter().filter(|(name, _)| this || name.as_slice() != b"$this").collect();
        names.sort_unstable_by_key(|(_, local)| local.0);
        let names: Vec<_> = names.into_iter().map(|(name, local)| (name.clone(), *local)).collect();
        let held = body.temporary((Type::Array, None));
        setup.push(mir::Statement::Set(held, mir::Expression::ArrayOf(Vec::new())));
        for (name, local) in names {
            let value = mir::Expression::Local(local);
            let kind = body.locals[local.0];
            let value = if kind == Type::Mixed { value } else { boxed(kind, value) };
            let passed = vec![mir::Expression::Local(held), text(&name), value];
            setup.push(mir::Statement::Set(held, mir::Expression::Given("sharp_held", Type::Array, passed)));
        }

        held
    }

    pub(super) fn extract_variables(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let (data, flags, prefix) = match arguments {
            [data] => (*data, None, None),
            [data, flags] => (*data, Some(*flags), None),
            [data, flags, prefix] => (*data, Some(*flags), Some(*prefix)),
            _ => return self.refuse(node, "An `extract` with these arguments"),
        };
        let data = self.value_of(body, data, Type::Array)?;
        let flags = match flags {
            Some(flags) => self.value_of(body, flags, Type::Int)?,
            None => mir::Expression::Int(0),
        };
        let prefix = match prefix {
            Some(prefix) => self.value_of(body, prefix, Type::Text)?,
            None => mir::Expression::Text(Vec::new()),
        };
        let mut setup = Vec::new();
        let held = self.held(body, false, &mut setup);
        let written = body.temporary((Type::Array, None));
        let passed = vec![data, mir::Expression::Local(held), flags, prefix];
        setup.push(mir::Statement::Set(written, mir::Expression::Runtime("sharp_extract", Type::Array, passed)));
        let mut names: Vec<_> = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this").collect();
        names.sort_unstable_by_key(|(_, local)| local.0);
        for (name, &local) in names {
            // A variable the method gives one type is one `extract` can't reach: the method's own temporaries.
            if body.locals[local.0] != Type::Mixed {
                continue;
            }
            let passed = vec![mir::Expression::Local(written), text(name), mir::Expression::Local(local)];
            setup.push(mir::Statement::Set(local, mir::Expression::Given("sharp_extract_into", Type::Mixed, passed)));
        }
        self.raises = true;
        let count = mir::Expression::ArrayCount(Box::new(mir::Expression::Local(written)));

        Ok((mir::Expression::Around(setup, Box::new(count), Vec::new()), Type::Int))
    }

    pub(super) fn compact_variables(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        arguments: &[&Expression<'_>],
    ) -> Result<Value, Unsupported> {
        let mut named = Vec::with_capacity(arguments.len());
        for argument in arguments {
            named.push(mir::Item::Next(self.value_of(body, argument, Type::Mixed)?));
        }
        let mut setup = Vec::new();
        let held = self.held(body, true, &mut setup);
        let passed = vec![
            mir::Expression::Local(held),
            mir::Expression::ArrayOf(named),
            mir::Expression::Text(self.file.as_bytes().to_vec()),
            mir::Expression::Int(i64::from(self.line_of(node))),
        ];
        self.raises = true;
        let found = mir::Expression::Given("sharp_compact", Type::Array, passed);

        Ok((mir::Expression::Around(setup, Box::new(found), Vec::new()), Type::Array))
    }
}

/// The variable's name, which its `$` is no part of.
fn text(name: &[u8]) -> mir::Expression {
    mir::Expression::Text(name.strip_prefix(b"$").unwrap_or(name).to_vec())
}
