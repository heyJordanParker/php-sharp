//! Sums that only one side of a condition works out, written with no jump. Which way a condition goes is often not to
//! be told ahead, and then a processor loses more time at the jump than both sums take. LLVM does the same for sums that
//! can't throw.

use inkwell::IntPredicate;
use inkwell::values::BasicValue;
use inkwell::values::BasicValueEnum;
use inkwell::values::IntValue;

use super::Failure;
use super::OVERFLOW;
use super::Writer;
use crate::mir::Binary;
use crate::mir::Expression;
use crate::mir::Local;
use crate::mir::Statement;
use crate::mir::Type;

/// How many operators a side may have.
const MOST: usize = 3;

impl<'context, 'body> Writer<'context, '_, 'body> {
    /// The value of a condition's sides, where both can be worked out and one of them can throw.
    pub(super) fn chosen(
        &mut self,
        condition: &'body Expression,
        then: &'body Expression,
        otherwise: &'body Expression,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        if self.cost(then).is_none() || self.cost(otherwise).is_none() {
            return Ok(None);
        }
        let holds = self.condition(condition)?;
        let first = self.in_case(Case { holds, whole: whole(condition, Binary::Equal) }, then)?;
        let not = self.builder.build_not(holds, "")?;
        let second = self.in_case(Case { holds: not, whole: whole(condition, Binary::NotEqual) }, otherwise)?;

        Ok(Some(self.select(holds, first, second)?))
    }

    /// Writes an `if` that gives one local a value on each side, or on its first side alone, and says whether it did.
    pub(super) fn chooses(
        &mut self,
        condition: &'body Expression,
        then: &'body [Statement],
        otherwise: &'body [Statement],
    ) -> Result<bool, Failure> {
        let Some((local, first)) = given(then) else {
            return Ok(false);
        };
        if self.types.get(local.0) != Some(&Type::Int) {
            return Ok(false);
        }
        let second = match otherwise {
            [] => None,
            statements => match given(statements) {
                Some((other, value)) if other == local => Some(value),
                Some(second) => return self.halves(condition, (local, first), second),
                None => return Ok(false),
            },
        };
        let costs = (self.cost(first), second.map(|value| self.cost(value)));
        let checked = match costs {
            (Some(first), None) => first.checked,
            (Some(_), Some(Some(_))) => true,
            _ => return Ok(false),
        };
        if !checked {
            return Ok(false);
        }
        let holds = self.condition(condition)?;
        let first = self.in_case(Case { holds, whole: whole(condition, Binary::Equal) }, first)?;
        let second = match second {
            Some(value) => {
                let holds = self.builder.build_not(holds, "")?;
                self.in_case(Case { holds, whole: whole(condition, Binary::NotEqual) }, value)?
            }
            None => self.load(local.0)?,
        };
        let value = self.select(holds, first, second)?;
        self.store(self.locals[local.0], value)?;

        Ok(true)
    }

    /// Writes an `if` that moves one end or the other of what a search halves, to its middle or beside it, and says
    /// whether it did. Which end that is can't be told ahead.
    fn halves(
        &mut self,
        condition: &'body Expression,
        (local, first): (Local, &'body Expression),
        (other, second): (Local, &'body Expression),
    ) -> Result<bool, Failure> {
        let middle = middle_of(first).filter(|middle| ![local, other].contains(middle));
        let is_int = [Some(other), middle]
            .iter()
            .all(|local| local.is_some_and(|local| self.types.get(local.0) == Some(&Type::Int)));
        if !is_int || middle != middle_of(second) {
            return Ok(false);
        }
        let holds = self.condition(condition)?;
        let first = self.in_case(Case { holds, whole: None }, first)?;
        let not = self.builder.build_not(holds, "")?;
        let second = self.in_case(Case { holds: not, whole: None }, second)?;
        let first = self.select(holds, first, self.load(local.0)?)?;
        let second = self.select(holds, self.load(other.0)?, second)?;
        self.store(self.locals[local.0], first)?;
        self.store(self.locals[other.0], second)?;

        Ok(true)
    }

    /// The first value where `holds` is true, and else the second, which stays with no jump: LLVM puts one back in a loop
    /// where nothing says that it can't be told ahead.
    fn select(
        &self,
        holds: IntValue<'context>,
        first: BasicValueEnum<'context>,
        second: BasicValueEnum<'context>,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let value = self.builder.build_select(holds, first, second, "")?;
        if let Some(select) = value.as_instruction_value() {
            let kind = self.context.get_kind_id("unpredictable");
            let none = self.context.metadata_node(&[]);
            select.set_metadata(none, kind).map_err(|_| Failure::new("LLVM refuses a select's metadata"))?;
        }

        Ok(value)
    }

    /// The value of the expression, which throws only where the case holds.
    fn in_case(
        &mut self,
        case: Case<'context>,
        expression: &'body Expression,
    ) -> Result<BasicValueEnum<'context>, Failure> {
        let outer = self.in_case.replace(case);
        let value = self.value(expression);
        self.in_case = outer;

        value
    }

    /// `fails` where `holds` is true, and false where it is not.
    pub(super) fn only_where(
        &self,
        holds: IntValue<'context>,
        fails: IntValue<'context>,
    ) -> Result<IntValue<'context>, Failure> {
        let fine = self.context.bool_type().const_zero();

        Ok(self.builder.build_select(holds, fails, fine, "")?.into_int_value())
    }

    /// The quotient of a local that the case says leaves nothing by the number.
    fn halved(&self, expression: &Expression) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let Some((local, by)) = self.in_case.and_then(|case| case.whole) else {
            return Ok(None);
        };
        let Expression::Binary(Binary::Divide, Type::Int, first, second) = expression else {
            return Ok(None);
        };
        if *strip(first) != Expression::Local(local) || *strip(second) != Expression::Int(by) {
            return Ok(None);
        }
        let value = self.load(local.0)?.into_int_value();
        let by = value.get_type().const_int(by.cast_unsigned(), true);

        Ok(Some(self.builder.build_int_exact_signed_div(value, by, "")?.into()))
    }

    /// The value of `x * 3 + 1`, for any two numbers the source writes, worked out in either case. Whether it passes an
    /// `int` is asked of `x`, so the sum, which the next turn of a loop may wait for, waits for no check.
    pub(super) fn linear(
        &mut self,
        expression: &'body Expression,
    ) -> Result<Option<BasicValueEnum<'context>>, Failure> {
        let (Some(Case { holds, .. }), Some((value, times, more))) = (self.in_case, line_of(expression)) else {
            return self.halved(expression);
        };
        let is_natural = more >= 0 && self.spans.is_not_below_zero(value);
        let value = self.value(value)?.into_int_value();
        let integer = value.get_type();
        let number = |number: i64| integer.const_int(number.cast_unsigned(), true);
        let least = if is_natural { 0 } else { (i64::MIN - more.min(0)) / times };
        let most = (i64::MAX - more.max(0)) / times;
        let above = if is_natural { value } else { self.builder.build_int_sub(value, number(least), "")? };
        let width = number(most.wrapping_sub(least));
        let past = self.builder.build_int_compare(IntPredicate::UGT, above, width, "")?;
        // Nearly no number is past, so only for one that is it is asked whether the sum counts.
        let (asks, goes_on) = (self.block("asks"), self.block("goes_on"));
        self.expect_not(past, asks, goes_on)?;
        self.builder.position_at_end(asks);
        self.throw_if(holds, OVERFLOW)?;
        self.builder.build_unconditional_branch(goes_on)?;
        self.builder.position_at_end(goes_on);
        let product = self.builder.build_int_nsw_mul(value, number(times), "")?;

        Ok(Some(self.builder.build_int_nsw_add(product, number(more), "")?.into()))
    }

    /// What it costs to work out the `int`, or none where it may do more than count, or takes long.
    fn cost(&self, expression: &Expression) -> Option<Cost> {
        let cost = self.cost_of(expression)?;

        (cost.operators <= MOST).then_some(cost)
    }

    fn cost_of(&self, expression: &Expression) -> Option<Cost> {
        match expression {
            Expression::Int(_) => Some(Cost::default()),
            Expression::Local(local) if self.types.get(local.0) == Some(&Type::Int) => Some(Cost::default()),
            Expression::At(_, expression) => self.cost_of(expression),
            Expression::Binary(operator, Type::Int, first, second) => {
                let (one, two) = (self.cost_of(first)?, self.cost_of(second)?);
                let by = numbered(*operator, first, second).map(|(_, by)| by);
                let checked = match operator {
                    Binary::Add | Binary::Subtract => !self.is_exact(expression),
                    // A product by a number the source writes takes few steps.
                    Binary::Multiply if by.is_some() => !self.is_exact(expression),
                    Binary::Divide | Binary::Remainder if by.is_some_and(|by| by > 1 && by.count_ones() == 1) => false,
                    Binary::ShiftLeft | Binary::ShiftRight if by.is_some_and(|by| (0..64).contains(&by)) => false,
                    Binary::BitwiseAnd | Binary::BitwiseOr | Binary::BitwiseXor => false,
                    _ => return None,
                };

                Some(Cost {
                    operators: one.operators + two.operators + 1,
                    checked: checked || one.checked || two.checked,
                })
            }
            _ => None,
        }
    }
}

/// What holds where a sum counts that is worked out in either case.
#[derive(Clone, Copy)]
pub(super) struct Case<'context> {
    pub(super) holds: IntValue<'context>,
    /// A local that leaves nothing by the number then.
    whole: Option<(Local, i64)>,
}

/// The local, and the number it leaves nothing by where `x % 2 == 0` holds, or where `x % 2 != 0` does not, by
/// `operator`.
fn whole(condition: &Expression, operator: Binary) -> Option<(Local, i64)> {
    let Expression::Binary(asked, Type::Int, left, right) = strip(condition) else {
        return None;
    };
    let Expression::Binary(Binary::Remainder, Type::Int, value, by) = strip(left) else {
        return None;
    };
    match (strip(value), strip(by), strip(right)) {
        (Expression::Local(local), Expression::Int(by), Expression::Int(0)) if *asked == operator && *by > 1 => {
            Some((*local, *by))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Default)]
struct Cost {
    operators: usize,
    /// Whether an operator can throw.
    checked: bool,
}

/// What the expression multiplies, by which number above one, and the number it then adds.
fn line_of(expression: &Expression) -> Option<(&Expression, i64, i64)> {
    let Expression::Binary(operator, Type::Int, first, second) = strip(expression) else {
        return None;
    };
    let (value, number) = numbered(*operator, first, second)?;
    match operator {
        Binary::Multiply if number > 1 => Some((value, number, 0)),
        Binary::Add | Binary::Subtract => {
            let (value, times, 0) = line_of(value)? else {
                return None;
            };
            let more = if *operator == Binary::Add { number } else { number.checked_neg()? };

            Some((value, times, more))
        }
        _ => None,
    }
}

/// The number the source writes on the right of the operator, or on either side of a sum or a product, and the other side.
fn numbered<'body>(
    operator: Binary,
    first: &'body Expression,
    second: &'body Expression,
) -> Option<(&'body Expression, i64)> {
    match (strip(first), strip(second)) {
        (_, Expression::Int(number)) => Some((first, *number)),
        (Expression::Int(number), _) if matches!(operator, Binary::Add | Binary::Multiply) => Some((second, *number)),
        _ => None,
    }
}

/// The local the statements do no more than give a value, and the value.
fn given(statements: &[Statement]) -> Option<(Local, &Expression)> {
    match statements {
        [Statement::Set(local, value)] => Some((*local, value)),
        [Statement::Evaluate(expression)] => match strip(expression) {
            Expression::Assign(local, value) | Expression::Replace(local, value) => Some((*local, value)),
            _ => None,
        },
        _ => None,
    }
}

/// The local that the number is, or is a few away from.
fn middle_of(number: &Expression) -> Option<Local> {
    match strip(number) {
        Expression::Local(local) => Some(*local),
        Expression::Binary(Binary::Add | Binary::Subtract, Type::Int, first, second) => {
            match (strip(first), strip(second)) {
                (Expression::Local(local), Expression::Int(_)) => Some(*local),
                _ => None,
            }
        }
        _ => None,
    }
}

fn strip(expression: &Expression) -> &Expression {
    match expression {
        Expression::At(_, expression) => strip(expression),
        expression => expression,
    }
}
