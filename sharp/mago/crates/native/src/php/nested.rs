//! A write into an array that another array holds.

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
use crate::mir;
use crate::mir::Type;

/// A write whose array is itself an entry.
struct Nested<'write, 'arena> {
    /// The entries on the way to the write, the one nearest the variable or property first.
    levels: Vec<(&'write Expression<'arena>, &'write Expression<'arena>, &'write Expression<'arena>)>,
    /// The key the write itself names, which an append has none of.
    key: Option<&'write Expression<'arena>>,
    value: Option<&'write Expression<'arena>>,
    /// Whether the value runs only where the target is not there, as `??=` has it.
    lazy: bool,
}

fn nested<'write, 'arena>(expression: &'write Expression<'arena>) -> Option<Nested<'write, 'arena>> {
    let (target, value, lazy) = match expression {
        Expression::Assignment(assignment) => {
            let lazy = matches!(assignment.operator, AssignmentOperator::Coalesce(_));

            (assignment.lhs, Some(assignment.rhs), lazy)
        }
        Expression::UnaryPostfix(unary) => match unary.operator {
            UnaryPostfixOperator::PostIncrement(_) | UnaryPostfixOperator::PostDecrement(_) => {
                (unary.operand, None, false)
            }
        },
        Expression::UnaryPrefix(unary) => match unary.operator {
            UnaryPrefixOperator::PreIncrement(_) | UnaryPrefixOperator::PreDecrement(_) => (unary.operand, None, false),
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

    (!levels.is_empty() && steady(held)).then_some(Nested { levels, key, value, lazy })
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
        for (entry, array, index) in write.levels {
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
        ran.push(self.effect(body, expression)?);
        for (place, _, key, local) in taken.into_iter().rev() {
            ran.push(self.entry_written(body, place, Some(key), mir::Expression::Local(local)));
        }
        for place in held {
            body.held.remove(&place);
        }

        Ok(mir::Statement::If { condition: mir::Expression::Bool(true), then: ran, otherwise: Vec::new() })
    }
}
