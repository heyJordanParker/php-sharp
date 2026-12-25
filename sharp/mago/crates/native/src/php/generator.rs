//! A text's `yield`, which makes the function around it give a `Generator`.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Node;
use mago_syntax::cst::Yield;

use super::Body;
use super::Front;
use super::Value;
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
    pub(super) fn yielded(&mut self, body: &mut Body, yielded: &Yield<'_>) -> Result<Value, Unsupported> {
        let (symbol, parts): (_, [Option<&Expression<'_>>; 2]) = match yielded {
            Yield::Value(one) => ("sharp_yield", [None, one.value]),
            Yield::Pair(pair) => ("sharp_yield", [Some(pair.key), Some(pair.value)]),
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
