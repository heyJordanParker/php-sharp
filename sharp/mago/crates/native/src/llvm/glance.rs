//! What an expression reads and is done with before any of the program's code runs.
//!
//! Whoever holds an object when a read of its field starts holds it still when the read is done. So a chain of reads,
//! such as the count of `this.steps` or an element of it, takes no holder of what it passes, whatever the function
//! writes elsewhere. What outlives the read is counted, or lent as [`super::borrow`] says.

use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;

use super::Failure;
use super::Memory;
use super::Writer;
use super::value_type;
use crate::mir::Expression;
use crate::mir::Type;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The value of the expression and whether another holder keeps it, for code that is done with it before it runs
    /// any of the program's code or lets anything go.
    pub(super) fn glance(
        &mut self,
        expression: &'body Expression,
    ) -> Result<(BasicValueEnum<'context>, bool), Failure> {
        if !self.is_at_hand(expression) {
            return self.lend(expression);
        }
        let value = match expression {
            Expression::Local(local) => self.load(local.0)?,
            Expression::Field(of, class, index) => {
                let (object, lent) = self.glance(of)?;
                let slot = self.slot(object.into_pointer_value(), *class, *index)?;
                let kind = value_type(self.context, self.classes[class.0].fields[*index]);
                let value = self.builder.build_load(kind, slot, "")?;
                let value = Memory::Field(*index, kind).read(self.context, value)?;
                self.of_pair(of, value.as_instruction_value())?;
                self.written(object, lent, value, *class, *index)?;
                value
            }
            Expression::Index(list, index, kind) if let Some(kept) = self.kept_list(list) => {
                self.element_of(kept, index, *kind)?
            }
            Expression::Index(list, index, kind) => {
                let (list, lent) = self.glance(list)?;
                self.element_at(list, lent, index, *kind)?
            }
            Expression::Part(value, index) => {
                let (value, _) = self.glance(value)?;
                self.field_of(value, *index)?
            }
            Expression::Unboxed(kind, value) => {
                let (value, _) = self.glance(value)?;
                self.unboxed_value(*kind, value)?
            }
            Expression::At(site, expression) => {
                let outer = self.site.replace(site);
                let value = self.glance(expression);
                self.site = outer;
                return value;
            }
            Expression::Conditional(condition, then, otherwise) => {
                let condition = self.condition(condition)?;
                let (yes, no, after) = (self.block("then"), self.block("else"), self.block("after"));
                self.builder.build_conditional_branch(condition, yes, no)?;
                let mut held = Vec::with_capacity(2);
                for (block, expression) in [(yes, then), (no, otherwise)] {
                    self.builder.position_at_end(block);
                    let (value, _) = self.glance(expression)?;
                    held.push((value, self.current()?));
                    self.builder.build_unconditional_branch(after)?;
                }
                self.builder.position_at_end(after);
                let phi = self.builder.build_phi(held[0].0.get_type(), "")?;
                for (value, block) in &held {
                    phi.add_incoming(&[(value, *block)]);
                }
                phi.as_basic_value()
            }
            Expression::Case(class, index) => self.case(*class, *index)?.into(),
            _ => self.value(expression)?,
        };

        Ok((value, true))
    }

    /// The values of two expressions, which the code around is done with at once. The second takes the place of none that
    /// the first gave.
    pub(super) fn glance_at_both(
        &mut self,
        first: &'body Expression,
        second: &'body Expression,
    ) -> Result<[(BasicValueEnum<'context>, bool); 2], Failure> {
        if self.is_at_hand(first) && self.is_quiet(second) {
            let first = self.glance(first)?;
            let second = if self.is_at_hand(second) { self.glance(second)? } else { (self.value(second)?, false) };

            return Ok([first, second]);
        }
        let first = self.value(first)?;
        let mark = self.kept.len();
        self.keep(first);
        let second = if self.is_at_hand(second) { self.glance(second)? } else { (self.value(second)?, false) };
        self.kept.truncate(mark);

        Ok([(first, false), second])
    }

    /// Whether the expression reads a value where another holder has it, and does nothing else.
    pub(super) fn is_at_hand(&self, expression: &Expression) -> bool {
        match expression {
            // The last read of a local takes the holder it is.
            Expression::Local(_) => !self.ends.moves.contains(&std::ptr::from_ref(expression)),
            Expression::Text(_) | Expression::Case(..) | Expression::Null(_) | Expression::Statics(_) => true,
            Expression::Field(value, ..)
            | Expression::Part(value, _)
            | Expression::At(_, value)
            | Expression::Unboxed(Type::Object | Type::Text, value) => self.is_at_hand(value),
            Expression::Index(list, index, _) => self.is_at_hand(list) && self.is_quiet(index),
            Expression::Conditional(condition, one, other) => {
                self.is_quiet(condition) && self.is_at_hand(one) && self.is_at_hand(other)
            }
            _ => false,
        }
    }

    /// Whether working the expression out runs none of the program's code, and writes and lets go of nothing.
    pub(super) fn is_quiet(&self, expression: &Expression) -> bool {
        match expression {
            Expression::Int(_) | Expression::Float(_) | Expression::Bool(_) => true,
            Expression::At(_, value)
            | Expression::Unary(_, value)
            | Expression::IsNull(value)
            | Expression::Small(_, value)
            | Expression::Whole(_, value) => self.is_quiet(value),
            Expression::Binary(_, _, one, other) | Expression::And(one, other) | Expression::Or(one, other) => {
                self.is_quiet(one) && self.is_quiet(other)
            }
            Expression::Within(index, start, count) => [index, start, count].iter().all(|part| self.is_quiet(part)),
            Expression::Count(value) | Expression::TextLength(value) => self.is_at_hand(value),
            value => self.is_at_hand(value),
        }
    }
}
