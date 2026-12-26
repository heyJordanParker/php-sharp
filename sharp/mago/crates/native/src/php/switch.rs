//! `switch`, written as one turn of a loop: the place of the first case that matches is found first, then each case
//! from that place on runs, until a `break` leaves the loop.

use mago_span::HasSpan;
use mago_syntax::cst::Expression;
use mago_syntax::cst::Literal;
use mago_syntax::cst::Switch;
use mago_syntax::cst::SwitchCase;

use super::Body;
use super::Front;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::Type;

impl Front<'_> {
    /// How many loops past the innermost a `break` or a `continue` leaves.
    pub(super) fn loops_out(&self, node: &impl HasSpan, level: Option<&Expression<'_>>) -> Result<usize, Unsupported> {
        let written = match level {
            None => Some(1),
            Some(Expression::Literal(Literal::Integer(number))) => {
                number.value.and_then(|number| usize::try_from(number).ok())
            }
            Some(_) => None,
        };

        match written.and_then(|levels| levels.checked_sub(1)) {
            Some(out) => Ok(out),
            None => self.refuse(node, "This count of loops to leave"),
        }
    }

    pub(super) fn switched(
        &mut self,
        body: &mut Body,
        switch: &Switch<'_>,
        written: &mut Vec<mir::Statement>,
    ) -> Result<(), Unsupported> {
        let (subject, kind) = self.value(body, switch.expression)?;
        let held = body.temporary((kind, None));
        written.push(mir::Statement::Set(held, subject));

        let cases = switch.body.cases();
        let fallback = cases.iter().position(|case| matches!(case, SwitchCase::Default(_))).unwrap_or(cases.len());
        // The cases are compared in order, each only where none before it matched.
        let mut place = mir::Expression::Int(i64::try_from(fallback).unwrap_or(i64::MAX));
        let mut compared = Vec::new();
        for (at, case) in cases.iter().enumerate() {
            let SwitchCase::Expression(case) = case else {
                continue;
            };
            let value = self.value(body, case.expression)?;
            let subject = (mir::Expression::Local(held), kind);
            let matches = self.mixed(case.expression, super::MixedOperator::Equal, subject, value)?.0;
            compared.push((at, mir::Expression::Cast(Type::Bool, Box::new(matches))));
        }
        for (at, matches) in compared.into_iter().rev() {
            let at = mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));
            place = mir::Expression::Conditional(Box::new(matches), Box::new(at), Box::new(place));
        }
        let first = body.temporary((Type::Int, None));
        written.push(mir::Statement::Set(first, place));

        let before = body.set.clone();
        let mut turn = Vec::new();
        for (at, case) in cases.iter().enumerate() {
            let statements = match case {
                SwitchCase::Expression(case) => case.statements.as_slice(),
                SwitchCase::Default(case) => case.statements.as_slice(),
            };
            let at = mir::Expression::Int(i64::try_from(at).unwrap_or(i64::MAX));
            let reached = mir::Expression::Binary(
                mir::Binary::LessOrEqual,
                Type::Int,
                Box::new(mir::Expression::Local(first)),
                Box::new(at),
            );
            let then = self.statements(body, statements)?;
            turn.push(mir::Statement::If { condition: reached, then, otherwise: Vec::new() });
        }
        body.set = before;
        let condition = mir::Expression::Bool(false);
        written.push(mir::Statement::Loop { condition, body: turn, step: Vec::new(), test_first: false });

        Ok(())
    }
}
