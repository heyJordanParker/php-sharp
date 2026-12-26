//! A text's `yield`, which makes the function around it give a `Generator`.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Method;
use mago_syntax::cst::Node;
use mago_syntax::cst::Yield;

use super::Body;
use super::Front;
use super::Kind;
use super::Value;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

/// Whether the function whose code this is holds a `yield` of its own, and not only one of a function written in it.
pub(super) fn yields(node: Node<'_, '_>) -> bool {
    match node {
        Node::Yield(_) => true,
        Node::Closure(_) | Node::ArrowFunction(_) | Node::Function(_) | Node::AnonymousClass(_) => false,
        _ => {
            let mut found = false;
            node.visit_children(&mut |child| found |= yields(child));

            found
        }
    }
}

impl Front<'_> {
    /// A compiled method with `yield`: a call runs nothing, and gives a `Generator` of the method's body, which is a
    /// method of its own.
    pub(super) fn generator(
        &mut self,
        class: usize,
        name: &[u8],
        method: &Method<'_>,
        body: Body,
        parameters: usize,
        returns: Option<Kind>,
    ) -> Result<mir::Function, Unsupported> {
        if method.parameter_list.parameters.iter().any(|parameter| parameter.ampersand.is_some()) {
            return self.refuse(method, "A method with `yield` that takes a variable by reference");
        }
        let hidden = [super::YIELDS, self.classes[class].full, b"\x03", name].concat();
        self.function_of(class, &hidden);
        (self.runs_text, self.raises) = (true, true);
        let instance = parameters > method.parameter_list.parameters.len();
        let taken = |at: usize| {
            let kind = body.locals.get(at).copied().unwrap_or(Type::Mixed);
            let value = mir::Expression::Local(mir::Local(at));

            if kind == Type::Mixed { value } else { boxed(kind, value) }
        };
        let holder = if instance {
            taken(0)
        } else {
            boxed(Type::Text, mir::Expression::Text(self.classes[class].full.to_vec()))
        };
        let callee = vec![mir::Item::Next(holder), mir::Item::Next(boxed(Type::Text, mir::Expression::Text(hidden)))];
        let variadic = method.parameter_list.parameters.iter().position(|parameter| parameter.ellipsis.is_some());
        let first = usize::from(instance);
        let passed = (first..parameters).map(|at| {
            if variadic == Some(at - first) { mir::Item::Spread(taken(at)) } else { mir::Item::Next(taken(at)) }
        });
        let passed = vec![
            boxed(Type::Array, mir::Expression::ArrayOf(callee)),
            boxed(Type::Array, mir::Expression::ArrayOf(passed.collect())),
        ];
        let made = mir::Expression::Runtime("sharp_generator", Type::Mixed, passed);
        let returned = vec![mir::Statement::Return(Some(made))];

        Ok(self.written(class, name, parameters, body, returns, returned))
    }

    pub(super) fn yielded(&mut self, body: &mut Body, yielded: &Yield<'_>) -> Result<Value, Unsupported> {
        let suspends = body.suspends;
        let (symbol, parts): (_, [Option<&Expression<'_>>; 2]) = match yielded {
            Yield::Value(one) => (if suspends { "sharp_suspend" } else { "sharp_yield" }, [None, one.value]),
            Yield::Pair(pair) => {
                let symbol = if suspends { "sharp_suspend_pair" } else { "sharp_yield" };

                (symbol, [Some(pair.key), Some(pair.value)])
            }
            Yield::From(_) if suspends => {
                return self.refuse(yielded, "A `yield from` in a method of a compiled class");
            }
            Yield::From(from) => ("sharp_yield_from", [None, Some(from.iterator)]),
            Yield::Spread(_) => return self.refuse(yielded, "A `yield` that spreads"),
        };
        let [key, value] = parts;
        let key = key.map(|key| self.value_of(body, key, Type::Mixed)).transpose()?;
        let value = match value {
            Some(value) => self.value_of(body, value, Type::Mixed)?,
            None => mir::Expression::Null(Type::Mixed),
        };
        let passed = key.into_iter().chain([value]).collect();

        Ok((mir::Expression::Runtime(symbol, Type::Mixed, passed), Type::Mixed))
    }
}
