//! The operators only a text has.

use mago_span::HasSpan;
use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::Expression;
use mago_syntax::cst::UnaryPrefix;
use mago_syntax::cst::UnaryPrefixOperator;
use mago_syntax::cst::Variable;

use super::Body;
use super::Front;
use super::Value;
use super::boxed;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

/// The runtime function `~` of a value of any type is written as, which only the interpreter reads.
pub(crate) const NOT: &str = "sharp_bitwise_not";

/// Whether the operator is one a value of any type has no `mir::MixedOperator` for.
pub(super) fn loose(operator: mir::Binary) -> bool {
    matches!(
        operator,
        mir::Binary::Divide
            | mir::Binary::Compare
            | mir::Binary::Power
            | mir::Binary::BitwiseAnd
            | mir::Binary::BitwiseOr
            | mir::Binary::BitwiseXor
            | mir::Binary::ShiftLeft
            | mir::Binary::ShiftRight
    )
}

pub(super) fn binary_of(operator: &BinaryOperator<'_>) -> Option<mir::Binary> {
    Some(match operator {
        BinaryOperator::Spaceship(_) => mir::Binary::Compare,
        BinaryOperator::Exponentiation(_) => mir::Binary::Power,
        BinaryOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        BinaryOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        BinaryOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        BinaryOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        BinaryOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

pub(super) fn assigned_of(operator: &AssignmentOperator) -> Option<mir::Binary> {
    Some(match operator {
        AssignmentOperator::Division(_) => mir::Binary::Divide,
        AssignmentOperator::Exponentiation(_) => mir::Binary::Power,
        AssignmentOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        AssignmentOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        AssignmentOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        AssignmentOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        AssignmentOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

impl Front<'_> {
    /// An operator `loose` names, on two values of a text.
    pub(super) fn loose_operator(
        &self,
        node: &impl HasSpan,
        operator: mir::Binary,
        lhs: Value,
        rhs: Value,
    ) -> Result<Value, Unsupported> {
        if operator == mir::Binary::Divide {
            return self.mixed(node, MixedOperator::Divide, lhs, rhs);
        }
        let bits = matches!(operator, mir::Binary::BitwiseAnd | mir::Binary::BitwiseOr | mir::Binary::BitwiseXor);
        if bits && lhs.1 == Type::Int && rhs.1 == Type::Int {
            return Ok((mir::Expression::Binary(operator, Type::Int, Box::new(lhs.0), Box::new(rhs.0)), Type::Int));
        }
        let (lhs, rhs) = (Box::new(boxed(lhs.1, lhs.0)), Box::new(boxed(rhs.1, rhs.0)));

        Ok((mir::Expression::Binary(operator, Type::Mixed, lhs, rhs), Type::Mixed))
    }

    /// `~`, `@` and `+` before a value of a text.
    pub(super) fn loose_unary(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        unary: &UnaryPrefix<'_>,
    ) -> Result<Value, Unsupported> {
        match unary.operator {
            // A text prints no warning, so there is none to silence.
            UnaryPrefixOperator::ErrorControl(_) => self.value(body, unary.operand),
            UnaryPrefixOperator::BitwiseNot(_) => {
                let (value, kind) = self.value(body, unary.operand)?;
                if kind == Type::Int {
                    return Ok((mir::Expression::Unary(mir::Unary::BitwiseNot, Box::new(value)), kind));
                }

                Ok((mir::Expression::Runtime(NOT, Type::Mixed, vec![boxed(kind, value)]), Type::Mixed))
            }
            UnaryPrefixOperator::Plus(_) => {
                let value = self.value(body, unary.operand)?;
                let one = (mir::Expression::Int(1), Type::Int);

                self.arithmetic(expression, mir::Binary::Multiply, value, one)
            }
            UnaryPrefixOperator::PreIncrement(_) | UnaryPrefixOperator::PreDecrement(_) => {
                self.stepped(body, expression, unary.operand, true)
            }
            _ => self.refuse(expression, "This operator"),
        }
    }

    /// A statement that writes nothing: a text runs its expression and drops the value.
    pub(super) fn dropped(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
        if !self.script {
            return self.refuse(expression, "A statement of this expression");
        }

        Ok(mir::Statement::Evaluate(self.value(body, expression)?.0))
    }

    /// `++` or `--` where its value is read: the new value before the target, and the old one after it.
    pub(super) fn stepped(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        target: &Expression<'_>,
        new: bool,
    ) -> Result<Value, Unsupported> {
        // The target is read apart from the write, so reading it must run nothing.
        if !reads_alone(target) {
            return self.refuse(expression, "An increment of this target inside an expression");
        }
        let step = self.effect(body, expression)?;
        let (read, kind) = self.value(body, target)?;
        let (before, after) = if new { (vec![step], Vec::new()) } else { (Vec::new(), vec![step]) };

        Ok((mir::Expression::Around(before, Box::new(read), after), kind))
    }
}

/// Whether reading the place a second time gives what it holds and does nothing else.
fn reads_alone(place: &Expression<'_>) -> bool {
    match place {
        Expression::Variable(Variable::Direct(_)) | Expression::Literal(_) => true,
        Expression::ArrayAccess(access) => reads_alone(access.array) && reads_alone(access.index),
        Expression::Access(Access::Property(access)) => reads_alone(access.object),
        Expression::Access(Access::StaticProperty(_)) => true,
        _ => false,
    }
}
