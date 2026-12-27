//! PHP's `func_num_args`, `func_get_args` and `func_get_arg`. A function that calls one takes, as it starts, what its
//! caller says it passed: how many arguments, and those past its parameters. The parameters give their values as they
//! are now.

use mago_syntax::cst::Argument;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameterList;
use mago_syntax::cst::Node;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

const LISTING: [&[u8]; 3] = [b"func_num_args", b"func_get_args", b"func_get_arg"];

/// Where a function that reads its arguments holds what it was passed.
pub(super) struct Passed {
    local: mir::Local,
    fixed: Vec<Vec<u8>>,
    variadic: Option<Vec<u8>>,
}

fn lists(node: Node<'_, '_>) -> bool {
    let mut found = matches!(node, Node::FunctionCall(call) if matches!(
        call.function,
        Expression::Identifier(name)
            if LISTING.iter().any(|listing| name.last_segment().eq_ignore_ascii_case(listing))
    ));
    node.visit_children(&mut |child| found = found || lists(child));

    found
}

/// Adds the name of each function and method under the node that reads its arguments.
pub(super) fn listing(node: Node<'_, '_>, found: &mut Vec<Vec<u8>>) {
    let name = match node {
        Node::Method(method) => Some(method.name.value),
        Node::Function(function) => Some(function.name.value),
        _ => None,
    };
    if let Some(name) = name
        && lists(node)
    {
        found.push(name.to_ascii_lowercase());
    }
    node.visit_children(&mut |child| listing(child, found));
}

impl Front<'_> {
    /// Whether a function of the name reads its arguments, so each call of the name says what it passes.
    pub(super) fn is_listing(&self, name: &[u8]) -> bool {
        !self.script && self.listing.iter().any(|listing| listing.eq_ignore_ascii_case(name))
    }

    /// Takes what the caller passed before the function's first statement.
    pub(super) fn open_arguments(
        &mut self,
        body: &mut Body,
        node: Node<'_, '_>,
        name: &[u8],
        parameters: &FunctionLikeParameterList<'_>,
        statements: &mut Vec<mir::Statement>,
    ) {
        if self.script || self.scoped || !lists(node) {
            return;
        }
        let (mut fixed, mut variadic) = (Vec::new(), None);
        for parameter in parameters.parameters.iter() {
            if parameter.ellipsis.is_some() {
                variadic = Some(parameter.variable.name.to_vec());
            } else {
                fixed.push(parameter.variable.name.to_vec());
            }
        }
        let local = body.temporary((Type::Array, None));
        let passed = vec![
            mir::Expression::Text(name.to_ascii_lowercase()),
            mir::Expression::Int(i64::try_from(fixed.len()).unwrap_or(i64::MAX)),
        ];
        let taken = mir::Expression::Given("sharp_passed_take", Type::Array, passed);
        statements.insert(0, mir::Statement::Set(local, taken));
        body.passed = Some(Passed { local, fixed, variadic });
    }

    /// The call, which says before it what it passes to a function that reads its arguments. `extra` are the arguments
    /// past the parameters, which no parameter takes.
    pub(super) fn said(
        &mut self,
        body: &mut Body,
        name: &[u8],
        written: &[Argument<'_>],
        extra: &[Argument<'_>],
        mut arguments: Vec<mir::Expression>,
        call: impl FnOnce(Vec<mir::Expression>) -> mir::Expression,
    ) -> Result<mir::Expression, Unsupported> {
        if !self.is_listing(name) {
            return Ok(call(arguments));
        }
        if super::parameters::spreads(written) {
            return Err(self.unsupported("A spread into a function that reads its arguments"));
        }
        let mut more = Vec::with_capacity(extra.len());
        for argument in extra {
            more.push(mir::Item::Next(self.value_of(body, argument.value(), Type::Mixed)?));
        }
        let passed = vec![
            mir::Expression::Text(name.to_ascii_lowercase()),
            mir::Expression::Int(i64::try_from(written.len()).unwrap_or(i64::MAX)),
            mir::Expression::ArrayOf(more),
        ];
        let said = mir::Statement::Evaluate(mir::Expression::Given("sharp_passed", Type::Bool, passed));

        // It is said once the last argument has run, since an argument may call a function of the same name.
        Ok(match arguments.pop() {
            Some(last) => {
                arguments.push(mir::Expression::Around(Vec::new(), Box::new(last), vec![said]));
                call(arguments)
            }
            None => mir::Expression::Around(vec![said], Box::new(call(arguments)), Vec::new()),
        })
    }

    /// One of the three calls, in a function that holds what it was passed.
    pub(super) fn argument_call(
        &mut self,
        body: &mut Body,
        node: &Expression<'_>,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Option<Value>, Unsupported> {
        if !LISTING.contains(&name) {
            return Ok(None);
        }
        let Some(Passed { local, fixed, variadic }) = &body.passed else {
            return Ok(None);
        };
        let (passed, fixed, variadic) = (*local, fixed.clone(), variadic.clone());
        let held: Vec<_> = fixed.iter().map(|name| mir::Item::Next(current(body, name))).collect();
        let rest = variadic.and_then(|name| body.names.get(&name).copied());
        let rest = rest.map_or_else(|| mir::Expression::ArrayOf(Vec::new()), mir::Expression::Local);
        let listed = vec![mir::Expression::Local(passed), mir::Expression::ArrayOf(held), rest];
        let listed = mir::Expression::Given("sharp_func_get_args", Type::Array, listed);

        Ok(Some(match (name, arguments) {
            (b"func_get_args", []) => (listed, Type::Array),
            (b"func_num_args", []) => (mir::Expression::ArrayCount(Box::new(listed)), Type::Int),
            (b"func_get_arg", [position]) => {
                let position = self.value_of(body, position, Type::Int)?;
                self.raises = true;
                let one = mir::Expression::Runtime("sharp_func_get_arg", Type::Mixed, vec![listed, position]);

                (one, Type::Mixed)
            }
            _ => return self.refuse(node, "A call of this function"),
        }))
    }
}

/// What the parameter's variable holds now, as a value of any type.
fn current(body: &Body, name: &[u8]) -> mir::Expression {
    if let Some(&holder) = body.shared.get(name) {
        return mir::Expression::Runtime("sharp_shared_get", Type::Mixed, vec![mir::Expression::Local(holder)]);
    }
    let Some(&local) = body.names.get(name) else {
        return mir::Expression::Null(Type::Mixed);
    };
    let value = mir::Expression::Local(local);
    let kind = body.locals[local.0];

    if kind == Type::Mixed { value } else { boxed(kind, value) }
}
