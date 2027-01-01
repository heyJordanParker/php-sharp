//! `BcMath.Number`, which `Decimal` and `BigInteger` work with. A number never changes, so compiled code holds it as
//! a `string` of the runtime that has its digits written once `value` is read, and each member is a function over that.
//! PHP's `RoundingMode`, which its `round` takes, is held as the `int` of its case.

use mago_codex::ttype::atomic::TAtomic;
use mago_codex::ttype::atomic::object::TObject;
use mago_syntax::cst::Argument;
use mago_syntax::cst::ArgumentList;
use mago_syntax::cst::Expression;

use super::Binding;
use super::Body;
use super::Front;
use super::Unsupported;
use crate::builtins::WRITTEN;
use crate::mir;
use crate::mir::Exception;
use crate::mir::Type;

/// The number's class, as the checker names it, in lowercase.
pub(super) const NUMBER: &[u8] = b"bcmath\\number";

/// The mode's enum, as the checker names it, in lowercase.
pub(super) const MODE: &[u8] = b"roundingmode";

/// The cases of `RoundingMode`, in the order the runtime numbers them.
const MODES: [&[u8]; 8] = [
    b"HalfAwayFromZero",
    b"HalfTowardsZero",
    b"HalfEven",
    b"HalfOdd",
    b"TowardsZero",
    b"AwayFromZero",
    b"NegativeInfinity",
    b"PositiveInfinity",
];

impl<'program> Front<'program, '_> {
    /// Whether the standard library's `expression` holds a number. A program's own use of the class is not compiled.
    pub(super) fn holds_number(&self, expression: &Expression<'_>) -> bool {
        // A class's name is no value, so the checker gives it no type.
        if !self.checked.file().is_standard_library || self.names_type(expression) {
            return false;
        }
        let found = self.checked.types().expression_type(expression);
        let found = found.types.iter().filter(|atomic| !matches!(atomic, TAtomic::Null)).collect::<Vec<_>>();

        matches!(found.as_slice(), [TAtomic::Object(TObject::Named(object))]
            if object.name.as_bytes().eq_ignore_ascii_case(NUMBER))
    }

    fn names_type(&self, expression: &Expression<'_>) -> bool {
        matches!(expression.unparenthesized(), Expression::ConstantAccess(name)
            if matches!(self.checked.names().binding(&name.name), Some(Binding::Class | Binding::TypeParameter { .. })))
    }

    /// `new Number(value)`.
    pub(super) fn new_number(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let [value] = self.number_arguments(expression, arguments)?[..] else {
            return self.refuse(expression, "A `new Number` of other than one value");
        };
        if self.type_of(body, value)? == Type::Int {
            return self.number_value(body, value);
        }
        let value = self.number_value(body, value)?;
        let made = mir::Expression::Runtime("sharp_number_new", Type::Text, vec![value]);
        let message = "BcMath\\Number::__construct(): Argument #1 ($num) is not well-formed";

        Ok(number_or_throw(body, made, Exception::Argument, message))
    }

    /// What the member `name` of the number `object` gives, of a property read or a call.
    pub(super) fn number_member(
        &self,
        body: &mut Body<'_>,
        expression: &Expression<'_>,
        object: &Expression<'_>,
        name: &[u8],
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<mir::Expression, Unsupported> {
        let number = self.expression(body, object)?;
        let values = self.number_arguments(expression, arguments)?;
        let call = |symbol, kind, values| mir::Expression::Runtime(symbol, kind, values);
        let omitted = mir::Expression::Int(-1);

        Ok(match (name, values.as_slice()) {
            (b"value", []) if arguments.is_none() => call(WRITTEN, Type::Text, vec![number]),
            (b"scale", []) if arguments.is_none() => call("sharp_number_scale", Type::Int, vec![number]),
            (b"compare", [other]) => {
                let other = self.number_value(body, other)?;
                call("sharp_number_compare", Type::Int, vec![number, other])
            }
            (b"add" | b"sub" | b"mul", [other]) => {
                let symbol = match name {
                    b"add" => "sharp_number_add",
                    b"sub" => "sharp_number_sub",
                    _ => "sharp_number_mul",
                };
                let other = self.number_value(body, other)?;
                call(symbol, Type::Text, vec![number, other])
            }
            (b"div", [other, scale]) => {
                let other = self.number_value(body, other)?;
                let scale = self.expression(body, scale)?;
                let made = call("sharp_number_div", Type::Text, vec![number, other, scale]);
                number_or_throw(body, made, Exception::DivideByZero, "Division by zero")
            }
            (b"mod", [other, scale @ ..]) if scale.len() <= 1 => {
                let other = self.number_value(body, other)?;
                let scale = match scale {
                    [scale] => self.expression(body, scale)?,
                    _ => omitted,
                };
                let made = call("sharp_number_mod", Type::Text, vec![number, other, scale]);
                number_or_throw(body, made, Exception::DivideByZero, "Modulo by zero")
            }
            (b"pow", [exponent, scale @ ..]) if scale.len() <= 1 => {
                let exponent = self.expression(body, exponent)?;
                let scale = match scale {
                    [scale] => self.expression(body, scale)?,
                    _ => omitted,
                };
                call("sharp_number_pow", Type::Text, vec![number, exponent, scale])
            }
            (b"round", [precision, mode]) => {
                let precision = self.expression(body, precision)?;
                let mode = self.expression(body, mode)?;
                call("sharp_number_round", Type::Text, vec![number, precision, mode])
            }
            _ => return self.refuse(expression, "This member of a `Number`"),
        })
    }

    /// The `int` of the case of `RoundingMode` that `case` names.
    pub(super) fn rounding_mode(
        &self,
        expression: &Expression<'_>,
        case: &[u8],
    ) -> Result<mir::Expression, Unsupported> {
        match MODES.iter().position(|mode| *mode == case) {
            Some(mode) => Ok(mir::Expression::Int(mode as i64)),
            None => self.refuse(expression, "This case of `RoundingMode`"),
        }
    }

    fn number_arguments(
        &self,
        expression: &Expression<'_>,
        arguments: Option<&'program ArgumentList<'program>>,
    ) -> Result<Vec<&'program Expression<'program>>, Unsupported> {
        let written = arguments.into_iter().flat_map(|list| list.arguments.iter());
        let values = written.map(|argument| match argument {
            Argument::Positional(argument) if argument.ellipsis.is_none() => Ok(argument.value),
            _ => self.refuse(expression, "A named or spread argument of a `Number`"),
        });

        values.collect()
    }

    /// A number, an `int` or a text, as the text the runtime reads.
    fn number_value(&self, body: &mut Body<'_>, value: &Expression<'_>) -> Result<mir::Expression, Unsupported> {
        let kind = self.type_of(body, value)?;
        let read = self.expression(body, value)?;

        Ok(match kind {
            Type::Int => mir::Expression::Runtime("sharp_number_of_int", Type::Text, vec![read]),
            Type::Text => read,
            _ => return self.refuse(value, "A number of this type"),
        })
    }
}

/// What `made` gives, or the throw of `message` where it gives null.
fn number_or_throw(body: &mut Body<'_>, made: mir::Expression, exception: Exception, message: &str) -> mir::Expression {
    let held = body.temporary(Type::Text);
    let message = Box::new(mir::Expression::Text(message.as_bytes().to_vec()));
    let thrown = mir::Expression::Exception(exception, message);
    let none = mir::Expression::IsNull(Box::new(mir::Expression::Assign(held, Box::new(made))));

    mir::Expression::Conditional(
        Box::new(none),
        Box::new(mir::Expression::Throw(Box::new(thrown), Type::Text)),
        Box::new(mir::Expression::Local(held)),
    )
}
