//! PHP's `empty` and `@`, and a `throw` that stands where a value does.

use mago_span::HasSpan;
use mago_span::Span;
use mago_syntax::cst::Access;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Call;
use mago_syntax::cst::Expression;
use mago_syntax::cst::MethodCall;
use mago_syntax::cst::NullSafeMethodCall;

use super::Body;
use super::Front;
use super::Kind;
use super::Value;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

impl Front<'_> {
    pub(super) fn empty(&mut self, body: &mut Body, value: &Expression<'_>) -> Result<Value, Unsupported> {
        let held = match self.quiet_read(body, value)? {
            Some(read) => read,
            None => self.value_of(body, value, Type::Mixed)?,
        };
        let truth = Box::new(mir::Expression::Cast(Type::Bool, Box::new(held)));

        Ok((mir::Expression::Unary(mir::Unary::Not, truth), Type::Bool))
    }

    /// The value `@` gives, with the warnings of working it out left unsaid.
    pub(super) fn silenced_value(&mut self, body: &mut Body, operand: &Expression<'_>) -> Result<Value, Unsupported> {
        let (value, kind) = self.value(body, operand)?;
        let class = self.class_of(body, &value);
        let made = body.temporary((kind, class));
        let ran = Self::silenced(body, mir::Statement::Set(made, value));

        Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(made)), Vec::new()), kind))
    }

    /// The statement between the two ends of `@`, the second of which also runs where the first throws.
    pub(super) fn silenced(body: &mut Body, statement: mir::Statement) -> Vec<mir::Statement> {
        let was = body.temporary((Type::Mixed, None));
        let start = mir::Expression::Runtime("sharp_silence", Type::Mixed, Vec::new());
        let end = mir::Expression::Runtime("sharp_unsilence", Type::Mixed, vec![mir::Expression::Local(was)]);
        let run = mir::Statement::Try {
            body: vec![statement],
            catches: Vec::new(),
            finally: vec![mir::Statement::Evaluate(end)],
        };

        vec![mir::Statement::Set(was, start), run]
    }

    pub(super) fn thrown(&mut self, body: &mut Body, exception: &Expression<'_>) -> Result<Value, Unsupported> {
        let mir::Statement::Throw(value) = self.throw(body, exception)? else {
            return self.refuse(exception, "A `throw` of this");
        };

        self.raises = true;

        Ok((mir::Expression::Throw(Box::new(value), Type::Mixed), Type::Mixed))
    }

    /// PHP's `exit` and `die`, which end the program.
    pub(super) fn exited(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        list: Option<&ArgumentList<'_>>,
    ) -> Result<Value, Unsupported> {
        let status = match list.map(|list| list.arguments.as_slice()).unwrap_or_default() {
            [] => mir::Expression::Boxed(Type::Int, Box::new(mir::Expression::Int(0))),
            [Argument::Positional(argument)] if argument.ellipsis.is_none() => {
                self.value_of(body, argument.value, Type::Mixed)?
            }
            [Argument::Named(argument)] if argument.name.value == b"status" => {
                self.value_of(body, argument.value, Type::Mixed)?
            }
            _ => return self.refuse(expression, "This call of `exit`"),
        };

        Ok((mir::Expression::Runtime("sharp_exit", Type::Mixed, vec![status]), Type::Mixed))
    }

    /// PHP's `?->method()` on a value of any type: null where the value is null, and the arguments are then not worked
    /// out.
    pub(super) fn safe_named(
        &mut self,
        body: &mut Body,
        object: mir::Expression,
        call: &NullSafeMethodCall<'_>,
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        let held = body.temporary((Type::Mixed, None));
        let null = mir::Expression::Null(Type::Mixed);
        let is_null = self.mixed(
            call.object,
            MixedOperator::Identical,
            (mir::Expression::Local(held), Type::Mixed),
            (null, Type::Mixed),
        )?;
        let (called, _) = self.named(body, mir::Expression::Local(held), &call.method, &call.argument_list)?;
        let skipped = self.skipped(call.span());
        let chosen = mir::Expression::Conditional(
            Box::new(mir::Expression::Cast(Type::Bool, Box::new(is_null.0))),
            Box::new(skipped),
            Box::new(called),
        );
        let before = vec![mir::Statement::Set(held, object)];

        Ok((mir::Expression::Around(before, Box::new(chosen), Vec::new()), Some((Type::Mixed, None))))
    }
}

impl Front<'_> {
    /// What a `?->` gives where its object is null: null, and the end of the chain it stands in.
    pub(super) fn skipped(&mut self, span: Span) -> mir::Expression {
        let null = mir::Expression::Null(Type::Mixed);
        match self.ending.get(&(span.start.offset, span.end.offset)) {
            Some(&ended) => {
                let set = mir::Statement::Set(ended, mir::Expression::Bool(true));
                mir::Expression::Around(vec![set], Box::new(null), Vec::new())
            }
            None => null,
        }
    }

    /// A call after a `?->` in its chain, which null skips whole: the chain up to the call is held, and the call runs
    /// only when no `?->` of it found null.
    pub(super) fn chained(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        call: &MethodCall<'_>,
    ) -> Result<(mir::Expression, Option<Kind>), Unsupported> {
        let mut nodes = Vec::new();
        ends_in(call.object, &mut nodes);
        let shared = nodes.iter().find_map(|node| self.ending.get(node).copied());
        let mut ran = Vec::new();
        let ended = match shared {
            Some(ended) => ended,
            None => {
                let ended = body.temporary((Type::Bool, None));
                ran.push(mir::Statement::Set(ended, mir::Expression::Bool(false)));
                for node in &nodes {
                    self.ending.insert(*node, ended);
                }
                ended
            }
        };
        let held = self.hold(body, call.object, &mut ran);
        if shared.is_none() {
            for node in &nodes {
                self.ending.remove(node);
            }
        }
        held?;
        let called = self.call(body, expression);
        body.held.remove(&super::assign::place_of(call.object));
        let (value, kind) = called?;
        let Some((kind, _)) = kind else {
            return self.refuse(expression, "A call after `?->`, which null skips whole");
        };
        let chosen = mir::Expression::Conditional(
            Box::new(mir::Expression::Local(ended)),
            Box::new(mir::Expression::Null(Type::Mixed)),
            Box::new(super::boxed(kind, value)),
        );

        Ok((mir::Expression::Around(ran, Box::new(chosen), Vec::new()), Some((Type::Mixed, None))))
    }
}

/// The places of the `?->` in the chain that gives the object.
fn ends_in(expression: &Expression<'_>, nodes: &mut Vec<(u32, u32)>) {
    let place = |span: Span| (span.start.offset, span.end.offset);
    match expression {
        Expression::Call(Call::NullSafeMethod(call)) => {
            nodes.push(place(call.span()));
            ends_in(call.object, nodes);
        }
        Expression::Access(Access::NullSafeProperty(access)) => {
            nodes.push(place(access.span()));
            ends_in(access.object, nodes);
        }
        Expression::Call(Call::Method(call)) => ends_in(call.object, nodes),
        Expression::Access(Access::Property(access)) => ends_in(access.object, nodes),
        Expression::ArrayAccess(access) => ends_in(access.array, nodes),
        _ => {}
    }
}

/// Whether a `?->` in the chain that gives the object may end the whole chain with null.
pub(super) fn short_circuits(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::Call(Call::NullSafeMethod(_)) | Expression::Access(Access::NullSafeProperty(_)) => true,
        Expression::Call(Call::Method(call)) => short_circuits(call.object),
        Expression::Access(Access::Property(access)) => short_circuits(access.object),
        Expression::ArrayAccess(access) => short_circuits(access.array),
        _ => false,
    }
}
