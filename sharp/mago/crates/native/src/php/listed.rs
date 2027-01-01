//! PHP's `extract` and `compact` in a compiled method, which write and read its variables by their names. Such a method
//! holds each of its variables as one that may hold nothing.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use super::scope;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the code reads variables by name: by `extract`, `compact` or a variable variable.
fn lists(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::IndirectVariable(_) | Node::NestedVariable(_))
        || matches!(node, Node::FunctionCall(call) if matches!(
            call.function,
            Expression::Identifier(name) if [b"extract".as_slice(), b"compact"]
                .iter()
                .any(|listing| name.last_segment().eq_ignore_ascii_case(listing))
        ));
    node.visit_children(&mut |child| found = found || lists(child));

    found
}

impl Front<'_> {
    /// The name that a variable variable names.
    fn variable_name(&mut self, body: &mut Body, variable: &Variable<'_>) -> Result<mir::Expression, Unsupported> {
        match variable {
            Variable::Indirect(indirect) => self.value_of(body, indirect.expression, Type::Mixed),
            Variable::Nested(nested) => {
                self.value_of(body, &Expression::Variable(nested.variable.clone()), Type::Mixed)
            }
            Variable::Direct(direct) => self.refuse(direct, "This expression"),
        }
    }

    /// A read of a variable variable.
    pub(super) fn named_read(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        variable: &Variable<'_>,
    ) -> Result<Value, Unsupported> {
        let name = self.variable_name(body, variable)?;
        let mut setup = Vec::new();
        let held = self.held(body, true, &mut setup);
        let passed = vec![
            mir::Expression::Local(held),
            name,
            mir::Expression::Text(self.file.as_bytes().to_vec()),
            mir::Expression::Int(i64::from(self.line_of(node))),
        ];
        self.raises = true;
        let found = mir::Expression::Given("sharp_named_variable", Type::Mixed, passed);

        Ok((mir::Expression::Around(setup, Box::new(found), Vec::new()), Type::Mixed))
    }

    /// A write of a variable variable.
    pub(super) fn named_write(
        &mut self,
        body: &mut Body,
        variable: &Variable<'_>,
        value: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        let value = self.value_of(body, value, Type::Mixed)?;

        self.named_set(body, variable, value)
    }

    /// A write of a value, of any type, into the variable a variable variable names.
    pub(super) fn named_set(
        &mut self,
        body: &mut Body,
        variable: &Variable<'_>,
        value: mir::Expression,
    ) -> Result<mir::Statement, Unsupported> {
        let name = self.variable_name(body, variable)?;
        let written = body.temporary((Type::Array, None));
        let given = body.temporary((Type::Mixed, None));
        // The value runs before the name, as it does where the variable is written by its name.
        let mut setup = vec![mir::Statement::Set(given, value)];
        let passed = vec![name, mir::Expression::Local(given)];
        setup.push(mir::Statement::Set(written, mir::Expression::Given("sharp_named", Type::Array, passed)));
        write_named(body, written, &mut setup);
        let count = mir::Expression::ArrayCount(Box::new(mir::Expression::Local(written)));

        Ok(mir::Statement::Evaluate(mir::Expression::Around(setup, Box::new(count), Vec::new())))
    }

    /// Holds each variable of a method that lists its variables as one that may hold nothing, of any type. A method
    /// found to list them is written again, so its parameters take such a variable too.
    pub(super) fn unsettle_listed(&mut self, node: Node<'_, '_>) -> Result<(), Unsupported> {
        if self.script || self.scoped || !lists(node) {
            return Ok(());
        }
        let mut names = Vec::new();
        scope::variables(node, &mut names);
        let mut added = false;
        for name in names {
            if !self.is_unsettled(&name) {
                added = true;
                self.widened.insert(name.clone());
                self.unsettled.push(name);
            }
        }
        if added {
            return Err(self.unsupported("A method that reads its variables by name"));
        }

        Ok(())
    }

    /// Starts the array of the variables that code reads by name and that the method never names itself.
    pub(super) fn declare_named(&self, body: &mut Body, node: Node<'_, '_>, statements: &mut Vec<mir::Statement>) {
        if self.script || self.scoped || !lists(node) {
            return;
        }
        let named = body.temporary((Type::Array, None));
        statements.push(mir::Statement::Set(named, mir::Expression::ArrayOf(Vec::new())));
        body.named_variables = Some(named);
    }

    /// The method's variables as the array of those that hold something, which `setup` makes.
    fn held(&self, body: &mut Body, this: bool, setup: &mut Vec<mir::Statement>) -> mir::Local {
        let mut names: Vec<_> = body.names.iter().filter(|(name, _)| this || name.as_slice() != b"$this").collect();
        names.sort_unstable_by_key(|(_, local)| local.0);
        let names: Vec<_> = names.into_iter().map(|(name, local)| (name.clone(), *local)).collect();
        let held = body.temporary((Type::Array, None));
        let extra = body.named_variables.map(mir::Expression::Local);
        setup.push(mir::Statement::Set(held, extra.unwrap_or_else(|| mir::Expression::ArrayOf(Vec::new()))));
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
        write_named(body, written, &mut setup);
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
        // A script's variables are each a local, so it has no array of those it sets by name.
        let held = if self.script {
            self.defined_variables(body)
        } else {
            mir::Expression::Local(self.held(body, true, &mut setup))
        };
        let passed = vec![
            held,
            mir::Expression::ArrayOf(named),
            mir::Expression::Text(self.file.as_bytes().to_vec()),
            mir::Expression::Int(i64::from(self.line_of(node))),
        ];
        self.raises = true;
        let found = mir::Expression::Given("sharp_compact", Type::Array, passed);

        Ok((mir::Expression::Around(setup, Box::new(found), Vec::new()), Type::Array))
    }
}

/// Gives each variable of the method what `written` holds under its name, and keeps the names no variable has.
fn write_named(body: &Body, written: mir::Local, setup: &mut Vec<mir::Statement>) {
    let mut names: Vec<_> = body.names.iter().filter(|(name, _)| name.as_slice() != b"$this").collect();
    names.sort_unstable_by_key(|(_, local)| local.0);
    if let Some(named) = body.named_variables {
        let both = [named, written]
            .map(|local| mir::Item::Next(boxed(Type::Array, mir::Expression::Local(local))))
            .into_iter()
            .collect();
        let merged = vec![mir::Expression::ArrayOf(both)];
        setup.push(mir::Statement::Set(named, mir::Expression::Given("sharp_array_merge", Type::Array, merged)));
    }
    for (name, &local) in names {
        // A variable the method gives one type is one no name reaches: the method's own temporaries.
        if body.locals[local.0] != Type::Mixed {
            continue;
        }
        let passed = vec![mir::Expression::Local(written), text(name), mir::Expression::Local(local)];
        setup.push(mir::Statement::Set(local, mir::Expression::Given("sharp_extract_into", Type::Mixed, passed)));
    }
}

/// The variable's name, which its `$` is no part of.
fn text(name: &[u8]) -> mir::Expression {
    mir::Expression::Text(name.strip_prefix(b"$").unwrap_or(name).to_vec())
}
