//! A write into an array that another array holds, and `+=` and its like on an entry.

use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::UnaryPostfixOperator;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::ARRAY;
use super::Body;
use super::Front;
use super::Unsupported;
use super::assign;
use super::boxed;
use super::operators;
use crate::mir;
use crate::mir::Type;

/// A write to an entry of an array that a variable or a property holds, however deep.
struct Nested<'write, 'arena> {
    /// The entries on the way to the write, the one nearest the variable or property first.
    levels: Vec<(&'write Expression<'arena>, &'write Expression<'arena>, &'write Expression<'arena>)>,
    /// The key the write itself names, which an append has none of.
    key: Option<&'write Expression<'arena>>,
    value: Option<&'write Expression<'arena>>,
    /// Whether the value runs only where the target is not there, as `??=` has it.
    lazy: bool,
    target: &'write Expression<'arena>,
    /// What `+=` and its like or `++` combine the entry with, none inside for `.=`.
    combined: Option<Option<mir::Binary>>,
}

fn nested<'write, 'arena>(expression: &'write Expression<'arena>) -> Option<Nested<'write, 'arena>> {
    let (target, value, lazy, combined) = match expression {
        Expression::Assignment(assignment) => {
            let lazy = matches!(assignment.operator, AssignmentOperator::Coalesce(_));

            (assignment.lhs, Some(assignment.rhs), lazy, operators::compound(&assignment.operator, false))
        }
        Expression::UnaryPostfix(unary) => match unary.operator {
            UnaryPostfixOperator::PostIncrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Add))),
            UnaryPostfixOperator::PostDecrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Subtract))),
        },
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::PreIncrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Add))),
            UnaryPrefixOperator::PreDecrement(_) => (unary.operand, None, false, Some(Some(mir::Binary::Subtract))),
            _ => return None,
        },
        _ => return None,
    };
    let (mut held, key) = match target {
        Expression::ArrayAccess(access) => (access.array, Some(access.index)),
        Expression::ArrayAppend(append) => (append.array, None),
        _ => return None,
    };
    let mut levels = Vec::new();
    while let Expression::ArrayAccess(access) = held {
        levels.push((held, access.array, access.index));
        held = access.array;
    }
    levels.reverse();

    steady(held).then_some(Nested { levels, key, value, lazy, target, combined })
}

/// Whether naming the variable or property runs no code.
fn steady(root: &Expression<'_>) -> bool {
    match root {
        Expression::Variable(Variable::Direct(_)) | Expression::Access(Access::StaticProperty(_)) => true,
        Expression::Access(Access::Property(access)) => steady(access.object),
        _ => false,
    }
}

impl Front<'_> {
    /// The statement an expression runs for what it writes. An entry on the way to a write is taken into a local of
    /// its own, which the write changes, and put back, so no array is copied.
    pub(super) fn written_effect(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        // A text's writes reach any depth by themselves.
        let Some(write) = nested(expression).filter(|_| !self.script) else {
            return self.effect(body, expression);
        };
        if write.levels.is_empty() && !self.combines(body, &write)? {
            return self.effect(body, expression);
        }
        let mut ran = Vec::new();
        let mut held = Vec::new();
        // Each key runs once, in the order it is written, and so does the value, before an entry is taken.
        let keys = write.levels.iter().map(|level| level.2).chain(write.key);
        for part in keys.chain(write.value.filter(|_| !write.lazy)) {
            if !matches!(part, Expression::Literal(_)) && !body.held.contains_key(&assign::place_of(part)) {
                held.push(self.hold(body, part, &mut ran)?);
            }
        }
        let mut taken = Vec::new();
        for &(entry, array, index) in &write.levels {
            let place = self.array_place(body, array)?;
            let key = self.value_of(body, index, Type::Mixed)?;
            let holds = self.value_of(body, array, Type::Mixed)?;
            let from = mir::Expression::Text(self.classes[self.class].name.to_vec());
            let passed = vec![holds, mir::Expression::Bool(false), key.clone(), from];
            let local = body.temporary((Type::Mixed, None));
            let read = mir::Expression::Runtime("sharp_look_step", Type::Mixed, passed);
            ran.push(mir::Statement::Set(local, read));
            body.held.insert(assign::place_of(entry), (local, Type::Mixed));
            held.push(assign::place_of(entry));
            taken.push((place, array, key, local));
        }
        // The new value is worked out while every entry still holds its old one, which an error there leaves.
        let written = match write.combined {
            Some(operator) => self.entry_combined(body, expression, &write, operator, &mut ran)?,
            None => None,
        };
        // With the local its only holder the write copies nothing. A `??=` may not write, so it leaves the entry.
        if !write.lazy {
            for (place, array, key, _) in &taken {
                let null = mir::Expression::Null(Type::Mixed);
                let emptied = self.entry_written(body, place.clone(), Some(key.clone()), null);
                if !self.untyped_place(body, place) {
                    ran.push(emptied);
                    continue;
                }
                // An object's own `offsetSet` is not to see the null.
                let holds = self.value_of(body, array, Type::Mixed)?;
                let tested = vec![holds, mir::Expression::Int(ARRAY.cast_signed())];
                let condition = mir::Expression::Given("sharp_is_type", Type::Bool, tested);
                ran.push(mir::Statement::If { condition, then: vec![emptied], otherwise: Vec::new() });
            }
        }
        ran.push(match written {
            Some(written) => written,
            None => self.effect(body, expression)?,
        });
        for (place, _, key, local) in taken.into_iter().rev() {
            ran.push(self.entry_written(body, place, Some(key), mir::Expression::Local(local)));
        }
        for place in held {
            body.held.remove(&place);
        }

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }

    /// Whether the write of an entry of a variable's or a property's array reads the entry first and works out its new
    /// value here. `++` on an array of a declared type adds in place by itself.
    fn combines(&mut self, body: &mut Body, write: &Nested<'_, '_>) -> Result<bool, Unsupported> {
        let in_place = write.value.is_none() && write.combined == Some(Some(mir::Binary::Add));
        match (write.combined, write.target) {
            (Some(_), Expression::ArrayAccess(access)) if in_place => {
                let place = self.array_place(body, access.array)?;

                Ok(self.untyped_place(body, &place))
            }
            (combined, _) => Ok(combined.is_some()),
        }
    }

    /// Works out the entry's new value in `ran`, and gives the statement that writes it.
    fn entry_combined(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        write: &Nested<'_, '_>,
        operator: Option<mir::Binary>,
        ran: &mut Vec<mir::Statement>,
    ) -> Result<Option<mir::Statement>, Unsupported> {
        let Expression::ArrayAccess(access) = write.target else {
            return Ok(None);
        };
        let current = self.value(body, write.target)?;
        let operand = match write.value {
            Some(value) => self.value(body, value)?,
            None => (mir::Expression::Int(1), Type::Int),
        };
        let (value, kind) = self.combined(expression, operator, current, operand)?;
        let local = body.temporary((Type::Mixed, None));
        ran.push(mir::Statement::Set(local, boxed(kind, value)));
        let place = self.array_place(body, access.array)?;
        let key = self.value_of(body, access.index, Type::Mixed)?;

        Ok(Some(self.entry_written(body, place, Some(key), mir::Expression::Local(local))))
    }
}
