//! PHP's `&`, `|`, `^`, `<<`, `>>` and `~` on values of any type.

use mago_span::HasSpan;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::BinaryOperator;

use super::Front;
use super::Value;
use crate::front::Unsupported;
use crate::mir;
use crate::mir::MixedOperator;
use crate::mir::Type;

/// The operator of `&`, `|`, `^`, `<<` or `>>`, or none for another.
pub(super) const fn bitwise_operator(operator: &BinaryOperator<'_>) -> Option<mir::Binary> {
    Some(match operator {
        BinaryOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        BinaryOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        BinaryOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        BinaryOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        BinaryOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

/// The operator of `&=`, `|=`, `^=`, `<<=` or `>>=`, or none for another.
pub(super) const fn bitwise_assignment(operator: &AssignmentOperator) -> Option<mir::Binary> {
    Some(match operator {
        AssignmentOperator::BitwiseAnd(_) => mir::Binary::BitwiseAnd,
        AssignmentOperator::BitwiseOr(_) => mir::Binary::BitwiseOr,
        AssignmentOperator::BitwiseXor(_) => mir::Binary::BitwiseXor,
        AssignmentOperator::LeftShift(_) => mir::Binary::ShiftLeft,
        AssignmentOperator::RightShift(_) => mir::Binary::ShiftRight,
        _ => return None,
    })
}

impl Front<'_> {
    /// Two `int`s take `&`, `|` and `^` as they are. Any other pair, and each shift, runs as PHP runs it.
    pub(super) fn bitwise(
        &self,
        node: &impl HasSpan,
        operator: mir::Binary,
        lhs: Value,
        rhs: Value,
    ) -> Result<Value, Unsupported> {
        let mixed = match operator {
            mir::Binary::BitwiseAnd => MixedOperator::BitwiseAnd,
            mir::Binary::BitwiseOr => MixedOperator::BitwiseOr,
            mir::Binary::BitwiseXor => MixedOperator::BitwiseXor,
            mir::Binary::ShiftLeft => MixedOperator::ShiftLeft,
            mir::Binary::ShiftRight => MixedOperator::ShiftRight,
            _ => return self.refuse(node, "This operator"),
        };
        let shift = matches!(operator, mir::Binary::ShiftLeft | mir::Binary::ShiftRight);
        if !shift && lhs.1 == Type::Int && rhs.1 == Type::Int {
            return Ok((mir::Expression::Binary(operator, Type::Int, Box::new(lhs.0), Box::new(rhs.0)), Type::Int));
        }

        self.mixed(node, mixed, lhs, rhs)
    }

    pub(super) fn bitwise_not(&self, node: &impl HasSpan, value: Value) -> Result<Value, Unsupported> {
        if value.1 == Type::Int {
            return Ok((mir::Expression::Unary(mir::Unary::BitwiseNot, Box::new(value.0)), Type::Int));
        }

        self.mixed(node, MixedOperator::BitwiseNot, value, (mir::Expression::Int(0), Type::Int))
    }
}
