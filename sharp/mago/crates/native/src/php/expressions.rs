//! PHP's `match`, `empty` and a `throw` that stands where a value does.

use mago_syntax::cst::Expression;
use mago_syntax::cst::Match;
use mago_syntax::cst::MatchArm;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

impl Front<'_> {
    pub(super) fn empty(&mut self, body: &mut Body, value: &Expression<'_>) -> Result<Value, Unsupported> {
        let read = if self.script { self.look(body, value)? } else { self.quiet_read(body, value)? };
        let held = match read {
            Some(read) => read,
            None => self.value_of(body, value, Type::Mixed)?,
        };
        let truth = Box::new(mir::Expression::Cast(Type::Bool, Box::new(held)));

        Ok((mir::Expression::Unary(mir::Unary::Not, truth), Type::Bool))
    }

    /// A copy of the object, on which the class's `__clone` then runs.
    pub(super) fn cloned(&mut self, body: &mut Body, object: &Expression<'_>) -> Result<Value, Unsupported> {
        let (value, _) = self.value(body, object)?;
        let Some(class) = self.class_of(body, &value) else {
            return self.refuse(object, "A `clone` of a value of no known class");
        };
        let extended = (0..self.classes.len())
            .any(|below| below != class && !self.is_interface(below) && self.closure(below).contains(&class));
        if self.script || extended || self.is_interface(class) || self.thrown_class(class) {
            return self.refuse(object, "A `clone` of an object whose class is picked while the program runs");
        }
        let copy = mir::Expression::Copy(self.use_class(class)?, Box::new(value));
        let Some((held, _)) = self.method_of(class, b"__clone") else {
            return Ok((copy, Type::Object));
        };
        let made = body.temporary((Type::Object, Some(class)));
        let call = mir::Expression::Call(self.function_of(held, b"__clone"), vec![mir::Expression::Local(made)]);
        let ran = vec![mir::Statement::Set(made, copy), mir::Statement::Evaluate(call)];
        self.raises = true;

        Ok((mir::Expression::Around(ran, Box::new(mir::Expression::Local(made)), Vec::new()), Type::Object))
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
        let was = body.temporary((Type::Int, None));
        let start = mir::Expression::Runtime("sharp_silence", Type::Int, Vec::new());
        let end = mir::Expression::Runtime("sharp_unsilence", Type::Int, vec![mir::Expression::Local(was)]);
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

    /// The first arm with a condition identical to the subject gives the value, else the `default` arm does, else PHP
    /// throws. The arms' one type is the value's, and where they differ it is a value of any type.
    pub(super) fn matched_value(&mut self, body: &mut Body, found: &Match<'_>) -> Result<Value, Unsupported> {
        let subject = self.value_of(body, found.expression, Type::Mixed)?;
        let held = body.temporary((Type::Mixed, None));
        let mut arms = Vec::new();
        let mut fallback = None;
        for arm in found.arms.iter() {
            match arm {
                MatchArm::Default(arm) => fallback = Some(self.arm(body, arm.expression)?),
                MatchArm::Expression(arm) => {
                    let mut test = None;
                    for condition in arm.conditions.iter() {
                        let condition = self.value(body, condition)?;
                        let subject = (mir::Expression::Local(held), Type::Mixed);
                        let (same, _) = self.mixed(found, MixedOperator::Identical, subject, condition)?;
                        let same = mir::Expression::Cast(Type::Bool, Box::new(same));
                        test = Some(match test {
                            Some(before) => mir::Expression::Or(Box::new(before), Box::new(same)),
                            None => same,
                        });
                    }
                    let Some(test) = test else {
                        return self.refuse(found, "A `match` arm with no condition");
                    };
                    arms.push((test, self.arm(body, arm.expression)?));
                }
            }
        }
        let mut kinds = arms.iter().map(|(_, arm)| arm).chain(&fallback).filter_map(|(_, kind)| *kind);
        let first = kinds.next();
        let kind = match first {
            Some(first) if first != Type::Object && kinds.all(|kind| kind == first) => first,
            _ => Type::Mixed,
        };
        let shaped = |(value, found): (mir::Expression, Option<Type>)| match (value, found) {
            (mir::Expression::Throw(exception, _), None) => mir::Expression::Throw(exception, kind),
            (value, Some(found)) if kind == Type::Mixed => boxed(found, value),
            (value, _) => value,
        };
        let missed = match fallback {
            Some(fallback) => shaped(fallback),
            None => {
                let subject = vec![mir::Expression::Local(held)];
                let mut error = mir::Expression::Runtime("sharp_unhandled_match", Type::Mixed, subject);
                if !self.script {
                    let Some(class) = self.class_named(b"UnhandledMatchError") else {
                        return self.refuse(found, "A `match` whose arms may all miss");
                    };
                    error = self.instance(class, error, b"match")?;
                }
                self.raises = true;

                mir::Expression::Throw(Box::new(error), kind)
            }
        };
        let chain = arms.into_iter().rev().fold(missed, |rest, (test, arm)| {
            mir::Expression::Conditional(Box::new(test), Box::new(shaped(arm)), Box::new(rest))
        });

        Ok((mir::Expression::Then(Box::new(mir::Expression::Assign(held, Box::new(subject))), Box::new(chain)), kind))
    }

    /// An arm's value and its type, which a `throw` has none of.
    fn arm(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<(mir::Expression, Option<Type>), Unsupported> {
        let (value, kind) = self.value(body, expression)?;
        let thrown = matches!(value, mir::Expression::Throw(..));

        Ok((value, (!thrown).then_some(kind)))
    }
}
