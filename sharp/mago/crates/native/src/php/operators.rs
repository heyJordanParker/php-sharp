//! PHP's operators on values of any type, for a package's code and for a text.

use mago_span::HasSpan;

use mago_syntax::cst::Access;
use mago_syntax::cst::AssignmentOperator;
use mago_syntax::cst::Binary;
use mago_syntax::cst::BinaryOperator;
use mago_syntax::cst::ClassLikeMemberSelector;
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

/// Whether the operands of `one * two` and its like trade places, as the engine puts a literal before anything else,
/// and a constant before an object just made.
pub(super) fn reorders(operator: mir::Binary, left: &Expression<'_>, right: &Expression<'_>) -> bool {
    let rank = |operand: &Expression<'_>| match operand {
        Expression::Literal(_) => 1,
        Expression::Array(array) if array.elements.is_empty() => 1,
        Expression::ConstantAccess(_) => 2,
        Expression::Instantiation(_) => 4,
        _ => 3,
    };
    let (left, right) = (rank(left), rank(right));

    matches!(
        operator,
        mir::Binary::Multiply | mir::Binary::BitwiseAnd | mir::Binary::BitwiseOr | mir::Binary::BitwiseXor
    ) && left < right
        && (left == 1 || (left, right) == (2, 4))
}

/// What `+=` and its like combine with, or none for `.=`. No value for an operator that combines nothing.
pub(super) fn compound(operator: &AssignmentOperator) -> Option<Option<mir::Binary>> {
    Some(match operator {
        AssignmentOperator::Addition(_) => Some(mir::Binary::Add),
        AssignmentOperator::Subtraction(_) => Some(mir::Binary::Subtract),
        AssignmentOperator::Multiplication(_) => Some(mir::Binary::Multiply),
        AssignmentOperator::Modulo(_) => Some(mir::Binary::Remainder),
        AssignmentOperator::Concat(_) => None,
        _ => Some(assigned_of(operator)?),
    })
}

fn assigned_of(operator: &AssignmentOperator) -> Option<mir::Binary> {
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

    /// `~` and `+` before a value of a text.
    pub(super) fn loose_unary(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
        unary: &UnaryPrefix<'_>,
    ) -> Result<Value, Unsupported> {
        match unary.operator {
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
            _ => self.refuse(expression, "This operator"),
        }
    }

    /// A statement that writes nothing: it runs the expression and drops the value.
    pub(super) fn dropped(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<mir::Statement, Unsupported> {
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
            mir::Binary::Power => return self.mixed(node, MixedOperator::Power, lhs, rhs),
            _ => return self.refuse(node, "This operator"),
        };
        let shift = matches!(operator, mir::Binary::ShiftLeft | mir::Binary::ShiftRight);
        if !shift && lhs.1 == Type::Int && rhs.1 == Type::Int {
            return Ok((mir::Expression::Binary(operator, Type::Int, Box::new(lhs.0), Box::new(rhs.0)), Type::Int));
        }

        self.mixed(node, mixed, lhs, rhs)
    }

    /// What a chain of entries and properties of compiled code holds, or null where a step is not there, as `??` reads
    /// one. None for what is no such chain.
    pub(super) fn quiet_read(
        &mut self,
        body: &mut Body,
        expression: &Expression<'_>,
    ) -> Result<Option<mir::Expression>, Unsupported> {
        // A quiet read of a variable that may hold nothing takes its local, whose nothing is null.
        if let Expression::Variable(Variable::Direct(variable)) = expression
            && self.is_unsettled(variable.name)
            && let Some(&local) = body.names.get(variable.name)
        {
            return Ok(Some(mir::Expression::Local(local)));
        }
        let (held, property) = match expression {
            Expression::Access(access @ Access::StaticProperty(_)) => {
                return Ok(Some(self.field_quiet(body, access)?));
            }
            // A property that holds a shared value is read through it, and is always there.
            Expression::Access(held @ Access::Property(access))
                if matches!(&access.property, ClassLikeMemberSelector::Identifier(name) if self.bound_named(name.value))
                    && self.property(body, held).is_ok_and(|(.., property)| self.celled(&property)) =>
            {
                let (value, kind) = self.value(body, expression)?;

                return Ok(Some(super::boxed(kind, value)));
            }
            Expression::ArrayAccess(access) => (access.array, None),
            Expression::Access(Access::Property(access)) => match &access.property {
                ClassLikeMemberSelector::Identifier(name) => (access.object, Some(name.value)),
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        let held = match self.quiet_read(body, held)? {
            Some(read) => read,
            None => self.value_of(body, held, Type::Mixed)?,
        };
        let key = match (property, expression) {
            (None, Expression::ArrayAccess(access)) => self.value_of(body, access.index, Type::Mixed)?,
            (name, _) => super::boxed(Type::Text, mir::Expression::Text(name.unwrap_or_default().to_vec())),
        };
        let from = mir::Expression::Text(self.classes[self.class].full.to_vec());
        let passed = vec![held, mir::Expression::Bool(property.is_some()), key, from];

        Ok(Some(mir::Expression::Runtime("sharp_look_step", Type::Mixed, passed)))
    }

    /// Whether a method's `isset` of the values holds: each one is there and is not null, asked in their order.
    pub(super) fn method_isset<'argument>(
        &mut self,
        body: &mut Body,
        values: impl Iterator<Item = &'argument Expression<'argument>>,
    ) -> Result<mir::Expression, Unsupported> {
        let mut all = None;
        for value in values {
            let set = self.method_isset_one(body, value)?;
            all = Some(match all {
                Some(before) => mir::Expression::And(Box::new(before), Box::new(set)),
                None => set,
            });
        }

        Ok(all.unwrap_or(mir::Expression::Bool(true)))
    }

    fn method_isset_one(&mut self, body: &mut Body, value: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        if self.loose_property(body, value) {
            return self.loose_isset(body, std::iter::once(value));
        }
        // An entry of an array, or of an object, that no other entry holds is asked for in one step.
        if let Expression::ArrayAccess(access) = value
            && !matches!(access.array, Expression::ArrayAccess(_))
        {
            if let Some(held) = self.untyped(body, access.array)? {
                let key = self.value_of(body, access.index, Type::Mixed)?;

                return Ok(mir::Expression::Runtime("sharp_offset_isset", Type::Bool, vec![held, key]));
            }
            let array = Box::new(self.value_of(body, access.array, Type::Array)?);
            let key = Box::new(self.value_of(body, access.index, Type::Mixed)?);

            return Ok(mir::Expression::ArrayIsset(array, key));
        }
        let held = match self.quiet_read(body, value)? {
            Some(read) => read,
            None if matches!(value, Expression::Access(Access::Property(_))) => {
                return self.refuse(value, "An `isset` of a computed property");
            }
            None => self.value_of(body, value, Type::Mixed)?,
        };
        let missing = mir::Expression::IsNull(Box::new(held));

        Ok(mir::Expression::Unary(mir::Unary::Not, Box::new(missing)))
    }

    /// `<=>`, `**` and `xor`.
    pub(super) fn other_operator(&mut self, body: &mut Body, binary: &Binary<'_>) -> Result<Value, Unsupported> {
        if matches!(binary.operator, BinaryOperator::LowXor(_)) {
            let lhs = Box::new(self.truth(body, binary.lhs)?);
            let rhs = Box::new(self.truth(body, binary.rhs)?);

            return Ok((mir::Expression::Binary(mir::Binary::NotEqual, Type::Bool, lhs, rhs), Type::Bool));
        }
        let operator = match binary.operator {
            BinaryOperator::Spaceship(_) => MixedOperator::Compare,
            _ => MixedOperator::Power,
        };
        let lhs = self.value(body, binary.lhs)?;
        let rhs = self.value(body, binary.rhs)?;

        self.mixed(binary, operator, lhs, rhs)
    }

    pub(super) fn bitwise_not(&self, node: &impl HasSpan, value: Value) -> Result<Value, Unsupported> {
        if value.1 == Type::Int {
            return Ok((mir::Expression::Unary(mir::Unary::BitwiseNot, Box::new(value.0)), Type::Int));
        }

        self.mixed(node, MixedOperator::BitwiseNot, value, (mir::Expression::Int(0), Type::Int))
    }
}
