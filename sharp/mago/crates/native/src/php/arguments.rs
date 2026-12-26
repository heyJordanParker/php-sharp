//! `func_num_args`, `func_get_args` and `func_get_arg`. Only a function that asks for its arguments is told them: each
//! call of its name says how many it gives, and what it gives past the parameters.

use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

const ASKING: [&[u8]; 3] = [b"func_num_args", b"func_get_args", b"func_get_arg"];

/// What a function that asks for its arguments holds: what the call gave, and its parameters' locals.
pub(super) struct Given {
    told: mir::Local,
    parameters: Vec<mir::Local>,
}

/// Whether the node's own code, no closure's or class's in it, asks for its arguments.
fn asks(node: Node<'_, '_>) -> bool {
    if matches!(node, Node::Closure(_) | Node::ArrowFunction(_) | Node::AnonymousClass(_)) {
        return false;
    }
    if let Node::FunctionCall(call) = node
        && let Expression::Identifier(name) = call.function
    {
        let name = name.value();
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        if ASKING.iter().any(|asking| name.eq_ignore_ascii_case(asking)) {
            return true;
        }
    }
    let mut found = false;
    node.visit_children(&mut |child| found = found || asks(child));

    found
}

impl Front<'_> {
    /// Whether a method or a function of the name asks for its arguments, so every call of the name says them.
    pub(super) fn counts(&mut self, name: &[u8]) -> bool {
        if self.script {
            return false;
        }
        let name = name.to_ascii_lowercase();
        if let Some(counts) = self.counting.get(&name) {
            return *counts;
        }
        let method = self.classes.iter().flat_map(|class| class.members).any(|member| {
            matches!(member, ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(&name) && asks(Node::Method(method)))
        });
        let counts = method || self.free_asks(&name, |function| asks(Node::Function(function)));
        self.counting.insert(name, counts);

        counts
    }

    /// Takes what the call gave into the body of a function that asks for it.
    pub(super) fn take_arguments(
        &self,
        body: &mut Body,
        node: Node<'_, '_>,
        parameters: Vec<mir::Local>,
        statements: &mut Vec<mir::Statement>,
    ) {
        if self.script || !asks(node) {
            return;
        }
        let told = body.temporary((Type::Array, None));
        let count = vec![mir::Expression::Int(parameters.len() as i64)];
        let taken = mir::Expression::Runtime("sharp_arguments_take", Type::Array, count);
        statements.push(mir::Statement::Set(told, taken));
        body.arguments = Some(Given { told, parameters });
    }

    /// A call of one of the three functions, or `None` for another.
    pub(super) fn arguments_call(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Option<Value>, Unsupported> {
        if !ASKING.contains(&name) {
            return Ok(None);
        }
        let Some(given) = &body.arguments else {
            return self.refuse(expression, "A function's arguments read outside the function");
        };
        let told = mir::Expression::Local(given.told);
        let held = given
            .parameters
            .iter()
            .map(|local| mir::Item::Next(boxed(body.locals[local.0], mir::Expression::Local(*local))));
        let held = mir::Expression::ArrayOf(held.collect());

        Ok(Some(match (name, arguments) {
            (b"func_num_args", []) => {
                (mir::Expression::Runtime("sharp_arguments_count", Type::Int, vec![told]), Type::Int)
            }
            (b"func_get_args", []) => {
                (mir::Expression::Runtime("sharp_arguments_all", Type::Array, vec![told, held]), Type::Array)
            }
            (b"func_get_arg", [position]) => {
                let position = self.value_of(body, position, Type::Int)?;
                let passed = vec![told, held, position];
                (mir::Expression::Runtime("sharp_arguments_at", Type::Mixed, passed), Type::Mixed)
            }
            _ => return self.refuse(expression, "A call of this function with these arguments"),
        }))
    }

    /// What says to the function called what it is given: `values` of its parameters, `given` of which the source
    /// writes, and the arguments `extra` past them. Each value moves to a local first, since working it out may call
    /// another function that asks.
    pub(super) fn telling(
        &mut self,
        body: &mut Body,
        values: &mut [mir::Expression],
        kinds: &[Type],
        given: usize,
        extra: &[Argument<'_>],
    ) -> Result<mir::Expression, Unsupported> {
        let mut moved = Vec::new();
        for (value, kind) in values.iter_mut().zip(kinds) {
            let local = body.temporary((*kind, None));
            let worked = std::mem::replace(value, mir::Expression::Local(local));
            moved.push(mir::Expression::Assign(local, Box::new(worked)));
        }
        let mut past = Vec::new();
        for argument in extra {
            let Argument::Positional(argument) = argument else {
                return self.refuse(argument, "An argument by name past the parameters");
            };
            if argument.ellipsis.is_some() {
                return self.refuse(argument, "Arguments unpacked past the parameters");
            }
            let local = body.temporary((Type::Mixed, None));
            let worked = self.value_of(body, argument.value, Type::Mixed)?;
            moved.push(mir::Expression::Assign(local, Box::new(worked)));
            past.push(mir::Item::Next(mir::Expression::Local(local)));
        }
        let told = vec![mir::Expression::Int(given as i64), mir::Expression::ArrayOf(past)];
        let told = mir::Expression::Runtime("sharp_arguments_give", Type::Bool, told);

        Ok(moved.into_iter().rev().fold(told, |then, first| mir::Expression::Then(Box::new(first), Box::new(then))))
    }
}
