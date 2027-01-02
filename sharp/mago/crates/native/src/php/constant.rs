//! The constants a program reads by a bare name, and those a text declares with `const`.

use mago_hash::HashMap;
use mago_hash::HashSet;
use mago_span::HasSpan;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ConstantAccess;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Node;
use mago_syntax::cst::Statement;

use super::Body;
use super::Front;
use super::Kind;
use super::UNTOLD;
use super::Value;
use super::full_name;
use super::magic;
use crate::front::Unsupported;
use crate::mir;

/// Whether the function of the name is one PHP keeps constants by.
pub(super) fn names_constants(name: &[u8]) -> bool {
    matches!(name, b"define" | b"defined" | b"constant")
}

/// The constants the files declare: the last part of the name of each `const` and of each `define` that names its
/// constant in text, and whether a `define` names its constant by an expression, which may name any.
#[derive(Debug, Default)]
pub(super) struct Declared {
    pub(super) names: HashSet<Vec<u8>>,
    pub(super) computed: bool,
    /// The value of each `const` of a file that is a literal, by its full name. Such a file declares nothing else to
    /// load it by, so the value stands where it is read, as a function of any file is called.
    pub(super) literals: HashMap<Vec<u8>, (mir::Expression, mir::Type)>,
}

/// Adds the literal `const`s of the statements, which stand in the namespace, to `found`.
pub(super) fn literals(statements: &[Statement<'_>], namespace: &[u8], found: &mut Declared) {
    for statement in statements {
        match statement {
            Statement::Namespace(inner) => {
                let name = inner.name.as_ref().map_or(&b""[..], |name| name.value());
                literals(inner.statements().as_slice(), name, found);
            }
            Statement::Constant(constant) => {
                for item in constant.items.iter() {
                    let Expression::Literal(literal) = item.value else {
                        continue;
                    };
                    let Some(value) = literal_value(literal) else {
                        continue;
                    };
                    let separator: &[u8] = if namespace.is_empty() { b"" } else { b"\\" };
                    found.literals.insert([namespace, separator, item.name.value].concat(), value);
                }
            }
            _ => {}
        }
    }
}

/// The value of a literal, but for `null`, an `int` past its range and a text that does not read.
fn literal_value(literal: &Literal<'_>) -> Option<(mir::Expression, mir::Type)> {
    Some(match literal {
        Literal::Integer(integer) => (mir::Expression::Int(i64::try_from(integer.value?).ok()?), mir::Type::Int),
        Literal::Float(float) => (mir::Expression::Float(float.value.into_inner()), mir::Type::Float),
        Literal::String(text) => (mir::Expression::Text(text.value?.to_vec()), mir::Type::Text),
        Literal::True(_) => (mir::Expression::Bool(true), mir::Type::Bool),
        Literal::False(_) => (mir::Expression::Bool(false), mir::Type::Bool),
        Literal::Null(_) => return None,
    })
}

/// Adds what the node and the ones in it declare to `found`.
pub(super) fn declared(node: Node<'_, '_>, found: &mut Declared) {
    match node {
        Node::ConstantItem(item) => {
            found.names.insert(item.name.value.to_vec());
        }
        Node::FunctionCall(call)
            if matches!(call.function, Expression::Identifier(name)
                if name.last_segment().eq_ignore_ascii_case(b"define")) =>
        {
            let name = call.argument_list.arguments.as_slice().first().map(Argument::value);
            match name {
                Some(Expression::Literal(Literal::String(text))) if text.value.is_some() => {
                    let text = text.value.unwrap_or_default();
                    let last = text.iter().rposition(|byte| *byte == b'\\').map_or(text, |at| &text[at + 1..]);
                    found.names.insert(last.to_vec());
                }
                _ => found.computed = true,
            }
        }
        _ => {}
    }
    node.visit_children(&mut |child| declared(child, found));
}

/// What starts the name of the function that gives a value kept in a local. Where the value is written follows.
pub(super) const STANDING: &[u8] = b"\x06value ";

impl Front<'_> {
    /// The value of an expression that is written outside any function's code, as a default is.
    pub(super) fn standing(&mut self, expression: &Expression<'_>, kind: Kind) -> Result<mir::Expression, Unsupported> {
        let mut body = Body::default();
        // The value stands in more than the function that asks for it, so a part of it that is refused refuses it whole.
        let stubbing = self.stubbing.take();
        let value = self.value_as(&mut body, expression, kind, UNTOLD);
        self.stubbing = stubbing;

        Ok(self.apart(body, expression, value?, kind.0))
    }

    /// As `standing`, for a value of whichever type the expression gives, as a class constant's is.
    pub(super) fn standing_value(&mut self, expression: &Expression<'_>) -> Result<Value, Unsupported> {
        let mut body = Body::default();
        let stubbing = self.stubbing.take();
        let value = self.value(&mut body, expression);
        self.stubbing = stubbing;
        let (value, kind) = value?;

        Ok((self.apart(body, expression, value, kind), kind))
    }

    /// The value as code of any function may run it: one that keeps something in a local is a function of its own, since
    /// the code it stands in holds other values in its locals.
    fn apart(&mut self, body: Body, node: &impl HasSpan, value: mir::Expression, kind: mir::Type) -> mir::Expression {
        if body.locals.is_empty() {
            return value;
        }
        let unit = self.classes.get(self.text).map_or(0, |class| class.unit);
        let name = [STANDING, format!("{unit} {}", node.span().start.offset).as_bytes()].concat();
        let taken = self.called.len();
        let function = self.function_of(self.class, &name);
        if self.called.len() > taken {
            let given = vec![mir::Statement::Return(Some(value))];
            let written = self.written(self.class, &name, 0, body, Some((kind, None)), given);
            self.closures.insert(taken, written);
        }

        mir::Expression::Call(function, Vec::new())
    }

    /// Whether a file may declare a constant of the name in a namespace, so that reading it there asks the program.
    fn may_be_declared(&self, name: &[u8]) -> bool {
        self.constants.computed || self.constants.names.contains(name)
    }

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
        if function != b"define"
            && !self.script
            && let Some(name) = arguments.first()
        {
            self.ask_constants(name);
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
        if let Some(held) = self.constants.literals.get(&full).filter(|_| !self.script) {
            return held.clone();
        }
        // A name no file declares in any namespace is PHP's, wherever it is read.
        if full == global || (!written.contains(&b'\\') && !self.may_be_declared(global)) {
            return magic::constant(global).unwrap_or_else(|| (self.read_constant(access, global), mir::Type::Mixed));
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
                b"define" => return mir::Expression::Runtime("sharp_define", mir::Type::Mixed, values),
                b"defined" => "sharp_constant_defined",
                _ => "sharp_constant",
            };
            // The class whose code asks, which reaches what is `protected` or `private`.
            let from = mir::Expression::Text(self.classes[self.class].full.to_vec());
            let from = mir::Expression::Boxed(mir::Type::Text, Box::new(from));

            return mir::Expression::Runtime(symbol, mir::Type::Mixed, [values, vec![from]].concat());
        }
        let line = self.line_of(node).to_string();
        let site = [function, self.file.as_bytes(), line.as_bytes()];
        let mut passed: Vec<_> = site.iter().map(|name| mir::Expression::Text(name.to_vec())).collect();
        passed.extend(values);

        mir::Expression::Runtime("sharp_call_function", mir::Type::Mixed, passed)
    }
}
