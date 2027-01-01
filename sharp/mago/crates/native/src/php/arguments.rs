//! `func_num_args`, `func_get_args` and `func_get_arg`. Only a function that asks for its arguments is told them: each
//! call of its name says how many it gives, and what it gives past the parameters.

use mago_syntax::cst::Argument;
use mago_syntax::cst::ClassLikeMember;
use mago_syntax::cst::ClassLikeMemberSelector;
use mago_syntax::cst::Expression;
use mago_syntax::cst::FunctionLikeParameter;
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
#[derive(Clone)]
pub(super) struct Given {
    told: mir::Local,
    parameters: Vec<mir::Local>,
    variadic: bool,
}

/// The name a call of one of PHP's functions writes, in lower case.
fn called(expression: &Expression<'_>) -> Option<Vec<u8>> {
    let Expression::Identifier(name) = expression else {
        return None;
    };
    let name = name.value();

    Some(name.strip_prefix(b"\\").unwrap_or(name).to_ascii_lowercase())
}

/// Whether the node reads the arguments of the calls a program is in: by the trace of an exception, or by a backtrace
/// that is not told to leave them out.
pub(super) fn reads_traces(node: Node<'_, '_>) -> bool {
    let reads = match node {
        Node::MethodCall(call) => matches!(&call.method, ClassLikeMemberSelector::Identifier(method)
            if [&b"gettrace"[..], b"gettraceasstring"].contains(&method.value.to_ascii_lowercase().as_slice())),
        Node::FunctionCall(call) => {
            let options = call.argument_list.arguments.as_slice().first().map(Argument::value);
            let ignored = options.is_some_and(|options| match options {
                Expression::ConstantAccess(access) => access.name.value().ends_with(b"DEBUG_BACKTRACE_IGNORE_ARGS"),
                Expression::Literal(mago_syntax::cst::Literal::Integer(held)) => held.value == Some(2),
                _ => false,
            });
            called(call.function).is_some_and(|name| name == b"debug_backtrace" || name == b"debug_print_backtrace")
                && !ignored
        }
        _ => false,
    };
    let mut found = reads;
    node.visit_children(&mut |child| found = found || reads_traces(child));

    found
}

fn has_default<'ast>(mut parameters: impl Iterator<Item = &'ast FunctionLikeParameter<'ast>>) -> bool {
    parameters.any(|parameter| parameter.default_value.is_some())
}

/// Whether the node writes to a variable of one of the names.
fn writes(node: Node<'_, '_>, names: &[Vec<u8>]) -> bool {
    if let Node::Assignment(assignment) = node {
        let mut target = assignment.lhs;
        while let Expression::ArrayAccess(access) = target {
            target = access.array;
        }
        if let Expression::Variable(mago_syntax::cst::Variable::Direct(variable)) = target
            && names.iter().any(|name| name == variable.name)
        {
            return true;
        }
    }
    let mut found = false;
    node.visit_children(&mut |child| found = found || writes(child, names));

    found
}

fn takes_variadic(node: Node<'_, '_>) -> bool {
    let parameters = match node {
        Node::Method(method) => &method.parameter_list.parameters,
        Node::Function(function) => &function.parameter_list.parameters,
        Node::Expression(Expression::Closure(closure)) => &closure.parameter_list.parameters,
        Node::Expression(Expression::ArrowFunction(arrow)) => &arrow.parameter_list.parameters,
        _ => return false,
    };

    parameters.iter().last().is_some_and(|last| last.ellipsis.is_some())
}

/// The values the parameters hold now, those of a variadic one each on its own.
fn values(body: &Body, parameters: &[mir::Local], variadic: bool) -> mir::Expression {
    let spread = if variadic { parameters.len().checked_sub(1) } else { None };
    let held = parameters.iter().enumerate().map(|(position, local)| {
        let value = mir::Expression::Local(*local);
        if spread == Some(position) {
            mir::Item::Spread(boxed(body.locals[local.0], value))
        } else {
            mir::Item::Next(boxed(body.locals[local.0], value))
        }
    });

    mir::Expression::ArrayOf(held.collect())
}

/// `count` arguments, and each the variadic local holds.
fn with_rest(count: usize, rest: mir::Local) -> mir::Expression {
    let rest = mir::Expression::ArrayCount(Box::new(mir::Expression::Local(rest)));
    let count = mir::Expression::Int(count as i64);

    mir::Expression::Binary(mir::Binary::Add, Type::Int, Box::new(count), Box::new(rest))
}

/// Whether the node's own code, no closure's or class's in it, asks for its arguments.
fn asks(node: Node<'_, '_>) -> bool {
    if matches!(node, Node::Closure(_) | Node::ArrowFunction(_) | Node::AnonymousClass(_)) {
        return false;
    }
    if let Node::FunctionCall(call) = node
        && called(call.function).is_some_and(|name| ASKING.contains(&name.as_slice()))
    {
        return true;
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
        // A trace lists only what a call gives, so where one is read, a function with a default is told too.
        let traced = self.traced;
        let method = self.classes.iter().flat_map(|class| class.members).any(|member| {
            matches!(member, ClassLikeMember::Method(method)
                if method.name.value.eq_ignore_ascii_case(&name)
                    && (asks(Node::Method(method))
                        || traced && has_default(method.parameter_list.parameters.iter())))
        });
        let counts = method
            || self.free_asks(&name, |function| {
                asks(Node::Function(function)) || traced && has_default(function.parameter_list.parameters.iter())
            });
        self.counting.insert(name, counts);

        counts
    }

    /// Takes what the call gave into the body of a function that asks for it, and keeps it where a trace is read.
    pub(super) fn take_arguments(
        &self,
        body: &mut Body,
        node: Node<'_, '_>,
        this: Option<mir::Local>,
        parameters: Vec<mir::Local>,
        statements: &mut Vec<mir::Statement>,
    ) {
        if self.script {
            return;
        }
        let defaults = |node: Node<'_, '_>| match node {
            Node::Method(method) => has_default(method.parameter_list.parameters.iter()),
            Node::Function(function) => has_default(function.parameter_list.parameters.iter()),
            _ => false,
        };
        // A closure asks for its own arguments, which a call of it says as a call by name does.
        let asks = match node {
            Node::Expression(Expression::Closure(closure)) => {
                closure.body.statements.iter().any(|statement| asks(Node::Statement(statement)))
            }
            Node::Expression(Expression::ArrowFunction(arrow)) => asks(Node::Expression(arrow.expression)),
            node => asks(node),
        };
        if asks || self.traced && defaults(node) {
            let told = body.temporary((Type::Array, None));
            let variadic = takes_variadic(node);
            let count = match parameters.split_last() {
                Some((rest, fixed)) if variadic => with_rest(fixed.len(), *rest),
                _ => mir::Expression::Int(parameters.len() as i64),
            };
            let count = vec![count];
            let taken = mir::Expression::Runtime("sharp_arguments_take", Type::Array, count);
            statements.push(mir::Statement::Set(told, taken));
            body.arguments = Some(Given { told, parameters: parameters.clone(), variadic });
        }
        if self.traced {
            let object = this
                .map_or(mir::Expression::Null(Type::Mixed), |this| boxed(Type::Object, mir::Expression::Local(this)));
            let names = body.names.iter().filter(|(_, local)| parameters.contains(local));
            let names = names.map(|(name, _)| name.clone()).collect();
            let variadic = takes_variadic(node);
            statements.push(mir::Statement::Frame(object, Self::kept(body, &parameters, variadic)));
            body.framed = Some((parameters, names, variadic));
        }
    }

    /// The arguments of the running function as a trace lists them: those its call gave.
    fn kept(body: &Body, parameters: &[mir::Local], variadic: bool) -> mir::Expression {
        let held = values(body, parameters, variadic);
        match &body.arguments {
            Some(given) => {
                let told = mir::Expression::Local(given.told);
                mir::Expression::Runtime("sharp_arguments_all", Type::Array, vec![told, held])
            }
            None => held,
        }
    }

    /// Keeps the arguments again where the statement wrote to a parameter.
    pub(super) fn rekeep(&self, body: &Body, node: Node<'_, '_>, statements: &mut Vec<mir::Statement>) {
        if let Some((parameters, names, variadic)) = &body.framed
            && writes(node, names)
        {
            statements.push(mir::Statement::Reframe(Self::kept(body, parameters, *variadic)));
        }
    }

    /// A call of `debug_backtrace` or `debug_print_backtrace` in compiled code, or `None` for another.
    pub(super) fn trace_call(
        &mut self,
        body: &mut Body,
        name: &[u8],
        arguments: &[&Expression<'_>],
    ) -> Result<Option<Value>, Unsupported> {
        // With no options, `debug_backtrace` gives the objects, and `debug_print_backtrace` none.
        let (symbol, returns, options) = match name {
            b"debug_backtrace" => ("sharp_debug_backtrace", Type::Array, 1),
            b"debug_print_backtrace" => ("sharp_debug_print_backtrace", Type::Bool, 0),
            _ => return Ok(None),
        };
        if self.script || arguments.len() > 2 {
            return Ok(None);
        }
        let mut passed = vec![mir::Expression::Int(options), mir::Expression::Int(0)];
        for (at, argument) in arguments.iter().enumerate() {
            passed[at] = self.value_of(body, argument, Type::Int)?;
        }

        Ok(Some((mir::Expression::Runtime(symbol, returns, passed), returns)))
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
        let held = values(body, &given.parameters, given.variadic);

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
    /// writes, and the arguments `extra` past them. Where the last parameter is variadic, `given` counts those of the
    /// others, and each value it holds adds one. Each value moves to a local first, since working it out may call
    /// another function that asks.
    pub(super) fn telling(
        &mut self,
        body: &mut Body,
        values: &mut [mir::Expression],
        kinds: &[Type],
        given: usize,
        extra: &[Argument<'_>],
        variadic: bool,
    ) -> Result<mir::Expression, Unsupported> {
        let mut moved = Vec::new();
        let mut last = None;
        let gathered = if variadic { values.len().checked_sub(1) } else { None };
        for (position, (value, kind)) in values.iter_mut().zip(kinds).enumerate() {
            // A variadic parameter holds its arguments in an array, whatever each is.
            let kind = if gathered == Some(position) { Type::Array } else { *kind };
            let local = body.temporary((kind, None));
            last = Some(local);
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
        let count = match last {
            Some(rest) if variadic => with_rest(given, rest),
            _ => mir::Expression::Int(given as i64),
        };
        let told = vec![count, mir::Expression::ArrayOf(past)];
        let told = mir::Expression::Runtime("sharp_arguments_give", Type::Bool, told);

        Ok(moved.into_iter().rev().fold(told, |then, first| mir::Expression::Then(Box::new(first), Box::new(then))))
    }
}
