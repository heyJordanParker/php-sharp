//! The constants a program reads by a bare name, and those a text declares with `const`.

use mago_span::HasSpan;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Expression;

use super::Body;
use super::Front;
use super::full_name;
use super::magic;
use crate::constants;
use crate::front::Unsupported;
use crate::mir;

/// Whether the function of the name is one PHP keeps constants by.
pub(super) fn names_constants(name: &[u8]) -> bool {
    matches!(name, b"define" | b"defined" | b"constant")
}

impl Front<'_> {
    /// A call of one of those functions, which the running program answers by its name.
    pub(super) fn constant_call(
        &mut self,
        body: &mut Body,
        node: &impl HasSpan,
        function: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<(mir::Expression, mir::Type), Unsupported> {
        let taken = if function == b"define" { 2 } else { 1 };
        if arguments.len() != taken {
            return self.refuse(node, "A call of this function");
        }
        let values = arguments.iter().map(|argument| self.value_of(body, argument, mir::Type::Mixed));
        let values = values.collect::<Result<_, _>>()?;

        Ok((self.by_name(node, function, values), mir::Type::Mixed))
    }

    /// What a bare name reads: the value PHP gives every program, or else the constant the running program holds under
    /// it. Inside a namespace that is the namespace's own name where something declares it, and else the global one.
    pub(super) fn bare_constant(&mut self, access: &ConstantAccess<'_>) -> (mir::Expression, mir::Type) {
        let written = access.name.value();
        let global = written.strip_prefix(b"\\").unwrap_or(written);
        let unit = self.classes.get(self.text).map(|held| held.unit);
        let full = unit.and_then(|unit| self.names.get(unit)).map_or(global, |names| full_name(names, &access.name));
        let full = full.strip_prefix(b"\\").unwrap_or(full).to_vec();
        if full == global {
            // The runtime says PHP's deprecation as the program reads the constant.
            let known = magic::constant(global).filter(|_| constants::deprecation(global).is_none());

            return known.unwrap_or_else(|| (self.read_constant(access, global), mir::Type::Mixed));
        }
        let name = mir::Expression::Boxed(mir::Type::Text, Box::new(mir::Expression::Text(full.clone())));
        let declared = self.by_name(access, b"defined", vec![name]);
        let own = self.read_constant(access, &full);
        let other = match magic::constant(global) {
            Some((value, mir::Type::Mixed)) => value,
            Some((value, kind)) => mir::Expression::Boxed(kind, Box::new(value)),
            None => self.read_constant(access, global),
        };
        let declared = Box::new(mir::Expression::Cast(mir::Type::Bool, Box::new(declared)));

        (mir::Expression::Conditional(declared, Box::new(own), Box::new(other)), mir::Type::Mixed)
    }

    /// `const NAME = value;` at a file's top, which declares each name in its namespace as the statement runs.
    pub(super) fn declared_constants(
        &mut self,
        body: &mut Body,
        constant: &mago_syntax::cst::Constant<'_>,
    ) -> Result<Vec<mir::Statement>, Unsupported> {
        let at = constant.span().start.offset;
        let around = self.namespaces.iter().find(|(start, end, _)| *start <= at && at < *end);
        let namespace = around.map_or_else(Vec::new, |(_, _, name)| name.clone());
        let mut written = Vec::new();
        for item in constant.items.iter() {
            let mut name = namespace.clone();
            if !name.is_empty() {
                name.push(b'\\');
            }
            name.extend_from_slice(item.name.value);
            let name = mir::Expression::Boxed(mir::Type::Text, Box::new(mir::Expression::Text(name)));
            let value = self.value_of(body, item.value, mir::Type::Mixed)?;
            written.push(mir::Statement::Evaluate(self.by_name(item, b"define", vec![name, value])));
        }

        Ok(written)
    }

    fn read_constant(&mut self, node: &impl HasSpan, name: &[u8]) -> mir::Expression {
        let name = mir::Expression::Boxed(mir::Type::Text, Box::new(mir::Expression::Text(name.to_vec())));

        self.by_name(node, b"constant", vec![name])
    }

    /// A call of PHP's function of the name, which may throw.
    fn by_name(&mut self, node: &impl HasSpan, function: &[u8], values: Vec<mir::Expression>) -> mir::Expression {
        self.raises = true;
        // Compiled code has no function table to look through: it calls the runtime's own.
        if !self.script {
            let symbol = match function {
                b"define" => "sharp_define",
                b"defined" => "sharp_constant_defined",
                _ => "sharp_constant",
            };

            return mir::Expression::Runtime(symbol, mir::Type::Mixed, values);
        }
        let line = self.line_of(node).to_string();
        let site = [function, self.file.as_bytes(), line.as_bytes()];
        let mut passed: Vec<_> = site.iter().map(|name| mir::Expression::Text(name.to_vec())).collect();
        passed.extend(values);

        mir::Expression::Runtime("sharp_call_function", mir::Type::Mixed, passed)
    }
}
